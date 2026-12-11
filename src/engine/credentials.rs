use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use chrono::Utc;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use zeroize::Zeroizing;

const SERVICE_NAME: &str = "dev.castforge.ide.vault";
pub const GIT_SYNC_VAULT_FILENAME: &str = ".castforge-vault.enc.json";
const VAULT_AAD: &[u8] = b"castforge-git-vault-v1";
const PBKDF2_ITERATIONS: u32 = 600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderId {
    Gemini,
    Anthropic,
    OpenAi,
    DeepSeek,
    Qwen,
    Nvidia,
    OllamaUrl,
}

impl ProviderId {
    pub fn all() -> &'static [ProviderId] {
        &[
            ProviderId::Nvidia,
            ProviderId::Gemini,
            ProviderId::Anthropic,
            ProviderId::OpenAi,
            ProviderId::DeepSeek,
            ProviderId::Qwen,
            ProviderId::OllamaUrl,
        ]
    }

    pub fn key_name(self) -> &'static str {
        match self {
            ProviderId::Gemini => "gemini_api_key",
            ProviderId::Anthropic => "anthropic_api_key",
            ProviderId::OpenAi => "openai_api_key",
            ProviderId::DeepSeek => "deepseek_api_key",
            ProviderId::Qwen => "qwen_api_key",
            ProviderId::Nvidia => "nvidia_api_key",
            ProviderId::OllamaUrl => "ollama_endpoint_url",
        }
    }

    pub fn from_key_name(name: &str) -> Option<ProviderId> {
        match name {
            "gemini_api_key" => Some(ProviderId::Gemini),
            "anthropic_api_key" => Some(ProviderId::Anthropic),
            "openai_api_key" => Some(ProviderId::OpenAi),
            "deepseek_api_key" => Some(ProviderId::DeepSeek),
            "qwen_api_key" => Some(ProviderId::Qwen),
            "nvidia_api_key" => Some(ProviderId::Nvidia),
            "ollama_endpoint_url" => Some(ProviderId::OllamaUrl),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ProviderId::Gemini => "Google Gemini",
            ProviderId::Anthropic => "Anthropic Claude",
            ProviderId::OpenAi => "OpenAI GPT",
            ProviderId::DeepSeek => "DeepSeek",
            ProviderId::Qwen => "Alibaba Qwen",
            ProviderId::Nvidia => "NVIDIA NIM",
            ProviderId::OllamaUrl => "Local Ollama / vLLM URL",
        }
    }

    pub fn env_var_name(self) -> &'static str {
        match self {
            ProviderId::Gemini => "GEMINI_API_KEY",
            ProviderId::Anthropic => "ANTHROPIC_API_KEY",
            ProviderId::OpenAi => "OPENAI_API_KEY",
            ProviderId::DeepSeek => "DEEPSEEK_API_KEY",
            ProviderId::Qwen => "QWEN_API_KEY",
            ProviderId::Nvidia => "NVIDIA_API_KEY",
            ProviderId::OllamaUrl => "OLLAMA_BASE_URL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyValidationState {
    NoKey,
    SavedUnvalidated,
    Validated,
    ValidationFailed,
}

impl KeyValidationState {
    pub fn as_str(self) -> &'static str {
        match self {
            KeyValidationState::NoKey => "no_key",
            KeyValidationState::SavedUnvalidated => "saved_unvalidated",
            KeyValidationState::Validated => "validated",
            KeyValidationState::ValidationFailed => "validation_failed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            KeyValidationState::NoKey => "No key saved",
            KeyValidationState::SavedUnvalidated => "Key saved (not yet validated)",
            KeyValidationState::Validated => "Key validated",
            KeyValidationState::ValidationFailed => "Validation failed",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderValidationRecord {
    pub validated: bool,
    pub http_status: Option<u16>,
    pub last_error: Option<String>,
    pub model_tested: Option<String>,
    pub last_tested_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultStatus {
    pub provider: ProviderId,
    pub label: String,
    pub configured: bool,
    pub key_state: String,
    pub validated: bool,
    pub last_error: Option<String>,
    pub last_tested_at: Option<String>,
    pub storage_backend: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedGitVault {
    pub version: u32,
    pub kdf: String,
    pub cipher: String,
    pub iterations: u32,
    #[serde(default)]
    pub has_passphrase: bool,
    pub salt_b64: String,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
    pub providers_present: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct EncryptedVaultSummary {
    pub exists: bool,
    pub has_passphrase: bool,
    pub provider_labels: Vec<String>,
    pub updated_at: String,
}

static SESSION_SECRETS: OnceLock<RwLock<HashMap<ProviderId, Zeroizing<String>>>> = OnceLock::new();
static PROVIDER_VALIDATIONS: OnceLock<RwLock<HashMap<ProviderId, ProviderValidationRecord>>> =
    OnceLock::new();

fn session_cache() -> &'static RwLock<HashMap<ProviderId, Zeroizing<String>>> {
    SESSION_SECRETS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn validation_cache() -> &'static RwLock<HashMap<ProviderId, ProviderValidationRecord>> {
    PROVIDER_VALIDATIONS.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Scrubs API keys, bearer tokens, authorization headers, and query-string secrets
/// from user-facing messages, traces, and diagnostic logs.
pub fn redact_secrets(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    fn is_token_char(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=')
    }

    let token_prefixes: &[(&str, &str)] = &[
        ("nvapi-", "[REDACTED_NVIDIA_KEY]"),
        ("sk-proj-", "[REDACTED_API_KEY]"),
        ("sk-ant-", "[REDACTED_API_KEY]"),
        ("sk-live-", "[REDACTED_API_KEY]"),
        ("sk-test-", "[REDACTED_API_KEY]"),
        ("sk-", "[REDACTED_API_KEY]"),
        ("AIza", "[REDACTED_GOOGLE_KEY]"),
        ("ghp_", "[REDACTED_GH_TOKEN]"),
        ("gho_", "[REDACTED_GH_TOKEN]"),
        ("ghu_", "[REDACTED_GH_TOKEN]"),
        ("ghs_", "[REDACTED_GH_TOKEN]"),
        ("ghr_", "[REDACTED_GH_TOKEN]"),
        ("github_pat_", "[REDACTED_GH_TOKEN]"),
        ("AKIA", "[REDACTED_AWS_KEY]"),
    ];

    let lower = input.to_ascii_lowercase();
    let lower_bytes = lower.as_bytes();

    while i < len {
        // 1. Bearer / Authorization / x-api-key / x-goog-api-key headers
        let header_prefixes = [
            "authorization:",
            "x-api-key:",
            "x-goog-api-key:",
            "bearer ",
        ];
        let mut matched_header = None;
        for hp in header_prefixes {
            if lower_bytes[i..].starts_with(hp.as_bytes()) {
                matched_header = Some(hp);
                break;
            }
        }
        if let Some(hp) = matched_header {
            let orig_prefix = &input[i..i + hp.len()];
            out.push_str(orig_prefix);
            i += hp.len();
            while i < len && (bytes[i] == b' ' || bytes[i] == b'\t') {
                out.push(bytes[i] as char);
                i += 1;
            }
            if hp == "authorization:" && lower_bytes[i..].starts_with(b"bearer ") {
                out.push_str(&input[i..i + 7]);
                i += 7;
            }
            out.push_str("[REDACTED]");
            while i < len
                && !matches!(
                    bytes[i],
                    b'\n' | b'\r' | b'"' | b'\'' | b',' | b'}' | b']' | b' ' | b'\t'
                )
            {
                i += 1;
            }
            continue;
        }

        // 2. Query parameters (?key=, &key=, ?api_key=, &api_key=, &token=)
        let query_prefixes = ["?key=", "&key=", "?api_key=", "&api_key=", "?token=", "&token="];
        let mut matched_qp = None;
        for qp in query_prefixes {
            if lower_bytes[i..].starts_with(qp.as_bytes()) {
                matched_qp = Some(qp);
                break;
            }
        }
        if let Some(qp) = matched_qp {
            out.push_str(&input[i..i + qp.len()]);
            i += qp.len();
            out.push_str("[REDACTED]");
            while i < len
                && !matches!(
                    bytes[i],
                    b'&' | b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b')' | b']'
                )
            {
                i += 1;
            }
            continue;
        }

        // 3. Known provider key prefixes (nvapi-, sk-, AIza, ghp_, AKIA, etc.)
        let mut matched_tok: Option<(&str, &str)> = None;
        for &(pref, repl) in token_prefixes {
            if bytes[i..].starts_with(pref.as_bytes()) {
                // Ensure the token has sufficient length after prefix to avoid false positives on normal words
                let mut end = i + pref.len();
                while end < len && is_token_char(bytes[end]) {
                    end += 1;
                }
                if end - (i + pref.len()) >= 6 {
                    matched_tok = Some((pref, repl));
                    out.push_str(repl);
                    i = end;
                    break;
                }
            }
        }
        if matched_tok.is_some() {
            continue;
        }

        // Advance one UTF-8 char
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

pub fn record_provider_validation(
    provider: ProviderId,
    validated: bool,
    http_status: Option<u16>,
    reason: Option<String>,
    model_tested: Option<String>,
) {
    let rec = ProviderValidationRecord {
        validated,
        http_status,
        last_error: if validated {
            None
        } else {
            reason.map(|r| redact_secrets(&r))
        },
        model_tested,
        last_tested_at: Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
    };
    if let Ok(mut guard) = validation_cache().write() {
        guard.insert(provider, rec);
    }
}

pub fn get_provider_validation(provider: ProviderId) -> Option<ProviderValidationRecord> {
    validation_cache()
        .read()
        .ok()
        .and_then(|g| g.get(&provider).cloned())
}

pub fn clear_provider_validation(provider: ProviderId) {
    if let Ok(mut guard) = validation_cache().write() {
        guard.remove(&provider);
    }
}

pub fn provider_key_state(provider: ProviderId) -> (KeyValidationState, Option<ProviderValidationRecord>) {
    if provider == ProviderId::OllamaUrl {
        return (KeyValidationState::Validated, None);
    }
    let has_key = resolve_secret_for_http(provider).is_some();
    if !has_key {
        return (KeyValidationState::NoKey, None);
    }
    if let Some(rec) = get_provider_validation(provider) {
        if rec.validated {
            return (KeyValidationState::Validated, Some(rec));
        }
        return (KeyValidationState::ValidationFailed, Some(rec));
    }
    (KeyValidationState::SavedUnvalidated, None)
}

/// Stores a provider API key inside Windows Credential Manager (DPAPI) via `keyring`
/// and caches it zeroized in process RAM for immediate HTTPS dispatch.
/// Secrets are never written to plaintext project files.
pub fn store_secret(provider: ProviderId, secret_value: &str) -> Result<()> {
    let trimmed = secret_value.trim();
    if trimmed.is_empty() {
        return clear_secret(provider);
    }
    if let Ok(mut guard) = session_cache().write() {
        guard.insert(provider, Zeroizing::new(trimmed.to_string()));
    }
    // Saving a new secret resets prior validation state until live-tested or accepted
    clear_provider_validation(provider);
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, provider.key_name()) {
        if let Err(err) = entry.set_password(trimmed) {
            if cfg!(target_os = "windows") {
                return Err(err).context("Failed writing secret to Windows Credential Manager");
            }
        }
    }
    Ok(())
}

/// Deletes a provider secret from both session memory and Windows Credential Manager.
pub fn clear_secret(provider: ProviderId) -> Result<()> {
    if let Ok(mut guard) = session_cache().write() {
        guard.remove(&provider);
    }
    clear_provider_validation(provider);
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, provider.key_name()) {
        let _ = entry.delete_credential();
    }
    Ok(())
}

/// Clears only the in-memory unlocked secrets (used to re-lock the session and test PIN prompt).
pub fn lock_session_memory_secrets() {
    if let Ok(mut guard) = session_cache().write() {
        guard.clear();
    }
}

fn is_placeholder_env_secret(val: &str) -> bool {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    low.starts_with("my_")
        || low.starts_with("your_")
        || low.starts_with("placeholder")
        || low.starts_with("changeme")
        || low.starts_with("replace_me")
        || low.starts_with("example_")
        || low.starts_with("sk-xxxx")
        || low.starts_with("nvapi-xxxx")
        || matches!(low.as_str(), "test" | "demo" | "none" | "null" | "undefined")
}

/// Resolves a secret strictly for internal Rust HTTPS dispatch.
/// Order: in-memory unlocked cache -> OS Credential Manager (DPAPI) -> host process env var.
pub fn resolve_secret_for_http(provider: ProviderId) -> Option<String> {
    if let Ok(guard) = session_cache().read() {
        if let Some(val) = guard.get(&provider) {
            if !val.trim().is_empty() {
                return Some(val.to_string());
            }
        }
    }
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, provider.key_name()) {
        if let Ok(val) = entry.get_password() {
            if !val.trim().is_empty() {
                if let Ok(mut guard) = session_cache().write() {
                    guard.insert(provider, Zeroizing::new(val.clone()));
                }
                return Some(val);
            }
        }
    }
    std::env::var(provider.env_var_name())
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !is_placeholder_env_secret(v))
}

/// Returns only non-secret key state flags for UI display — never raw secret strings.
pub fn inspect_vault_status() -> Vec<VaultStatus> {
    let backend = if cfg!(target_os = "windows") {
        "Windows Credential Manager (DPAPI)".to_string()
    } else if cfg!(target_os = "macos") {
        "macOS Keychain".to_string()
    } else {
        "OS Secret Service / Encrypted RAM".to_string()
    };

    ProviderId::all()
        .iter()
        .map(|&provider| {
            let (state, rec) = provider_key_state(provider);
            let configured = !matches!(state, KeyValidationState::NoKey);
            let validated = matches!(state, KeyValidationState::Validated);
            VaultStatus {
                provider,
                label: provider.display_name().to_string(),
                configured,
                key_state: state.as_str().to_string(),
                validated,
                last_error: rec.as_ref().and_then(|r| r.last_error.clone()),
                last_tested_at: rec.as_ref().map(|r| r.last_tested_at.clone()),
                storage_backend: backend.clone(),
            }
        })
        .collect()
}

pub fn git_sync_vault_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(GIT_SYNC_VAULT_FILENAME)
}

pub fn encrypted_vault_exists(workspace_root: &Path) -> bool {
    git_sync_vault_path(workspace_root).is_file()
}

pub fn inspect_encrypted_vault_summary(workspace_root: &Path) -> Option<EncryptedVaultSummary> {
    let raw = fs::read_to_string(git_sync_vault_path(workspace_root)).ok()?;
    let vault: EncryptedGitVault = serde_json::from_str(&raw).ok()?;
    let provider_labels = vault
        .providers_present
        .iter()
        .map(|k| {
            ProviderId::from_key_name(k)
                .map(|p| p.display_name().to_string())
                .unwrap_or_else(|| k.clone())
        })
        .collect();
    Some(EncryptedVaultSummary {
        exists: true,
        has_passphrase: vault.has_passphrase,
        provider_labels,
        updated_at: vault.updated_at,
    })
}

/// Returns true when a `.castforge-vault.enc.json` file exists in the pulled workspace
/// and at least one encrypted provider key is not yet unlocked on this machine.
pub fn workspace_needs_pin_unlock(workspace_root: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(git_sync_vault_path(workspace_root)) else {
        return false;
    };
    let Ok(vault) = serde_json::from_str::<EncryptedGitVault>(&raw) else {
        return false;
    };
    vault.providers_present.iter().any(|key_name| {
        ProviderId::from_key_name(key_name)
            .map(|p| resolve_secret_for_http(p).is_none())
            .unwrap_or(false)
    })
}

pub fn validate_pin_format(pin: &str) -> Result<()> {
    let trimmed = pin.trim();
    if trimmed.len() != 4 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        bail!("PIN must be exactly 4 numeric digits (0-9).");
    }
    Ok(())
}

fn derive_vault_key(
    pin: &str,
    optional_passphrase: &str,
    salt: &[u8],
    iterations: u32,
) -> Result<Zeroizing<[u8; 32]>> {
    validate_pin_format(pin)?;
    let iters = NonZeroU32::new(iterations.max(100_000))
        .context("Invalid PBKDF2 iteration count")?;
    let combined = Zeroizing::new(format!(
        "cf-vault-v1:{}:{}",
        pin.trim(),
        optional_passphrase.trim()
    ));
    let mut key_bytes = Zeroizing::new([0u8; 32]);
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iters,
        salt,
        combined.as_bytes(),
        key_bytes.as_mut(),
    );
    Ok(key_bytes)
}

/// Encrypts configured provider secrets (and any newly entered `extra_secrets`) into
/// `.castforge-vault.enc.json` using PBKDF2-HMAC-SHA256 + AES-256-GCM so it can be safely pushed to GitHub.
/// Plaintext keys are never written to disk.
pub fn save_secrets_to_encrypted_git_vault(
    workspace_root: &Path,
    pin: &str,
    optional_passphrase: &str,
    extra_secrets: &[(ProviderId, String)],
) -> Result<usize> {
    save_secrets_to_encrypted_git_vault_with_iterations(
        workspace_root,
        pin,
        optional_passphrase,
        extra_secrets,
        PBKDF2_ITERATIONS,
    )
}

fn save_secrets_to_encrypted_git_vault_with_iterations(
    workspace_root: &Path,
    pin: &str,
    optional_passphrase: &str,
    extra_secrets: &[(ProviderId, String)],
    iterations: u32,
) -> Result<usize> {
    validate_pin_format(pin)?;

    let mut payload_map: HashMap<String, String> = HashMap::new();
    for &provider in ProviderId::all() {
        if let Some(val) = resolve_secret_for_http(provider) {
            if !val.trim().is_empty() {
                payload_map.insert(provider.key_name().to_string(), val);
            }
        }
    }
    for (provider, secret) in extra_secrets {
        let trimmed = secret.trim();
        if !trimmed.is_empty() {
            store_secret(*provider, trimmed)?;
            payload_map.insert(provider.key_name().to_string(), trimmed.to_string());
        }
    }

    if payload_map.is_empty() {
        bail!("Enter at least one API key (such as NVIDIA NIM) before creating the encrypted Git vault.");
    }

    let mut providers_present: Vec<String> = payload_map.keys().cloned().collect();
    providers_present.sort();
    let count = providers_present.len();

    let plaintext_json = Zeroizing::new(serde_json::to_vec(&payload_map)?);
    let mut in_out = Zeroizing::new(plaintext_json.to_vec());

    let rng = SystemRandom::new();
    let mut salt = [0u8; 32];
    rng.fill(&mut salt)
        .map_err(|_| anyhow::anyhow!("CSPRNG salt generation failed"))?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| anyhow::anyhow!("CSPRNG nonce generation failed"))?;

    let derived_key = derive_vault_key(pin, optional_passphrase, &salt, iterations)?;
    let unbound = UnboundKey::new(&AES_256_GCM, derived_key.as_ref())
        .map_err(|_| anyhow::anyhow!("Failed initializing AES-256-GCM key"))?;
    let sealing_key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    sealing_key
        .seal_in_place_append_tag(nonce, Aad::from(VAULT_AAD), &mut *in_out)
        .map_err(|_| anyhow::anyhow!("AES-256-GCM encryption failed"))?;

    let vault = EncryptedGitVault {
        version: 1,
        kdf: format!("PBKDF2-HMAC-SHA256-{}", iterations),
        cipher: "AES-256-GCM".to_string(),
        iterations,
        has_passphrase: !optional_passphrase.trim().is_empty(),
        salt_b64: B64.encode(salt),
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(in_out.as_slice()),
        providers_present,
        updated_at: Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
    };

    let target = git_sync_vault_path(workspace_root);
    let tmp = target.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&vault)?)?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target)?;
    }

    Ok(count)
}

/// Decrypts `.castforge-vault.enc.json` using the user's 4-digit PIN (and optional passphrase)
/// and loads the unlocked secrets into the local OS Credential Manager + process memory.
pub fn unlock_encrypted_git_vault_with_pin(
    workspace_root: &Path,
    pin: &str,
    optional_passphrase: &str,
) -> Result<Vec<ProviderId>> {
    validate_pin_format(pin)?;
    let raw = fs::read_to_string(git_sync_vault_path(workspace_root))
        .context("No encrypted vault (.castforge-vault.enc.json) found in this workspace.")?;
    let vault: EncryptedGitVault = serde_json::from_str(&raw)
        .context("Encrypted vault file is malformed.")?;

    let salt = B64
        .decode(vault.salt_b64.trim())
        .context("Invalid vault salt encoding")?;
    let nonce_vec = B64
        .decode(vault.nonce_b64.trim())
        .context("Invalid vault nonce encoding")?;
    if nonce_vec.len() != NONCE_LEN {
        bail!("Invalid AES-GCM nonce length in vault.");
    }
    let mut ciphertext = Zeroizing::new(
        B64.decode(vault.ciphertext_b64.trim())
            .context("Invalid vault ciphertext encoding")?,
    );

    let derived_key = derive_vault_key(pin, optional_passphrase, &salt, vault.iterations)?;
    let unbound = UnboundKey::new(&AES_256_GCM, derived_key.as_ref())
        .map_err(|_| anyhow::anyhow!("Failed initializing AES-256-GCM key"))?;
    let opening_key = LessSafeKey::new(unbound);
    let nonce_arr: [u8; NONCE_LEN] = nonce_vec
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid nonce bytes"))?;
    let nonce = Nonce::assume_unique_for_key(nonce_arr);

    let plaintext = opening_key
        .open_in_place(nonce, Aad::from(VAULT_AAD), ciphertext.as_mut_slice())
        .map_err(|_| {
            anyhow::anyhow!("Incorrect 4-digit PIN (or sync passphrase) — decryption failed.")
        })?;

    let map: HashMap<String, String> =
        serde_json::from_slice(plaintext).context("Corrupted decrypted vault payload")?;

    let mut unlocked = Vec::new();
    for (key_name, secret_val) in map {
        if let Some(provider) = ProviderId::from_key_name(&key_name) {
            store_secret(provider, &secret_val)?;
            unlocked.push(provider);
        }
    }
    Ok(unlocked)
}

/// Removes a provider key from local RAM/OS keyring and, when `.castforge-vault.enc.json`
/// exists, verifies the 4-digit PIN before re-encrypting the remaining secrets (or removing the file if empty).
pub fn delete_secret_from_encrypted_git_vault(
    workspace_root: &Path,
    pin: Option<&str>,
    optional_passphrase: &str,
    provider: ProviderId,
) -> Result<bool> {
    let target = git_sync_vault_path(workspace_root);
    let mut removed_from_vault = false;

    if target.is_file() {
        let raw = fs::read_to_string(&target)
            .context("Failed reading encrypted vault (.castforge-vault.enc.json).")?;
        let vault: EncryptedGitVault = serde_json::from_str(&raw)
            .context("Encrypted vault file is malformed.")?;

        if vault.providers_present.iter().any(|k| k == provider.key_name()) {
            let pin_val = pin
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .context("Enter your 4-digit vault PIN to delete a saved key from the encrypted vault.")?;
            validate_pin_format(pin_val)?;

            let salt = B64
                .decode(vault.salt_b64.trim())
                .context("Invalid vault salt encoding")?;
            let nonce_vec = B64
                .decode(vault.nonce_b64.trim())
                .context("Invalid vault nonce encoding")?;
            if nonce_vec.len() != NONCE_LEN {
                bail!("Invalid AES-GCM nonce length in vault.");
            }
            let mut ciphertext = Zeroizing::new(
                B64.decode(vault.ciphertext_b64.trim())
                    .context("Invalid vault ciphertext encoding")?,
            );

            let derived_key =
                derive_vault_key(pin_val, optional_passphrase, &salt, vault.iterations)?;
            let unbound = UnboundKey::new(&AES_256_GCM, derived_key.as_ref())
                .map_err(|_| anyhow::anyhow!("Failed initializing AES-256-GCM key"))?;
            let opening_key = LessSafeKey::new(unbound);
            let nonce_arr: [u8; NONCE_LEN] = nonce_vec
                .try_into()
                .map_err(|_| anyhow::anyhow!("Invalid nonce bytes"))?;
            let nonce = Nonce::assume_unique_for_key(nonce_arr);

            let plaintext = opening_key
                .open_in_place(nonce, Aad::from(VAULT_AAD), ciphertext.as_mut_slice())
                .map_err(|_| {
                    anyhow::anyhow!("Incorrect 4-digit PIN (or sync passphrase) — deletion cancelled.")
                })?;

            let mut map: HashMap<String, String> =
                serde_json::from_slice(plaintext).context("Corrupted decrypted vault payload")?;
            removed_from_vault = map.remove(provider.key_name()).is_some();

            if map.is_empty() {
                let _ = fs::remove_file(&target);
            } else {
                let mut providers_present: Vec<String> = map.keys().cloned().collect();
                providers_present.sort();
                let plaintext_json = Zeroizing::new(serde_json::to_vec(&map)?);
                let mut in_out = Zeroizing::new(plaintext_json.to_vec());

                let rng = SystemRandom::new();
                let mut new_salt = [0u8; 32];
                rng.fill(&mut new_salt)
                    .map_err(|_| anyhow::anyhow!("CSPRNG salt generation failed"))?;
                let mut new_nonce = [0u8; NONCE_LEN];
                rng.fill(&mut new_nonce)
                    .map_err(|_| anyhow::anyhow!("CSPRNG nonce generation failed"))?;

                let new_key =
                    derive_vault_key(pin_val, optional_passphrase, &new_salt, vault.iterations)?;
                let new_unbound = UnboundKey::new(&AES_256_GCM, new_key.as_ref())
                    .map_err(|_| anyhow::anyhow!("Failed initializing AES-256-GCM key"))?;
                let sealing_key = LessSafeKey::new(new_unbound);
                sealing_key
                    .seal_in_place_append_tag(
                        Nonce::assume_unique_for_key(new_nonce),
                        Aad::from(VAULT_AAD),
                        &mut *in_out,
                    )
                    .map_err(|_| anyhow::anyhow!("AES-256-GCM encryption failed"))?;

                let updated = EncryptedGitVault {
                    version: 1,
                    kdf: format!("PBKDF2-HMAC-SHA256-{}", vault.iterations),
                    cipher: "AES-256-GCM".to_string(),
                    iterations: vault.iterations,
                    has_passphrase: !optional_passphrase.trim().is_empty(),
                    salt_b64: B64.encode(new_salt),
                    nonce_b64: B64.encode(new_nonce),
                    ciphertext_b64: B64.encode(in_out.as_slice()),
                    providers_present,
                    updated_at: Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
                };
                let tmp = target.with_extension("json.tmp");
                fs::write(&tmp, serde_json::to_string_pretty(&updated)?)?;
                if fs::rename(&tmp, &target).is_err() {
                    let _ = fs::remove_file(&target);
                    fs::rename(&tmp, &target)?;
                }
            }
        }
    }

    let had_local = resolve_secret_for_http(provider).is_some();
    clear_secret(provider)?;
    Ok(removed_from_vault || had_local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_four_digit_pin_strictly() {
        assert!(validate_pin_format("4829").is_ok());
        assert!(validate_pin_format("0007").is_ok());
        assert!(validate_pin_format("123").is_err());
        assert!(validate_pin_format("12345").is_err());
        assert!(validate_pin_format("12ab").is_err());
        assert!(validate_pin_format("").is_err());
    }

    #[test]
    fn encrypts_nvidia_key_and_unlocks_with_four_digit_pin() {
        let dir = std::env::temp_dir().join(format!("cf-vault-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let fake_nvidia = "nvapi-demo-placeholder-token-00000000";
        let count = save_secrets_to_encrypted_git_vault_with_iterations(
            &dir,
            "4829",
            "",
            &[(ProviderId::Nvidia, fake_nvidia.to_string())],
            100_000,
        )
        .unwrap();
        assert!(count >= 1);

        // Ciphertext on disk must NEVER contain the plaintext API key or PIN
        let raw_file = fs::read_to_string(git_sync_vault_path(&dir)).unwrap();
        assert!(!raw_file.contains(fake_nvidia));
        assert!(!raw_file.contains("4829"));
        assert!(raw_file.contains("nvidia_api_key"));

        // Clear memory before simulating a fresh git pull on user's computer
        lock_session_memory_secrets();

        // Wrong PIN must fail
        assert!(unlock_encrypted_git_vault_with_pin(&dir, "0000", "").is_err());

        // Correct 4-digit PIN unlocks and restores the key into memory
        let unlocked = unlock_encrypted_git_vault_with_pin(&dir, "4829", "").unwrap();
        assert!(unlocked.contains(&ProviderId::Nvidia));
        assert_eq!(
            resolve_secret_for_http(ProviderId::Nvidia).as_deref(),
            Some(fake_nvidia)
        );

        let _ = clear_secret(ProviderId::Nvidia);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn filters_placeholder_env_secrets() {
        assert!(is_placeholder_env_secret(""));
        assert!(is_placeholder_env_secret("   "));
        assert!(is_placeholder_env_secret("MY_GEMINI_API_KEY_12345"));
        assert!(is_placeholder_env_secret("your_api_key_here"));
        assert!(is_placeholder_env_secret("placeholder"));
        assert!(!is_placeholder_env_secret("AIzaSyRealTokenValueExample987654"));
        assert!(!is_placeholder_env_secret("nvapi-real-token-12345"));
    }

    #[test]
    fn redacts_secrets_and_headers_cleanly() {
        let raw = "Authorization: Bearer nvapi-SecretToken1234567890 failed with x-api-key: sk-proj-AbCdEf1234567890 and https://api.example.com?key=AIzaSySuperSecretKey12345&foo=bar";
        let scrubbed = redact_secrets(raw);
        assert!(!scrubbed.contains("SecretToken1234567890"));
        assert!(!scrubbed.contains("AbCdEf1234567890"));
        assert!(!scrubbed.contains("AIzaSySuperSecretKey12345"));
        assert!(scrubbed.contains("[REDACTED]"));
        assert!(scrubbed.contains("&foo=bar"));
    }
}
