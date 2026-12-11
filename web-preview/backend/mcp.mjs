import { execFileSync, spawn } from 'node:child_process';
import {
  buildScrubbedEnv,
  validateOutboundUrl,
  redactSecrets,
} from './security.mjs';
import {
  getTrustStatus,
  scanWorkspaceFiles,
  readWorkspaceFile,
  writeWorkspaceFileAtomic,
  deleteWorkspaceFile,
  getWorkspaceGitDiffHunks,
  getCurrentBranch,
  isGitRepository,
  loadMcpConfig,
} from './workspace.mjs';

const MAX_LINE_BYTES = 256 * 1024;
const IDLE_EVICT_MS = 5 * 60 * 1000;

// Warm connection pool keyed by `${workspaceRoot}::${command}`
const stdioPool = new Map();

function tokenizeCommand(cmdStr) {
  const tokens = [];
  let cur = '';
  let quote = null;
  for (let i = 0; i < cmdStr.length; i++) {
    const ch = cmdStr[i];
    if (quote) {
      if (ch === quote) quote = null;
      else cur += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (cur) { tokens.push(cur); cur = ''; }
    } else {
      cur += ch;
    }
  }
  if (cur) tokens.push(cur);
  return tokens;
}

export function getBuiltinTools(command) {
  if (command === 'builtin:confined-fs') {
    return [
      {
        name: 'list_files',
        description: 'List confined workspace files.',
        inputSchema: { type: 'object', properties: { filter: { type: 'string' } } },
      },
      {
        name: 'read_file',
        description: 'Read a text file inside the workspace.',
        inputSchema: { type: 'object', properties: { path: { type: 'string' } }, required: ['path'] },
      },
      {
        name: 'write_file',
        description: 'Atomically write a file inside the workspace.',
        inputSchema: {
          type: 'object',
          properties: { path: { type: 'string' }, content: { type: 'string' } },
          required: ['path', 'content'],
        },
      },
      {
        name: 'delete_file',
        description: 'Delete a file inside the workspace after snapshot.',
        inputSchema: { type: 'object', properties: { path: { type: 'string' } }, required: ['path'] },
      },
    ];
  }
  if (command === 'builtin:git-cli') {
    return [
      {
        name: 'git_branch',
        description: 'Return current git branch and repo status.',
        inputSchema: { type: 'object', properties: {} },
      },
      {
        name: 'git_diff',
        description: 'Return uncommitted unified diff hunks.',
        inputSchema: { type: 'object', properties: {} },
      },
    ];
  }
  return null;
}

function callBuiltinTool(workspaceRoot, command, toolName, args = {}) {
  if (command === 'builtin:confined-fs') {
    if (toolName === 'list_files') {
      const scan = scanWorkspaceFiles(workspaceRoot, { maxFiles: 150, inlineContentLimitBytes: 0 });
      return { ok: true, result: { files: scan.files.map((f) => f.path) } };
    }
    if (toolName === 'read_file') {
      return { ok: true, result: readWorkspaceFile(workspaceRoot, args.path) };
    }
    if (toolName === 'write_file') {
      return { ok: true, result: writeWorkspaceFileAtomic(workspaceRoot, args.path, args.content) };
    }
    if (toolName === 'delete_file') {
      return { ok: true, result: deleteWorkspaceFile(workspaceRoot, args.path) };
    }
    return { ok: false, error: `Unknown builtin fs tool: ${toolName}` };
  }
  if (command === 'builtin:git-cli') {
    if (toolName === 'git_branch') {
      return { ok: true, result: { branch: getCurrentBranch(workspaceRoot), isGitRepo: isGitRepository(workspaceRoot) } };
    }
    if (toolName === 'git_diff') {
      return { ok: true, result: getWorkspaceGitDiffHunks(workspaceRoot) };
    }
    return { ok: false, error: `Unknown builtin git tool: ${toolName}` };
  }
  return { ok: false, error: `Unknown builtin server: ${command}` };
}

function sanitizeExtraEnv(rawEnv) {
  if (!rawEnv || typeof rawEnv !== 'object' || Array.isArray(rawEnv)) return {};
  const clean = {};
  for (const [k, v] of Object.entries(rawEnv)) {
    if (typeof k === 'string' && /^[A-Za-z_][A-Za-z0-9_]*$/.test(k) && v !== undefined && v !== null) {
      clean[k] = String(v);
    }
  }
  return clean;
}

export function resolveStdioSpec(server) {
  const cmd = String(server?.command || '').trim();
  const extraEnv = sanitizeExtraEnv(server?.env);
  if (!cmd) {
    throw new Error('Empty MCP stdio command.');
  }
  if (Array.isArray(server?.args) && server.args.length > 0) {
    const argv = [cmd, ...server.args.map((a) => String(a))];
    return {
      bin: argv[0],
      args: argv.slice(1),
      extraEnv,
      poolKeyTail: `${JSON.stringify(argv)}::${JSON.stringify(extraEnv)}`,
    };
  }
  const tokens = tokenizeCommand(cmd);
  if (tokens.length === 0) {
    throw new Error('Empty MCP stdio command.');
  }
  return {
    bin: tokens[0],
    args: tokens.slice(1),
    extraEnv,
    poolKeyTail: `${JSON.stringify(tokens)}::${JSON.stringify(extraEnv)}`,
  };
}

function createPooledStdioSession(workspaceRoot, spec) {
  const { bin, args, extraEnv, poolKeyTail } = spec;
  const isWin = process.platform === 'win32';
  const child = spawn(bin, args, {
    cwd: workspaceRoot,
    env: buildScrubbedEnv(extraEnv),
    detached: !isWin,
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  // Allow Node test runner / process to exit cleanly even if warm daemon is pooled
  try {
    child.unref();
    child.stdin?.unref?.();
    child.stdout?.unref?.();
    child.stderr?.unref?.();
  } catch {
    // ignore
  }

  const session = {
    key: `${workspaceRoot}::${poolKeyTail}`,
    workspaceRoot,
    commandStr: [bin, ...args].join(' '),
    child,
    alive: true,
    initialized: false,
    nextId: 1,
    pending: new Map(),
    buf: '',
    stderr: '',
    idleTimer: null,
  };

  const resetIdleTimer = () => {
    if (session.idleTimer) clearTimeout(session.idleTimer);
    session.idleTimer = setTimeout(() => {
      destroySession(session, 'MCP idle timeout eviction');
    }, IDLE_EVICT_MS);
    session.idleTimer.unref?.();
  };

  const killTree = () => {
    try {
      if (!isWin && child.pid) {
        process.kill(-child.pid, 'SIGKILL');
      } else if (isWin && child.pid) {
        try {
          execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], {
            stdio: 'ignore',
            windowsHide: true,
            timeout: 3000,
          });
        } catch {
          try { child.kill('SIGKILL'); } catch { /* ignore */ }
        }
      } else {
        child.kill('SIGKILL');
      }
    } catch {
      try { child.kill('SIGKILL'); } catch { /* ignore */ }
    }
  };

  function destroySession(s, reason = 'MCP process closed') {
    if (!s.alive) return;
    s.alive = false;
    if (s.idleTimer) clearTimeout(s.idleTimer);
    stdioPool.delete(s.key);
    killTree();
    const errMsg = `${reason}${s.stderr ? `: ${redactSecrets(s.stderr).slice(0, 200)}` : ''}`;
    for (const entry of s.pending.values()) {
      clearTimeout(entry.timer);
      entry.resolve({ ok: false, error: errMsg });
    }
    s.pending.clear();
  }

  child.stderr.on('data', (chunk) => {
    if (session.stderr.length < 4096) session.stderr += chunk.toString('utf8');
  });

  child.stdout.on('data', (chunk) => {
    session.buf += chunk.toString('utf8');
    if (session.buf.length > MAX_LINE_BYTES) {
      destroySession(session, 'MCP server output exceeded 256KB line safety limit');
      return;
    }
    let nl;
    while ((nl = session.buf.indexOf('\n')) !== -1) {
      const line = session.buf.slice(0, nl).trim();
      session.buf = session.buf.slice(nl + 1);
      if (!line) continue;
      try {
        const msg = JSON.parse(line);
        if (msg.id !== undefined && session.pending.has(msg.id)) {
          const entry = session.pending.get(msg.id);
          session.pending.delete(msg.id);
          clearTimeout(entry.timer);
          if (msg.error) {
            entry.resolve({ ok: false, error: msg.error.message || 'MCP JSON-RPC error' });
          } else {
            entry.resolve({ ok: true, result: msg.result });
          }
        }
      } catch {
        // ignore non-JSON diagnostic lines on stdout
      }
    }
  });

  child.on('error', (err) => {
    destroySession(session, `MCP server '${bin}' could not start: ${err.message}`);
  });

  child.on('close', (code) => {
    destroySession(session, `MCP server exited prematurely (code ${code})`);
  });

  session.sendRequest = (method, params = {}, timeoutMs = 15000) => {
    return new Promise((resolve) => {
      if (!session.alive) {
        return resolve({ ok: false, error: 'MCP session is closed.' });
      }
      resetIdleTimer();
      const id = session.nextId++;
      const timer = setTimeout(() => {
        session.pending.delete(id);
        destroySession(session, `MCP server timed out after ${timeoutMs}ms and was terminated.`);
        resolve({ ok: false, timedOut: true, error: `MCP server timed out after ${timeoutMs}ms and was terminated.` });
      }, timeoutMs);

      session.pending.set(id, { resolve, timer });
      try {
        child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
      } catch (err) {
        session.pending.delete(id);
        clearTimeout(timer);
        destroySession(session, `Failed writing JSON-RPC to MCP stdin: ${err.message}`);
        resolve({ ok: false, error: `Failed writing JSON-RPC to MCP stdin: ${err.message}` });
      }
    });
  };

  session.destroy = () => destroySession(session, 'Evicted from pool');
  resetIdleTimer();
  return session;
}

async function getOrInitPooledStdioSession(workspaceRoot, server, timeoutMs = 8000) {
  let spec;
  try {
    spec = resolveStdioSpec(server);
  } catch (err) {
    return { ok: false, error: err.message };
  }
  const key = `${workspaceRoot}::${spec.poolKeyTail}`;
  let session = stdioPool.get(key);

  if (session && session.alive) {
    if (session.initialized) {
      return { ok: true, session, reusedPool: true };
    }
    if (session.initPromise) {
      const initRes = await session.initPromise;
      if (!initRes.ok) return initRes;
      if (session.alive && session.initialized) {
        return { ok: true, session, reusedPool: true };
      }
    }
  }

  if (session) {
    session.destroy();
  }

  try {
    session = createPooledStdioSession(workspaceRoot, spec);
  } catch (err) {
    return { ok: false, error: err.message };
  }

  stdioPool.set(key, session);
  session.initPromise = session.sendRequest(
    'initialize',
    {
      protocolVersion: '2024-11-05',
      clientInfo: { name: 'castforge', version: '1.0.0' },
      capabilities: {},
    },
    timeoutMs
  );
  const initRes = await session.initPromise;
  session.initPromise = null;
  if (!initRes.ok) {
    session.destroy();
    return initRes;
  }
  session.initialized = true;
  return { ok: true, session, reusedPool: false };
}

export function closeMcpPool(workspaceRoot = null) {
  let closed = 0;
  for (const [key, session] of stdioPool.entries()) {
    if (!workspaceRoot || session.workspaceRoot === workspaceRoot) {
      session.destroy();
      stdioPool.delete(key);
      closed += 1;
    }
  }
  return { ok: true, closed };
}

export function parseJsonRpcHttpPayload(ok, status, raw) {
  if (!ok) {
    return { ok: false, error: `MCP HTTP error (${status}): ${redactSecrets(raw).slice(0, 180)}` };
  }
  let data;
  try {
    data = JSON.parse(raw);
  } catch {
    return { ok: false, error: `MCP HTTP endpoint returned invalid JSON: ${redactSecrets(raw).slice(0, 120)}` };
  }
  if (data?.error) return { ok: false, error: data.error.message || 'MCP JSON-RPC error' };
  return { ok: true, result: data?.result };
}

async function runHttpJsonRpc(urlStr, method, params, { timeoutMs = 10000 } = {}) {
  const urlCheck = validateOutboundUrl(urlStr, { allowLocalhost: false });
  if (!urlCheck.ok) {
    return { ok: false, blocked: true, error: urlCheck.error };
  }
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), timeoutMs);
  try {
    const resp = await fetch(urlCheck.url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
      signal: ac.signal,
    });
    const raw = await resp.text().catch(() => '');
    return parseJsonRpcHttpPayload(resp.ok, resp.status, raw);
  } catch (err) {
    return { ok: false, error: err.name === 'AbortError' ? `MCP HTTP server timed out after ${timeoutMs}ms.` : err.message };
  } finally {
    clearTimeout(timer);
  }
}

export async function probeMcpServer(workspaceRoot, server, { timeoutMs = 8000 } = {}) {
  const started = Date.now();
  const cmd = String(server?.command || '').trim();
  const builtinTools = getBuiltinTools(cmd);
  if (builtinTools) {
    return {
      ok: true,
      transport: 'builtin',
      tools: builtinTools,
      durationMs: Date.now() - started,
      status: `Connected (${builtinTools.length} built-in tools)`,
    };
  }

  if (!getTrustStatus(workspaceRoot)) {
    closeMcpPool(workspaceRoot);
    return {
      ok: false,
      blocked: true,
      error: 'Workspace is in Safe Mode (untrusted). Trust this workspace before connecting external MCP servers.',
      durationMs: Date.now() - started,
    };
  }

  const httpTarget = String(server?.url || cmd || '').trim();
  if (server?.transport === 'sse' || server?.transport === 'http' || /^https?:\/\//i.test(httpTarget)) {
    const res = await runHttpJsonRpc(httpTarget, 'tools/list', {}, { timeoutMs });
    if (!res.ok) return { ...res, durationMs: Date.now() - started };
    const tools = Array.isArray(res.result?.tools) ? res.result.tools : [];
    return {
      ok: true,
      transport: server?.transport === 'http' ? 'http' : 'sse',
      tools,
      durationMs: Date.now() - started,
      status: `Connected (${tools.length} tool(s) discovered)`,
    };
  }

  const pooled = await getOrInitPooledStdioSession(workspaceRoot, server, timeoutMs);
  if (!pooled.ok) return { ...pooled, durationMs: Date.now() - started };

  const listRes = await pooled.session.sendRequest('tools/list', {}, timeoutMs);
  if (!listRes.ok) return { ...listRes, durationMs: Date.now() - started };

  const tools = Array.isArray(listRes.result?.tools) ? listRes.result.tools : [];
  return {
    ok: true,
    transport: 'stdio',
    reusedPool: pooled.reusedPool,
    tools,
    durationMs: Date.now() - started,
    status: `Connected (${tools.length} tool(s) discovered)`,
  };
}

export async function callMcpServerTool(workspaceRoot, server, toolName, args = {}, { timeoutMs = 15000 } = {}) {
  const cmd = String(server?.command || '').trim();
  if (getBuiltinTools(cmd)) {
    return callBuiltinTool(workspaceRoot, cmd, toolName, args);
  }
  if (!getTrustStatus(workspaceRoot)) {
    closeMcpPool(workspaceRoot);
    return {
      ok: false,
      blocked: true,
      error: 'Workspace is in Safe Mode (untrusted). Trust this workspace before invoking external MCP tools.',
    };
  }
  const httpTarget = String(server?.url || cmd || '').trim();
  if (server?.transport === 'sse' || server?.transport === 'http' || /^https?:\/\//i.test(httpTarget)) {
    return runHttpJsonRpc(httpTarget, 'tools/call', { name: toolName, arguments: args }, { timeoutMs });
  }
  const pooled = await getOrInitPooledStdioSession(workspaceRoot, server, timeoutMs);
  if (!pooled.ok) return pooled;

  const callRes = await pooled.session.sendRequest('tools/call', { name: toolName, arguments: args }, timeoutMs);
  if (!callRes.ok) return callRes;
  return { ok: true, reusedPool: pooled.reusedPool, result: callRes.result };
}

export async function discoverEnabledMcpAgentTools(workspaceRoot, { timeoutMs = 4000 } = {}) {
  const servers = loadMcpConfig(workspaceRoot).filter((s) => s && s.enabled !== false);
  const discovered = [];

  for (const srv of servers) {
    const cmd = String(srv.command || '').trim();
    // Skip built-in fs/git servers because native agent tools already cover them directly
    if (getBuiltinTools(cmd)) continue;
    if (!getTrustStatus(workspaceRoot)) continue;

    const safeServerSlug = String(srv.name || srv.id || 'mcp')
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_]/g, '_');

    let toolSchemas = Array.isArray(srv.toolSchemas) ? srv.toolSchemas : null;
    if (!toolSchemas || toolSchemas.length === 0) {
      const probed = await probeMcpServer(workspaceRoot, srv, { timeoutMs });
      if (probed.ok && Array.isArray(probed.tools)) {
        toolSchemas = probed.tools;
      }
    }
    if (!Array.isArray(toolSchemas)) continue;

    for (const t of toolSchemas) {
      if (!t || !t.name) continue;
      const safeToolSlug = String(t.name).trim().replace(/[^A-Za-z0-9_-]/g, '_');
      const fullName = `mcp__${safeServerSlug}__${safeToolSlug}`;
      discovered.push({
        name: fullName,
        qualifiedName: fullName,
        server: srv,
        rawToolName: t.name,
        description: `[MCP ${srv.name}] ${t.description || t.name}`,
        parameters: t.inputSchema || t.parameters || { type: 'object', properties: {} },
      });
    }
  }
  return discovered;
}
