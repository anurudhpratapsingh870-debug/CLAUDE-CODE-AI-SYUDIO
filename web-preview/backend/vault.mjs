import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

const VAULT_FILENAME = '.castforge-vault.enc.json';
const VAULT_AAD = Buffer.from('castforge-git-vault-v1', 'utf8');
export const DEFAULT_PBKDF2_ITERATIONS = 600000;

export const PROVIDER_KEY_TO_ENV = {
  anthropic_api_key: 'ANTHROPIC_API_KEY',
  openai_api_key: 'OPENAI_API_KEY',
  gemini_api_key: 'GEMINI_API_KEY',
  nvidia_api_key: 'NVIDIA_API_KEY',
  deepseek_api_key: 'DEEPSEEK_API_KEY',
  qwen_api_key: 'QWEN_API_KEY',
  ollama_url: 'OLLAMA_URL',
};

export function validatePin(pin) {
  return typeof pin === 'string' && /^[0-9]{4}$/.test(pin.trim());
}

/**
 * Canonical Rust-compatible key derivation matching `src/engine/credentials.rs`:
 * `format!("cf-vault-v1:{}:{}", pin.trim(), optional_passphrase.trim())`
 */
export function deriveCanonicalVaultKey(pin, passphrase, salt, iterations = DEFAULT_PBKDF2_ITERATIONS) {
  const combined = `cf-vault-v1:${String(pin || '').trim()}:${String(passphrase || '').trim()}`;
  return crypto.pbkdf2Sync(Buffer.from(combined, 'utf8'), salt, Math.max(100000, iterations), 32, 'sha256');
}

/**
 * Legacy Node preview KDF fallback so vaults created before this fix can still unlock and migrate.
 */
function deriveLegacyVaultKey(pin, passphrase, salt, iterations = DEFAULT_PBKDF2_ITERATIONS) {
  const p = String(pin || '').trim();
  const pp = String(passphrase || '').trim();
  const secret = pp ? `${p}:${pp}` : p;
  return crypto.pbkdf2Sync(Buffer.from(secret, 'utf8'), salt, Math.max(100000, iterations), 32, 'sha256');
}

function decryptWithKey(vault, key) {
  const nonce = Buffer.from(vault.nonce_b64, 'base64');
  const combinedBuf = Buffer.from(vault.ciphertext_b64, 'base64');
  if (combinedBuf.length < 17) throw new Error('Corrupt vault ciphertext');
  const ct = combinedBuf.subarray(0, combinedBuf.length - 16);
  const tag = combinedBuf.subarray(combinedBuf.length - 16);
  const decipher = crypto.createDecipheriv('aes-256-gcm', key, nonce);
  decipher.setAAD(VAULT_AAD);
  decipher.setAuthTag(tag);
  const dec = Buffer.concat([decipher.update(ct), decipher.final()]);
  return JSON.parse(dec.toString('utf8'));
}

export function createVaultManager(workspaceRoot) {
  const vaultPath = () => path.join(workspaceRoot, VAULT_FILENAME);
  const unlockedSecrets = new Map();
  let failedPinAttempts = 0;

  function listConfiguredEnvProviders() {
    return Object.entries(PROVIDER_KEY_TO_ENV)
      .filter(([, envName]) => {
        const val = process.env[envName] ? process.env[envName].trim() : '';
        return Boolean(val) && !/^(?:MY_[A-Z0-9_]*API_KEY|YOUR_[A-Z0-9_]*KEY|REPLACE_ME|CHANGEME)$/i.test(val);
      })
      .map(([k]) => k);
  }

  function readSummary() {
    const vp = vaultPath();
    const envProviders = listConfiguredEnvProviders();
    if (!fs.existsSync(vp)) {
      return {
        exists: false,
        unlocked_providers: Array.from(unlockedSecrets.keys()),
        env_providers: envProviders,
      };
    }
    try {
      const v = JSON.parse(fs.readFileSync(vp, 'utf8'));
      return {
        exists: true,
        cipher: v.cipher || 'AES-256-GCM',
        kdf: v.kdf || `PBKDF2-HMAC-SHA256-${v.iterations || DEFAULT_PBKDF2_ITERATIONS}`,
        kdf_format: 'cf-vault-v1',
        has_passphrase: Boolean(v.has_passphrase),
        providers_present: Array.isArray(v.providers_present) ? v.providers_present : [],
        updated_at: v.updated_at || '',
        unlocked_providers: Array.from(unlockedSecrets.keys()),
        env_providers: envProviders,
      };
    } catch {
      return { exists: false, unlocked_providers: [], env_providers: envProviders };
    }
  }

  function decryptVaultPayload(vault, pin, passphrase) {
    const salt = Buffer.from(vault.salt_b64, 'base64');
    const iters = vault.iterations || DEFAULT_PBKDF2_ITERATIONS;
    try {
      const key = deriveCanonicalVaultKey(pin, passphrase, salt, iters);
      return { map: decryptWithKey(vault, key), migratedFromLegacy: false };
    } catch {
      // Try legacy Node format for backward compatibility
      const legacyKey = deriveLegacyVaultKey(pin, passphrase, salt, iters);
      return { map: decryptWithKey(vault, legacyKey), migratedFromLegacy: true };
    }
  }

  function encryptSecret({ provider, apiKey, pin, passphrase = '', iterations = DEFAULT_PBKDF2_ITERATIONS, overwrite = false }) {
    const trimmedPin = String(pin || '').trim();
    const trimmedPass = String(passphrase || '').trim();
    const trimmedKey = String(apiKey || '').trim();
    const prov = String(provider || 'nvidia_api_key').trim() || 'nvidia_api_key';

    if (!validatePin(trimmedPin)) {
      return { status: 400, ok: false, error: 'PIN must be exactly 4 numeric digits.' };
    }
    if (!trimmedKey) {
      return { status: 400, ok: false, error: 'Enter an API key before encrypting.' };
    }

    const payloadObj = { [prov]: trimmedKey };
    const vp = vaultPath();
    if (fs.existsSync(vp)) {
      try {
        const existing = JSON.parse(fs.readFileSync(vp, 'utf8'));
        const { map } = decryptVaultPayload(existing, trimmedPin, trimmedPass);
        Object.assign(payloadObj, map, { [prov]: trimmedKey });
      } catch {
        if (!overwrite) {
          return {
            status: 403,
            ok: false,
            error: 'Existing encrypted vault could not be unlocked with that PIN/passphrase. Enter your current PIN to add a key safely without erasing existing keys.',
          };
        }
      }
    }

    const salt = crypto.randomBytes(32);
    const nonce = crypto.randomBytes(12);
    const key = deriveCanonicalVaultKey(trimmedPin, trimmedPass, salt, iterations);
    const cipher = crypto.createCipheriv('aes-256-gcm', key, nonce);
    cipher.setAAD(VAULT_AAD);
    const plaintext = Buffer.from(JSON.stringify(payloadObj), 'utf8');
    const enc = Buffer.concat([cipher.update(plaintext), cipher.final()]);
    const tag = cipher.getAuthTag();

    const providersPresent = Object.keys(payloadObj).sort();
    const vaultOut = {
      version: 1,
      kdf: `PBKDF2-HMAC-SHA256-${iterations}`,
      cipher: 'AES-256-GCM',
      iterations,
      has_passphrase: trimmedPass.length > 0,
      salt_b64: salt.toString('base64'),
      nonce_b64: nonce.toString('base64'),
      ciphertext_b64: Buffer.concat([enc, tag]).toString('base64'),
      providers_present: providersPresent,
      updated_at: new Date().toISOString().slice(0, 16).replace('T', ' ') + ' UTC',
    };

    const tmp = `${vp}.${process.pid}.${crypto.randomBytes(6).toString('hex')}.tmp`;
    try {
      fs.writeFileSync(tmp, JSON.stringify(vaultOut, null, 2), { mode: 0o600 });
      fs.renameSync(tmp, vp);
    } catch (err) {
      try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch { /* ignore */ }
      throw err;
    }

    // Keep unlocked in server memory for immediate live LLM usage
    for (const [k, v] of Object.entries(payloadObj)) {
      unlockedSecrets.set(k, v);
    }
    failedPinAttempts = 0;

    return {
      status: 200,
      ok: true,
      providers_present: providersPresent,
      message: `Encrypted ${providersPresent.length} key(s) into .castforge-vault.enc.json (Rust-compatible AES-256-GCM) and unlocked in session memory.`,
    };
  }

  function verifyAndUnlock({ pin, passphrase = '' }) {
    const trimmedPin = String(pin || '').trim();
    const trimmedPass = String(passphrase || '').trim();
    if (!validatePin(trimmedPin)) {
      return { status: 400, ok: false, error: 'PIN must be exactly 4 numeric digits.' };
    }
    if (failedPinAttempts >= 8) {
      return { status: 429, ok: false, error: 'Too many failed PIN attempts. Wait or restart server.' };
    }
    const vp = vaultPath();
    if (!fs.existsSync(vp)) {
      return { status: 404, ok: false, error: 'No .castforge-vault.enc.json file found yet.' };
    }
    try {
      const vault = JSON.parse(fs.readFileSync(vp, 'utf8'));
      const { map, migratedFromLegacy } = decryptVaultPayload(vault, trimmedPin, trimmedPass);
      for (const [k, v] of Object.entries(map)) {
        if (typeof v === 'string' && v.trim()) {
          unlockedSecrets.set(k, v.trim());
        }
      }
      failedPinAttempts = 0;
      const keys = Object.keys(map);
      return {
        status: 200,
        ok: true,
        unlocked_providers: keys,
        migrated_from_legacy: migratedFromLegacy,
        message: `Unlocked ${keys.length} encrypted provider key(s) (${keys.join(', ')}) with AES-256-GCM${migratedFromLegacy ? ' (legacy KDF detected; re-save to migrate to Rust cf-vault-v1)' : ''}.`,
      };
    } catch {
      failedPinAttempts += 1;
      return {
        status: 403,
        ok: false,
        error: `Incorrect 4-digit PIN or passphrase (attempt ${failedPinAttempts}/8).`,
      };
    }
  }

  function resolveProviderSecret(providerKey) {
    if (unlockedSecrets.has(providerKey)) {
      return unlockedSecrets.get(providerKey);
    }
    const envName = PROVIDER_KEY_TO_ENV[providerKey];
    if (envName && process.env[envName] && process.env[envName].trim()) {
      const val = process.env[envName].trim();
      if (/^(?:MY_[A-Z0-9_]*API_KEY|YOUR_[A-Z0-9_]*KEY|REPLACE_ME|CHANGEME)$/i.test(val)) {
        return null;
      }
      return val;
    }
    return null;
  }

  function lockSecrets() {
    unlockedSecrets.clear();
  }

  function hasAnyCloudSecret() {
    return Object.keys(PROVIDER_KEY_TO_ENV).some((k) => k !== 'ollama_url' && Boolean(resolveProviderSecret(k)));
  }

  return {
    readSummary,
    encryptSecret,
    verifyAndUnlock,
    resolveProviderSecret,
    lockSecrets,
    hasAnyCloudSecret,
  };
}
