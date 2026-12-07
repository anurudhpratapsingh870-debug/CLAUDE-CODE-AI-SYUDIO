export type RuntimeTransportMode = 'cloud_web' | 'native_rust';

export interface NativeBridgeStatus {
  mode: RuntimeTransportMode;
  endpoint: string;
  connected: boolean;
  engine?: string;
  version?: string;
  os?: string;
  arch?: string;
  workspaceRoot?: string;
  branch?: string;
  error?: string;
}

export const DEFAULT_NATIVE_BRIDGE_URL = 'http://127.0.0.1:4190';

/**
 * Validates that a user-supplied native bridge endpoint points strictly to loopback
 * (`127.0.0.1` or `localhost`) over HTTP so browser tokens are never leaked to remote hosts.
 */
export function validateLoopbackBridgeUrl(rawUrl: string): string | null {
  try {
    const parsed = new URL(rawUrl.trim());
    if (parsed.protocol !== 'http:') return null;
    if (parsed.hostname !== '127.0.0.1' && parsed.hostname !== 'localhost') {
      return null;
    }
    return parsed.origin;
  } catch {
    return null;
  }
}

/**
 * Builds authenticated fetch headers strictly for the loopback Rust Native Bridge.
 * Pairing tokens live only in React memory — never persisted to localStorage.
 */
export function buildBridgeHeaders(pairingToken: string): Record<string, string> {
  return {
    'Content-Type': 'application/json',
    Authorization: `Bearer ${pairingToken.trim()}`,
  };
}

/**
 * Probes the local Castforge Native Rust loopback bridge (`127.0.0.1:4190/api/native/health`).
 * Automatically resolves to `native_rust` when reachable and authenticated, otherwise cleanly
 * falls back to `cloud_web`.
 */
export async function probeNativeRustBridge(
  endpointUrl: string,
  pairingToken: string
): Promise<NativeBridgeStatus> {
  const safeOrigin = validateLoopbackBridgeUrl(endpointUrl);
  if (!safeOrigin) {
    return {
      mode: 'cloud_web',
      endpoint: endpointUrl,
      connected: false,
      error: 'Bridge URL must be http://127.0.0.1:<port> or http://localhost:<port>.',
    };
  }

  const trimmedToken = pairingToken.trim();
  if (trimmedToken.length < 8) {
    return {
      mode: 'cloud_web',
      endpoint: safeOrigin,
      connected: false,
      error: 'Paste the per-session Pairing Token shown inside Castforge Native (Web Bridge tab).',
    };
  }

  try {
    const controller = new AbortController();
    const timer = window.setTimeout(() => controller.abort(), 2500);
    const resp = await fetch(`${safeOrigin}/api/native/health`, {
      method: 'GET',
      headers: buildBridgeHeaders(trimmedToken),
      signal: controller.signal,
    });
    window.clearTimeout(timer);

    if (resp.status === 401) {
      return {
        mode: 'cloud_web',
        endpoint: safeOrigin,
        connected: false,
        error: 'Pairing token rejected by local Castforge Native daemon.',
      };
    }

    if (!resp.ok) {
      return {
        mode: 'cloud_web',
        endpoint: safeOrigin,
        connected: false,
        error: `Local Rust bridge returned HTTP ${resp.status}.`,
      };
    }

    const data = await resp.json();
    return {
      mode: 'native_rust',
      endpoint: safeOrigin,
      connected: Boolean(data?.ok),
      engine: data?.engine,
      version: data?.version,
      os: data?.os,
      arch: data?.arch,
      workspaceRoot: data?.workspace_root,
      branch: data?.branch,
    };
  } catch {
    return {
      mode: 'cloud_web',
      endpoint: safeOrigin,
      connected: false,
      error:
        'Castforge Native desktop app is not running on this machine (falling back to Cloud Web Backend).',
    };
  }
}

/**
 * Resolves the active API target for workspace sync / sandbox execution / web search:
 * uses the connected native Rust bridge when paired, otherwise uses the cloud Express route.
 */
export function resolveRuntimeRoute(
  status: NativeBridgeStatus,
  pairingToken: string,
  kind: 'sync' | 'exec' | 'search'
): { url: string; headers: Record<string, string>; isNative: boolean } {
  if (status.mode === 'native_rust' && status.connected && pairingToken.trim()) {
    const path =
      kind === 'sync'
        ? '/api/native/workspace/sync'
        : kind === 'exec'
        ? '/api/native/sandbox/exec'
        : '/api/native/search';
    return {
      url: `${status.endpoint}${path}`,
      headers: buildBridgeHeaders(pairingToken),
      isNative: true,
    };
  }

  const cloudPath =
    kind === 'sync'
      ? '/api/workspace/sync'
      : kind === 'exec'
      ? '/api/sandbox/exec'
      : '/api/search';
  return {
    url: cloudPath,
    headers: { 'Content-Type': 'application/json' },
    isNative: false,
  };
}
