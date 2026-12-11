import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  executeSandboxedCommand,
  redactSecrets,
  resolveConfinedPath,
  validateSameOriginRequest,
} from './backend/security.mjs';
import { execFileSync } from 'node:child_process';
import { createVaultManager } from './backend/vault.mjs';
import {
  scanWorkspaceFiles,
  isGitRepository,
  getCurrentBranch,
  listGitWorktrees,
  createGitWorktree,
  mergeGitBranch,
  getWorkspaceGitDiffHunks,
  readWorkspaceFile,
  writeWorkspaceFileAtomic,
  deleteWorkspaceFile,
  renameWorkspaceFile,
  listCheckpoints,
  createCheckpointSnapshot,
  restoreCheckpointSnapshot,
  loadSessions,
  saveSessions,
  loadSettings,
  saveSettings,
  loadTasks,
  markInterruptedTasksOnBoot,
  loadTelemetry,
  loadWorkflows,
  saveWorkflows,
  loadMcpConfig,
  saveMcpConfig,
  getTrustStatus,
  setTrustStatus,
  runReliabilitySuiteCheck,
  exportRedactedDiagnosticBundle,
  closeWorkspaceDb,
} from './backend/workspace.mjs';
import { probeMcpServer, callMcpServerTool, closeMcpPool } from './backend/mcp.mjs';
import { createAgentRuntime, MODEL_CATALOG, validateFileSyntax } from './backend/agent.mjs';
import {
  loadProjectMemory,
  saveProjectMemory,
  generateProjectContextMarkdown,
  getWorkspaceCodeIntel,
  runWorkspaceVerificationGate,
  analyzeWorkspaceHealth,
} from './backend/intelligence.mjs';
import { runMultiAgentOrchestration } from './backend/orchestrator.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_WORKSPACE = process.env.CASTFORGE_WORKSPACE
  ? path.resolve(process.env.CASTFORGE_WORKSPACE)
  : path.resolve(__dirname, '..');

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
};

function sendJson(res, code, data) {
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Cache-Control': 'no-store',
  });
  res.end(JSON.stringify(data));
}

function readJsonBody(req, maxBytes = 1024 * 1024) {
  return new Promise((resolve, reject) => {
    let raw = '';
    let size = 0;
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > maxBytes) {
        req.destroy();
        const err = new Error('Request payload too large.');
        err.statusCode = 413;
        reject(err);
        return;
      }
      raw += chunk.toString('utf8');
    });
    req.on('end', () => {
      try {
        resolve(raw ? JSON.parse(raw) : {});
      } catch {
        reject(new Error('Invalid JSON payload.'));
      }
    });
    req.on('error', reject);
  });
}

let cachedBuildInfo = null;
function getBuildInfo(repoRoot) {
  if (cachedBuildInfo) return cachedBuildInfo;
  let version = '0.0.0';
  let commit = 'unknown';
  try {
    const pkgPath = path.resolve(__dirname, '..', 'package.json');
    if (fs.existsSync(pkgPath)) {
      const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
      if (pkg && pkg.version) version = String(pkg.version);
    }
  } catch { /* ignore */ }
  try {
    commit = execFileSync('git', ['rev-parse', '--short', 'HEAD'], {
      cwd: repoRoot,
      stdio: ['ignore', 'pipe', 'ignore'],
      timeout: 1500,
    })
      .toString('utf8')
      .trim() || 'unknown';
  } catch { /* ignore */ }
  cachedBuildInfo = {
    version,
    commit,
    runtime: 'node-preview',
    assetSource: 'disk-web-preview',
  };
  return cachedBuildInfo;
}

function buildModelsPayload(vault) {
  return MODEL_CATALOG.map((m) => {
    if (m.protocol === 'local') {
      return {
        id: m.id,
        label: m.label,
        provider: m.provider,
        providerKey: m.providerKey,
        protocol: m.protocol,
        ctx: m.ctx,
        maxContextTokens: m.maxContextTokens,
        supportsTools: m.supportsTools,
        supportsVision: m.supportsVision,
        costPer1kInput: 0,
        costPer1kOutput: 0,
        keyState: 'local',
        statusLabel: 'Built-in Local (no key required)',
        hasKey: true,
        validated: true,
        locked: false,
        source: 'builtin',
        validationReason: '',
        ready: true,
      };
    }
    if (m.protocol === 'ollama') {
      return {
        id: m.id,
        label: m.label,
        provider: m.provider,
        providerKey: m.providerKey,
        protocol: m.protocol,
        ctx: m.ctx,
        maxContextTokens: m.maxContextTokens,
        supportsTools: m.supportsTools,
        supportsVision: m.supportsVision,
        costPer1kInput: 0,
        costPer1kOutput: 0,
        keyState: 'local',
        statusLabel: 'Local Ollama (optional endpoint)',
        hasKey: true,
        validated: false,
        locked: false,
        source: 'local',
        validationReason: '',
        ready: true,
      };
    }
    const pStatus = vault.getProviderStatus(m.providerKey);
    return {
      id: m.id,
      label: m.label,
      provider: m.provider,
      providerKey: m.providerKey,
      protocol: m.protocol,
      ctx: m.ctx,
      maxContextTokens: m.maxContextTokens,
      supportsTools: m.supportsTools,
      supportsVision: m.supportsVision,
      costPer1kInput: m.costPer1kInput || 0,
      costPer1kOutput: m.costPer1kOutput || 0,
      keyState: pStatus.keyState,
      statusLabel: pStatus.statusLabel,
      hasKey: pStatus.hasKey,
      validated: pStatus.keyState === 'validated',
      locked: pStatus.locked,
      source: pStatus.source,
      checkedAt: pStatus.checkedAt,
      httpStatus: pStatus.httpStatus,
      validationReason: pStatus.validationReason,
      // Never claim ready solely from a failed or missing key; only validated keys are "validated"
      ready: pStatus.keyState === 'validated',
    };
  });
}

export function createPreviewServer({ workspaceRoot = DEFAULT_WORKSPACE, staticDir = __dirname } = {}) {
  const vault = createVaultManager(workspaceRoot);
  const agent = createAgentRuntime(workspaceRoot, vault);
  const activeShellRuns = new Map();
  let currentShellCwd = workspaceRoot;
  markInterruptedTasksOnBoot(workspaceRoot);

  const applyConfinedCdTarget = (rawTarget) => {
    const target = String(rawTarget || '.').trim().replace(/^["']|["']$/g, '') || '.';
    const rootReal = fs.realpathSync(workspaceRoot);
    let nextCandidate;
    if (target === '~' || target === '/') {
      nextCandidate = rootReal;
    } else {
      nextCandidate = path.resolve(currentShellCwd, target);
    }
    if (!fs.existsSync(nextCandidate) || !fs.statSync(nextCandidate).isDirectory()) {
      return { ok: false, exitCode: 1, cwd: currentShellCwd, output: `cd: no such directory: ${target}` };
    }
    const nextReal = fs.realpathSync(nextCandidate);
    if (nextReal !== rootReal && !nextReal.startsWith(rootReal + path.sep)) {
      return { ok: false, exitCode: 1, cwd: currentShellCwd, output: 'cd: cannot navigate outside workspace root.' };
    }
    currentShellCwd = nextReal;
    return { ok: true, exitCode: 0, cwd: currentShellCwd, output: `cwd -> ${currentShellCwd}` };
  };

  const processLeadingCd = (cmd) => {
    const trim = String(cmd || '').trim();
    const compoundMatch = trim.match(/^(?:cd|set-location)\s+(.+?)\s*(?:&&|;)\s*([\s\S]+)$/i);
    if (compoundMatch) {
      const targetPart = compoundMatch[1].trim();
      const restCmd = compoundMatch[2].trim();
      if (!/[|&;<>`$\n]/.test(targetPart) && restCmd) {
        const cdRes = applyConfinedCdTarget(targetPart);
        if (!cdRes.ok) return { done: cdRes };
        return { nextCmd: restCmd, cdNote: cdRes.output };
      }
      return { nextCmd: trim };
    }
    if (/[;&|]/.test(trim)) return { nextCmd: trim };
    const parts = trim.split(/\s+/);
    const first = (parts[0] || '').toLowerCase();
    if (first !== 'cd' && first !== 'set-location') return { nextCmd: trim };
    const target = parts.length === 1 ? '~' : parts.slice(1).join(' ');
    return { done: applyConfinedCdTarget(target) };
  };

  const server = http.createServer(async (req, res) => {
    const parsedUrl = new URL(req.url || '/', 'http://localhost');
    const urlPath = parsedUrl.pathname;
    const method = (req.method || 'GET').toUpperCase();

    if (method === 'HEAD') {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      return res.end();
    }

    if (urlPath.startsWith('/api/')) {
      const originCheck = validateSameOriginRequest(req);
      if (!originCheck.ok) {
        return sendJson(res, 403, { ok: false, error: originCheck.error });
      }
    }

    try {
      if (method === 'GET' && urlPath === '/api/heartbeat') {
        return sendJson(res, 200, { ok: true, backend: 'castforge-unified-node' });
      }

      if (method === 'GET' && urlPath === '/api/health') {
        return sendJson(res, 200, { ok: true, status: 'healthy', cwd: currentShellCwd });
      }

      if (method === 'GET' && urlPath === '/api/diagnostics') {
        const diagnostics = [];
        const scan = scanWorkspaceFiles(workspaceRoot, { maxFiles: 250, maxFileBytes: 512 * 1024, inlineContentLimitBytes: 64 * 1024 });
        for (const f of scan.files) {
          if (f.path.endsWith('.js') || f.path.endsWith('.mjs')) {
            try {
              execFileSync(process.execPath, ['--check', path.join(workspaceRoot, f.path)], { stdio: 'pipe' });
            } catch (err) {
              diagnostics.push({
                file: f.path,
                line: 1,
                column: 1,
                severity: 'Error',
                code: 'syntax',
                message: String(err.stderr || err.message || 'Syntax error').slice(0, 220),
              });
            }
          }
        }
        return sendJson(res, 200, {
          ok: true,
          report: {
            tool_used: 'node --check / static web audit',
            success: diagnostics.length === 0,
            error_count: diagnostics.length,
            warning_count: 0,
            raw_summary: diagnostics.length === 0
              ? `Validated ${scan.files.length} workspace file(s) with 0 errors.`
              : `${diagnostics.length} diagnostic issue(s) found.`,
            diagnostics,
          },
        });
      }

      if (method === 'GET' && urlPath === '/api/desktop-state') {
        const scan = scanWorkspaceFiles(workspaceRoot, {
          maxFiles: 300,
          maxFileBytes: 1024 * 1024,
          inlineContentLimitBytes: 48 * 1024,
        });
        const diff = getWorkspaceGitDiffHunks(workspaceRoot);
        const diffMap = new Map(diff.files.map((f) => [f.path, f.hunks]));
        const files = scan.files.map((f) => ({
          path: f.path,
          size: f.size,
          lines: f.lines,
          lazy: f.lazy,
          sha256: f.sha256,
          content: f.content,
          originalContent: f.originalContent,
          hunks: diffMap.get(f.path) || [],
        }));
        const vaultSummary = vault.readSummary();
        const models = buildModelsPayload(vault);
        const projectMemory = loadProjectMemory(workspaceRoot);
        return sendJson(res, 200, {
          ok: true,
          native_desktop: true,
          backend_kind: 'unified-server',
          buildInfo: getBuildInfo(workspaceRoot),
          workspace_root: workspaceRoot,
          workspace_name: path.basename(workspaceRoot),
          cwd: currentShellCwd,
          is_git_repo: isGitRepository(workspaceRoot),
          branch: getCurrentBranch(workspaceRoot),
          trusted: getTrustStatus(workspaceRoot),
          file_count: files.length,
          indexed_file_count: scan.indexedCount,
          index_duration_ms: scan.durationMs,
          files,
          worktrees: listGitWorktrees(workspaceRoot),
          checkpoints: listCheckpoints(workspaceRoot).map(({ id, label, time, files: count }) => ({
            id,
            label,
            time,
            files: count,
          })),
          workflows: loadWorkflows(workspaceRoot),
          mcpServers: loadMcpConfig(workspaceRoot),
          sessions: loadSessions(workspaceRoot),
          settings: loadSettings(workspaceRoot),
          tasks: loadTasks(workspaceRoot),
          telemetry: loadTelemetry(workspaceRoot),
          projectMemory: {
            hasMemory: projectMemory.hasMemory,
            activePath: projectMemory.activePath,
            activeSafe: projectMemory.activeSafe,
            detected: projectMemory.detected,
            stack: projectMemory.stack,
          },
          models,
          providerStatuses: vaultSummary.provider_statuses || [],
          vault: vaultSummary,
        });
      }

      if (method === 'POST' && urlPath === '/api/pick-folder') {
        return sendJson(res, 200, {
          ok: false,
          picked: false,
          workspace_root: workspaceRoot,
          workspace_name: path.basename(workspaceRoot),
        });
      }

      /* ---- FILE READ / SAVE / DELETE / RENAME / DIFF ---- */
      if (method === 'GET' && urlPath === '/api/file-read') {
        const rel = parsedUrl.searchParams.get('path') || '';
        const data = readWorkspaceFile(workspaceRoot, rel);
        return sendJson(res, 200, { ok: true, ...data });
      }

      if (method === 'POST' && urlPath === '/api/file-save') {
        const body = await readJsonBody(req);
        const saved = writeWorkspaceFileAtomic(workspaceRoot, body.path, body.content, {
          expectedSha256: body.expectedSha256 || null,
        });
        const diff = getWorkspaceGitDiffHunks(workspaceRoot);
        return sendJson(res, 200, {
          ok: true,
          ...saved,
          message: `Saved ${saved.path} atomically.`,
          diffFiles: diff.files,
        });
      }

      if (method === 'POST' && urlPath === '/api/file-delete') {
        const body = await readJsonBody(req);
        const deleted = deleteWorkspaceFile(workspaceRoot, body.path);
        return sendJson(res, 200, {
          ok: true,
          ...deleted,
          message: `Deleted ${deleted.path} (checkpoint ${deleted.checkpointId} saved).`,
        });
      }

      if (method === 'POST' && urlPath === '/api/file-rename') {
        const body = await readJsonBody(req);
        const renamed = renameWorkspaceFile(workspaceRoot, body.from, body.to);
        return sendJson(res, 200, {
          ok: true,
          ...renamed,
          message: `Renamed ${renamed.from} to ${renamed.to}.`,
        });
      }

      if (method === 'POST' && urlPath === '/api/inline-edit') {
        const body = await readJsonBody(req);
        const relPath = String(body.path || '').trim();
        const instruction = String(body.instruction || '').trim();
        if (!relPath || !instruction) {
          return sendJson(res, 400, { ok: false, error: 'Both path and instruction are required.' });
        }
        const existing = readWorkspaceFile(workspaceRoot, relPath);
        const cp = createCheckpointSnapshot(workspaceRoot, `Ctrl+K: ${existing.path}`);

        const applyDeterministicInlineTransform = (src, instr, filePath) => {
          const repMatch = instr.match(/^(?:replace|change)\s+["'`]?([^"'`]+?)["'`]?\s+(?:with|to)\s+["'`]?([^"'`]+?)["'`]?$/i);
          if (repMatch) {
            const [, fromStr, toStr] = repMatch;
            if (fromStr && src.includes(fromStr)) {
              return { changed: true, next: src.split(fromStr).join(toStr), summary: `Replaced "${fromStr}" with "${toStr}".` };
            }
          }
          const titleMatch = instr.match(/^(?:set\s+)?title\s+(?:to\s+)?["'`]?(.+?)["'`]?$/i);
          if (titleMatch && /\.html?$/i.test(filePath)) {
            const nextTitle = titleMatch[1].trim();
            let next = src.replace(/<title>[\s\S]*?<\/title>/i, `<title>${nextTitle}</title>`);
            next = next.replace(/(<h1[^>]*>)[\s\S]*?(<\/h1>)/i, `$1${nextTitle}$2`);
            if (next !== src) {
              return { changed: true, next, summary: `Updated page title & heading to "${nextTitle}".` };
            }
          }
          const appendMatch = instr.match(/^append\s+([\s\S]+)$/i);
          if (appendMatch) {
            const addition = appendMatch[1].trim();
            return { changed: true, next: `${src.replace(/\s*$/, '')}\n${addition}\n`, summary: `Appended snippet to ${filePath}.` };
          }
          const prependMatch = instr.match(/^prepend\s+([\s\S]+)$/i);
          if (prependMatch) {
            const addition = prependMatch[1].trim();
            return { changed: true, next: `${addition}\n${src}`, summary: `Prepended snippet to ${filePath}.` };
          }
          const commentMatch = instr.match(/^add\s+comment\s+([\s\S]+)$/i);
          if (commentMatch) {
            const note = commentMatch[1].trim();
            const line = /\.html?$/i.test(filePath)
              ? `<!-- ${note} -->`
              : /\.css$/i.test(filePath)
                ? `/* ${note} */`
                : /\.py$/i.test(filePath)
                  ? `# ${note}`
                  : `// ${note}`;
            return { changed: true, next: `${line}\n${src}`, summary: `Added header comment to ${filePath}.` };
          }
          return { changed: false, next: src, summary: '' };
        };

        const det = applyDeterministicInlineTransform(existing.content, instruction, existing.path);
        if (det.changed) {
          const saved = writeWorkspaceFileAtomic(workspaceRoot, existing.path, det.next);
          const syntax = validateFileSyntax(workspaceRoot, saved.path, det.next);
          const warn = syntax && syntax.syntaxValid === false ? syntax.syntaxError || 'Syntax check reported an issue' : null;
          return sendJson(res, 200, {
            ok: true,
            path: saved.path,
            sha256: saved.sha256,
            content: det.next,
            checkpointId: cp.checkpoint.id,
            syntaxWarning: warn,
            message: `${det.summary}${warn ? ` (Warning: ${warn})` : ''}`,
          });
        }

        const scopedPrompt = `Inline Edit (Ctrl+K) ONLY on file @${existing.path}.\nInstruction: ${instruction}\nApply a minimal surgical edit to ${existing.path} only and verify syntax.`;
        const result = await agent.runAgentMission({
          prompt: scopedPrompt,
          mode: 'Local',
          effort: 'Low',
          model: body.model,
          ownedFiles: [existing.path],
        });
        const reloaded = readWorkspaceFile(workspaceRoot, existing.path);
        const modified = reloaded.sha256 !== existing.sha256;
        if (!modified) {
          return sendJson(res, 200, {
            ok: false,
            path: existing.path,
            checkpointId: cp.checkpoint.id,
            error: 'No live LLM key unlocked for open-ended inline edit. Unlock a key in Customize -> Vault, or use direct commands like: replace "old" with "new", set title to "...", add comment ..., or append ....',
          });
        }
        const syntax = validateFileSyntax(workspaceRoot, reloaded.path, reloaded.content);
        const warn = syntax && syntax.syntaxValid === false ? syntax.syntaxError || 'Syntax check reported an issue' : null;
        return sendJson(res, 200, {
          ok: true,
          path: reloaded.path,
          sha256: reloaded.sha256,
          content: reloaded.content,
          checkpointId: cp.checkpoint.id,
          syntaxWarning: warn,
          message: result.prose || `Applied inline edit to ${reloaded.path}.`,
        });
      }

      if (method === 'GET' && urlPath === '/api/git-diff') {
        const diff = getWorkspaceGitDiffHunks(workspaceRoot);
        return sendJson(res, 200, { ok: true, ...diff });
      }

      /* ---- SANDBOXED SHELL (SYNC + STREAMING SSE + KILL) ---- */
      if (method === 'POST' && urlPath === '/api/shell-exec') {
        const body = await readJsonBody(req);
        const cmd = String(body.command || '').trim();
        if (!cmd) return sendJson(res, 400, { ok: false, error: 'Empty command.' });
        const cdStep = processLeadingCd(cmd);
        if (cdStep.done) return sendJson(res, 200, cdStep.done);
        const effectiveCmd = cdStep.nextCmd;
        const shellId = body.shellId || `sh-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
        const controller = new AbortController();
        activeShellRuns.set(shellId, { controller, command: effectiveCmd, startedAt: Date.now() });
        try {
          const result = await executeSandboxedCommand(workspaceRoot, effectiveCmd, {
            cwd: currentShellCwd,
            timeoutMs: Number(body.timeoutMs || 25000),
            approvedOverride: Boolean(body.approvedOverride),
            signal: controller.signal,
          });
          return sendJson(res, 200, { shellId, cwd: currentShellCwd, ...result });
        } finally {
          activeShellRuns.delete(shellId);
        }
      }

      if (method === 'POST' && urlPath === '/api/shell-stream') {
        const body = await readJsonBody(req);
        const cmd = String(body.command || '').trim();
        if (!cmd) return sendJson(res, 400, { ok: false, error: 'Empty command.' });
        const shellId = body.shellId || `sh-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
        const cdStep = processLeadingCd(cmd);
        if (cdStep.done) {
          res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8', 'Cache-Control': 'no-cache, no-transform' });
          res.write(`event: start\ndata: ${JSON.stringify({ shellId, command: cmd, cwd: cdStep.done.cwd })}\n\n`);
          res.write(`event: output\ndata: ${JSON.stringify({ shellId, stream: cdStep.done.ok ? 'stdout' : 'stderr', text: cdStep.done.output + '\n' })}\n\n`);
          res.write(`event: done\ndata: ${JSON.stringify({ shellId, ...cdStep.done })}\n\n`);
          return res.end();
        }
        const effectiveCmd = cdStep.nextCmd;
        const controller = new AbortController();
        activeShellRuns.set(shellId, { controller, command: effectiveCmd, startedAt: Date.now() });

        res.writeHead(200, {
          'Content-Type': 'text/event-stream; charset=utf-8',
          'Cache-Control': 'no-cache, no-transform',
          Connection: 'keep-alive',
        });

        const writeEvent = (event, payload) => {
          if (res.writableEnded) return;
          res.write(`event: ${event}\ndata: ${JSON.stringify(payload)}\n\n`);
        };

        const onDisconnect = () => {
          if (!res.writableEnded) {
            controller.abort();
          }
        };
        res.on('close', onDisconnect);

        writeEvent('start', { shellId, command: cmd, cwd: currentShellCwd });
        if (cdStep.cdNote) {
          writeEvent('output', { shellId, stream: 'stdout', text: `${cdStep.cdNote}\n` });
        }
        try {
          const result = await executeSandboxedCommand(workspaceRoot, effectiveCmd, {
            cwd: currentShellCwd,
            timeoutMs: Number(body.timeoutMs || 60000),
            approvedOverride: Boolean(body.approvedOverride),
            signal: controller.signal,
            onChunk: ({ stream, text }) => {
              writeEvent('output', { shellId, stream, text });
            },
          });
          writeEvent('done', { shellId, cwd: currentShellCwd, ...result });
        } finally {
          activeShellRuns.delete(shellId);
          res.off('close', onDisconnect);
          if (!res.writableEnded) res.end();
        }
        return;
      }

      if (method === 'POST' && urlPath === '/api/shell-kill') {
        const body = await readJsonBody(req);
        const targetId = body.shellId ? String(body.shellId) : null;
        const killed = [];
        if (targetId && targetId !== '*') {
          const entry = activeShellRuns.get(targetId);
          if (entry) {
            entry.controller.abort();
            activeShellRuns.delete(targetId);
            killed.push(targetId);
          }
        } else {
          for (const [id, entry] of activeShellRuns.entries()) {
            entry.controller.abort();
            activeShellRuns.delete(id);
            killed.push(id);
          }
        }
        return sendJson(res, 200, {
          ok: true,
          killed,
          message: killed.length
            ? `Terminated process group (${killed.join(', ')}).`
            : 'No active shell process matched (already exited).',
        });
      }

      /* ---- STREAMING AGENT (SSE) + NON-STREAMING + APPROVAL + CANCEL ---- */
      if (method === 'POST' && urlPath === '/api/agent-stream') {
        const body = await readJsonBody(req);
        res.writeHead(200, {
          'Content-Type': 'text/event-stream; charset=utf-8',
          'Cache-Control': 'no-cache, no-transform',
          Connection: 'keep-alive',
        });
        let activeRunId = null;
        let finished = false;
        const onDisconnect = () => {
          if (activeRunId && !finished) {
            agent.cancelRun(activeRunId);
          }
        };
        res.on('close', onDisconnect);
        req.on('aborted', onDisconnect);
        const writeEvent = (event, payload) => {
          if (event === 'start' && payload.runId) activeRunId = payload.runId;
          if (event === 'done') finished = true;
          if (res.writableEnded || res.destroyed) return;
          res.write(`event: ${event}\ndata: ${JSON.stringify(payload)}\n\n`);
        };
        try {
          await agent.runAgentMission(body, writeEvent);
        } finally {
          res.off('close', onDisconnect);
          req.off('aborted', onDisconnect);
          if (!res.writableEnded) res.end();
        }
        return;
      }

      if (method === 'POST' && urlPath === '/api/agent-chat') {
        const body = await readJsonBody(req);
        const result = await agent.runAgentMission(body, null);
        return sendJson(res, 200, result);
      }

      if (method === 'POST' && urlPath === '/api/agent-approve') {
        const body = await readJsonBody(req);
        const r = agent.resolveApproval(body.runId, body.approvalId, body.decision || 'deny');
        return sendJson(res, r.ok ? 200 : 404, r);
      }

      if (method === 'POST' && urlPath === '/api/agent-cancel') {
        const body = await readJsonBody(req);
        const r = agent.cancelRun(body.runId);
        return sendJson(res, r.ok ? 200 : 404, r);
      }

      /* ---- GIT WORKTREES ---- */
      if (method === 'GET' && urlPath === '/api/worktrees') {
        return sendJson(res, 200, { ok: true, isGitRepo: isGitRepository(workspaceRoot), worktrees: listGitWorktrees(workspaceRoot) });
      }

      if (method === 'POST' && urlPath === '/api/worktrees') {
        const body = await readJsonBody(req);
        const wt = createGitWorktree(workspaceRoot, body.branch, body.role || 'Engineer');
        return sendJson(res, 200, { ok: true, worktree: wt, worktrees: listGitWorktrees(workspaceRoot) });
      }

      if (method === 'POST' && urlPath === '/api/worktrees/merge') {
        const body = await readJsonBody(req);
        const merged = mergeGitBranch(workspaceRoot, body.branch);
        return sendJson(res, 200, { ...merged, worktrees: listGitWorktrees(workspaceRoot) });
      }

      /* ---- CHECKPOINTS ---- */
      if (method === 'GET' && urlPath === '/api/checkpoints') {
        const list = listCheckpoints(workspaceRoot).map(({ id, label, time, files }) => ({ id, label, time, files }));
        return sendJson(res, 200, { ok: true, checkpoints: list });
      }

      if (method === 'POST' && urlPath === '/api/checkpoints') {
        const body = await readJsonBody(req);
        const created = createCheckpointSnapshot(workspaceRoot, body.label || 'Manual snapshot');
        return sendJson(res, 200, { ok: true, ...created });
      }

      if (method === 'POST' && urlPath === '/api/checkpoints/restore') {
        const body = await readJsonBody(req);
        const restored = restoreCheckpointSnapshot(workspaceRoot, body.id);
        return sendJson(res, 200, { ok: true, ...restored });
      }

      /* ---- SESSIONS / SETTINGS / TASKS / TELEMETRY / WORKFLOWS / MCP ---- */
      if (method === 'GET' && urlPath === '/api/sessions') {
        return sendJson(res, 200, { ok: true, ...loadSessions(workspaceRoot) });
      }

      if (method === 'POST' && urlPath === '/api/sessions') {
        const body = await readJsonBody(req);
        saveSessions(workspaceRoot, body);
        return sendJson(res, 200, { ok: true });
      }

      if (method === 'GET' && urlPath === '/api/settings') {
        return sendJson(res, 200, { ok: true, settings: loadSettings(workspaceRoot) });
      }

      if (method === 'POST' && urlPath === '/api/settings') {
        const body = await readJsonBody(req);
        const settings = saveSettings(workspaceRoot, body);
        return sendJson(res, 200, { ok: true, settings });
      }

      if (method === 'GET' && urlPath === '/api/tasks') {
        return sendJson(res, 200, { ok: true, tasks: loadTasks(workspaceRoot) });
      }

      if (method === 'GET' && urlPath === '/api/telemetry') {
        return sendJson(res, 200, { ok: true, telemetry: loadTelemetry(workspaceRoot) });
      }

      if (method === 'GET' && urlPath === '/api/workflows') {
        return sendJson(res, 200, { ok: true, workflows: loadWorkflows(workspaceRoot) });
      }

      if (method === 'POST' && urlPath === '/api/workflows') {
        const body = await readJsonBody(req);
        const list = Array.isArray(body.workflows) ? body.workflows : [];
        return sendJson(res, 200, saveWorkflows(workspaceRoot, list));
      }

      if (method === 'POST' && urlPath === '/api/workflows/run') {
        if (!getTrustStatus(workspaceRoot)) {
          return sendJson(res, 403, {
            ok: false,
            blocked: true,
            error: 'Workspace is in Safe Mode (untrusted). Trust this workspace in Customize -> Safety & Reliability before running workflows.',
          });
        }
        const body = await readJsonBody(req);
        const workflows = loadWorkflows(workspaceRoot);
        const requestedId = body.id ? String(body.id).trim() : '';
        const wf = requestedId
          ? workflows.find((w) => w.id === requestedId)
          : workflows[0];
        if (!wf) {
          return sendJson(res, 404, {
            ok: false,
            error: requestedId ? `Workflow '${requestedId}' not found.` : 'Workflow not found.',
          });
        }
        const nodeResults = [];
        let overallOk = true;
        for (const node of wf.nodes || []) {
          const cmd = node.meta || node.detail || wf.command || 'npm run lint';
          const started = Date.now();
          const resExec = await executeSandboxedCommand(workspaceRoot, cmd, { timeoutMs: 25000 });
          const passed = Boolean(resExec.ok);
          if (!passed) overallOk = false;
          node.state = passed ? 'passed' : 'failed';
          nodeResults.push({
            id: node.id,
            title: node.title || node.label || cmd,
            command: cmd,
            passed,
            exitCode: resExec.exitCode,
            durationMs: Date.now() - started,
            output: resExec.output.slice(0, 1200),
          });
        }
        const passCount = nodeResults.filter((n) => n.passed).length;
        wf.status = overallOk
          ? `Passed (${passCount}/${nodeResults.length} nodes)`
          : `Failed (${passCount}/${nodeResults.length} passed)`;
        wf.lastRun = new Date().toISOString().slice(11, 19) + ' UTC';
        wf.lastRunLog = nodeResults
          .map((n) => `[${n.passed ? 'PASS' : 'FAIL'}] ${n.title} (${n.durationMs}ms, exit ${n.exitCode}): ${n.output.split('\n')[0] || ''}`)
          .join('\n');
        saveWorkflows(workspaceRoot, workflows);
        return sendJson(res, 200, { ok: overallOk, workflow: wf, nodeResults });
      }

      if (method === 'GET' && urlPath === '/api/mcp') {
        return sendJson(res, 200, { ok: true, servers: loadMcpConfig(workspaceRoot) });
      }

      if (method === 'POST' && urlPath === '/api/mcp') {
        const body = await readJsonBody(req);
        const servers = Array.isArray(body.servers) ? body.servers : [];
        return sendJson(res, 200, saveMcpConfig(workspaceRoot, servers));
      }

      if (method === 'POST' && urlPath === '/api/mcp/probe') {
        const body = await readJsonBody(req);
        const servers = loadMcpConfig(workspaceRoot);
        const target = servers.find((s) => s.id === body.id) || body.server;
        if (!target) return sendJson(res, 404, { ok: false, error: 'MCP server not found.' });
        const result = await probeMcpServer(workspaceRoot, target, { timeoutMs: Number(body.timeoutMs || 8000) });
        if (servers.some((s) => s.id === target.id)) {
          const idx = servers.findIndex((s) => s.id === target.id);
          servers[idx].tools = Array.isArray(result.tools) ? result.tools.length : servers[idx].tools || 0;
          servers[idx].lastStatus = result.ok ? result.status : `Error: ${result.error}`;
          saveMcpConfig(workspaceRoot, servers);
        }
        return sendJson(res, result.blocked ? 403 : 200, { ...result, servers });
      }

      if (method === 'POST' && urlPath === '/api/mcp/call') {
        const body = await readJsonBody(req);
        const servers = loadMcpConfig(workspaceRoot);
        const target = servers.find((s) => s.id === body.id) || body.server;
        if (!target) return sendJson(res, 404, { ok: false, error: 'MCP server not found.' });
        const result = await callMcpServerTool(workspaceRoot, target, body.tool, body.args || {}, {
          timeoutMs: Number(body.timeoutMs || 15000),
        });
        return sendJson(res, result.blocked ? 403 : 200, result);
      }

      /* ---- TRUST / RELIABILITY / DIAGNOSTICS ---- */
      if (method === 'POST' && urlPath === '/api/trust-workspace') {
        const body = await readJsonBody(req);
        const trusted = setTrustStatus(workspaceRoot, body.trusted !== false);
        return sendJson(res, 200, { ok: true, trusted });
      }

      if (method === 'POST' && urlPath === '/api/reliability-suite') {
        return sendJson(res, 200, runReliabilitySuiteCheck(workspaceRoot));
      }

      if (method === 'POST' && urlPath === '/api/diagnostic-bundle') {
        return sendJson(res, 200, exportRedactedDiagnosticBundle(workspaceRoot, vault.readSummary()));
      }

      /* ---- VAULT (RUST cf-vault-v1 COMPATIBLE) ---- */
      if (method === 'GET' && urlPath === '/api/vault-status') {
        const summary = vault.readSummary();
        return sendJson(res, 200, {
          ...summary,
          models: buildModelsPayload(vault),
        });
      }

      if (method === 'POST' && urlPath === '/api/vault-encrypt') {
        const body = await readJsonBody(req, 32768);
        const out = vault.encryptSecret({
          provider: body.provider,
          apiKey: body.api_key || body.nvidia_key,
          pin: body.pin,
          passphrase: body.passphrase,
        });
        return sendJson(res, out.status, {
          ...out,
          vault: vault.readSummary(),
          models: buildModelsPayload(vault),
        });
      }

      if (method === 'POST' && urlPath === '/api/vault-verify-pin') {
        const body = await readJsonBody(req, 32768);
        const out = vault.verifyAndUnlock({
          pin: body.pin,
          passphrase: body.passphrase,
        });
        return sendJson(res, out.status, {
          ...out,
          vault: vault.readSummary(),
          models: buildModelsPayload(vault),
        });
      }

      if (method === 'POST' && urlPath === '/api/vault-delete') {
        const body = await readJsonBody(req, 32768);
        const out = vault.deleteSecret({
          provider: body.provider,
          pin: body.pin,
          passphrase: body.passphrase,
        });
        return sendJson(res, out.status, {
          ...out,
          vault: vault.readSummary(),
          models: buildModelsPayload(vault),
        });
      }

      if (method === 'POST' && urlPath === '/api/vault-test-key') {
        const body = await readJsonBody(req, 32768);
        const out = await agent.testProviderKey({
          provider: body.provider,
          modelId: body.modelId || body.model,
        });
        return sendJson(res, out.status || 200, {
          ...out,
          vault: vault.readSummary(),
          models: buildModelsPayload(vault),
        });
      }

      if (method === 'POST' && urlPath === '/api/vault-lock') {
        vault.lockSecrets();
        return sendJson(res, 200, {
          ok: true,
          message: 'Locked session vault secrets in RAM. Saved keys remain encrypted on disk until unlocked with your 4-digit PIN.',
          vault: vault.readSummary(),
          models: buildModelsPayload(vault),
        });
      }

      /* ---- PROJECT MEMORY, CODE INTELLIGENCE & VERIFICATION GATE ---- */
      if (method === 'GET' && urlPath === '/api/project-context') {
        return sendJson(res, 200, loadProjectMemory(workspaceRoot));
      }

      if (method === 'POST' && urlPath === '/api/project-context') {
        const body = await readJsonBody(req);
        const out = saveProjectMemory(workspaceRoot, body.path || 'CASTFORGE.md', body.content || '');
        return sendJson(res, out.blocked ? 403 : 200, out);
      }

      if (method === 'POST' && urlPath === '/api/project-context/generate') {
        const body = await readJsonBody(req);
        const generated = generateProjectContextMarkdown(workspaceRoot);
        if (body.save === false) {
          return sendJson(res, 200, { ok: true, ...generated });
        }
        const saved = saveProjectMemory(workspaceRoot, body.path || 'CASTFORGE.md', generated.markdown);
        return sendJson(res, saved.blocked ? 403 : 200, {
          ...saved,
          markdown: generated.markdown,
          stack: generated.stack,
        });
      }

      if (method === 'GET' && urlPath === '/api/code-intel') {
        const target = parsedUrl.searchParams.get('path') || '';
        return sendJson(res, 200, getWorkspaceCodeIntel(workspaceRoot, target));
      }

      if (method === 'POST' && urlPath === '/api/verify-workspace') {
        const body = await readJsonBody(req);
        const focusFiles = Array.isArray(body.focusFiles) ? body.focusFiles.map(String) : [];
        const skipShellTests = body.skipShellTests === true;
        const gate = await runWorkspaceVerificationGate(workspaceRoot, { focusFiles, skipShellTests });
        return sendJson(res, 200, gate);
      }

      if (method === 'GET' && urlPath === '/api/project-health') {
        const threshold = Number(parsedUrl.searchParams.get('largeFileThreshold') || 450);
        return sendJson(res, 200, analyzeWorkspaceHealth(workspaceRoot, {
          largeFileThreshold: Number.isFinite(threshold) && threshold >= 50 ? threshold : 450,
        }));
      }

      if (method === 'POST' && urlPath === '/api/orchestrate') {
        const body = await readJsonBody(req);
        const result = await runMultiAgentOrchestration(workspaceRoot, vault, agent, {
          goal: body.goal || body.prompt || '',
          mode: body.mode || 'plan-verify',
          effort: body.effort || 'Medium',
          ownedFiles: Array.isArray(body.ownedFiles) ? body.ownedFiles : [],
          skipShellTests: body.skipShellTests === true,
        });
        return sendJson(res, result.ok ? 200 : 400, result);
      }

      if (urlPath.startsWith('/api/')) {
        return sendJson(res, 404, { ok: false, error: `Unknown API route: ${method} ${urlPath}` });
      }

      /* ---- CONFINED WORKSPACE PREVIEW SERVER (/preview/...) ---- */
      if (urlPath === '/preview' || urlPath.startsWith('/preview/')) {
        let rawSub = '';
        try {
          rawSub = decodeURIComponent(urlPath.slice('/preview'.length).replace(/^\/+/, ''));
        } catch {
          res.writeHead(400, { 'Content-Type': 'text/plain; charset=utf-8' });
          return res.end('Malformed preview path');
        }
        const cleanSub = rawSub || 'index.html';
        if (cleanSub === '.git' || cleanSub.startsWith('.git/')) {
          res.writeHead(403, { 'Content-Type': 'text/plain; charset=utf-8' });
          return res.end('Forbidden');
        }
        let targetAbs;
        try {
          const resolved = resolveConfinedPath(workspaceRoot, cleanSub, { forWrite: false });
          targetAbs = resolved.absPath;
          if (fs.existsSync(targetAbs) && fs.statSync(targetAbs).isDirectory()) {
            const indexRel = `${resolved.relPath.replace(/\/+$/, '')}/index.html`.replace(/^\/+/, '');
            targetAbs = resolveConfinedPath(workspaceRoot, indexRel, { forWrite: false }).absPath;
          }
        } catch (err) {
          res.writeHead(String(err.message || '').includes('secret') ? 403 : 400, { 'Content-Type': 'text/plain; charset=utf-8' });
          return res.end(err.message || 'Forbidden');
        }
        if (!fs.existsSync(targetAbs) || fs.statSync(targetAbs).isDirectory()) {
          res.writeHead(404, { 'Content-Type': 'text/html; charset=utf-8' });
          return res.end('<html><body style="font-family:sans-serif;padding:24px;color:#555"><h3>Preview File Not Found</h3><p>Create <code>index.html</code> or select an HTML artifact to preview.</p></body></html>');
        }
        const pExt = path.extname(targetAbs).toLowerCase();
        res.writeHead(200, { 'Content-Type': MIME[pExt] || 'application/octet-stream', 'Cache-Control': 'no-store' });
        return fs.createReadStream(targetAbs).pipe(res);
      }

      /* ---- STATIC ASSETS ---- */
      const rel = urlPath === '/' ? 'index.html' : urlPath.replace(/^\/+/, '');
      const baseStatic = path.resolve(staticDir);
      const safePath = path.resolve(baseStatic, rel);
      if (safePath !== baseStatic && !safePath.startsWith(baseStatic + path.sep)) {
        res.writeHead(403);
        return res.end('Forbidden');
      }
      if (!fs.existsSync(safePath) || fs.statSync(safePath).isDirectory()) {
        res.writeHead(404);
        return res.end('Not found');
      }
      const ext = path.extname(safePath);
      res.writeHead(200, { 'Content-Type': MIME[ext] || 'application/octet-stream' });
      fs.createReadStream(safePath).pipe(res);
    } catch (err) {
      const safeErrMsg = redactSecrets(err?.message || 'Server error.');
      if (res.headersSent) {
        if (!res.writableEnded) {
          const msg = redactSecrets(err?.message || 'Stream interrupted.');
          try {
            res.write(`event: done\ndata: ${JSON.stringify({ ok: false, status: 'FAILED', prose: msg, error: msg })}\n\n`);
          } catch { /* ignore */ }
          res.end();
        }
        return;
      }
      const code = err.statusCode || (err.code === 'CONFLICT' ? 409 : 400);
      return sendJson(res, code, { ok: false, error: safeErrMsg });
    }
  });

  server.on('close', () => {
    for (const run of activeShellRuns.values()) {
      try { run.controller.abort(); } catch { /* ignore */ }
    }
    activeShellRuns.clear();
    closeMcpPool(workspaceRoot);
    closeWorkspaceDb(workspaceRoot);
  });

  return server;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  const PORT = Number(process.env.CASTFORGE_PREVIEW_PORT || process.env.PORT || 3000);
  const server = createPreviewServer();
  server.listen(PORT, '0.0.0.0', () => {
    console.log(`Castforge Unified Backend & Studio running on http://0.0.0.0:${PORT}`);
  });
}
