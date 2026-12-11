import path from 'node:path';
import fs from 'node:fs';
import { execFileSync, spawn } from 'node:child_process';

const SCRUBBED_ENV_KEYS = [
  'GEMINI_API_KEY',
  'OPENAI_API_KEY',
  'ANTHROPIC_API_KEY',
  'DEEPSEEK_API_KEY',
  'QWEN_API_KEY',
  'NVIDIA_API_KEY',
  'OPENROUTER_API_KEY',
  'AWS_ACCESS_KEY_ID',
  'AWS_SECRET_ACCESS_KEY',
  'AWS_SESSION_TOKEN',
  'GITHUB_TOKEN',
  'GH_TOKEN',
  'CASTFORGE_WEBHOOK_SECRET',
  'ANTHROPIC_BASE_URL',
  'OPENAI_BASE_URL',
];

const HARD_DENY_PATTERNS = [
  { id: 'CF-001', re: /\brm\s+-[a-zA-Z]*[rf][a-zA-Z]*\s+(~|\$HOME|%USERPROFILE%)/i, reason: 'Recursive deletion of home directory is blocked.' },
  { id: 'CF-002', re: /\brm\s+-[a-zA-Z]*[rf][a-zA-Z]*\s+\/(\s|$|\*|['";&|])/i, reason: 'Recursive deletion of filesystem root is blocked.' },
  { id: 'CF-002', re: /\brmdir\s+\/s\s+\/q\s+[a-zA-Z]:\\/i, reason: 'Drive root deletion is blocked.' },
  { id: 'CF-003', re: /\brm\s+-[a-zA-Z]*[rf][a-zA-Z]*\s+\$[A-Za-z_][A-Za-z0-9_]*\/?(\s|$)/, reason: 'Unquoted variable path deletion is blocked.' },
  { id: 'CF-004', re: /\brm\s+-[a-zA-Z]*[rf][a-zA-Z]*\s+\.\.(\/|\s|$)/, reason: 'Parent-directory recursive deletion is blocked.' },
  { id: 'CF-005', re: /\b(mkfs|diskpart|dd\s+if=.*of=\/dev\/|chmod\s+-R\s+777\s+\/|chown\s+-R\s+\S+\s+\/(\s|$))/i, reason: 'Disk formatting, raw device writes, or root permission changes are blocked.' },
  { id: 'CF-006', re: />\|?\s*(~\/|\$HOME\/|\/etc\/|\/usr\/)/i, reason: 'Out-of-workspace shell redirection is blocked.' },
  { id: 'CF-031', re: /\b(find\b.*\s-exec(dir)?\b|fd\b.*\s(-x|-X|--exec)\b)/i, reason: 'Secondary execution via find/fd is blocked.' },
  { id: 'CF-032', re: /\brg\b.*\s--pre\b/i, reason: 'Ripgrep --pre preprocessor command execution is blocked.' },
  { id: 'CF-033', re: /\bgit\b.*\s-c\s+(core\.sshCommand|core\.fsmonitor|core\.pager|credential\.helper)=/i, reason: 'Git config command injection flag is blocked.' },
  { id: 'CF-035', re: /\b(curl|wget|iwr|irm)\b.*\|\s*(sh|bash|zsh|pwsh|powershell|iex)\b/i, reason: 'Pipe-to-shell remote execution is blocked.' },
  { id: 'CF-036', re: /\b(powershell|pwsh)\b.*\s-(e|enc|encodedcommand)\b/i, reason: 'Obfuscated PowerShell encoded command is blocked.' },
  { id: 'CF-037', re: /\b(nc|ncat|netcat)\b.*\s-e\s/i, reason: 'Interactive reverse-shell execution is blocked.' },
];

const REQUIRE_APPROVAL_PATTERNS = [
  { id: 'CF-007', op: 'git reset --hard', re: /\bgit\s+reset\s+--hard\b/i, reason: 'Destructive git reset can discard uncommitted work.' },
  { id: 'CF-008', op: 'git clean -f', re: /\bgit\s+clean\s+-[a-zA-Z]*f/i, reason: 'git clean deletes untracked files permanently.' },
  { id: 'CF-009', op: 'git push --force', re: /\bgit\s+push\b.*(--force|-f\b)/i, reason: 'Force-pushing rewrites remote history.' },
  { id: 'CF-038', op: 'rm -rf', re: /\brm\s+-[a-zA-Z]*r[a-zA-Z]*f|\brm\s+-[a-zA-Z]*f[a-zA-Z]*r/i, reason: 'Recursive forced removal requires explicit approval.' },
];

const PROTECTED_WRITE_SEGMENTS = [
  '.git/hooks',
  '.git/config',
  '.castforge-vault.enc.json',
  '.castforge/trust.json',
  '.castforge/mcp.json',
  '.castforge/hooks.json',
  '.mcp.json',
];

const PROTECTED_READ_BASENAMES = new Set([
  'id_rsa',
  'id_ed25519',
  'id_ecdsa',
  '.castforge-vault.enc.json',
]);

export function isProtectedReadPath(relPath) {
  const norm = String(relPath || '').replace(/\\/g, '/').replace(/^\/+/, '').toLowerCase();
  if (!norm) return true;
  const base = path.basename(norm);
  if (norm === '.env' || norm.startsWith('.env.') || norm.includes('/.env')) {
    return norm !== '.env.example' && !norm.endsWith('/.env.example');
  }
  if (PROTECTED_READ_BASENAMES.has(base)) return true;
  if (base.endsWith('.pem') || base.endsWith('.key') || base.endsWith('.p12')) return true;
  return false;
}

export function isProtectedWritePath(relPath) {
  const norm = String(relPath || '').replace(/\\/g, '/').replace(/^\/+/, '').toLowerCase();
  if (!norm) return true;
  if (isProtectedReadPath(norm)) return true;
  for (const seg of PROTECTED_WRITE_SEGMENTS) {
    if (norm === seg || norm.startsWith(`${seg}/`)) return true;
  }
  if (/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i.test(path.basename(norm))) {
    return true;
  }
  if (norm.includes(':')) return true;
  return false;
}

export function resolveConfinedPath(workspaceRoot, relPath, { forWrite = false } = {}) {
  const cleaned = String(relPath || '').trim().replace(/\\/g, '/');
  if (!cleaned || cleaned.includes('\0') || path.isAbsolute(cleaned)) {
    throw new Error(`Invalid relative path: ${relPath}`);
  }
  const baseReal = fs.realpathSync(workspaceRoot);
  const candidate = path.resolve(baseReal, cleaned);
  if (candidate !== baseReal && !candidate.startsWith(baseReal + path.sep)) {
    throw new Error(`Path escapes workspace root: ${relPath}`);
  }

  // Verify nearest existing ancestor does not escape via symlink
  let probe = candidate;
  while (!fs.existsSync(probe)) {
    const parent = path.dirname(probe);
    if (parent === probe) break;
    probe = parent;
  }
  if (fs.existsSync(probe)) {
    const probeReal = fs.realpathSync(probe);
    if (probeReal !== baseReal && !probeReal.startsWith(baseReal + path.sep)) {
      throw new Error(`Symlink escapes workspace root: ${relPath}`);
    }
  }

  const normalizedRel = path.relative(baseReal, candidate).replace(/\\/g, '/');
  if (forWrite && isProtectedWritePath(normalizedRel)) {
    throw new Error(`Write blocked by confinement policy for protected path: ${normalizedRel}`);
  }
  if (!forWrite && isProtectedReadPath(normalizedRel)) {
    throw new Error(`Read blocked by secret-protection policy for protected path: ${normalizedRel}`);
  }
  return { absPath: candidate, relPath: normalizedRel };
}

export function validateOutboundUrl(rawUrl, { allowLocalhost = false } = {}) {
  let parsed;
  try {
    parsed = new URL(String(rawUrl || '').trim());
  } catch {
    return { ok: false, error: 'Malformed URL.' };
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    return { ok: false, error: `Unsupported URL protocol: ${parsed.protocol}` };
  }
  const host = parsed.hostname.toLowerCase().replace(/^\[|\]$/g, '');
  if (!host) return { ok: false, error: 'Missing hostname.' };

  const isLoopback =
    host === 'localhost' ||
    host === '127.0.0.1' ||
    host === '::1' ||
    host === '::' ||
    host === '0.0.0.0' ||
    host.endsWith('.localhost');
  if (isLoopback) {
    if (allowLocalhost && host !== '0.0.0.0' && host !== '::') return { ok: true, url: parsed.toString() };
    return { ok: false, error: `Blocked loopback network target: ${host}` };
  }

  // Block cloud metadata & link-local addresses
  if (host === '169.254.169.254' || host.startsWith('169.254.') || host === 'metadata.google.internal') {
    return { ok: false, error: `Blocked cloud metadata endpoint: ${host}` };
  }

  const isPrivateIpv4 = (a, b) =>
    a === 10 ||
    a === 127 ||
    a === 0 ||
    (a === 169 && b === 254) ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 100 && b >= 64 && b <= 127);

  // Block RFC1918, loopback, link-local, and CGNAT IPv4 ranges
  const ipv4 = host.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (ipv4) {
    const [a, b] = [Number(ipv4[1]), Number(ipv4[2])];
    if (isPrivateIpv4(a, b)) {
      return { ok: false, error: `Blocked private network address: ${host}` };
    }
  }

  // Block IPv4-mapped IPv6 addresses (e.g. ::ffff:127.0.0.1 -> ::ffff:7f00:1 or ::ffff:a9fe:a9fe)
  if (host.includes('::ffff:') || /^0*:0*:0*:0*:0*:ffff:/i.test(host)) {
    const mappedHex = host.match(/ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/i);
    if (mappedHex) {
      const hi = parseInt(mappedHex[1], 16);
      const a = (hi >> 8) & 0xff;
      const b = hi & 0xff;
      if (isPrivateIpv4(a, b)) {
        return { ok: false, error: `Blocked IPv4-mapped private IPv6 address: ${host}` };
      }
    } else {
      return { ok: false, error: `Blocked IPv4-mapped IPv6 address: ${host}` };
    }
  }

  if (host.startsWith('fc') || host.startsWith('fd') || host.startsWith('fe80:') || host.startsWith('::')) {
    return { ok: false, error: `Blocked private IPv6 address: ${host}` };
  }

  return { ok: true, url: parsed.toString() };
}

export function evaluateShellPolicy(rawCommand) {
  const cmd = String(rawCommand || '').trim();
  if (!cmd) {
    return { verdict: 'deny', ruleId: 'CF-030', reason: 'Empty command.' };
  }
  if (cmd.length > 2000) {
    return { verdict: 'deny', ruleId: 'CF-030', reason: 'Command exceeds maximum length (2000 chars).' };
  }
  for (const rule of HARD_DENY_PATTERNS) {
    if (rule.re.test(cmd)) {
      return { verdict: 'deny', ruleId: rule.id, reason: rule.reason };
    }
  }
  for (const rule of REQUIRE_APPROVAL_PATTERNS) {
    if (rule.re.test(cmd)) {
      return { verdict: 'require_approval', ruleId: rule.id, operation: rule.op, reason: rule.reason };
    }
  }
  return { verdict: 'allow', ruleId: null, reason: 'Allowed by policy.' };
}

export function redactSecrets(text) {
  let out = String(text || '');
  out = out.replace(/\b(sk-(?:proj-|live-|test-)?[A-Za-z0-9_-]{12,}|nvapi-[A-Za-z0-9_-]{12,}|AIza[0-9A-Za-z_-]{16,}|gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{16,}|AKIA[0-9A-Z]{16})\b/g, '[REDACTED_SECRET]');
  out = out.replace(/(Bearer\s+)[A-Za-z0-9._~+/=-]{8,}/gi, '$1[REDACTED_SECRET]');
  out = out.replace(/(Authorization\s*:\s*(?:Bearer\s+)?)[^\r\n"',}\s]+/gi, '$1[REDACTED_SECRET]');
  out = out.replace(/(x-api-key\s*:\s*)[^\r\n"',}\s]+/gi, '$1[REDACTED_SECRET]');
  out = out.replace(/([?&](?:key|api_key|apikey|token|access_token)=)[^&\s"'<>]+/gi, '$1[REDACTED_SECRET]');
  out = out.replace(/("(?:api_key|apiKey|authorization|x-api-key|access_token|secret|token)"\s*:\s*")[^"]+(")/gi, '$1[REDACTED_SECRET]$2');
  out = out.replace(/[\u200B-\u200F\u202A-\u202E\u2066-\u2069\uFEFF]/g, '');
  return out;
}

export function buildScrubbedEnv(extraEnv = {}) {
  const env = { ...process.env, ...extraEnv };
  for (const key of SCRUBBED_ENV_KEYS) {
    delete env[key];
  }
  env.PAGER = 'cat';
  env.GIT_TERMINAL_PROMPT = '0';
  return env;
}

export function executeSandboxedCommand(
  workspaceRoot,
  rawCommand,
  { timeoutMs = 25000, approvedOverride = false, signal = null, maxCaptureBytes = 64 * 1024, onChunk = null, cwd = null } = {}
) {
  return new Promise((resolve) => {
    const emitChunk = (stream, rawText) => {
      if (typeof onChunk === 'function' && rawText) {
        try {
          onChunk({ stream, text: redactSecrets(String(rawText)) });
        } catch {
          // ignore listener errors
        }
      }
    };

    const policy = evaluateShellPolicy(rawCommand);
    if (policy.verdict === 'deny') {
      const msg = `[BLOCKED ${policy.ruleId}] ${policy.reason}`;
      emitChunk('stderr', `${msg}\n`);
      return resolve({
        ok: false,
        blocked: true,
        exitCode: 126,
        ruleId: policy.ruleId,
        output: msg,
        lines: [`$ ${rawCommand}`, msg],
      });
    }
    if (policy.verdict === 'require_approval' && !approvedOverride) {
      const msg = `[GUARD ${policy.ruleId}] '${policy.operation}' requires explicit approval: ${policy.reason}`;
      emitChunk('stderr', `${msg}\n`);
      return resolve({
        ok: false,
        blocked: true,
        requiresApproval: true,
        exitCode: 125,
        ruleId: policy.ruleId,
        output: msg,
        lines: [`$ ${rawCommand}`, msg],
      });
    }

    if (signal && signal.aborted) {
      const msg = '[CANCELLED] Command aborted before launch.';
      emitChunk('stderr', `${msg}\n`);
      return resolve({
        ok: false,
        cancelled: true,
        exitCode: 130,
        output: msg,
        lines: [`$ ${rawCommand}`, msg],
      });
    }

    const isWin = process.platform === 'win32';
    const bin = isWin ? 'cmd.exe' : '/bin/sh';
    const args = isWin ? ['/C', rawCommand] : ['-c', rawCommand];
    const effectiveCwd = cwd && fs.existsSync(cwd) ? cwd : workspaceRoot;

    const child = spawn(bin, args, {
      cwd: effectiveCwd,
      env: buildScrubbedEnv(),
      detached: !isWin,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    });

    let stdout = '';
    let stderr = '';
    let truncated = false;
    let timedOut = false;
    let cancelled = false;
    const started = Date.now();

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

    const onAbort = () => {
      cancelled = true;
      killTree();
    };
    if (signal) signal.addEventListener('abort', onAbort, { once: true });

    const timer = setTimeout(() => {
      timedOut = true;
      killTree();
    }, timeoutMs);

    child.stdout.on('data', (chunk) => {
      const text = chunk.toString('utf8');
      if (stdout.length < maxCaptureBytes) {
        const slice = text.slice(0, maxCaptureBytes - stdout.length);
        stdout += slice;
        emitChunk('stdout', slice);
        if (slice.length < text.length) truncated = true;
      } else {
        truncated = true;
      }
    });
    child.stderr.on('data', (chunk) => {
      const text = chunk.toString('utf8');
      if (stderr.length < maxCaptureBytes) {
        const slice = text.slice(0, maxCaptureBytes - stderr.length);
        stderr += slice;
        emitChunk('stderr', slice);
        if (slice.length < text.length) truncated = true;
      } else {
        truncated = true;
      }
    });

    const cleanup = () => {
      clearTimeout(timer);
      if (signal) signal.removeEventListener('abort', onAbort);
    };

    child.on('error', (err) => {
      cleanup();
      const msg = `Failed to spawn command: ${err.message}`;
      emitChunk('stderr', `${msg}\n`);
      resolve({
        ok: false,
        exitCode: 1,
        durationMs: Date.now() - started,
        output: msg,
        lines: [`$ ${rawCommand}`, msg],
      });
    });

    child.on('close', (code) => {
      cleanup();
      let combined = [stdout.trimEnd(), stderr.trimEnd()].filter(Boolean).join('\n');
      if (truncated) {
        combined += `\n[OUTPUT TRUNCATED at ${Math.round(maxCaptureBytes / 1024)}KB ring-buffer limit]`;
      }
      if (cancelled) {
        const cancelMsg = '[CANCELLED] Command terminated by operator cancellation.';
        emitChunk('stderr', `\n${cancelMsg}\n`);
        combined = `${combined ? `${combined}\n` : ''}${cancelMsg}`;
      } else if (timedOut) {
        const timeoutMsg = `[TIMEOUT] Command exceeded ${Math.round(timeoutMs / 1000)}s and process group was terminated.`;
        emitChunk('stderr', `\n${timeoutMsg}\n`);
        combined = `${combined ? `${combined}\n` : ''}${timeoutMsg}`;
      }
      combined = redactSecrets(combined);
      const output = combined || `Executed '${rawCommand}' (exit ${code ?? 0})`;
      resolve({
        ok: !timedOut && !cancelled && code === 0,
        timedOut,
        cancelled,
        truncated,
        exitCode: cancelled ? 130 : timedOut ? 124 : (code ?? 0),
        durationMs: Date.now() - started,
        output,
        lines: [`$ ${rawCommand}`, ...output.split('\n').slice(0, 120)],
      });
    });
  });
}

export function streamSandboxedCommand(workspaceRoot, rawCommand, options = {}) {
  return executeSandboxedCommand(workspaceRoot, rawCommand, {
    timeoutMs: 60000,
    ...options,
  });
}

export function validateSameOriginRequest(req) {
  const method = (req.method || 'GET').toUpperCase();
  if (method === 'GET' || method === 'HEAD' || method === 'OPTIONS') {
    return { ok: true };
  }
  const origin = req.headers.origin;
  const customHeader = req.headers['x-castforge-client'];
  const host = String(req.headers['x-forwarded-host'] || req.headers.host || '').split(',')[0].trim().toLowerCase();

  if (origin) {
    try {
      const parsed = new URL(origin);
      const originHost = parsed.host.toLowerCase();
      if (host && originHost === host) {
        return { ok: true };
      }
      if (
        (parsed.hostname === '127.0.0.1' || parsed.hostname === 'localhost') &&
        (host.startsWith('127.0.0.1:') || host.startsWith('localhost:')) &&
        parsed.port === host.split(':')[1]
      ) {
        return { ok: true };
      }
      return { ok: false, error: `Cross-origin request blocked (${originHost} != ${host}).` };
    } catch {
      return { ok: false, error: 'Malformed Origin header.' };
    }
  }

  if (customHeader === 'studio' || !req.headers.referer) {
    return { ok: true };
  }
  try {
    const refHost = new URL(req.headers.referer).host.toLowerCase();
    if (host && refHost === host) return { ok: true };
  } catch { /* fall through */ }
  return { ok: false, error: 'Blocked untrusted cross-site mutation request.' };
}
