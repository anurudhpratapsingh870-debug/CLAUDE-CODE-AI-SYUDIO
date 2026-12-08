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
    #[serde(default)]
    pub thought_signature: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResultEntry {
    pub tool_call_id: String,
    pub tool_name: String,
    pub output: String,
}

/// Provider-neutral multi-turn conversation record that serializes faithfully
/// into OpenAI/NVIDIA `role:"tool"`, Anthropic `tool_use`/`tool_result`, and
/// Gemini `functionCall`/`functionResponse` wire formats.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ConversationTurn {
    UserText(String),
    AssistantTurn {
        text: String,
        tool_calls: Vec<NativeToolCall>,
    },
    ToolResults(Vec<ToolResultEntry>),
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
            id: "claude-sonnet-4".to_string(),
            display_name: "Claude Sonnet 4 (Prompt Cached)".to_string(),
            provider: ProviderId::Anthropic,
            model_slug: "claude-sonnet-4-20250514".to_string(),
            role_specialty: "Surgical Patching & Deep Architecture".to_string(),
            supports_prompt_cache: true,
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
            id: "nvidia-deepseek-r1".to_string(),
            display_name: "NVIDIA NIM (DeepSeek R1)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "deepseek-ai/deepseek-r1".to_string(),
            role_specialty: "NVIDIA NIM Deep Reasoning & Audits".to_string(),
            supports_prompt_cache: false,
        },
        ModelRoute {
            id: "gemini-4-hydrogen".to_string(),
            display_name: "Gemini 4 Hydrogen".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-4-hydrogen".to_string(),
            role_specialty: "Orchestrator & Native Multi-Tool Swarm".to_string(),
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
            id: "qwen-coder-plus".to_string(),
            display_name: "Alibaba Qwen Coder Plus".to_string(),
            provider: ProviderId::Qwen,
            model_slug: "qwen-coder-plus".to_string(),
            role_specialty: "Multi-Language Patch Synthesis".to_string(),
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

/// Picks the preferred route if its API key is present; otherwise falls back to any configured cloud key.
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

/// Sends a lightweight live verification ping to validate that the selected provider key & model work.
pub async fn ping_model_route(route: &ModelRoute) -> Result<String> {
    let conv = vec![ConversationTurn::UserText(
        "Reply with the single word READY.".to_string(),
    )];
    let resp = call_provider_with_tools(
        route,
        "You are a connectivity verification probe. Reply briefly.",
        &conv,
        &[],
    )
    .await?;
    Ok(format!(
        "{} ({}) responded: {} [{} in / {} out tok]",
        route.provider.display_name(),
        resp.model_used,
        resp.text.trim(),
        resp.usage.input_tokens,
        resp.usage.output_tokens
    ))
}

/// Dispatches a native multi-provider tool-calling turn using real structured wire protocols
/// (Anthropic tool_use/tool_result + prompt cache, Gemini functionCall/functionResponse,
/// OpenAI/NVIDIA/DeepSeek/Qwen role:"tool" + tool_call_id, and Ollama /api/chat).
pub async fn call_provider_with_tools(
    preferred_route: &ModelRoute,
    system_instruction: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    let route = resolve_route_with_fallback(preferred_route);
    match route.provider {
        ProviderId::Gemini => {
            call_gemini_native_tools(&route.model_slug, system_instruction, conversation, tools)
                .await
        }
        ProviderId::Anthropic => {
            call_anthropic_native_tools(&route.model_slug, system_instruction, conversation, tools)
                .await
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

/// Dispatches a structured JSON prompt to any configured provider using credentials from the vault.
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
            call_openai_json(
                route.provider,
                &route.model_slug,
                system_instruction,
                user_prompt,
            )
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

fn serialize_gemini_contents(conversation: &[ConversationTurn]) -> Vec<serde_json::Value> {
    let mut contents = Vec::new();
    for turn in conversation {
        match turn {
            ConversationTurn::UserText(text) => {
                contents.push(serde_json::json!({
                    "role": "user",
                    "parts": [{ "text": text }]
                }));
            }
            ConversationTurn::AssistantTurn { text, tool_calls } => {
                let mut parts = Vec::new();
                if !text.trim().is_empty() {
                    parts.push(serde_json::json!({ "text": text }));
                }
                for tc in tool_calls {
                    let mut obj = serde_json::json!({
                        "functionCall": {
                            "name": tc.name,
                            "args": tc.arguments
                        }
                    });
                    if let Some(sig) = &tc.thought_signature {
                        obj["thoughtSignature"] = serde_json::Value::String(sig.clone());
                    }
                    parts.push(obj);
                }
                if !parts.is_empty() {
                    contents.push(serde_json::json!({
                        "role": "model",
                        "parts": parts
                    }));
                }
            }
            ConversationTurn::ToolResults(results) => {
                let parts: Vec<serde_json::Value> = results
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "functionResponse": {
                                "name": r.tool_name,
                                "response": { "output": r.output }
                            }
                        })
                    })
                    .collect();
                if !parts.is_empty() {
                    contents.push(serde_json::json!({
                        "role": "user",
                        "parts": parts
                    }));
                }
            }
        }
    }
    contents
}

fn serialize_anthropic_messages(conversation: &[ConversationTurn]) -> Vec<serde_json::Value> {
    let mut messages = Vec::new();
    for turn in conversation {
        match turn {
            ConversationTurn::UserText(text) => {
                messages.push(serde_json::json!({
                    "role": "user",
                    "content": text
                }));
            }
            ConversationTurn::AssistantTurn { text, tool_calls } => {
                let mut blocks = Vec::new();
                if !text.trim().is_empty() {
                    blocks.push(serde_json::json!({
                        "type": "text",
                        "text": text
                    }));
                }
                for tc in tool_calls {
                    blocks.push(serde_json::json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments
                    }));
                }
                if !blocks.is_empty() {
                    messages.push(serde_json::json!({
                        "role": "assistant",
                        "content": blocks
                    }));
                }
            }
            ConversationTurn::ToolResults(results) => {
                let blocks: Vec<serde_json::Value> = results
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "type": "tool_result",
                            "tool_use_id": r.tool_call_id,
                            "content": r.output
                        })
                    })
                    .collect();
                if !blocks.is_empty() {
                    messages.push(serde_json::json!({
                        "role": "user",
                        "content": blocks
                    }));
                }
            }
        }
    }
    messages
}

fn serialize_openai_messages(
    system: &str,
    conversation: &[ConversationTurn],
) -> Vec<serde_json::Value> {
    let mut messages = vec![serde_json::json!({
        "role": "system",
        "content": system
    })];
    for turn in conversation {
        match turn {
            ConversationTurn::UserText(text) => {
                messages.push(serde_json::json!({
                    "role": "user",
                    "content": text
                }));
            }
            ConversationTurn::AssistantTurn { text, tool_calls } => {
                if tool_calls.is_empty() {
                    messages.push(serde_json::json!({
                        "role": "assistant",
                        "content": text
                    }));
                } else {
                    let tc_json: Vec<serde_json::Value> = tool_calls
                        .iter()
                        .map(|tc| {
                            serde_json::json!({
                                "id": tc.id,
                                "type": "function",
                                "function": {
                                    "name": tc.name,
                                    "arguments": serde_json::to_string(&tc.arguments)
                                        .unwrap_or_else(|_| "{}".to_string())
                                }
                            })
                        })
                        .collect();
                    let content_val = if text.trim().is_empty() {
                        serde_json::Value::Null
                    } else {
                        serde_json::Value::String(text.clone())
                    };
                    messages.push(serde_json::json!({
                        "role": "assistant",
                        "content": content_val,
                        "tool_calls": tc_json
                    }));
                }
            }
            ConversationTurn::ToolResults(results) => {
                for r in results {
                    messages.push(serde_json::json!({
                        "role": "tool",
                        "tool_call_id": r.tool_call_id,
                        "name": r.tool_name,
                        "content": r.output
                    }));
                }
            }
        }
    }
    messages
}

async fn call_gemini_native_tools(
    model: &str,
    system: &str,
    conversation: &[ConversationTurn],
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

    let contents = serialize_gemini_contents(conversation);
    let mut body = serde_json::json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": contents,
    });
    if !decls.is_empty() {
        body["tools"] = serde_json::json!([{ "functionDeclarations": decls }]);
    }

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.5")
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
                if !t.trim().is_empty() {
                    text_parts.push(t.to_string());
                }
            }
            if let Some(fc) = part.get("functionCall") {
                if let Some(name) = fc["name"].as_str() {
                    let thought_sig = part
                        .get("thoughtSignature")
                        .or_else(|| part.get("thought_signature"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    tool_calls.push(NativeToolCall {
                        id: format!("gem-tc-{}-{}", idx, uuid::Uuid::new_v4().simple()),
                        name: name.to_string(),
                        arguments: fc["args"].clone(),
                        thought_signature: thought_sig,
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
    conversation: &[ConversationTurn],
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

    let messages = serialize_anthropic_messages(conversation);

    let mut body = serde_json::json!({
        "model": model,
        "max_tokens": 8192,
        "system": [{
            "type": "text",
            "text": system,
            "cache_control": { "type": "ephemeral" }
        }],
        "messages": messages
    });
    if !claude_tools.is_empty() {
        body["tools"] = serde_json::Value::Array(claude_tools);
    }

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.5")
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
                            id: block["id"]
                                .as_str()
                                .unwrap_or("claude-tc")
                                .to_string(),
                            name: name.to_string(),
                            arguments: block["input"].clone(),
                            thought_signature: None,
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
            estimated_cost_usd: estimate_cost_usd(
                model,
                in_tok + cached_tok,
                cached_tok,
                out_tok,
            ),
        },
        model_used: model.to_string(),
    })
}

async fn call_openai_native_tools(
    provider: ProviderId,
    model: &str,
    system: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    let api_key = resolve_secret_for_http(provider).with_context(|| {
        format!(
            "{} API key not found in Credential Vault (unlock 4-digit PIN or add key in Settings).",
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

    let messages = serialize_openai_messages(system, conversation);

    let mut body = serde_json::json!({
        "model": model,
        "messages": messages,
    });
    if !oa_tools.is_empty() {
        body["tools"] = serde_json::Value::Array(oa_tools);
        body["tool_choice"] = serde_json::Value::String("auto".to_string());
    }

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.5")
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
    let raw_text = msg["content"].as_str().unwrap_or("");
    let text = strip_think_tags(raw_text);
    let mut tool_calls = Vec::new();

    if let Some(arr) = msg["tool_calls"].as_array() {
        for (idx, tc) in arr.iter().enumerate() {
            let name = tc["function"]["name"].as_str().unwrap_or("").to_string();
            let args_val = match &tc["function"]["arguments"] {
                serde_json::Value::String(s) => {
                    serde_json::from_str(s).unwrap_or_else(|_| serde_json::json!({}))
                }
                other if other.is_object() => other.clone(),
                _ => serde_json::json!({}),
            };
            if !name.is_empty() {
                let id = tc["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("call_{}_{}", idx, uuid::Uuid::new_v4().simple()));
                tool_calls.push(NativeToolCall {
                    id,
                    name,
                    arguments: args_val,
                    thought_signature: None,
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
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    let base = resolve_secret_for_http(ProviderId::OllamaUrl)
        .unwrap_or_else(|| "http://127.0.0.1:11434".to_string());
    let url = format!("{}/api/chat", base.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()?;

    let messages = serialize_openai_messages(system, conversation);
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

    let mut body = serde_json::json!({
        "model": model,
        "messages": messages,
        "stream": false
    });
    if !oa_tools.is_empty() {
        body["tools"] = serde_json::Value::Array(oa_tools);
    }

    let resp = client.post(url).json(&body).send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let err_txt = resp.text().await.unwrap_or_default();
        bail!("Local Ollama error ({}): {}", status, err_txt);
    }
    let json: serde_json::Value = resp.json().await?;
    let msg = &json["message"];
    let text = msg["content"].as_str().unwrap_or("").to_string();
    let mut tool_calls = Vec::new();
    if let Some(arr) = msg["tool_calls"].as_array() {
        for (i, tc) in arr.iter().enumerate() {
            if let Some(name) = tc["function"]["name"].as_str() {
                tool_calls.push(NativeToolCall {
                    id: format!("ollama-tc-{}", i),
                    name: name.to_string(),
                    arguments: tc["function"]["arguments"].clone(),
                    thought_signature: None,
                });
            }
        }
    }
    let in_tok = json["prompt_eval_count"].as_u64().unwrap_or(0);
    let out_tok = json["eval_count"].as_u64().unwrap_or(0);
    Ok(NativeTurnResponse {
        text,
        tool_calls,
        usage: TokenUsage {
            input_tokens: in_tok,
            cached_input_tokens: 0,
            output_tokens: out_tok,
            estimated_cost_usd: 0.0,
        },
        model_used: model.to_string(),
    })
}

async fn call_gemini_json(model: &str, system: &str, prompt: &str) -> Result<(String, TokenUsage)> {
    let api_key = resolve_secret_for_http(ProviderId::Gemini)
        .context("Google Gemini API key not found in Credential Vault.")?;
    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.5")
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
        bail!(
            "Gemini API error ({}): {}",
            resp.status(),
            resp.text().await.unwrap_or_default()
        );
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
        .context("Anthropic API key not found in Credential Vault.")?;
    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.5")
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
        bail!(
            "Anthropic API error ({}): {}",
            resp.status(),
            resp.text().await.unwrap_or_default()
        );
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
            "{} API key not found in Credential Vault.",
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
        .user_agent("Castforge-Native-Rust/3.5")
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
        bail!(
            "{} API error ({}): {}",
            provider.display_name(),
            resp.status(),
            resp.text().await.unwrap_or_default()
        );
    }
    let json: serde_json::Value = resp.json().await?;
    let in_tok = json["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let out_tok = json["usage"]["completion_tokens"].as_u64().unwrap_or(0);
    let raw = json["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("{}");
    let text = strip_think_tags(raw);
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
        bail!(
            "Local Ollama error ({}): {}",
            resp.status(),
            resp.text().await.unwrap_or_default()
        );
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

fn strip_think_tags(raw: &str) -> String {
    if let Some(start) = raw.find("<think>") {
        if let Some(end) = raw.find("</think>") {
            let before = raw[..start].trim();
            let after = raw[end + 8..].trim();
            return format!("{}{}", before, after).trim().to_string();
        }
    }
    raw.trim().to_string()
}

pub fn strip_json_fences(raw: &str) -> String {
    let cleaned = strip_think_tags(raw);
    let trimmed = cleaned.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim().trim_end_matches("```").trim().to_string()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim().trim_end_matches("```").trim().to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_tool_calls_and_results_for_all_provider_formats() {
        let conv = vec![
            ConversationTurn::UserText("Fix calc.rs".into()),
            ConversationTurn::AssistantTurn {
                text: String::new(),
                tool_calls: vec![NativeToolCall {
                    id: "tc_1".into(),
                    name: "read_file_lines".into(),
                    arguments: serde_json::json!({ "path": "src/calc.rs", "start_line": 1 }),
                    thought_signature: Some("sig_abc".into()),
                }],
            },
            ConversationTurn::ToolResults(vec![ToolResultEntry {
                tool_call_id: "tc_1".into(),
                tool_name: "read_file_lines".into(),
                output: "1 | fn add() {}".into(),
            }]),
        ];

        let oa = serialize_openai_messages("sys", &conv);
        assert_eq!(oa.len(), 4);
        assert_eq!(oa[2]["tool_calls"][0]["id"], "tc_1");
        assert_eq!(oa[3]["role"], "tool");
        assert_eq!(oa[3]["tool_call_id"], "tc_1");

        let ant = serialize_anthropic_messages(&conv);
        assert_eq!(ant.len(), 3);
        assert_eq!(ant[1]["content"][0]["type"], "tool_use");
        assert_eq!(ant[2]["content"][0]["type"], "tool_result");
        assert_eq!(ant[2]["content"][0]["tool_use_id"], "tc_1");

        let gem = serialize_gemini_contents(&conv);
        assert_eq!(gem.len(), 3);
        assert_eq!(gem[1]["parts"][0]["functionCall"]["name"], "read_file_lines");
        assert_eq!(gem[1]["parts"][0]["thoughtSignature"], "sig_abc");
        assert_eq!(
            gem[2]["parts"][0]["functionResponse"]["name"],
            "read_file_lines"
        );
    }

    #[test]
    fn strips_think_tags_and_json_fences() {
        let raw = "<think>let me check</think>\n```json\n{\"ok\":true}\n```";
        assert_eq!(strip_json_fences(raw), "{\"ok\":true}");
    }
}
