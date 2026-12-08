use crate::engine::audit::{estimate_cost_usd, TokenUsage};
use crate::engine::credentials::{resolve_secret_for_http, ProviderId};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentRole {
    Orchestrator,
    Patcher,
    Verifier,
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRoute {
    pub id: String,
    pub display_name: String,
    pub provider: ProviderId,
    pub model_slug: String,
    pub role_specialty: String,
    pub supports_prompt_cache: bool,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeTurnResponse {
    pub text: String,
    pub tool_calls: Vec<NativeToolCall>,
    pub usage: TokenUsage,
    pub model_used: String,
}

pub fn default_model_routes() -> Vec<ModelRoute> {
    vec![
        ModelRoute {
            id: "gemini-4-hydrogen".to_string(),
            display_name: "Gemini 4 Hydrogen".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-4-hydrogen".to_string(),
            role_specialty: "Orchestrator & Native Multi-Tool Swarm".to_string(),
            supports_prompt_cache: true,
        },
        ModelRoute {
            id: "claude-sonnet-4".to_string(),
            display_name: "Claude Sonnet 4 (Prompt Cached)".to_string(),
            provider: ProviderId::Anthropic,
            model_slug: "claude-sonnet-4-20250514".to_string(),
            role_specialty: "Surgical Patching & Deep Architecture".to_string(),
            supports_prompt_cache: true,
        },
        ModelRoute {
            id: "gpt-4.1".to_string(),
            display_name: "OpenAI GPT-4.1".to_string(),
            provider: ProviderId::OpenAi,
            model_slug: "gpt-4.1".to_string(),
            role_specialty: "Codex-Style Refactoring & Verification".to_string(),
            supports_prompt_cache: true,
        },
        ModelRoute {
            id: "deepseek-reasoner".to_string(),
            display_name: "DeepSeek Reasoner".to_string(),
            provider: ProviderId::DeepSeek,
            model_slug: "deepseek-reasoner".to_string(),
            role_specialty: "Compiler Repair & Formal Security Audit".to_string(),
            supports_prompt_cache: true,
        },
        ModelRoute {
            id: "gemini-3.1-flash-lite".to_string(),
            display_name: "Gemini 3.1 Flash Lite".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-3.1-flash-lite".to_string(),
            role_specialty: "Ultra-Low-Latency Patching & Compaction".to_string(),
            supports_prompt_cache: true,
        },
        ModelRoute {
            id: "qwen-coder-plus".to_string(),
            display_name: "Alibaba Qwen Coder Plus".to_string(),
            provider: ProviderId::Qwen,
            model_slug: "qwen-coder-plus".to_string(),
            role_specialty: "Multi-Language Patch Synthesis".to_string(),
            supports_prompt_cache: false,
        },
        ModelRoute {
            id: "nvidia-llama-3.3-70b".to_string(),
            display_name: "NVIDIA NIM (Llama 3.3 70B Instruct)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "meta/llama-3.3-70b-instruct".to_string(),
            role_specialty: "NVIDIA NIM Fast Tool-Calling Agent".to_string(),
            supports_prompt_cache: false,
        },
        ModelRoute {
            id: "nvidia-qwen-coder-32b".to_string(),
            display_name: "NVIDIA NIM (Qwen 2.5 Coder 32B)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "qwen/qwen2.5-coder-32b-instruct".to_string(),
            role_specialty: "NVIDIA NIM Coding & Patch Synthesis".to_string(),
            supports_prompt_cache: false,
        },
        ModelRoute {
            id: "nvidia-nemotron-70b".to_string(),
            display_name: "NVIDIA NIM (Llama 3.1 Nemotron 70B)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "nvidia/llama-3.1-nemotron-70b-instruct".to_string(),
            role_specialty: "NVIDIA Nemotron Deep Reasoning".to_string(),
            supports_prompt_cache: false,
        },
        ModelRoute {
            id: "ollama-qwen-coder".to_string(),
            display_name: "Local Ollama (Qwen2.5-Coder)".to_string(),
            provider: ProviderId::OllamaUrl,
            model_slug: "qwen2.5-coder:14b".to_string(),
            role_specialty: "100% Offline Zero-Cost Local GPU".to_string(),
            supports_prompt_cache: false,
        },
    ]
}

/// Automatically picks the best configured route for a requested role, falling back gracefully
/// to any other configured provider in Windows DPAPI Credential Manager (or Local Ollama).
pub fn resolve_route_with_fallback(preferred: &ModelRoute) -> ModelRoute {
    if resolve_secret_for_http(preferred.provider).is_some()
        || preferred.provider == ProviderId::OllamaUrl
    {
        return preferred.clone();
    }
    for candidate in default_model_routes() {
        if candidate.provider != ProviderId::OllamaUrl
            && resolve_secret_for_http(candidate.provider).is_some()
        {
            return candidate;
        }
    }
    preferred.clone()
}

/// Dispatches a native multi-provider tool-calling turn (with Anthropic prompt caching,
/// Gemini functionDeclarations, OpenAI/DeepSeek/Qwen tools, and Ollama JSON tool fallback).
pub async fn call_provider_with_tools(
    preferred_route: &ModelRoute,
    system_instruction: &str,
    conversation: &[serde_json::Value],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    let route = resolve_route_with_fallback(preferred_route);
    match route.provider {
        ProviderId::Gemini => {
            call_gemini_native_tools(&route.model_slug, system_instruction, conversation, tools).await
        }
        ProviderId::Anthropic => {
            call_anthropic_native_tools(&route.model_slug, system_instruction, conversation, tools).await
        }
        ProviderId::OpenAi | ProviderId::DeepSeek | ProviderId::Qwen | ProviderId::Nvidia => {
            call_openai_native_tools(
                route.provider,
                &route.model_slug,
                system_instruction,
                conversation,
                tools,
            )
            .await
        }
        ProviderId::OllamaUrl => {
            call_ollama_tools(&route.model_slug, system_instruction, conversation, tools).await
        }
    }
}

/// Dispatches a structured JSON prompt to any configured provider using credentials from Windows DPAPI Vault.
pub async fn call_provider_json(
    preferred_route: &ModelRoute,
    system_instruction: &str,
    user_prompt: &str,
) -> Result<(serde_json::Value, TokenUsage, String)> {
    let route = resolve_route_with_fallback(preferred_route);
    let (raw, usage) = match route.provider {
        ProviderId::Gemini => {
            call_gemini_json(&route.model_slug, system_instruction, user_prompt).await?
        }
        ProviderId::Anthropic => {
            call_anthropic_json(&route.model_slug, system_instruction, user_prompt).await?
        }
        ProviderId::OpenAi | ProviderId::DeepSeek | ProviderId::Qwen | ProviderId::Nvidia => {
            call_openai_json(route.provider, &route.model_slug, system_instruction, user_prompt)
                .await?
        }
        ProviderId::OllamaUrl => {
            call_ollama_json(&route.model_slug, system_instruction, user_prompt).await?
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
    Ok((parsed, usage, route.model_slug))
}

async fn call_gemini_native_tools(
    model: &str,
    system: &str,
    conversation: &[serde_json::Value],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    let api_key = resolve_secret_for_http(ProviderId::Gemini).context(
        "Google Gemini API key not found in Windows Credential Manager (or GEMINI_API_KEY).",
    )?;

    let decls: Vec<serde_json::Value> = tools
        .iter()
        .map(|t| {
            serde_json::json!({
                "name": t.name,
                "description": t.description,
                "parameters": t.parameters
            })
        })
        .collect();

    let contents: Vec<serde_json::Value> = conversation
        .iter()
        .map(|m| {
            let role = if m["role"].as_str() == Some("assistant") {
                "model"
            } else {
                "user"
            };
            serde_json::json!({
                "role": role,
                "parts": [{ "text": m["content"].as_str().unwrap_or("") }]
            })
        })
        .collect();

    let body = serde_json::json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": contents,
        "tools": [{ "functionDeclarations": decls }]
    });

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.0")
        .timeout(Duration::from_secs(90))
        .build()?;

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model
    );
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
    let mut text_parts = Vec::new();
    let mut tool_calls = Vec::new();

    if let Some(parts) = json["candidates"][0]["content"]["parts"].as_array() {
        for (idx, part) in parts.iter().enumerate() {
            if let Some(t) = part["text"].as_str() {
                text_parts.push(t.to_string());
            }
            if let Some(fc) = part.get("functionCall") {
                if let Some(name) = fc["name"].as_str() {
                    tool_calls.push(NativeToolCall {
                        id: format!("gem-tc-{}", idx),
                        name: name.to_string(),
                        arguments: fc["args"].clone(),
                    });
                }
            }
        }
    }

    let in_tok = json["usageMetadata"]["promptTokenCount"].as_u64().unwrap_or(0);
    let cached_tok = json["usageMetadata"]["cachedContentTokenCount"]
        .as_u64()
        .unwrap_or(0);
    let out_tok = json["usageMetadata"]["candidatesTokenCount"]
        .as_u64()
        .unwrap_or(0);

    Ok(NativeTurnResponse {
        text: text_parts.join("\n"),
        tool_calls,
        usage: TokenUsage {
            input_tokens: in_tok,
            cached_input_tokens: cached_tok,
            output_tokens: out_tok,
            estimated_cost_usd: estimate_cost_usd(model, in_tok, cached_tok, out_tok),
        },
        model_used: model.to_string(),
    })
}

async fn call_anthropic_native_tools(
    model: &str,
    system: &str,
    conversation: &[serde_json::Value],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    let api_key = resolve_secret_for_http(ProviderId::Anthropic)
        .context("Anthropic API key not found in Windows Credential Manager.")?;

    let claude_tools: Vec<serde_json::Value> = tools
        .iter()
        .map(|t| {
            serde_json::json!({
                "name": t.name,
                "description": t.description,
                "input_schema": t.parameters
            })
        })
        .collect();

    // Ephemeral prompt caching block saves up to 90% on repeated system + repo context!
    let body = serde_json::json!({
        "model": model,
        "max_tokens": 8192,
        "system": [{
            "type": "text",
            "text": system,
            "cache_control": { "type": "ephemeral" }
        }],
        "tools": claude_tools,
        "messages": conversation
    });

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.0")
        .timeout(Duration::from_secs(90))
        .build()?;

    let resp = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .header("anthropic-beta", "prompt-caching-2024-07-31")
        .json(&body)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        bail!("Anthropic API error ({}): {}", status, text);
    }

    let json: serde_json::Value = resp.json().await?;
    let mut text_parts = Vec::new();
    let mut tool_calls = Vec::new();

    if let Some(blocks) = json["content"].as_array() {
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => {
                    if let Some(t) = block["text"].as_str() {
                        text_parts.push(t.to_string());
                    }
                }
                Some("tool_use") => {
                    if let Some(name) = block["name"].as_str() {
                        tool_calls.push(NativeToolCall {
                            id: block["id"].as_str().unwrap_or("claude-tc").to_string(),
                            name: name.to_string(),
                            arguments: block["input"].clone(),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    let in_tok = json["usage"]["input_tokens"].as_u64().unwrap_or(0);
    let cached_tok = json["usage"]["cache_read_input_tokens"]
        .as_u64()
        .unwrap_or(0);
    let out_tok = json["usage"]["output_tokens"].as_u64().unwrap_or(0);

    Ok(NativeTurnResponse {
        text: text_parts.join("\n"),
        tool_calls,
        usage: TokenUsage {
            input_tokens: in_tok + cached_tok,
            cached_input_tokens: cached_tok,
            output_tokens: out_tok,
            estimated_cost_usd: estimate_cost_usd(model, in_tok + cached_tok, cached_tok, out_tok),
        },
        model_used: model.to_string(),
    })
}

async fn call_openai_native_tools(
    provider: ProviderId,
    model: &str,
    system: &str,
    conversation: &[serde_json::Value],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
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
        ProviderId::Nvidia => "https://integrate.api.nvidia.com/v1/chat/completions",
        _ => "https://api.openai.com/v1/chat/completions",
    };

    let oa_tools: Vec<serde_json::Value> = tools
        .iter()
        .map(|t| {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters
                }
            })
        })
        .collect();

    let mut messages = vec![serde_json::json!({ "role": "system", "content": system })];
    messages.extend(conversation.iter().cloned());

    let body = serde_json::json!({
        "model": model,
        "messages": messages,
        "tools": oa_tools
    });

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.0")
        .timeout(Duration::from_secs(90))
        .build()?;

    let resp = client
        .post(endpoint)
        .bearer_auth(api_key)
        .json(&body)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        bail!("{} API error ({}): {}", provider.display_name(), status, text);
    }

    let json: serde_json::Value = resp.json().await?;
    let msg = &json["choices"][0]["message"];
    let text = msg["content"].as_str().unwrap_or("").to_string();
    let mut tool_calls = Vec::new();

    if let Some(arr) = msg["tool_calls"].as_array() {
        for tc in arr {
            let name = tc["function"]["name"].as_str().unwrap_or("").to_string();
            let args_raw = tc["function"]["arguments"].as_str().unwrap_or("{}");
            let args: serde_json::Value =
                serde_json::from_str(args_raw).unwrap_or_else(|_| serde_json::json!({}));
            if !name.is_empty() {
                tool_calls.push(NativeToolCall {
                    id: tc["id"].as_str().unwrap_or("oa-tc").to_string(),
                    name,
                    arguments: args,
                });
            }
        }
    }

    let in_tok = json["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let cached_tok = json["usage"]["prompt_tokens_details"]["cached_tokens"]
        .as_u64()
        .unwrap_or(0);
    let out_tok = json["usage"]["completion_tokens"].as_u64().unwrap_or(0);

    Ok(NativeTurnResponse {
        text,
        tool_calls,
        usage: TokenUsage {
            input_tokens: in_tok,
            cached_input_tokens: cached_tok,
            output_tokens: out_tok,
            estimated_cost_usd: estimate_cost_usd(model, in_tok, cached_tok, out_tok),
        },
        model_used: model.to_string(),
    })
}

async fn call_ollama_tools(
    model: &str,
    system: &str,
    conversation: &[serde_json::Value],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    let tool_names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    let prompt = format!(
        "Available tools: {:?}\nConversation:\n{}\n\nReturn JSON: {{ \"text\": string, \"tool_calls\": [{{ \"name\": string, \"arguments\": object }}] }}",
        tool_names,
        serde_json::to_string_pretty(conversation).unwrap_or_default()
    );
    let (raw, usage) = call_ollama_json(model, system, &prompt).await?;
    let cleaned = strip_json_fences(&raw);
    let parsed: serde_json::Value = serde_json::from_str(&cleaned).unwrap_or_default();
    let text = parsed["text"].as_str().unwrap_or(&cleaned).to_string();
    let mut tool_calls = Vec::new();
    if let Some(arr) = parsed["tool_calls"].as_array() {
        for (i, tc) in arr.iter().enumerate() {
            if let Some(name) = tc["name"].as_str() {
                tool_calls.push(NativeToolCall {
                    id: format!("ollama-tc-{}", i),
                    name: name.to_string(),
                    arguments: tc["arguments"].clone(),
                });
            }
        }
    }
    Ok(NativeTurnResponse {
        text,
        tool_calls,
        usage,
        model_used: model.to_string(),
    })
}

async fn call_gemini_json(model: &str, system: &str, prompt: &str) -> Result<(String, TokenUsage)> {
    let api_key = resolve_secret_for_http(ProviderId::Gemini)
        .context("Google Gemini API key not found in Windows Credential Manager.")?;
    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.0")
        .timeout(Duration::from_secs(75))
        .build()?;
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model
    );
    let body = serde_json::json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": { "responseMimeType": "application/json" }
    });
    let resp = client
        .post(url)
        .header("x-goog-api-key", api_key)
        .json(&body)
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("Gemini API error ({}): {}", resp.status(), resp.text().await.unwrap_or_default());
    }
    let json: serde_json::Value = resp.json().await?;
    let in_tok = json["usageMetadata"]["promptTokenCount"].as_u64().unwrap_or(0);
    let out_tok = json["usageMetadata"]["candidatesTokenCount"].as_u64().unwrap_or(0);
    let text = json["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()
        .unwrap_or("{}")
        .to_string();
    Ok((
        text,
        TokenUsage {
            input_tokens: in_tok,
            cached_input_tokens: 0,
            output_tokens: out_tok,
            estimated_cost_usd: estimate_cost_usd(model, in_tok, 0, out_tok),
        },
    ))
}

async fn call_anthropic_json(
    model: &str,
    system: &str,
    prompt: &str,
) -> Result<(String, TokenUsage)> {
    let api_key = resolve_secret_for_http(ProviderId::Anthropic)
        .context("Anthropic API key not found in Windows Credential Manager.")?;
    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.0")
        .timeout(Duration::from_secs(75))
        .build()?;
    let body = serde_json::json!({
        "model": model,
        "max_tokens": 8192,
        "system": [{
            "type": "text",
            "text": format!("{} Return strict valid JSON only without markdown fences.", system),
            "cache_control": { "type": "ephemeral" }
        }],
        "messages": [{ "role": "user", "content": prompt }]
    });
    let resp = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .header("anthropic-beta", "prompt-caching-2024-07-31")
        .json(&body)
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("Anthropic API error ({})", resp.status());
    }
    let json: serde_json::Value = resp.json().await?;
    let in_tok = json["usage"]["input_tokens"].as_u64().unwrap_or(0);
    let cached = json["usage"]["cache_read_input_tokens"].as_u64().unwrap_or(0);
    let out_tok = json["usage"]["output_tokens"].as_u64().unwrap_or(0);
    let text = json["content"][0]["text"].as_str().unwrap_or("{}").to_string();
    Ok((
        text,
        TokenUsage {
            input_tokens: in_tok + cached,
            cached_input_tokens: cached,
            output_tokens: out_tok,
            estimated_cost_usd: estimate_cost_usd(model, in_tok + cached, cached, out_tok),
        },
    ))
}

async fn call_openai_json(
    provider: ProviderId,
    model: &str,
    system: &str,
    prompt: &str,
) -> Result<(String, TokenUsage)> {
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
        ProviderId::Nvidia => "https://integrate.api.nvidia.com/v1/chat/completions",
        _ => "https://api.openai.com/v1/chat/completions",
    };
    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.0")
        .timeout(Duration::from_secs(75))
        .build()?;
    let mut body = serde_json::json!({
        "model": model,
        "messages": [
            { "role": "system", "content": format!("{} Return strict JSON only.", system) },
            { "role": "user", "content": prompt }
        ]
    });
    if matches!(provider, ProviderId::OpenAi | ProviderId::DeepSeek) {
        body["response_format"] = serde_json::json!({ "type": "json_object" });
    }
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
    let in_tok = json["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let out_tok = json["usage"]["completion_tokens"].as_u64().unwrap_or(0);
    let text = json["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("{}")
        .to_string();
    Ok((
        text,
        TokenUsage {
            input_tokens: in_tok,
            cached_input_tokens: 0,
            output_tokens: out_tok,
            estimated_cost_usd: estimate_cost_usd(model, in_tok, 0, out_tok),
        },
    ))
}

async fn call_ollama_json(model: &str, system: &str, prompt: &str) -> Result<(String, TokenUsage)> {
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
    let in_tok = json["prompt_eval_count"].as_u64().unwrap_or(0);
    let out_tok = json["eval_count"].as_u64().unwrap_or(0);
    Ok((
        json["response"].as_str().unwrap_or("{}").to_string(),
        TokenUsage {
            input_tokens: in_tok,
            cached_input_tokens: 0,
            output_tokens: out_tok,
            estimated_cost_usd: 0.0,
        },
    ))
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
