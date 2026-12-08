// Seamless bridge: uses native Tauri v2 invoke() when running inside Tauri WebView2,
// uses the embedded Rust HTTP/RPC engine (/api/*) when running inside `cargo run --release`,
// and falls back cleanly to local browser preview routes.

export function isTauriDesktop() {
  return typeof window !== 'undefined' && Boolean(window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke);
}

async function tauriInvoke(cmd, args = {}) {
  return window.__TAURI_INTERNALS__.invoke(cmd, args);
}

export async function bridgeDesktopState() {
  try {
    const res = await fetch('/api/desktop-state');
    if (!res.ok) return { ok: false, native_desktop: false };
    return await res.json();
  } catch {
    return { ok: false, native_desktop: false };
  }
}

export async function bridgeVaultStatus() {
  if (isTauriDesktop()) {
    return tauriInvoke('vault_status');
  }
  const res = await fetch('/api/vault-status');
  return res.json();
}

export async function bridgeVaultEncrypt({ provider, api_key, pin, passphrase }) {
  if (isTauriDesktop()) {
    return tauriInvoke('vault_encrypt', { provider, apiKey: api_key, pin, passphrase });
  }
  const res = await fetch('/api/vault-encrypt', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ provider, api_key, pin, passphrase }),
  });
  const data = await res.json();
  return { ok: res.ok && Boolean(data.ok), ...data };
}

export async function bridgeVaultVerifyPin({ pin, passphrase }) {
  if (isTauriDesktop()) {
    return tauriInvoke('vault_verify_pin', { pin, passphrase });
  }
  const res = await fetch('/api/vault-verify-pin', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ pin, passphrase }),
  });
  const data = await res.json();
  return { ok: res.ok && Boolean(data.ok), ...data };
}

export async function bridgePickFolder() {
  if (isTauriDesktop()) {
    return tauriInvoke('pick_workspace_folder');
  }
  try {
    const res = await fetch('/api/pick-folder', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({}),
    });
    if (!res.ok) return null;
    const data = await res.json();
    return data && data.ok ? data : null;
  } catch {
    return null;
  }
}

export async function bridgeListWorktrees() {
  if (isTauriDesktop()) {
    return tauriInvoke('list_git_worktrees');
  }
  try {
    const res = await fetch('/api/worktrees');
    if (!res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}

export async function bridgeCreateWorktree(branch, role = 'Engineer') {
  if (isTauriDesktop()) {
    return tauriInvoke('create_git_worktree', { branch });
  }
  try {
    const res = await fetch('/api/worktrees', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ branch, role }),
    });
    if (!res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}

export async function bridgeShellExec(command) {
  try {
    const res = await fetch('/api/shell-exec', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ command }),
    });
    if (!res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}

export async function bridgeFileSave(path, content) {
  try {
    const res = await fetch('/api/file-save', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ path, content }),
    });
    if (!res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}

export async function bridgeAgentChat({ prompt, model, branch, mode, effort }) {
  try {
    const res = await fetch('/api/agent-chat', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ prompt, model, branch, mode, effort }),
    });
    if (!res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}
