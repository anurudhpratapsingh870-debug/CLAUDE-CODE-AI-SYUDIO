import crypto from 'node:crypto';
import {
  scanWorkspaceFiles,
  getWorkspaceGitDiffHunks,
  getCurrentBranch,
  loadSettings,
  upsertTask,
  recordUsageTelemetry,
  createCheckpointSnapshot,
} from './workspace.mjs';
import {
  buildCodeDependencyGraph,
  loadProjectMemory,
  runWorkspaceVerificationGate,
  scanInstructionPoisoning,
} from './intelligence.mjs';
import { MODEL_CATALOG, resolveModelSpec } from './agent.mjs';
import { searchSymbolsBM25 } from '../logic.mjs';

export const DEFAULT_ROLE_ROUTING = {
  architect: 'gemini-2.5-pro',
  developer: 'gpt-4.1',
  tester: 'gemini-2.5-flash',
  reviewer: 'claude-sonnet-4-20250514',
};

/**
 * Resolve the ordered fallback chain for a given role model so transient outages
 * or missing keys degrade predictably without stalling an engineering mission.
 */
export function resolveRoleModelChain(role, settings, vaultManager) {
  const roleMap = { ...DEFAULT_ROLE_ROUTING, ...(settings?.roleModels || {}) };
  const primaryId = roleMap[role] || DEFAULT_ROLE_ROUTING[role] || MODEL_CATALOG[0].id;
  const primaryResolved = resolveModelSpec(primaryId, vaultManager);

  const candidates = [];
  const seen = new Set();
  const pushUnique = (spec, hasKey) => {
    if (!spec || seen.has(spec.id)) return;
    seen.add(spec.id);
    candidates.push({
      id: spec.id,
      label: spec.label,
      provider: spec.provider,
      hasKey: Boolean(hasKey),
      ready: Boolean(hasKey),
      costPer1kInput: spec.costPer1kInput || 0,
      costPer1kOutput: spec.costPer1kOutput || 0,
    });
  };

  pushUnique(
    primaryResolved.spec,
    Boolean(primaryResolved.secret) || primaryResolved.spec.protocol === 'ollama' || primaryResolved.spec.protocol === 'local'
  );
  for (const m of MODEL_CATALOG) {
    const hasKey = m.protocol === 'ollama' || m.protocol === 'local' || Boolean(vaultManager.resolveProviderSecret(m.providerKey));
    if (hasKey) pushUnique(m, true);
  }
  return {
    role,
    requestedModel: primaryId,
    selectedModel: primaryResolved.spec.id,
    selectedLabel: primaryResolved.spec.label,
    missingKey: Boolean(primaryResolved.missingKey),
    downgraded: false,
    fallbackChain: candidates,
  };
}

/**
 * Pure task planner that decomposes an engineering goal into deterministic Architect,
 * Developer, Tester, and Reviewer stages with explicit file ownership boundaries.
 */
export function planOrchestrationStages(goal, files, graph, { requestedFiles = [] } = {}) {
  const cleanGoal = String(goal || '').trim();
  const hits = searchSymbolsBM25(files || [], cleanGoal, 6);
  const owned = [];
  const addOwned = (p) => {
    const clean = String(p || '').replace(/^\/+/, '').trim();
    if (clean && !owned.includes(clean)) owned.push(clean);
  };
  for (const f of requestedFiles) addOwned(f);
  for (const h of hits.slice(0, 4)) addOwned(h.path);

  const impactedCallers = [];
  for (const rel of owned) {
    const node = graph?.files?.[rel];
    if (node && Array.isArray(node.importedBy)) {
      for (const caller of node.importedBy) {
        if (!owned.includes(caller) && !impactedCallers.includes(caller)) {
          impactedCallers.push(caller);
        }
      }
    }
  }

  return {
    goal: cleanGoal,
    ownedFiles: owned.slice(0, 6),
    impactedCallers: impactedCallers.slice(0, 8),
    bm25Matches: hits.slice(0, 5).map((h) => ({ path: h.path, score: h.score, symbols: h.symbols || [] })),
    stages: [
      { id: 'architect', role: 'Architect', mode: 'read-only', objective: 'Map relevant symbols, dependency callers, and file ownership scope.' },
      { id: 'developer', role: 'Developer', mode: 'scoped-write', objective: 'Apply minimal surgical changes strictly within owned files with checkpoint.' },
      { id: 'tester', role: 'Tester', mode: 'verify', objective: 'Execute workspace syntax, lint, and test gates with honest pass/fail telemetry.' },
      { id: 'reviewer', role: 'Reviewer', mode: 'audit', objective: 'Audit uncommitted diffs, security hazards, prompt-injection rules, and caller impact.' },
    ],
  };
}

const REVIEW_HAZARD_RULES = [
  {
    id: 'SEC-001',
    severity: 'high',
    label: 'Dynamic code evaluation (eval / new Function)',
    regex: /\b(?:eval\s*\(|new\s+Function\s*\()/,
  },
  {
    id: 'SEC-002',
    severity: 'high',
    label: 'Potential hardcoded credential or API token',
    regex: /\b(?:sk-[A-Za-z0-9]{20,}|nvapi-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{24,})\b/,
  },
  {
    id: 'SEC-003',
    severity: 'medium',
    label: 'Raw HTML injection surface (innerHTML / dangerouslySetInnerHTML)',
    regex: /\b(?:dangerouslySetInnerHTML|\.innerHTML\s*=)/,
  },
  {
    id: 'QUAL-001',
    severity: 'low',
    label: 'Leftover debugger statement',
    regex: /^\s*debugger\s*;?\s*$/m,
  },
];

/**
 * Independent static & diff Reviewer that audits added lines or target files
 * and returns a structured APPROVE / CHANGES_REQUESTED verdict.
 */
export function runIndependentCodeReview({ diffFiles = [], inspectedFiles = [], graph = null, verification = null }) {
  const findings = [];

  // 1. Audit verification gate outcome first
  if (verification && !verification.allPassed) {
    findings.push({
      severity: 'high',
      code: 'VERIFY-FAIL',
      file: 'workspace',
      message: `${verification.failedCount} of ${verification.totalChecks} verification check(s) failed; resolve failures before shipping.`,
    });
  }

  // 2. Scan added lines in git diff (or inspected files when diff is clean)
  const scanTarget = [];
  if (diffFiles.length > 0) {
    for (const df of diffFiles) {
      const addedLines = [];
      for (const h of df.hunks || []) {
        for (const l of h.lines || []) {
          if (l.kind === 'add') addedLines.push(l.text);
        }
      }
      if (addedLines.length > 0) {
        scanTarget.push({ path: df.path, text: addedLines.join('\n'), source: 'diff' });
      }
    }
  } else {
    for (const f of inspectedFiles.slice(0, 6)) {
      if (typeof f.content === 'string' && f.content.length > 0) {
        scanTarget.push({ path: f.path, text: f.content, source: 'file' });
      }
    }
  }

  for (const item of scanTarget) {
    // Skip scanning test fixtures and security rule-catalog source files during read-only full-file scans
    if (/\.test\.(?:mjs|js|ts)$/.test(item.path)) continue;
    if (
      item.source === 'file' &&
      /(?:^|\/)(?:reliability_guard\.rs|security\.mjs|intelligence\.mjs|orchestrator\.mjs)$/.test(item.path)
    ) {
      continue;
    }
    for (const rule of REVIEW_HAZARD_RULES) {
      if (rule.regex.test(item.text)) {
        // Allow innerHTML in UI renderer files if not flagged as high severity
        if (rule.id === 'SEC-003' && item.source === 'file') continue;
        findings.push({
          severity: rule.severity,
          code: rule.id,
          file: item.path,
          message: rule.label,
        });
      }
    }
    const isInstructionDoc = /(?:^|\/)(?:CASTFORGE\.md|CLAUDE\.md|AGENTS\.md|\.cursorrules)$|\.(?:md|txt|rules)$/i.test(item.path);
    if (item.source === 'diff' || isInstructionDoc) {
      const pi = scanInstructionPoisoning(item.text);
      if (pi.blocked) {
        findings.push({
          severity: 'high',
          code: 'CF-015',
          file: item.path,
          message: `Prompt-injection pattern detected: ${pi.findings.map((x) => x.label).join(', ')}`,
        });
      }
    }
  }

  // 3. Downstream caller blast-radius awareness
  const callerWarnings = [];
  for (const df of diffFiles) {
    const node = graph?.files?.[df.path];
    if (node && node.importedBy.length >= 2) {
      callerWarnings.push(`${df.path} is imported by ${node.importedBy.length} downstream file(s): ${node.importedBy.slice(0, 4).join(', ')}`);
    }
  }

  const highCount = findings.filter((f) => f.severity === 'high').length;
  const verdict = highCount > 0 ? 'CHANGES_REQUESTED' : 'APPROVE';

  return {
    verdict,
    highCount,
    findingCount: findings.length,
    auditedTargets: scanTarget.length,
    callerWarnings,
    findings: findings.slice(0, 12),
    summary:
      verdict === 'APPROVE'
        ? `Approved (${scanTarget.length} target(s) audited, 0 high-severity issues${callerWarnings.length ? `, ${callerWarnings.length} caller impact note(s)` : ''}).`
        : `Changes requested: ${highCount} high-severity issue(s) across ${findings.length} total finding(s).`,
  };
}

/**
 * Execute a full, honest 4-stage Multi-Agent Engineering Pipeline:
 * Architect -> Developer -> Tester (Verification Gate) -> Independent Reviewer.
 */
export async function runMultiAgentOrchestration(workspaceRoot, vaultManager, agentRuntime, options = {}) {
  const startedAt = Date.now();
  const goal = String(options.goal || '').trim();
  if (!goal) {
    return { ok: false, error: 'Provide an engineering goal to orchestrate.' };
  }

  const runId = `orch-${crypto.randomBytes(4).toString('hex')}`;
  const mode = options.mode === 'apply' ? 'apply' : 'plan-verify';
  const requestedFiles = Array.isArray(options.ownedFiles) ? options.ownedFiles.map(String) : [];
  const skipShellTests = options.skipShellTests === true;
  const settings = loadSettings(workspaceRoot);
  const branch = getCurrentBranch(workspaceRoot);

  upsertTask(workspaceRoot, {
    id: runId,
    kind: 'orchestration',
    prompt: `[Orchestrator:${mode}] ${goal.slice(0, 140)}`,
    mode: mode === 'apply' ? 'Auto Swarm' : 'Plan',
    model: resolveRoleModelChain('architect', settings, vaultManager).selectedModel,
    branch,
    status: 'RUNNING',
    startedAt: new Date().toISOString(),
    editedFiles: [],
  });
  recordUsageTelemetry(workspaceRoot, { runStarted: true });

  const stages = [];
  let editedFiles = [];
  let totalCostUsd = 0;
  let totalInput = 0;
  let totalOutput = 0;
  let checkpointId = null;

  try {
    // STAGE 1: ARCHITECT (Read-only repo intelligence, memory, dependency callers & ownership lock)
    const archStart = Date.now();
    const archRoute = resolveRoleModelChain('architect', settings, vaultManager);
    const scan = scanWorkspaceFiles(workspaceRoot, { maxFiles: 220, maxFileBytes: 512 * 1024 });
    const graph = buildCodeDependencyGraph(scan.files);
    const mem = loadProjectMemory(workspaceRoot);
    const plan = planOrchestrationStages(goal, scan.files, graph, { requestedFiles });

    stages.push({
      id: 'architect',
      role: 'Architect',
      status: 'PASSED',
      model: archRoute.selectedLabel,
      durationMs: Math.max(1, Date.now() - archStart),
      ownedFiles: plan.ownedFiles,
      summary: `Indexed ${scan.indexedCount} files, locked ${plan.ownedFiles.length} owned target(s), mapped ${plan.impactedCallers.length} downstream caller(s)${mem.hasMemory ? ` using ${mem.activePath}` : ''}.`,
      detail: [
        plan.ownedFiles.length ? `Owned files: ${plan.ownedFiles.join(', ')}` : 'Owned files: workspace-wide discovery',
        plan.impactedCallers.length ? `Downstream callers to protect: ${plan.impactedCallers.join(', ')}` : 'No external downstream callers impacted.',
      ].join('\n'),
    });

    // STAGE 2: DEVELOPER (Scoped execution inside ownedFiles when mode === 'apply', or dry-run plan when 'plan-verify')
    const devStart = Date.now();
    const devRoute = resolveRoleModelChain('developer', settings, vaultManager);
    if (mode === 'apply' && agentRuntime) {
      const cp = createCheckpointSnapshot(workspaceRoot, `Pre-orchestrate: ${goal.slice(0, 28)}`);
      checkpointId = cp.checkpoint.id;
      const devRes = await agentRuntime.runAgentMission(
        {
          prompt: [
            `[Orchestrated Developer Stage] Goal: ${goal}`,
            plan.ownedFiles.length ? `Strict owned files: ${plan.ownedFiles.join(', ')}` : '',
            plan.impactedCallers.length ? `Protect downstream callers: ${plan.impactedCallers.join(', ')}` : '',
          ].filter(Boolean).join('\n'),
          mode: 'Local',
          effort: options.effort || 'Medium',
          model: devRoute.selectedModel,
          ownedFiles: plan.ownedFiles,
        },
        null
      );
      editedFiles = Array.isArray(devRes?.editedFiles) ? devRes.editedFiles : [];
      if (devRes?.usage) {
        totalInput += Number(devRes.usage.input || 0);
        totalOutput += Number(devRes.usage.output || 0);
        totalCostUsd += Number(devRes.usage.costUsd || 0);
      }
      stages.push({
        id: 'developer',
        role: 'Developer',
        status: devRes && devRes.ok ? 'PASSED' : 'FAILED',
        model: devRes?.model || devRoute.selectedLabel,
        durationMs: Math.max(1, Date.now() - devStart),
        ownedFiles: editedFiles.length ? editedFiles : plan.ownedFiles,
        summary: devRes && devRes.ok
          ? `Completed with ${editedFiles.length} file edit(s) (checkpoint ${checkpointId}).`
          : `Developer stage stopped: ${devRes?.prose || 'Execution failed'}`,
        detail: String(devRes?.prose || '').slice(0, 600),
      });
    } else {
      stages.push({
        id: 'developer',
        role: 'Developer',
        status: 'SKIPPED',
        model: devRoute.selectedLabel,
        durationMs: Math.max(1, Date.now() - devStart),
        ownedFiles: plan.ownedFiles,
        summary: 'Dry-run Plan & Verify mode: no files modified (switch execution mode to Apply & Verify to edit files).',
        detail: plan.ownedFiles.length
          ? `Scoped write lock ready for: ${plan.ownedFiles.join(', ')}`
          : 'Ready to execute against workspace targets.',
      });
    }

    // STAGE 3: TESTER (Real Workspace Verification Gate — syntax, lint, tests)
    const testStart = Date.now();
    const testRoute = resolveRoleModelChain('tester', settings, vaultManager);
    const verification = await runWorkspaceVerificationGate(workspaceRoot, {
      focusFiles: editedFiles,
      skipShellTests,
    });
    stages.push({
      id: 'tester',
      role: 'Tester',
      status: verification.allPassed ? 'PASSED' : 'FAILED',
      model: `${testRoute.selectedLabel} + Verify Gate`,
      durationMs: Math.max(1, Date.now() - testStart),
      ownedFiles: editedFiles,
      summary: verification.allPassed
        ? `All ${verification.passedCount}/${verification.totalChecks} verification checks passed in ${verification.totalDurationMs}ms.`
        : `${verification.failedCount}/${verification.totalChecks} verification check(s) failed.`,
      detail: (verification.checks || [])
        .map((c) => `[${c.passed ? 'PASS' : 'FAIL'}] ${c.label} (${c.durationMs}ms) — ${c.summary}`)
        .join('\n'),
    });

    // STAGE 4: REVIEWER (Independent diff, security, CF-015 & caller blast-radius audit)
    const revStart = Date.now();
    const revRoute = resolveRoleModelChain('reviewer', settings, vaultManager);
    const diff = getWorkspaceGitDiffHunks(workspaceRoot);
    const inspectedObjs = scan.files.filter((f) => plan.ownedFiles.includes(f.path));
    const review = runIndependentCodeReview({
      diffFiles: diff.files,
      inspectedFiles: inspectedObjs,
      graph,
      verification,
    });
    stages.push({
      id: 'reviewer',
      role: 'Reviewer',
      status: review.verdict === 'APPROVE' ? 'PASSED' : 'FAILED',
      model: revRoute.selectedLabel,
      durationMs: Math.max(1, Date.now() - revStart),
      ownedFiles: diff.files.map((d) => d.path),
      summary: review.summary,
      detail: [
        ...review.findings.map((f) => `[${f.severity.toUpperCase()} ${f.code}] ${f.file}: ${f.message}`),
        ...review.callerWarnings.map((w) => `[IMPACT] ${w}`),
      ].join('\n') || 'Zero security, prompt-injection, or verification blockers detected.',
    });

    const overallPassed = stages.every((s) => s.status === 'PASSED' || s.status === 'SKIPPED');
    const totalDurationMs = Math.max(1, Date.now() - startedAt);
    const status = overallPassed ? 'COMPLETED' : 'FAILED';

    upsertTask(workspaceRoot, {
      id: runId,
      status,
      editedFiles,
      checkpointId,
      verdict: review.verdict,
      stages: stages.map(({ id, role, status: st, durationMs, summary }) => ({ id, role, status: st, durationMs, summary })),
      usage: { input: totalInput, output: totalOutput, costUsd: Number(totalCostUsd.toFixed(6)) },
      endedAt: new Date().toISOString(),
    });
    recordUsageTelemetry(workspaceRoot, {
      completed: overallPassed,
      failed: !overallPassed,
    });

    return {
      ok: true,
      runId,
      goal,
      mode,
      branch,
      status,
      verdict: review.verdict,
      allPassed: overallPassed,
      checkpointId,
      editedFiles,
      totalDurationMs,
      plan,
      verification,
      review,
      stages,
    };
  } catch (err) {
    upsertTask(workspaceRoot, {
      id: runId,
      status: 'FAILED',
      error: err.message,
      endedAt: new Date().toISOString(),
    });
    recordUsageTelemetry(workspaceRoot, { failed: true });
    return {
      ok: false,
      runId,
      error: err.message || 'Orchestration failed.',
      stages,
    };
  }
}
