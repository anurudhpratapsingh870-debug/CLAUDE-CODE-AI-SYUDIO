import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_MODELS,
  DEFAULT_ROUTING_RULES,
  selectModelForTask,
} from './modelRouter';
import {
  buildDependencyGraph,
  computeLineDiff,
  extractSymbols,
  runStaticDiagnostics,
  searchWorkspace,
} from './codeIntelligence';
import {
  buildMissionTaskGraph,
  computeVerificationGate,
  detectFileOwnershipConflicts,
  evaluateOperationPolicy,
  getReadyTasks,
} from './orchestrator';
import { executeSandboxCommand, runProjectTestSuite } from './sandboxRuntime';
import { buildZipArchive, computeCrc32 } from './zipArchive';
import {
  DEFAULT_NATIVE_BRIDGE_URL,
  resolveRuntimeRoute,
  validateLoopbackBridgeUrl,
} from './runtimeBridge';
import { DEFAULT_SECURITY_POLICIES, SEED_PROJECTS } from '../data/seedProjects';

test('model router respects manual overrides and falls back when criteria fail', () => {
  const customRules = DEFAULT_ROUTING_RULES.map((r) =>
    r.category === 'security_analysis'
      ? { ...r, overrideModelId: 'gemini-4-hydrogen' }
      : r
  );

  const overridden = selectModelForTask(
    'security_analysis',
    customRules,
    DEFAULT_MODELS
  );
  assert.equal(overridden.model.id, 'gemini-4-hydrogen');
  assert.equal(overridden.usedOverride, true);

  // Require live backend -> must pick one of the live Gemini models even for Claude-recommended category
  const liveOnly = selectModelForTask(
    'large_implementation',
    DEFAULT_ROUTING_RULES,
    DEFAULT_MODELS,
    { requireLiveBackend: true }
  );
  assert.equal(liveOnly.model.liveBackend, true);
  assert.equal(liveOnly.fallbackApplied, true);
});

test('orchestrator detects file ownership conflicts across parallel coding agents', () => {
  const tasks = buildMissionTaskGraph(
    'Refactor pricing and checkout',
    SEED_PROJECTS[0].files,
    DEFAULT_ROUTING_RULES,
    DEFAULT_MODELS
  );

  // Default generated graph must have zero ownership conflicts
  assert.equal(detectFileOwnershipConflicts(tasks).length, 0);

  // Introduce overlapping file ownership between Coding Agent A and B
  const conflicting = tasks.map((t) =>
    t.id === 'task-coder-ui'
      ? { ...t, ownedFiles: [...t.ownedFiles, tasks.find((c) => c.id === 'task-coder-core')!.ownedFiles[0]] }
      : t
  );
  const conflicts = detectFileOwnershipConflicts(conflicting);
  assert.equal(conflicts.length, 1);
  assert.equal(conflicts[0].taskIds.length, 2);
});

test('orchestrator topological readiness and security policy invariants', () => {
  const tasks = buildMissionTaskGraph(
    'Add telemetry export',
    SEED_PROJECTS[0].files,
    DEFAULT_ROUTING_RULES,
    DEFAULT_MODELS
  );
  const initialReady = getReadyTasks(tasks);
  assert.deepEqual(
    initialReady.map((t) => t.id),
    ['task-research']
  );

  // Credential access must always be denied even if policies list is empty
  const credEval = evaluateOperationPolicy('access_credentials', []);
  assert.equal(credEval.decision, 'deny');

  // Production deploy requires explicit approval
  const deployEval = evaluateOperationPolicy('deploy_production', DEFAULT_SECURITY_POLICIES);
  assert.equal(deployEval.decision, 'ask');
});

test('code intelligence extracts symbols, builds import edges, diffs, and catches security flaws', () => {
  const files = SEED_PROJECTS[0].files;
  const pricingFile = files.find((f) => f.path === 'src/pricing.ts')!;
  const symbols = extractSymbols(pricingFile.path, pricingFile.content);
  assert.ok(symbols.some((s) => s.name === 'calculateOrderTotal' && s.kind === 'function'));

  const edges = buildDependencyGraph(files);
  assert.ok(edges.some((e) => e.from === 'src/checkout.tsx' && e.to === 'src/pricing.ts'));

  const hits = searchWorkspace(files, 'LAUNCH15');
  assert.ok(hits.length >= 1);

  const diff = computeLineDiff('a\nb\nc', 'a\nb2\nc');
  assert.ok(diff.some((d) => d.type === 'removed' && d.content === 'b'));
  assert.ok(diff.some((d) => d.type === 'added' && d.content === 'b2'));

  const unsafeDiagnostics = runStaticDiagnostics([
    {
      path: 'src/bad.ts',
      language: 'typescript',
      content: 'const secret = "sk_live_1234567890";\neval("1+1");',
      originalContent: '',
    },
  ]);
  assert.equal(unsafeDiagnostics.filter((d) => d.source === 'security').length, 2);
});

test('sandbox runtime executes commands, enforces policy gates, and runs real project tests', () => {
  const project = SEED_PROJECTS[0];
  const testResults = runProjectTestSuite(project.files);
  assert.ok(testResults.length >= 4);
  assert.ok(testResults.every((r) => r.status === 'passed'));

  // Credential exfiltration via shell is unconditionally blocked
  const envAttempt = executeSandboxCommand('cat .env', {
    files: project.files,
    worktrees: project.worktrees,
    policies: DEFAULT_SECURITY_POLICIES,
    activeBranch: 'main',
  });
  assert.equal(envAttempt.policyBlocked, true);

  // Policy-controlled package install requests approval
  const installAttempt = executeSandboxCommand('npm install stripe', {
    files: project.files,
    worktrees: project.worktrees,
    policies: DEFAULT_SECURITY_POLICIES,
    activeBranch: 'main',
  });
  assert.equal(installAttempt.policyBlocked, true);
  assert.equal(installAttempt.requiresApproval?.operation, 'install_packages');

  // Verification gate fails while any task awaits approval
  const gate = computeVerificationGate(project.tasks, testResults, []);
  assert.equal(gate.verified, false);

  // Live internet search command forwards to backend with parsed query
  const searchCmd = executeSandboxCommand('search typescript playwright', {
    files: project.files,
    worktrees: project.worktrees,
    policies: DEFAULT_SECURITY_POLICIES,
    activeBranch: 'main',
  });
  assert.equal(searchCmd.backendForward, true);
  assert.equal(searchCmd.searchQuery, 'typescript playwright');

  // Empty search command returns usage error immediately
  const emptySearch = executeSandboxCommand('search', {
    files: project.files,
    worktrees: project.worktrees,
    policies: DEFAULT_SECURITY_POLICIES,
    activeBranch: 'main',
  });
  assert.equal(emptySearch.isError, true);
});

test('zipArchive produces valid PKZIP headers and CRC32 checksums', () => {
  const bytes = buildZipArchive([
    { name: 'castforge-native/Cargo.toml', content: '[package]\nname = "castforge-native"\n' },
    { name: 'castforge-native/src/main.rs', content: 'fn main() {}\n' },
  ]);
  // Local file header magic PK\x03\x04
  assert.equal(bytes[0], 0x50);
  assert.equal(bytes[1], 0x4b);
  assert.equal(bytes[2], 0x03);
  assert.equal(bytes[3], 0x04);
  // End of central directory signature PK\x05\x06 at tail - 22
  const eocdOffset = bytes.length - 22;
  assert.equal(bytes[eocdOffset], 0x50);
  assert.equal(bytes[eocdOffset + 1], 0x4b);
  assert.equal(bytes[eocdOffset + 2], 0x05);
  assert.equal(bytes[eocdOffset + 3], 0x06);
  // Known IEEE CRC32 of "123456789" is 0xcbf43926
  assert.equal(computeCrc32(new TextEncoder().encode('123456789')), 0xcbf43926);
});

test('runtimeBridge restricts bridge URLs to loopback and routes dynamically between native Rust and cloud web', () => {
  assert.equal(validateLoopbackBridgeUrl(DEFAULT_NATIVE_BRIDGE_URL), 'http://127.0.0.1:4190');
  assert.equal(validateLoopbackBridgeUrl('http://localhost:4190/extra'), 'http://localhost:4190');
  assert.equal(validateLoopbackBridgeUrl('https://evil.example.com:4190'), null);
  assert.equal(validateLoopbackBridgeUrl('http://10.0.0.5:4190'), null);

  const cloudRoute = resolveRuntimeRoute(
    { mode: 'cloud_web', endpoint: DEFAULT_NATIVE_BRIDGE_URL, connected: false },
    '',
    'exec'
  );
  assert.equal(cloudRoute.isNative, false);
  assert.equal(cloudRoute.url, '/api/sandbox/exec');

  const nativeRoute = resolveRuntimeRoute(
    { mode: 'native_rust', endpoint: DEFAULT_NATIVE_BRIDGE_URL, connected: true },
    'test-pairing-token-1234',
    'exec'
  );
  assert.equal(nativeRoute.isNative, true);
  assert.equal(nativeRoute.url, 'http://127.0.0.1:4190/api/native/sandbox/exec');
  assert.equal(nativeRoute.headers.Authorization, 'Bearer test-pairing-token-1234');
});

test('diffHunks computes independent hunks and supports selective per-hunk Accept and Reject', async () => {
  const { computeDiffHunks, acceptDiffHunk, rejectDiffHunk } = await import('./diffHunks');
  const orig = ['line1', 'line2', 'line3', 'line4', 'line5', 'line6'].join('\n') + '\n';
  const mod = ['line1', 'line2-edited', 'line3', 'line4', 'line5-edited', 'line6'].join('\n') + '\n';

  const hunks = computeDiffHunks(orig, mod);
  assert.equal(hunks.length, 2);

  // Reject ONLY hunk 1 -> hunk 2 must remain modified
  const afterReject1 = rejectDiffHunk(orig, mod, hunks[0].id);
  assert.ok(afterReject1.modifiedContent.includes('line2\n'));
  assert.ok(afterReject1.modifiedContent.includes('line5-edited\n'));
  assert.equal(computeDiffHunks(afterReject1.originalContent, afterReject1.modifiedContent).length, 1);

  // Accept ONLY hunk 1 -> baseline adopts line2-edited while hunk 2 remains open in diff
  const afterAccept1 = acceptDiffHunk(orig, mod, hunks[0].id);
  assert.ok(afterAccept1.originalContent.includes('line2-edited\n'));
  assert.equal(computeDiffHunks(afterAccept1.originalContent, afterAccept1.modifiedContent).length, 1);
});

test('real TypeScript compiler catches genuine TS2322 type errors and passes clean Aurora files', async () => {
  const { runRealTypeScriptDiagnostics, evaluateShellCommandPolicy } = await import(
    '../server/compilerAndRunner'
  );
  const { validatePublicGitRepoUrl } = await import('../server/workspaceStore');

  const cleanDiags = runRealTypeScriptDiagnostics(SEED_PROJECTS[0].files);
  assert.equal(cleanDiags.filter((d) => d.severity === 'error').length, 0);

  const brokenDiags = runRealTypeScriptDiagnostics([
    { path: 'src/broken.ts', content: 'export const count: number = "not-a-number";\n' },
  ]);
  assert.ok(brokenDiags.some((d) => d.code === 'TS2322' && d.line === 1 && d.severity === 'error'));

  // Shell policy blocks secret inspection and chaining, gates installs
  assert.equal(evaluateShellCommandPolicy('cat .env').decision, 'deny');
  assert.equal(evaluateShellCommandPolicy('ls && cat .env').decision, 'deny');
  assert.equal(evaluateShellCommandPolicy('npm install zod').decision, 'ask');
  assert.equal(evaluateShellCommandPolicy('git status').decision, 'allow');

  // Public HTTPS Git URL validation blocks loopback/private/non-HTTPS URLs
  assert.ok(validatePublicGitRepoUrl('https://github.com/octocat/Hello-World').startsWith('https://'));
  assert.throws(() => validatePublicGitRepoUrl('http://github.com/octocat/Hello-World'));
  assert.throws(() => validatePublicGitRepoUrl('https://127.0.0.1/owner/repo'));
  assert.throws(() => validatePublicGitRepoUrl('https://192.168.1.10/owner/repo'));
});

test('workbenchStore compiles inline diff comments into agent prompts and ranks BM25 search hits', async () => {
  const {
    buildSeedSessionThreads,
    compileInlineCommentsToPrompt,
    createNewSessionThread,
    rankWorkbenchSearch,
  } = await import('./workbenchStore');

  const project = SEED_PROJECTS[0];
  const seedThreads = buildSeedSessionThreads(project);
  assert.ok(seedThreads.length >= 3);

  const created = createNewSessionThread({
    prompt: 'Add VIP30 discount guard and update checkout tests',
    project,
    modelId: 'gemini-4-hydrogen',
    permissionMode: 'auto',
    effort: 'high',
  });
  assert.equal(created.status, 'running');
  assert.ok(created.worktreeBranch.startsWith('wt/'));
  assert.equal(created.messages.length, 1);

  const prompt = compileInlineCommentsToPrompt([
    {
      id: 'c1',
      filePath: 'src/pricing.ts',
      lineNumber: 24,
      lineSnippet: 'TEAM25: { code: "TEAM25", percentOff: 25 }',
      body: 'Cap maximum discount at 12000 cents instead of 15000.',
      createdAt: '14:12',
      resolved: false,
    },
    {
      id: 'c2',
      filePath: 'src/pricing.ts',
      lineNumber: 30,
      lineSnippet: 'return total;',
      body: 'Already handled.',
      createdAt: '14:13',
      resolved: true,
    },
  ]);
  assert.ok(prompt.includes('src/pricing.ts (line 24)'));
  assert.ok(prompt.includes('12000 cents'));
  assert.ok(!prompt.includes('Already handled'));

  const hits = rankWorkbenchSearch('pricing coupon', seedThreads, project, []);
  assert.ok(hits.length > 0);
  assert.ok(hits.some((h) => h.title.includes('pricing')));
});



