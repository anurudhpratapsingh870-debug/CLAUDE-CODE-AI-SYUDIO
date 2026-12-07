use crate::engine::credentials::{resolve_secret_for_http, ProviderId};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRoute {
    pub id: String,
    pub display_name: String,
    pub provider: ProviderId,
    pub model_slug: String,
    pub role_specialty: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedAgentTask {
    pub title: String,
    pub role: String,
    pub worktree_branch: String,
    pub owned_files: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutonomousFileEdit {
    pub path: String,
    pub content: String,
    pub change_note: String,
    pub agent_name: String,
}

pub fn default_model_routes() -> Vec<ModelRoute> {
    vec![
        ModelRoute {
            id: "gemini-4-hydrogen".to_string(),
            display_name: "Gemini 4 Hydrogen".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-4-hydrogen".to_string(),
            role_specialty: "Orchestrator & Multi-Turn Autonomous Coding".to_string(),
        },
        ModelRoute {
            id: "gemini-3.1-flash-lite".to_string(),
            display_name: "Gemini 3.1 Flash Lite".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-3.1-flash-lite".to_string(),
            role_specialty: "Fast Ctrl+K Inline Edits & Rapid Iteration".to_string(),
        },
        ModelRoute {
            id: "claude-sonnet-4".to_string(),
            display_name: "Claude Sonnet 4".to_string(),
            provider: ProviderId::Anthropic,
            model_slug: "claude-sonnet-4-20250514".to_string(),
            role_specialty: "Deep Architecture & Complex Refactoring".to_string(),
        },
        ModelRoute {
            id: "gpt-4.1".to_string(),
            display_name: "OpenAI GPT-4.1".to_string(),
            provider: ProviderId::OpenAi,
            model_slug: "gpt-4.1".to_string(),
            role_specialty: "Systems Debugging & Code Review".to_string(),
        },
        ModelRoute {
            id: "deepseek-reasoner".to_string(),
            display_name: "DeepSeek Reasoner".to_string(),
            provider: ProviderId::DeepSeek,
            model_slug: "deepseek-reasoner".to_string(),
            role_specialty: "Security Audits & Formal Edge-Case Proofs".to_string(),
        },
        ModelRoute {
            id: "qwen-coder-plus".to_string(),
            display_name: "Alibaba Qwen Coder Plus".to_string(),
            provider: ProviderId::Qwen,
            model_slug: "qwen-coder-plus".to_string(),
            role_specialty: "Multi-Language Patch Synthesis".to_string(),
        },
        ModelRoute {
            id: "ollama-qwen-coder".to_string(),
            display_name: "Local Ollama (Qwen2.5-Coder)".to_string(),
            provider: ProviderId::OllamaUrl,
            model_slug: "qwen2.5-coder:14b".to_string(),
            role_specialty: "100% Offline Local GPU Execution".to_string(),
        },
    ]
}

/// Dispatches a structured JSON prompt to any configured provider using credentials from Windows DPAPI Vault.
pub async fn call_provider_json(
    route: &ModelRoute,
    system_instruction: &str,
    user_prompt: &str,
) -> Result<serde_json::Value> {
    let raw = match route.provider {
        ProviderId::Gemini => call_gemini_rest(&route.model_slug, system_instruction, user_prompt).await?,
        ProviderId::Anthropic => {
            call_anthropic_rest(&route.model_slug, system_instruction, user_prompt).await?
        }
        ProviderId::OpenAi | ProviderId::DeepSeek | ProviderId::Qwen => {
            call_openai_compatible(route.provider, &route.model_slug, system_instruction, user_prompt)
                .await?
        }
        ProviderId::OllamaUrl => {
            call_ollama_local(&route.model_slug, system_instruction, user_prompt).await?
        }
    };

    let cleaned = strip_json_fences(&raw);
    let parsed: serde_json::Value = serde_json::from_str(&cleaned).with_context(|| {
        format!(
            "Provider '{}' returned non-JSON payload: {}",
            route.display_name,
            cleaned.chars().take(240).collect::<String>()
        )
    })?;
    Ok(parsed)
}

async fn call_gemini_rest(model: &str, system: &str, prompt: &str) -> Result<String> {
    let api_key = resolve_secret_for_http(ProviderId::Gemini).context(
        "Google Gemini API key not found in Windows Credential Manager. Open Models & Vault to store it securely.",
    )?;

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/2.0")
        .timeout(Duration::from_secs(75))
        .build()?;

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model
    );

    let body = serde_json::json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": {
            "responseMimeType": "application/json"
        }
    });

    let resp = client
        .post(url)
        .header("x-goog-api-key", api_key)
        .json(&body)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        bail!("Gemini API error ({}): {}", status, text);
    }

    let json: serde_json::Value = resp.json().await?;
    Ok(json["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()
        .unwrap_or("{}")
        .to_string())
}

async fn call_anthropic_rest(model: &str, system: &str, prompt: &str) -> Result<String> {
    let api_key = resolve_secret_for_http(ProviderId::Anthropic)
        .context("Anthropic API key not found in Windows Credential Manager.")?;

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/2.0")
        .timeout(Duration::from_secs(75))
        .build()?;

    let body = serde_json::json!({
        "model": model,
        "max_tokens": 8192,
        "system": format!("{} Return strict valid JSON only without markdown fences.", system),
        "messages": [{ "role": "user", "content": prompt }]
    });

    let resp = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await?;

    if !resp.status().is_success() {
        bail!("Anthropic API error ({})", resp.status());
    }
    let json: serde_json::Value = resp.json().await?;
    Ok(json["content"][0]["text"]
        .as_str()
        .unwrap_or("{}")
        .to_string())
}

async fn call_openai_compatible(
    provider: ProviderId,
    model: &str,
    system: &str,
    prompt: &str,
) -> Result<String> {
    let api_key = resolve_secret_for_http(provider).with_context(|| {
        format!(
            "{} API key not found in Windows Credential Manager.",
            provider.display_name()
        )
    })?;

    let endpoint = match provider {
        ProviderId::OpenAi => "https://api.openai.com/v1/chat/completions",
        ProviderId::DeepSeek => "https://api.deepseek.com/chat/completions",
        ProviderId::Qwen => "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions",
        _ => "https://api.openai.com/v1/chat/completions",
    };

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/2.0")
        .timeout(Duration::from_secs(75))
        .build()?;

    let body = serde_json::json!({
        "model": model,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": format!("{} Return strict JSON only.", system) },
            { "role": "user", "content": prompt }
        ]
    });

    let resp = client
        .post(endpoint)
        .bearer_auth(api_key)
        .json(&body)
        .send()
        .await?;

    if !resp.status().is_success() {
        bail!("{} API error ({})", provider.display_name(), resp.status());
    }
    let json: serde_json::Value = resp.json().await?;
    Ok(json["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("{}")
        .to_string())
}

async fn call_ollama_local(model: &str, system: &str, prompt: &str) -> Result<String> {
    let base = resolve_secret_for_http(ProviderId::OllamaUrl)
        .unwrap_or_else(|| "http://127.0.0.1:11434".to_string());
    let url = format!("{}/api/generate", base.trim_end_matches('/'));

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()?;

    let body = serde_json::json!({
        "model": model,
        "system": system,
        "prompt": prompt,
        "format": "json",
        "stream": false
    });

    let resp = client.post(url).json(&body).send().await?;
    if !resp.status().is_success() {
        bail!("Local Ollama error ({})", resp.status());
    }
    let json: serde_json::Value = resp.json().await?;
    Ok(json["response"].as_str().unwrap_or("{}").to_string())
}

pub fn strip_json_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim().trim_end_matches("```").trim().to_string()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim().trim_end_matches("```").trim().to_string()
    } else {
        trimmed.to_string()
    }
}
