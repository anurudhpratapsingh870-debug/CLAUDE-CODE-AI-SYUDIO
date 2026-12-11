// Unified Studio Bridge:
// 1. Uses native Tauri v2 invoke() when running inside Tauri WebView2.
// 2. Uses unified HTTP/SSE RPC (/api/*) when running inside embedded Rust webview_host or Node server.

const STUDIO_HEADERS = {
  'Content-Type': 'application/json',
  'X-Castforge-Client': 'studio',
};

export function isTauriDesktop() {
  return typeof window !== 'undefined' && Boolean(window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke);
}

async function tauriInvoke(cmd, args = {}) {
  return window.__TAURI_INTERNALS__.invoke(cmd, args);
}

async function postJson(url, body = {}) {
  try {
    const res = await fetch(url, {
      method: 'POST',
      headers: STUDIO_HEADERS,
      body: JSON.stringify(body),
    });
    const data = await res.json().catch(() => ({ ok: false }));
    return { ...data, status: res.status, ok: res.ok && Boolean(data.ok) };
  } catch (err) {
    return {
      status: 0,
      ok: false,
      networkError: true,
      error: err?.message || 'Unable to reach Castforge backend.',
    };
  }
}

export async function bridgeDesktopState() {
  if (isTauriDesktop()) {
    try {
      return await tauriInvoke('desktop_state');
    } catch {
      // Fall through to HTTP fallback
    }
  }
  try {
    const res = await fetch('/api/desktop-state', { headers: { 'X-Castforge-Client': 'studio' } });
    if (!res.ok) return { ok: false, native_desktop: false };
    return await res.json();
  } catch {
    return { ok: false, native_desktop: false };
  }
}

export async function bridgeVaultStatus() {
  if (isTauriDesktop()) return tauriInvoke('vault_status');
  const res = await fetch('/api/vault-status');
  return res.json();
}

export async function bridgeVaultEncrypt({ provider, api_key, pin, passphrase }) {
  if (isTauriDesktop()) {
    return tauriInvoke('vault_encrypt', { provider, apiKey: api_key, pin, passphrase });
  }
  return postJson('/api/vault-encrypt', { provider, api_key, pin, passphrase });
}

export async function bridgeVaultVerifyPin({ pin, passphrase }) {
  if (isTauriDesktop()) {
    return tauriInvoke('vault_verify_pin', { pin, passphrase });
  }
  return postJson('/api/vault-verify-pin', { pin, passphrase });
}

export async function bridgePickFolder() {
  if (isTauriDesktop()) return tauriInvoke('pick_workspace_folder');
  try {
    const data = await postJson('/api/pick-folder', {});
    return data.ok ? data : null;
  } catch {
    return null;
  }
}

export async function bridgeListWorktrees() {
  if (isTauriDesktop()) return tauriInvoke('list_git_worktrees');
  try {
    const res = await fetch('/api/worktrees');
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeCreateWorktree(branch, role = 'Engineer') {
  if (isTauriDesktop()) return tauriInvoke('create_git_worktree', { branch });
  try {
    return await postJson('/api/worktrees', { branch, role });
  } catch {
    return { ok: false, error: 'Could not reach worktree API.' };
  }
}

export async function bridgeMergeWorktree(branch) {
  try {
    return await postJson('/api/worktrees/merge', { branch });
  } catch {
    return { ok: false, error: 'Could not reach worktree merge API.' };
  }
}

export async function bridgeFileRead(filePath) {
  if (isTauriDesktop()) {
    try { return await tauriInvoke('file_read', { path: filePath }); } catch { /* fallback */ }
  }
  try {
    const res = await fetch(`/api/file-read?path=${encodeURIComponent(filePath)}`);
    const data = await res.json().catch(() => ({ ok: false }));
    return { ok: res.ok && Boolean(data.ok), ...data };
  } catch {
    return null;
  }
}

export async function bridgeFileSave(filePath, content, expectedSha256 = null) {
  if (isTauriDesktop()) {
    try { return await tauriInvoke('file_save', { path: filePath, content }); } catch { /* fallback */ }
  }
  try {
    return await postJson('/api/file-save', { path: filePath, content, expectedSha256 });
  } catch {
    return { ok: false, error: 'Could not save file.' };
  }
}

export async function bridgeFileDelete(filePath) {
  try {
    return await postJson('/api/file-delete', { path: filePath });
  } catch {
    return { ok: false, error: 'Could not delete file.' };
  }
}

export async function bridgeFileRename(from, to) {
  try {
    return await postJson('/api/file-rename', { from, to });
  } catch {
    return { ok: false, error: 'Could not rename file.' };
  }
}

export async function bridgeGitDiff() {
  if (isTauriDesktop()) {
    try { return await tauriInvoke('git_diff'); } catch { /* fallback */ }
  }
  try {
    const res = await fetch('/api/git-diff');
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeShellExec(command, approvedOverride = false) {
  if (isTauriDesktop()) {
    try { return await tauriInvoke('shell_exec', { command, approvedOverride }); } catch { /* fallback */ }
  }
  try {
    return await postJson('/api/shell-exec', { command, approvedOverride });
  } catch {
    return null;
  }
}

export async function bridgeShellStream(command, callbacks = {}, approvedOverride = false) {
  if (isTauriDesktop()) {
    const res = await bridgeShellExec(command, approvedOverride);
    if (res && callbacks.onDone) callbacks.onDone(res);
    return res;
  }
  let res;
  try {
    res = await fetch('/api/shell-stream', {
      method: 'POST',
      headers: STUDIO_HEADERS,
      body: JSON.stringify({ command, approvedOverride }),
    });
  } catch (err) {
    const errPayload = { ok: false, exitCode: 1, output: `Network error: ${err?.message || 'Backend unreachable.'}` };
    if (callbacks.onDone) callbacks.onDone(errPayload);
    return errPayload;
  }
  if (!res.ok || !res.body) {
    if (res.status === 404 || res.status === 405 || res.status === 501) {
      const fallback = await bridgeShellExec(command, approvedOverride);
      if (fallback && callbacks.onDone) callbacks.onDone(fallback);
      return fallback;
    }
    const errJson = await res.json().catch(() => ({}));
    const errPayload = { ok: false, exitCode: 1, output: errJson.error || `Shell error (HTTP ${res.status}).` };
    if (callbacks.onDone) callbacks.onDone(errPayload);
    return errPayload;
  }

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  let finalPayload = null;

  const dispatchBlock = (rawBlock) => {
    let eventName = 'message';
    let dataStr = '';
    for (const line of rawBlock.split('\n')) {
      if (line.startsWith('event:')) eventName = line.slice(6).trim();
      else if (line.startsWith('data:')) dataStr += line.slice(5).trim();
    }
    if (!dataStr) return;
    let parsed;
    try { parsed = JSON.parse(dataStr); } catch { return; }
    if (eventName === 'start' && callbacks.onStart) callbacks.onStart(parsed);
    else if (eventName === 'output' && callbacks.onOutput) callbacks.onOutput(parsed);
    else if (eventName === 'done') {
      finalPayload = parsed;
      if (callbacks.onDone) callbacks.onDone(parsed);
    }
  };

  while (true) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    let sepIdx;
    while ((sepIdx = buffer.indexOf('\n\n')) !== -1) {
      dispatchBlock(buffer.slice(0, sepIdx));
      buffer = buffer.slice(sepIdx + 2);
    }
  }
  buffer += decoder.decode();
  if (buffer.trim()) dispatchBlock(buffer);

  if (!finalPayload) {
    finalPayload = { ok: false, exitCode: 1, output: 'Shell stream disconnected before completion.' };
    if (callbacks.onDone) callbacks.onDone(finalPayload);
  }
  return finalPayload;
}

export async function bridgeShellKill(shellId = null) {
  try {
    return await postJson('/api/shell-kill', { shellId });
  } catch {
    return { ok: false, error: 'Could not reach shell kill API.' };
  }
}

export async function bridgeAgentChat(payload) {
  if (isTauriDesktop()) {
    try { return await tauriInvoke('agent_chat', payload); } catch { /* fallback */ }
  }
  try {
    return await postJson('/api/agent-chat', payload);
  } catch {
    return null;
  }
}

export async function bridgeAgentStream(payload, callbacks = {}) {
  if (isTauriDesktop()) {
    const res = await bridgeAgentChat(payload);
    if (res && callbacks.onDone) callbacks.onDone(res);
    return res;
  }
  let res;
  try {
    res = await fetch('/api/agent-stream', {
      method: 'POST',
      headers: STUDIO_HEADERS,
      body: JSON.stringify(payload),
    });
  } catch (err) {
    const errPayload = { ok: false, status: 'FAILED', prose: `Connection failed: ${err?.message || 'Backend unreachable.'}`, meta: 'Network Error' };
    if (callbacks.onDone) callbacks.onDone(errPayload);
    return errPayload;
  }
  if (!res.ok || !res.body) {
    if (res.status === 404 || res.status === 405 || res.status === 501) {
      const fallback = await bridgeAgentChat(payload);
      if (fallback && callbacks.onDone) callbacks.onDone(fallback);
      return fallback;
    }
    const errJson = await res.json().catch(() => ({}));
    const errPayload = { ok: false, status: 'FAILED', prose: errJson.error || `Agent request rejected (HTTP ${res.status}).`, meta: `HTTP ${res.status}` };
    if (callbacks.onDone) callbacks.onDone(errPayload);
    return errPayload;
  }

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  let finalPayload = null;

  const dispatchBlock = (rawBlock) => {
    let eventName = 'message';
    let dataStr = '';
    for (const line of rawBlock.split('\n')) {
      if (line.startsWith('event:')) eventName = line.slice(6).trim();
      else if (line.startsWith('data:')) dataStr += line.slice(5).trim();
    }
    if (!dataStr) return;
    let parsed;
    try { parsed = JSON.parse(dataStr); } catch { return; }
    if (eventName === 'start' && callbacks.onStart) callbacks.onStart(parsed);
    else if (eventName === 'trace' && callbacks.onTrace) callbacks.onTrace(parsed);
    else if (eventName === 'token' && callbacks.onToken) callbacks.onToken(parsed);
    else if (eventName === 'approval' && callbacks.onApproval) callbacks.onApproval(parsed);
    else if (eventName === 'done') {
      finalPayload = parsed;
      if (callbacks.onDone) callbacks.onDone(parsed);
    }
  };

  while (true) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    let sepIdx;
    while ((sepIdx = buffer.indexOf('\n\n')) !== -1) {
      dispatchBlock(buffer.slice(0, sepIdx));
      buffer = buffer.slice(sepIdx + 2);
    }
  }
  buffer += decoder.decode();
  if (buffer.trim()) dispatchBlock(buffer);

  if (!finalPayload) {
    finalPayload = { ok: false, status: 'INTERRUPTED', prose: 'Agent stream disconnected before completion. Inspect History or checkpoints to recover.', meta: 'Disconnected' };
    if (callbacks.onDone) callbacks.onDone(finalPayload);
  }
  return finalPayload;
}

export async function bridgeAgentApprove(runId, approvalId, decision) {
  return postJson('/api/agent-approve', { runId, approvalId, decision });
}

export async function bridgeAgentCancel(runId) {
  return postJson('/api/agent-cancel', { runId });
}

export async function bridgeCreateCheckpoint(label) {
  return postJson('/api/checkpoints', { label });
}

export async function bridgeRestoreCheckpoint(id) {
  return postJson('/api/checkpoints/restore', { id });
}

export async function bridgeSaveSessions(payload) {
  return postJson('/api/sessions', payload);
}

export async function bridgeSaveSettings(partial) {
  return postJson('/api/settings', partial);
}

export async function bridgeFetchTasks() {
  try {
    const res = await fetch('/api/tasks');
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeFetchTelemetry() {
  try {
    const res = await fetch('/api/telemetry');
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeSaveWorkflows(workflows) {
  return postJson('/api/workflows', { workflows });
}

export async function bridgeRunWorkflow(id) {
  return postJson('/api/workflows/run', { id });
}

export async function bridgeSaveMcp(servers) {
  return postJson('/api/mcp', { servers });
}

export async function bridgeProbeMcp(id) {
  return postJson('/api/mcp/probe', { id });
}

export async function bridgeCallMcp(id, tool, args = {}) {
  return postJson('/api/mcp/call', { id, tool, args });
}

export async function bridgeSetTrust(trusted) {
  if (isTauriDesktop()) return tauriInvoke('set_workspace_trust', { trusted });
  return postJson('/api/trust-workspace', { trusted });
}

export async function bridgeRunReliabilitySuite() {
  if (isTauriDesktop()) return tauriInvoke('run_reliability_suite');
  return postJson('/api/reliability-suite', {});
}

export async function bridgeExportDiagnosticBundle() {
  if (isTauriDesktop()) return tauriInvoke('export_diagnostic_bundle');
  return postJson('/api/diagnostic-bundle', {});
}

export async function bridgeDiagnostics() {
  try {
    const res = await fetch('/api/diagnostics');
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeVaultLock() {
  return postJson('/api/vault-lock', {});
}

export async function bridgeVaultDelete({ provider, pin = '', passphrase = '' }) {
  return postJson('/api/vault-delete', { provider, pin, passphrase });
}

export async function bridgeVaultTestKey({ provider, modelId = '' }) {
  return postJson('/api/vault-test-key', { provider, modelId });
}

export async function bridgeInlineEdit({ path, instruction, model }) {
  return postJson('/api/inline-edit', { path, instruction, model });
}

export async function bridgeProjectContextGet() {
  try {
    const res = await fetch('/api/project-context');
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeProjectContextSave(path, content) {
  return postJson('/api/project-context', { path, content });
}

export async function bridgeProjectContextGenerate(path = 'CASTFORGE.md', save = true) {
  return postJson('/api/project-context/generate', { path, save });
}

export async function bridgeCodeIntel(relPath = '') {
  try {
    const qs = relPath ? `?path=${encodeURIComponent(relPath)}` : '';
    const res = await fetch(`/api/code-intel${qs}`);
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeVerifyWorkspace(options = {}) {
  return postJson('/api/verify-workspace', options);
}

export async function bridgeProjectHealth() {
  try {
    const res = await fetch('/api/project-health');
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  }
}

export async function bridgeOrchestrate(payload = {}) {
  return postJson('/api/orchestrate', payload);
}


