import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { redactSecrets } from './security.mjs';

export const VAULT_FILENAME = '.castforge-vault.enc.json';
const VAULT_META_REL = path.join('.castforge', 'vault-meta.json');
const VAULT_AAD = Buffer.from('castforge-git-vault-v1', 'utf8');
const PBKDF2_ITERATIONS = 600000;

export const PROVIDER_CATALOG = [
  { key: 'gemini_api_key', label: 'Google Gemini', envVar: 'GEMINI_API_KEY', keyHint: 'AIza...' },
  { key: 'nvidia_api_key', label: 'NVIDIA NIM', envVar: 'NVIDIA_API_KEY', keyHint: 'nvapi-...' },
  { key: 'anthropic_api_key', label: 'Anthropic Claude', envVar: 'ANTHROPIC_API_KEY', keyHint: 'sk-ant-...' },
  { key: 'openai_api_key', label: 'OpenAI GPT', envVar: 'OPENAI_API_KEY', keyHint: 'sk-...' },
  { key: 'deepseek_api_key', label: 'DeepSeek', envVar: 'DEEPSEEK_API_KEY', keyHint: 'sk-...' },
  { key: 'qwen_api_key', label: 'Alibaba Qwen', envVar: 'QWEN_API_KEY', keyHint: 'sk-...' },
];

export const PROVIDER_LABELS = Object.fromEntries(
  PROVIDER_CATALOG.map((p) => [p.key, p.label])
);

const ENV_MAP = {
  ...Object.fromEntries(PROVIDER_CATALOG.map((p) => [p.key, p.envVar])),
  ollama_url: 'OLLAMA_BASE_URL',
};

export function normalizeProviderKey(raw) {
  const low = String(raw || '').trim().toLowerCase();
  if (low.includes('ollama')) return 'ollama_url';
  if (low === 'local_builtin' || low === 'castforge-local') return 'local_builtin';
  if (low.includes('nvidia') || low.includes('nim')) return 'nvidia_api_key';
  if (low.includes('gemini') || low.includes('google')) return 'gemini_api_key';
  if (low.includes('anthropic') || low.includes('claude')) return 'anthropic_api_key';
  if (low.includes('openai') || low.includes('gpt')) return 'openai_api_key';
  if (low.includes('deepseek')) return 'deepseek_api_key';
  if (low.includes('qwen')) return 'qwen_api_key';
  if (PROVIDER_LABELS[low]) return low;
  return 'nvidia_api_key';
}

export function validatePinFormat(pin) {
  const trimmed = String(pin || '').trim();
  if (!/^\d{4}$/.test(trimmed)) {
    return { ok: false, error: 'PIN must be exactly 4 numeric digits (0-9).' };
  }
  return { ok: true, pin: trimmed };
}

export function deriveCanonicalVaultKey(pin, passphrase, salt, iterations = PBKDF2_ITERATIONS) {
  const combined = `cf-vault-v1:${String(pin).trim()}:${String(passphrase || '').trim()}`;
  return crypto.pbkdf2Sync(
    Buffer.from(combined, 'utf8'),
    salt,
    Math.max(100000, Number(iterations) || PBKDF2_ITERATIONS),
    32,
    'sha256'
  );
}

const deriveVaultKey = deriveCanonicalVaultKey;

function isPlaceholderSecret(val) {
  const s = String(val || '').trim();
  if (!s) return true;
  const low = s.toLowerCase();
  return (
    low.startsWith('my_') ||
    low.startsWith('your_') ||
    low.startsWith('placeholder') ||
    low.startsWith('changeme') ||
    low.startsWith('replace_me') ||
    low.startsWith('example_') ||
    low.startsWith('sk-xxxx') ||
    low.startsWith('nvapi-xxxx') ||
    ['test', 'demo', 'none', 'null', 'undefined'].includes(low)
  );
}

export function createVaultManager(workspaceRoot) {
  const sessionSecrets = new Map();
  let failedPinAttempts = 0;

  const vaultPath = () => path.join(workspaceRoot, VAULT_FILENAME);
  const metaPath = () => path.join(workspaceRoot, VAULT_META_REL);

  function loadValidationMeta() {
    try {
      if (!fs.existsSync(metaPath())) return {};
      const parsed = JSON.parse(fs.readFileSync(metaPath(), 'utf8'));
      return parsed && typeof parsed === 'object' ? parsed : {};
    } catch {
      return {};
    }
  }

  function saveValidationMeta(meta) {
    try {
      const dir = path.dirname(metaPath());
      if (!fs.existsSync(dir)) fs.mkdirSync(dir, { recursive: true });
      const tmp = `${metaPath()}.tmp`;
      fs.writeFileSync(tmp, JSON.stringify(meta, null, 2), 'utf8');
      fs.renameSync(tmp, metaPath());
    } catch {
      /* non-fatal metadata write */
    }
  }

  let validationMeta = loadValidationMeta();

  function setValidationRecord(providerKey, record) {
    const key = normalizeProviderKey(providerKey);
    if (!record) {
      delete validationMeta[key];
    } else {
      validationMeta[key] = {
        state: record.state,
        checkedAt: record.checkedAt || new Date().toISOString(),
        httpStatus: record.httpStatus || null,
        reason: record.reason ? redactSecrets(String(record.reason)).slice(0, 220) : '',
        modelTested: record.modelTested ? String(record.modelTested) : '',
      };
    }
    saveValidationMeta(validationMeta);
  }

  function readRawVaultFile() {
    if (!fs.existsSync(vaultPath())) return null;
    try {
      return JSON.parse(fs.readFileSync(vaultPath(), 'utf8'));
    } catch {
      return null;
    }
  }

  function resolveEnvSecret(providerKey) {
    const envName = ENV_MAP[providerKey];
    if (!envName) return null;
    const envVal = process.env[envName];
    if (envVal && !isPlaceholderSecret(envVal)) {
      return envVal.trim();
    }
    return null;
  }

  function resolveProviderSecret(providerKey) {
    const key = normalizeProviderKey(providerKey);
    const inMem = sessionSecrets.get(key);
    if (inMem && !isPlaceholderSecret(inMem)) return inMem;
    return resolveEnvSecret(key);
  }

  function getProviderStatus(providerKey) {
    const key = normalizeProviderKey(providerKey);
    const info = PROVIDER_CATALOG.find((p) => p.key === key) || {
      key,
      label: PROVIDER_LABELS[key] || key,
      envVar: ENV_MAP[key] || '',
      keyHint: '',
    };
    const rawVault = readRawVaultFile();
    const inVaultFile = Boolean(rawVault && Array.isArray(rawVault.providers_present) && rawVault.providers_present.includes(key));
    const inMem = Boolean(sessionSecrets.get(key) && !isPlaceholderSecret(sessionSecrets.get(key)));
    const inEnv = Boolean(resolveEnvSecret(key));
    const hasUsableSecret = inMem || inEnv;
    const hasAnySavedSecret = hasUsableSecret || inVaultFile;
    const locked = inVaultFile && !inMem && !inEnv;
    const source = inMem ? 'vault_unlocked' : inEnv ? 'env' : inVaultFile ? 'vault_locked' : 'none';

    const meta = validationMeta[key] || null;
    let keyState = 'no_key';
    let statusLabel = 'No key saved';
    let validationReason = '';
    let checkedAt = null;
    let httpStatus = null;
    let modelTested = '';

    if (!hasAnySavedSecret) {
      keyState = 'no_key';
      statusLabel = 'No key saved';
    } else if (locked) {
      keyState = 'saved_unvalidated';
      statusLabel = 'Saved in locked vault (enter 4-digit PIN to unlock)';
      if (meta && meta.state === 'validation_failed') {
        keyState = 'validation_failed';
        statusLabel = 'Validation failed (vault locked)';
        validationReason = meta.reason || '';
        checkedAt = meta.checkedAt || null;
        httpStatus = meta.httpStatus || null;
        modelTested = meta.modelTested || '';
      }
    } else if (meta && meta.state === 'validated') {
      keyState = 'validated';
      statusLabel = 'Key validated';
      checkedAt = meta.checkedAt || null;
      httpStatus = meta.httpStatus || 200;
      modelTested = meta.modelTested || '';
    } else if (meta && meta.state === 'validation_failed') {
      keyState = 'validation_failed';
      statusLabel = 'Validation failed';
      validationReason = meta.reason || 'Provider rejected the saved key.';
      checkedAt = meta.checkedAt || null;
      httpStatus = meta.httpStatus || null;
      modelTested = meta.modelTested || '';
    } else {
      keyState = 'saved_unvalidated';
      statusLabel = 'Key saved, not yet validated';
    }

    return {
      key,
      providerKey: key,
      provider: info.label,
      label: info.label,
      envVar: info.envVar,
      keyHint: info.keyHint,
      keyState,
      statusLabel,
      hasKey: hasUsableSecret,
      validated: keyState === 'validated',
      inVaultFile,
      locked,
      source,
      checkedAt,
      httpStatus,
      validationReason,
      modelTested,
    };
  }

  function getProviderStatuses() {
    return PROVIDER_CATALOG.map((p) => getProviderStatus(p.key));
  }

  function recordValidationResult(providerKey, { ok, httpStatus = null, reason = '', modelTested = '' }) {
    const key = normalizeProviderKey(providerKey);
    if (ok) {
      setValidationRecord(key, {
        state: 'validated',
        httpStatus: httpStatus || 200,
        reason: '',
        modelTested,
      });
    } else {
      setValidationRecord(key, {
        state: 'validation_failed',
        httpStatus: httpStatus || null,
        reason: reason || 'Provider validation failed.',
        modelTested,
      });
    }
    return getProviderStatus(key);
  }

  function readSummary() {
    const providerStatuses = getProviderStatuses();
    const raw = readRawVaultFile();
    if (!raw) {
      return {
        exists: false,
        unlocked_providers: Array.from(sessionSecrets.keys()),
        provider_statuses: providerStatuses,
        providerStatuses,
      };
    }
    return {
      exists: true,
      cipher: raw.cipher || 'AES-256-GCM',
      kdf: raw.kdf || `PBKDF2-HMAC-SHA256-${raw.iterations || PBKDF2_ITERATIONS}`,
      has_passphrase: Boolean(raw.has_passphrase),
      providers_present: (raw.providers_present || []).map((k) => PROVIDER_LABELS[k] || k),
      provider_keys_present: Array.isArray(raw.providers_present) ? raw.providers_present : [],
      unlocked_providers: Array.from(sessionSecrets.keys()),
      updated_at: raw.updated_at || '',
      provider_statuses: providerStatuses,
      providerStatuses,
    };
  }

  function decryptPayload(vaultObj, pin, passphrase) {
    const salt = Buffer.from(String(vaultObj.salt_b64 || '').trim(), 'base64');
    const nonce = Buffer.from(String(vaultObj.nonce_b64 || '').trim(), 'base64');
    const rawCt = Buffer.from(String(vaultObj.ciphertext_b64 || '').trim(), 'base64');
    if (nonce.length !== 12 || rawCt.length < 17) {
      throw new Error('Encrypted vault file is malformed.');
    }
    const key = deriveVaultKey(pin, passphrase, salt, vaultObj.iterations || PBKDF2_ITERATIONS);
    const ciphertext = rawCt.subarray(0, rawCt.length - 16);
    const authTag = rawCt.subarray(rawCt.length - 16);
    const decipher = crypto.createDecipheriv('aes-256-gcm', key, nonce);
    decipher.setAAD(VAULT_AAD);
    decipher.setAuthTag(authTag);
    const plain = Buffer.concat([decipher.update(ciphertext), decipher.final()]);
    return JSON.parse(plain.toString('utf8'));
  }

  function writeEncryptedPayload(payloadMap, pin, passphrase, iterations = PBKDF2_ITERATIONS) {
    const providersPresent = Object.keys(payloadMap).sort();
    if (providersPresent.length === 0) {
      if (fs.existsSync(vaultPath())) {
        fs.unlinkSync(vaultPath());
      }
      return 0;
    }

    const salt = crypto.randomBytes(32);
    const nonce = crypto.randomBytes(12);
    const key = deriveVaultKey(pin, passphrase, salt, iterations);
    const cipher = crypto.createCipheriv('aes-256-gcm', key, nonce);
    cipher.setAAD(VAULT_AAD);
    const plaintext = Buffer.from(JSON.stringify(payloadMap), 'utf8');
    const encrypted = Buffer.concat([cipher.update(plaintext), cipher.final()]);
    const authTag = cipher.getAuthTag();
    const combined = Buffer.concat([encrypted, authTag]);

    const nowUtc = new Date().toISOString().replace('T', ' ').slice(0, 16) + ' UTC';
    const vaultObj = {
      version: 1,
      kdf: `PBKDF2-HMAC-SHA256-${iterations}`,
      cipher: 'AES-256-GCM',
      iterations,
      has_passphrase: Boolean(String(passphrase || '').trim()),
      salt_b64: salt.toString('base64'),
      nonce_b64: nonce.toString('base64'),
      ciphertext_b64: combined.toString('base64'),
      providers_present: providersPresent,
      updated_at: nowUtc,
    };

    const tmp = `${vaultPath()}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(vaultObj, null, 2), 'utf8');
    fs.renameSync(tmp, vaultPath());
    return providersPresent.length;
  }

  function encryptSecret({ provider, apiKey, pin, passphrase = '', iterations = PBKDF2_ITERATIONS }) {
    const pinCheck = validatePinFormat(pin);
    if (!pinCheck.ok) return { ok: false, status: 400, error: pinCheck.error };

    const cleanKey = String(apiKey || '').trim();
    if (!cleanKey) {
      return { ok: false, status: 400, error: 'Enter a provider API key before saving to the vault.' };
    }
    const providerKey = normalizeProviderKey(provider);

    const payloadMap = {};
    if (fs.existsSync(vaultPath())) {
      const existingRaw = readRawVaultFile();
      if (!existingRaw) {
        return {
          ok: false,
          status: 400,
          error: 'Existing .castforge-vault.enc.json is malformed; back it up or remove it before overwriting.',
        };
      }
      try {
        const existing = decryptPayload(existingRaw, pinCheck.pin, passphrase);
        Object.assign(payloadMap, existing);
      } catch {
        return {
          ok: false,
          status: 403,
          error: 'Existing vault requires the matching 4-digit PIN (and passphrase if set) before adding or updating keys.',
        };
      }
    }

    for (const [k, v] of sessionSecrets.entries()) {
      if (v && !isPlaceholderSecret(v)) payloadMap[k] = v;
    }

    payloadMap[providerKey] = cleanKey;
    sessionSecrets.set(providerKey, cleanKey);
    // Newly saved key is NOT yet live-validated
    setValidationRecord(providerKey, null);

    const count = writeEncryptedPayload(payloadMap, pinCheck.pin, passphrase, iterations);
    return {
      ok: true,
      status: 200,
      providerKey,
      providerLabel: PROVIDER_LABELS[providerKey] || providerKey,
      count,
      summary: readSummary(),
      providerStatus: getProviderStatus(providerKey),
      message: `Saved ${PROVIDER_LABELS[providerKey] || providerKey} API key into .castforge-vault.enc.json (AES-256-GCM). Status: saved, not yet validated — click "Test Key" to verify with the provider.`,
    };
  }

  function verifyAndUnlock({ pin, passphrase = '' }) {
    const pinCheck = validatePinFormat(pin);
    if (!pinCheck.ok) return { ok: false, status: 400, error: pinCheck.error };

    if (failedPinAttempts >= 8) {
      return { ok: false, status: 429, error: 'Too many failed PIN attempts. Lock/reset before trying again.' };
    }

    if (!fs.existsSync(vaultPath())) {
      return { ok: false, status: 404, error: 'No .castforge-vault.enc.json found in this workspace yet. Save an API key with a 4-digit PIN first.' };
    }

    try {
      const raw = readRawVaultFile();
      if (!raw) throw new Error('Vault file is unreadable.');
      const map = decryptPayload(raw, pinCheck.pin, passphrase);
      failedPinAttempts = 0;
      const unlockedLabels = [];
      for (const [k, v] of Object.entries(map)) {
        if (typeof v === 'string' && v.trim()) {
          sessionSecrets.set(k, v.trim());
          unlockedLabels.push(PROVIDER_LABELS[k] || k);
        }
      }
      return {
        ok: true,
        status: 200,
        unlockedCount: unlockedLabels.length,
        unlockedProviders: unlockedLabels,
        summary: readSummary(),
        message: `Vault PIN verified — unlocked ${unlockedLabels.length} saved key(s) in session memory (${unlockedLabels.join(', ')}). Note: verifying your PIN unlocks saved keys and does not save or live-validate a provider API key.`,
      };
    } catch {
      failedPinAttempts += 1;
      return {
        ok: false,
        status: 403,
        error: `Incorrect 4-digit PIN or passphrase (attempt ${failedPinAttempts}/8).`,
      };
    }
  }

  function deleteSecret({ provider, pin = '', passphrase = '', iterations = PBKDF2_ITERATIONS }) {
    const providerKey = normalizeProviderKey(provider);
    const providerLabel = PROVIDER_LABELS[providerKey] || providerKey;
    const rawVault = readRawVaultFile();
    const inVaultFile = Boolean(rawVault && Array.isArray(rawVault.providers_present) && rawVault.providers_present.includes(providerKey));

    if (inVaultFile) {
      const pinCheck = validatePinFormat(pin);
      if (!pinCheck.ok) {
        return {
          ok: false,
          status: 400,
          requiresPin: true,
          error: `Enter your 4-digit vault PIN to delete the saved ${providerLabel} key from .castforge-vault.enc.json.`,
        };
      }
      let existingMap;
      try {
        existingMap = decryptPayload(rawVault, pinCheck.pin, passphrase);
      } catch {
        return {
          ok: false,
          status: 403,
          error: 'Incorrect 4-digit PIN (or passphrase) — could not modify .castforge-vault.enc.json.',
        };
      }
      delete existingMap[providerKey];
      writeEncryptedPayload(existingMap, pinCheck.pin, passphrase, rawVault.iterations || iterations);
    }

    sessionSecrets.delete(providerKey);
    setValidationRecord(providerKey, null);
    const stillInEnv = Boolean(resolveEnvSecret(providerKey));

    return {
      ok: true,
      status: 200,
      providerKey,
      providerLabel,
      summary: readSummary(),
      providerStatus: getProviderStatus(providerKey),
      message: stillInEnv
        ? `Removed ${providerLabel} key from the Castforge vault. Note: ${ENV_MAP[providerKey]} is still set in your host environment.`
        : `Deleted ${providerLabel} API key from the Castforge vault and session memory.`,
    };
  }

  function lockSecrets() {
    sessionSecrets.clear();
    failedPinAttempts = 0;
  }

  return {
    vaultPath,
    readSummary,
    encryptSecret,
    verifyAndUnlock,
    deleteSecret,
    lockSecrets,
    resolveProviderSecret,
    getProviderStatus,
    getProviderStatuses,
    recordValidationResult,
  };
}
