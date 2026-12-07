use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const SERVICE_NAME: &str = "dev.castforge.ide.vault";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderId {
    Gemini,
    Anthropic,
    OpenAi,
    DeepSeek,
    Qwen,
    OllamaUrl,
}

impl ProviderId {
    pub fn all() -> &'static [ProviderId] {
        &[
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
            ProviderId::OllamaUrl => "ollama_endpoint_url",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ProviderId::Gemini => "Google Gemini",
            ProviderId::Anthropic => "Anthropic Claude",
            ProviderId::OpenAi => "OpenAI GPT",
            ProviderId::DeepSeek => "DeepSeek",
            ProviderId::Qwen => "Alibaba Qwen",
            ProviderId::OllamaUrl => "Local Ollama / vLLM URL",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultStatus {
    pub provider: ProviderId,
    pub label: String,
    pub configured: bool,
    pub storage_backend: String,
}

/// Stores a provider API key inside Windows Credential Manager (DPAPI) via `keyring`.
/// Secrets are never written to plaintext project files.
pub fn store_secret(provider: ProviderId, secret_value: &str) -> Result<()> {
    let trimmed = secret_value.trim();
    if trimmed.is_empty() {
        return clear_secret(provider);
    }
    let entry = keyring::Entry::new(SERVICE_NAME, provider.key_name())
        .context("Failed initializing OS credential vault handle")?;
    entry
        .set_password(trimmed)
        .context("Failed writing secret to Windows Credential Manager")?;
    Ok(())
}

/// Deletes a provider secret from Windows Credential Manager.
pub fn clear_secret(provider: ProviderId) -> Result<()> {
    let entry = keyring::Entry::new(SERVICE_NAME, provider.key_name())
        .context("Failed initializing OS credential vault handle")?;
    let _ = entry.delete_credential();
    Ok(())
}

/// Resolves a secret strictly for internal Rust HTTPS dispatch.
/// Falls back to host process environment variables when running in CI.
pub fn resolve_secret_for_http(provider: ProviderId) -> Option<String> {
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, provider.key_name()) {
        if let Ok(val) = entry.get_password() {
            if !val.trim().is_empty() {
                return Some(val);
            }
        }
    }
    let env_name = match provider {
        ProviderId::Gemini => "GEMINI_API_KEY",
        ProviderId::Anthropic => "ANTHROPIC_API_KEY",
        ProviderId::OpenAi => "OPENAI_API_KEY",
        ProviderId::DeepSeek => "DEEPSEEK_API_KEY",
        ProviderId::Qwen => "QWEN_API_KEY",
        ProviderId::OllamaUrl => "OLLAMA_BASE_URL",
    };
    std::env::var(env_name)
        .ok()
        .filter(|v| !v.trim().is_empty())
}

/// Returns only boolean presence flags for UI display — never raw secret strings.
pub fn inspect_vault_status() -> Vec<VaultStatus> {
    let backend = if cfg!(target_os = "windows") {
        "Windows Credential Manager (DPAPI)".to_string()
    } else if cfg!(target_os = "macos") {
        "macOS Keychain".to_string()
    } else {
        "OS Secret Service".to_string()
    };

    ProviderId::all()
        .iter()
        .map(|&provider| VaultStatus {
            provider,
            label: provider.display_name().to_string(),
            configured: resolve_secret_for_http(provider).is_some(),
            storage_backend: backend.clone(),
        })
        .collect()
}
