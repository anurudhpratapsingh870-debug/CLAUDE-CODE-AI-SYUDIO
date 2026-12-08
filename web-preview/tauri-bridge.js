// Seamless bridge: uses native Tauri v2 invoke() when running inside Castforge Desktop (WebView2),
// and falls back cleanly to local HTTP /api/* routes during browser preview.

export function isTauriDesktop() {
  return typeof window !== 'undefined' && Boolean(window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke);
}

async function tauriInvoke(cmd, args = {}) {
  return window.__TAURI_INTERNALS__.invoke(cmd, args);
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
  return null;
}

export async function bridgeListWorktrees() {
  if (isTauriDesktop()) {
    return tauriInvoke('list_git_worktrees');
  }
  return null;
}

export async function bridgeCreateWorktree(branch) {
  if (isTauriDesktop()) {
    return tauriInvoke('create_git_worktree', { branch });
  }
  return null;
}
