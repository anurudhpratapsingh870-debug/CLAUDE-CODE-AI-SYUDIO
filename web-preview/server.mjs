import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WORKSPACE = path.resolve(__dirname, '..');
const VAULT_PATH = path.join(WORKSPACE, '.castforge-vault.enc.json');
const VAULT_AAD = Buffer.from('castforge-git-vault-v1', 'utf8');
const ITERATIONS = 600000;
let failedPinAttempts = 0;

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
};

function validatePin(pin) {
  return typeof pin === 'string' && /^[0-9]{4}$/.test(pin);
}

function deriveKey(pin, passphrase, salt, iterations = ITERATIONS) {
  const secret = passphrase ? `${pin}:${passphrase}` : pin;
  return crypto.pbkdf2Sync(Buffer.from(secret, 'utf8'), salt, iterations, 32, 'sha256');
}

function readVaultSummary() {
  if (!fs.existsSync(VAULT_PATH)) return { exists: false };
  try {
    const v = JSON.parse(fs.readFileSync(VAULT_PATH, 'utf8'));
    return {
      exists: true,
      cipher: v.cipher || 'AES-256-GCM',
      kdf: v.kdf || `PBKDF2-HMAC-SHA256-${ITERATIONS}`,
      has_passphrase: Boolean(v.has_passphrase),
      providers_present: Array.isArray(v.providers_present) ? v.providers_present : [],
      updated_at: v.updated_at || '',
    };
  } catch {
    return { exists: false };
  }
}

function sendJson(res, code, data) {
  res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8' });
  res.end(JSON.stringify(data));
}

const server = http.createServer((req, res) => {
  const urlPath = (req.url || '/').split('?')[0];

  if (req.method === 'HEAD') {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
    return res.end();
  }

  if (req.method === 'GET' && urlPath === '/api/desktop-state') {
    return sendJson(res, 200, { ok: false, native_desktop: false });
  }

  if (req.method === 'GET' && urlPath === '/api/vault-status') {
    return sendJson(res, 200, readVaultSummary());
  }

  if (req.method === 'POST' && (urlPath === '/api/vault-encrypt' || urlPath === '/api/vault-verify-pin')) {
    let raw = '';
    req.on('data', (chunk) => {
      raw += chunk;
      if (raw.length > 32768) req.destroy();
    });
    req.on('end', () => {
      try {
        const body = JSON.parse(raw || '{}');
        const pin = String(body.pin || '').trim();
        const passphrase = String(body.passphrase || '').trim();
        if (!validatePin(pin)) {
          return sendJson(res, 400, { ok: false, error: 'PIN must be exactly 4 numeric digits.' });
        }

        if (urlPath === '/api/vault-verify-pin') {
          if (failedPinAttempts >= 8) {
            return sendJson(res, 429, { ok: false, error: 'Too many failed PIN attempts. Wait or restart preview.' });
          }
          if (!fs.existsSync(VAULT_PATH)) {
            return sendJson(res, 404, { ok: false, error: 'No .castforge-vault.enc.json file found yet.' });
          }
          const vault = JSON.parse(fs.readFileSync(VAULT_PATH, 'utf8'));
          const salt = Buffer.from(vault.salt_b64, 'base64');
          const nonce = Buffer.from(vault.nonce_b64, 'base64');
          const combinedBuf = Buffer.from(vault.ciphertext_b64, 'base64');
          const ct = combinedBuf.subarray(0, combinedBuf.length - 16);
          const tag = combinedBuf.subarray(combinedBuf.length - 16);
          const key = deriveKey(pin, passphrase, salt, vault.iterations || ITERATIONS);
          try {
            const decipher = crypto.createDecipheriv('aes-256-gcm', key, nonce);
            decipher.setAAD(VAULT_AAD);
            decipher.setAuthTag(tag);
            const dec = Buffer.concat([decipher.update(ct), decipher.final()]);
            const map = JSON.parse(dec.toString('utf8'));
            failedPinAttempts = 0;
            return sendJson(res, 200, {
              ok: true,
              message: `Unlocked ${Object.keys(map).length} encrypted provider key(s) (${Object.keys(map).join(', ')}) with AES-256-GCM.`,
            });
          } catch {
            failedPinAttempts += 1;
            return sendJson(res, 403, {
              ok: false,
              error: `Incorrect 4-digit PIN or passphrase (attempt ${failedPinAttempts}/8).`,
            });
          }
        }

        const provider = String(body.provider || 'nvidia_api_key').trim() || 'nvidia_api_key';
        const apiKey = String(body.api_key || body.nvidia_key || '').trim();
        if (!apiKey) {
          return sendJson(res, 400, { ok: false, error: 'Enter an API key before encrypting.' });
        }
        const payloadObj = { [provider]: apiKey };
        if (fs.existsSync(VAULT_PATH)) {
          try {
            const existing = JSON.parse(fs.readFileSync(VAULT_PATH, 'utf8'));
            const salt = Buffer.from(existing.salt_b64, 'base64');
            const nonce = Buffer.from(existing.nonce_b64, 'base64');
            const combinedBuf = Buffer.from(existing.ciphertext_b64, 'base64');
            const ct = combinedBuf.subarray(0, combinedBuf.length - 16);
            const tag = combinedBuf.subarray(combinedBuf.length - 16);
            const key = deriveKey(pin, passphrase, salt, existing.iterations || ITERATIONS);
            const decipher = crypto.createDecipheriv('aes-256-gcm', key, nonce);
            decipher.setAAD(VAULT_AAD);
            decipher.setAuthTag(tag);
            const dec = Buffer.concat([decipher.update(ct), decipher.final()]);
            const prevMap = JSON.parse(dec.toString('utf8'));
            Object.assign(payloadObj, prevMap, { [provider]: apiKey });
          } catch {
            // New vault key replaces unreadable payload
          }
        }

        const salt = crypto.randomBytes(32);
        const nonce = crypto.randomBytes(12);
        const key = deriveKey(pin, passphrase, salt, ITERATIONS);
        const cipher = crypto.createCipheriv('aes-256-gcm', key, nonce);
        cipher.setAAD(VAULT_AAD);
        const plaintext = Buffer.from(JSON.stringify(payloadObj), 'utf8');
        const enc = Buffer.concat([cipher.update(plaintext), cipher.final()]);
        const tag = cipher.getAuthTag();
        const providersPresent = Object.keys(payloadObj).sort();
        const vaultOut = {
          version: 1,
          kdf: `PBKDF2-HMAC-SHA256-${ITERATIONS}`,
          cipher: 'AES-256-GCM',
          iterations: ITERATIONS,
          has_passphrase: passphrase.length > 0,
          salt_b64: salt.toString('base64'),
          nonce_b64: nonce.toString('base64'),
          ciphertext_b64: Buffer.concat([enc, tag]).toString('base64'),
          providers_present: providersPresent,
          updated_at: new Date().toISOString().slice(0, 16).replace('T', ' ') + ' UTC',
        };
        const tmp = `${VAULT_PATH}.tmp`;
        fs.writeFileSync(tmp, JSON.stringify(vaultOut, null, 2));
        fs.renameSync(tmp, VAULT_PATH);
        return sendJson(res, 200, {
          ok: true,
          message: `Encrypted ${providersPresent.length} key(s) into .castforge-vault.enc.json (AES-256-GCM).`,
        });
      } catch {
        return sendJson(res, 500, { ok: false, error: 'Server vault error.' });
      }
    });
    return;
  }

  // Serve static assets from /web-preview
  const rel = urlPath === '/' ? 'index.html' : urlPath.replace(/^\/+/, '');
  const safePath = path.normalize(path.join(__dirname, rel));
  if (!safePath.startsWith(__dirname)) {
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
});

const PORT = Number(process.env.CASTFORGE_PREVIEW_PORT || 3000);
server.listen(PORT, '0.0.0.0', () => {
  console.log(`Castforge v3 Interactive Preview running on http://0.0.0.0:${PORT}`);
});
