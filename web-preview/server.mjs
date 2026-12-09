import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  executeSandboxedCommand,
  validateSameOriginRequest,
} from './backend/security.mjs';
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
} from './backend/workspace.mjs';
import { probeMcpServer, callMcpServerTool } from './backend/mcp.mjs';
import { createAgentRuntime, MODEL_CATALOG } from './backend/agent.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_WORKSPACE = path.resolve(__dirname, '..');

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
        reject(new Error('Request payload too large.'));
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

export function createPreviewServer({ workspaceRoot = DEFAULT_WORKSPACE, staticDir = __dirname } = {}) {
  const vault = createVaultManager(workspaceRoot);
  const agent = createAgentRuntime(workspaceRoot, vault);
  const activeShellRuns = new Map();
  markInterruptedTasksOnBoot(workspaceRoot);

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
        const models = MODEL_CATALOG.map((m) => ({
          id: m.id,
          label: m.label,
          provider: m.provider,
          ctx: m.ctx,
          maxContextTokens: m.maxContextTokens,
          supportsTools: m.supportsTools,
          supportsVision: m.supportsVision,
          ready: m.protocol === 'ollama' || Boolean(vault.resolveProviderSecret(m.providerKey)),
        }));
        return sendJson(res, 200, {
          ok: true,
          native_desktop: true,
          backend_kind: 'unified-server',
          workspace_root: workspaceRoot,
          workspace_name: path.basename(workspaceRoot),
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
          models,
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

      if (method === 'GET' && urlPath === '/api/git-diff') {
        const diff = getWorkspaceGitDiffHunks(workspaceRoot);
        return sendJson(res, 200, { ok: true, ...diff });
      }

      /* ---- SANDBOXED SHELL (SYNC + STREAMING SSE + KILL) ---- */
      if (method === 'POST' && urlPath === '/api/shell-exec') {
        const body = await readJsonBody(req);
        const cmd = String(body.command || '').trim();
        if (!cmd) return sendJson(res, 400, { ok: false, error: 'Empty command.' });
        const shellId = body.shellId || `sh-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
        const controller = new AbortController();
        activeShellRuns.set(shellId, { controller, command: cmd, startedAt: Date.now() });
        try {
          const result = await executeSandboxedCommand(workspaceRoot, cmd, {
            timeoutMs: Number(body.timeoutMs || 25000),
            approvedOverride: Boolean(body.approvedOverride),
            signal: controller.signal,
          });
          return sendJson(res, 200, { shellId, ...result });
        } finally {
          activeShellRuns.delete(shellId);
        }
      }

      if (method === 'POST' && urlPath === '/api/shell-stream') {
        const body = await readJsonBody(req);
        const cmd = String(body.command || '').trim();
        if (!cmd) return sendJson(res, 400, { ok: false, error: 'Empty command.' });
        const shellId = body.shellId || `sh-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
        const controller = new AbortController();
        activeShellRuns.set(shellId, { controller, command: cmd, startedAt: Date.now() });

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

        writeEvent('start', { shellId, command: cmd });
        try {
          const result = await executeSandboxedCommand(workspaceRoot, cmd, {
            timeoutMs: Number(body.timeoutMs || 60000),
            approvedOverride: Boolean(body.approvedOverride),
            signal: controller.signal,
            onChunk: ({ stream, text }) => {
              writeEvent('output', { shellId, stream, text });
            },
          });
          writeEvent('done', { shellId, ...result });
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
        const onDisconnect = () => {
          if (activeRunId && !res.writableEnded) {
            agent.cancelRun(activeRunId);
          }
        };
        res.on('close', onDisconnect);
        const writeEvent = (event, payload) => {
          if (event === 'start' && payload.runId) activeRunId = payload.runId;
          if (res.writableEnded) return;
          res.write(`event: ${event}\ndata: ${JSON.stringify(payload)}\n\n`);
        };
        await agent.runAgentMission(body, writeEvent);
        res.off('close', onDisconnect);
        if (!res.writableEnded) res.end();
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
        const wf = workflows.find((w) => w.id === body.id) || workflows[0];
        if (!wf) return sendJson(res, 404, { ok: false, error: 'Workflow not found.' });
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
        return sendJson(res, 200, vault.readSummary());
      }

      if (method === 'POST' && urlPath === '/api/vault-encrypt') {
        const body = await readJsonBody(req, 32768);
        const out = vault.encryptSecret({
          provider: body.provider,
          apiKey: body.api_key || body.nvidia_key,
          pin: body.pin,
          passphrase: body.passphrase,
        });
        return sendJson(res, out.status, out);
      }

      if (method === 'POST' && urlPath === '/api/vault-verify-pin') {
        const body = await readJsonBody(req, 32768);
        const out = vault.verifyAndUnlock({
          pin: body.pin,
          passphrase: body.passphrase,
        });
        return sendJson(res, out.status, out);
      }

      if (method === 'POST' && urlPath === '/api/vault-lock') {
        vault.lockSecrets();
        return sendJson(res, 200, { ok: true, message: 'Locked session vault secrets.' });
      }

      if (urlPath.startsWith('/api/')) {
        return sendJson(res, 404, { ok: false, error: `Unknown API route: ${method} ${urlPath}` });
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
      const code = err.code === 'CONFLICT' ? 409 : 400;
      return sendJson(res, code, { ok: false, error: err.message || 'Server error.' });
    }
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
