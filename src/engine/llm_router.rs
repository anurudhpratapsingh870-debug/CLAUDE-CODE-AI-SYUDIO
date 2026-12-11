use crate::engine::audit::{estimate_cost_usd, TokenUsage};
use crate::engine::credentials::{
    record_provider_validation, redact_secrets, resolve_secret_for_http, ProviderId,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::mpsc;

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
    #[serde(default)]
    pub custom_endpoint: Option<String>,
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

#[derive(Debug, Clone)]
pub enum StreamDelta {
    Text(String),
    Reasoning(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageAttachment {
    pub label: String,
    pub mime_type: String,
    pub base64_data: String,
}

/// Provider-neutral multi-turn conversation record that serializes faithfully
/// into OpenAI/NVIDIA `role:"tool"`, Anthropic `tool_use`/`tool_result`, and
/// Gemini `functionCall`/`functionResponse` wire formats (with optional multimodal images).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ConversationTurn {
    UserText(String),
    UserWithImages {
        text: String,
        images: Vec<ImageAttachment>,
    },
    AssistantTurn {
        text: String,
        tool_calls: Vec<NativeToolCall>,
    },
    ToolResults(Vec<ToolResultEntry>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeTurnResponse {
    pub text: String,
    #[serde(default)]
    pub reasoning: String,
    pub tool_calls: Vec<NativeToolCall>,
    pub usage: TokenUsage,
    pub model_used: String,
}

pub fn route_has_credentials(route: &ModelRoute) -> bool {
    route.provider == ProviderId::OllamaUrl || resolve_secret_for_http(route.provider).is_some()
}

pub fn estimated_context_window(model: &str) -> u64 {
    let m = model.to_lowercase();
    if m.contains("gemini") || m.contains("gpt-4.1") {
        1_000_000
    } else if m.contains("claude") {
        200_000
    } else if m.contains("qwen3")
        || m.contains("llama-3.3")
        || m.contains("nemotron")
        || m.contains("qwen2.5")
    {
        131_072
    } else if m.contains("deepseek") {
        65_536
    } else {
        32_768
    }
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
            custom_endpoint: None,
        },
        ModelRoute {
            id: "nvidia-nemotron-3-super-120b".to_string(),
            display_name: "NVIDIA NIM (Nemotron 3 Super 120B)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "nvidia/nemotron-3-super-120b-a12b".to_string(),
            role_specialty: "NVIDIA NIM Flagship Coding & Reasoning".to_string(),
            supports_prompt_cache: false,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "nvidia-nemotron-super-49b".to_string(),
            display_name: "NVIDIA NIM (Llama 3.3 Nemotron Super 49B)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "nvidia/llama-3.3-nemotron-super-49b-v1.5".to_string(),
            role_specialty: "NVIDIA NIM High-Precision Code Reasoning".to_string(),
            supports_prompt_cache: false,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "nvidia-llama-3.3-70b".to_string(),
            display_name: "NVIDIA NIM (Llama 3.3 70B Instruct)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "meta/llama-3.3-70b-instruct".to_string(),
            role_specialty: "NVIDIA NIM Fast Tool-Calling Agent".to_string(),
            supports_prompt_cache: false,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "nvidia-deepseek-r1".to_string(),
            display_name: "NVIDIA NIM (DeepSeek R1)".to_string(),
            provider: ProviderId::Nvidia,
            model_slug: "deepseek-ai/deepseek-r1".to_string(),
            role_specialty: "NVIDIA NIM Deep Reasoning & Audits".to_string(),
            supports_prompt_cache: false,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "gemini-3.5-flash-lite".to_string(),
            display_name: "Gemini 3.5 Flash Lite".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-3.5-flash-lite".to_string(),
            role_specialty: "High-Intelligence Agentic Reasoning & Code Generation".to_string(),
            supports_prompt_cache: true,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "gemini-3.8-flash".to_string(),
            display_name: "Gemini 3.8 Flash".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-3.8-flash".to_string(),
            role_specialty: "High-Intelligence Agentic Reasoning & Software Engineering".to_string(),
            supports_prompt_cache: true,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "gemini-2.5-flash".to_string(),
            display_name: "Gemini 2.5 Flash".to_string(),
            provider: ProviderId::Gemini,
            model_slug: "gemini-2.5-flash".to_string(),
            role_specialty: "Ultra-Low-Latency Patching & Compaction".to_string(),
            supports_prompt_cache: true,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "gpt-4.1".to_string(),
            display_name: "OpenAI GPT-4.1".to_string(),
            provider: ProviderId::OpenAi,
            model_slug: "gpt-4.1".to_string(),
            role_specialty: "Codex-Style Refactoring & Verification".to_string(),
            supports_prompt_cache: true,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "deepseek-reasoner".to_string(),
            display_name: "DeepSeek Reasoner".to_string(),
            provider: ProviderId::DeepSeek,
            model_slug: "deepseek-reasoner".to_string(),
            role_specialty: "Compiler Repair & Formal Security Audit".to_string(),
            supports_prompt_cache: true,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "qwen-coder-plus".to_string(),
            display_name: "Alibaba Qwen Coder Plus".to_string(),
            provider: ProviderId::Qwen,
            model_slug: "qwen-coder-plus".to_string(),
            role_specialty: "Multi-Language Patch Synthesis".to_string(),
            supports_prompt_cache: false,
            custom_endpoint: None,
        },
        ModelRoute {
            id: "castforge-local".to_string(),
            display_name: "Castforge Local Engine".to_string(),
            provider: ProviderId::OllamaUrl,
            model_slug: "Castforge Local Engine".to_string(),
            role_specialty: "Built-In Rust BM25 + Local Analysis & Scaffolding".to_string(),
            supports_prompt_cache: false,
            custom_endpoint: Some("builtin::local".to_string()),
        },
        ModelRoute {
            id: "ollama-qwen-coder".to_string(),
            display_name: "Local Ollama (Qwen2.5-Coder)".to_string(),
            provider: ProviderId::OllamaUrl,
            model_slug: "qwen2.5-coder:14b".to_string(),
            role_specialty: "100% Offline Zero-Cost Local GPU".to_string(),
            supports_prompt_cache: false,
            custom_endpoint: None,
        },
    ]
}

static SHARED_HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();

fn shared_http_client() -> reqwest::Client {
    SHARED_HTTP_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("Castforge-Native-Rust/3.5")
                .http1_only()
                .connect_timeout(Duration::from_secs(15))
                .pool_idle_timeout(Duration::from_secs(30))
                .timeout(Duration::from_secs(180))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone()
}

/// Probes local offline inference servers (Ollama `/api/tags`, LM Studio `:1234/v1/models`,
/// llama.cpp / vLLM `:8080/v1/models`) so offline users immediately see their installed models.
pub async fn discover_local_models() -> Vec<ModelRoute> {
    let mut found = Vec::new();
    let client = shared_http_client();
    let probe_timeout = Duration::from_millis(850);

    let ollama_base = resolve_secret_for_http(ProviderId::OllamaUrl)
        .unwrap_or_else(|| "http://127.0.0.1:11434".to_string())
        .trim_end_matches('/')
        .to_string();

    if ollama_base.ends_with("/v1") {
        let models_url = format!("{}/models", ollama_base);
        if let Ok(resp) = client.get(&models_url).timeout(probe_timeout).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    let chat_ep = format!("{}/chat/completions", ollama_base);
                    found.extend(parse_openai_models_json(&val, "Custom Local", &chat_ep));
                }
            }
        }
    } else {
        let tags_url = format!("{}/api/tags", ollama_base);
        if let Ok(resp) = client.get(&tags_url).timeout(probe_timeout).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    found.extend(parse_ollama_tags_json(&val, &ollama_base));
                }
            }
        }
    }

    for (label, base) in [
        ("LM Studio", "http://127.0.0.1:1234/v1"),
        ("llama.cpp / vLLM", "http://127.0.0.1:8080/v1"),
    ] {
        let url = format!("{}/models", base);
        if let Ok(resp) = client.get(&url).timeout(probe_timeout).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    let chat_ep = format!("{}/chat/completions", base);
                    found.extend(parse_openai_models_json(&val, label, &chat_ep));
                }
            }
        }
    }

    found
}

pub fn parse_ollama_tags_json(json: &serde_json::Value, base_url: &str) -> Vec<ModelRoute> {
    let mut routes = Vec::new();
    let Some(arr) = json["models"].as_array() else {
        return routes;
    };
    for m in arr {
        let Some(name) = m["name"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let param_sz = m["details"]["parameter_size"].as_str().unwrap_or("");
        let display = if param_sz.is_empty() {
            format!("Offline Ollama: {}", name)
        } else {
            format!("Offline Ollama: {} ({})", name, param_sz)
        };
        routes.push(ModelRoute {
            id: format!("local-ollama-{}", name),
            display_name: display,
            provider: ProviderId::OllamaUrl,
            model_slug: name.to_string(),
            role_specialty: format!("Detected local Ollama at {}", base_url),
            supports_prompt_cache: false,
            custom_endpoint: Some(format!("ollama::{}", base_url.trim_end_matches('/'))),
        });
    }
    routes
}

pub fn parse_openai_models_json(
    json: &serde_json::Value,
    server_label: &str,
    chat_completions_url: &str,
) -> Vec<ModelRoute> {
    let mut routes = Vec::new();
    let Some(arr) = json["data"].as_array() else {
        return routes;
    };
    for m in arr {
        let Some(id) = m["id"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        routes.push(ModelRoute {
            id: format!("local-{}-{}", server_label.to_lowercase().replace(' ', "-"), id),
            display_name: format!("Offline {}: {}", server_label, id),
            provider: ProviderId::OllamaUrl,
            model_slug: id.to_string(),
            role_specialty: format!("Detected local OpenAI-compatible ({})", server_label),
            supports_prompt_cache: false,
            custom_endpoint: Some(format!("openai::{}", chat_completions_url)),
        });
    }
    routes
}

pub fn is_chat_coding_cloud_model(id: &str) -> bool {
    let low = id.to_lowercase();
    if low.is_empty() {
        return false;
    }
    const EXCLUDE: &[&str] = &[
        "embed", "rerank", "bge-", "nv-embed", "neva", "kosmos", "paligemma",
        "deplot", "vila", "guard", "safety", "shield", "parse", "ocr", "whisper",
        "tts", "dall-e", "moderation", "audio", "realtime", "sora", "image",
    ];
    !EXCLUDE.iter().any(|kw| low.contains(kw))
}

pub fn parse_cloud_models_json(
    json: &serde_json::Value,
    provider: ProviderId,
    limit: usize,
) -> Vec<ModelRoute> {
    let mut routes = Vec::new();
    let Some(arr) = json["data"].as_array() else {
        return routes;
    };

    let mut ranked: Vec<(i32, String)> = arr
        .iter()
        .filter_map(|m| m["id"].as_str())
        .filter(|id| is_chat_coding_cloud_model(id))
        .map(|id| {
            let low = id.to_lowercase();
            let mut priority = 10;
            if low.contains("coder") || low.contains("codestral") || low.contains("deepseek") {
                priority += 50;
            }
            if low.contains("qwen3") || low.contains("llama-3.3") || low.contains("nemotron") || low.contains("gpt-4.1") {
                priority += 40;
            }
            if low.contains("instruct") || low.contains("chat") || low.contains("r1") {
                priority += 15;
            }
            (priority, id.to_string())
        })
        .collect();

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    for (_prio, slug) in ranked.into_iter().take(limit) {
        routes.push(ModelRoute {
            id: format!(
                "cloud-{}-{}",
                provider.display_name().to_lowercase().replace(' ', "-"),
                slug
            ),
            display_name: format!("{} ({})", provider.display_name(), slug),
            provider,
            model_slug: slug,
            role_specialty: format!("Live discovered from {} /v1/models", provider.display_name()),
            supports_prompt_cache: !matches!(provider, ProviderId::Nvidia | ProviderId::Qwen),
            custom_endpoint: None,
        });
    }
    routes
}

/// Queries live `/models` catalogs for ALL configured cloud API keys
/// (NVIDIA NIM, OpenAI, DeepSeek, Anthropic, Google Gemini)
/// so deprecated slugs never strand the user with HTTP 404/410 errors.
pub async fn discover_live_cloud_models() -> Vec<ModelRoute> {
    let mut found = Vec::new();
    let client = shared_http_client();
    let req_timeout = Duration::from_secs(6);

    let targets = [
        (ProviderId::Nvidia, "https://integrate.api.nvidia.com/v1/models", 25usize),
        (ProviderId::OpenAi, "https://api.openai.com/v1/models", 15usize),
        (ProviderId::DeepSeek, "https://api.deepseek.com/models", 8usize),
    ];

    for (prov, url, limit) in targets {
        let Some(key) = resolve_secret_for_http(prov) else {
            continue;
        };
        if let Ok(resp) = client.get(url).timeout(req_timeout).bearer_auth(key).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    found.extend(parse_cloud_models_json(&val, prov, limit));
                }
            }
        }
    }

    // Anthropic live `/v1/models`
    if let Some(key) = resolve_secret_for_http(ProviderId::Anthropic) {
        if let Ok(resp) = client
            .get("https://api.anthropic.com/v1/models")
            .timeout(req_timeout)
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    found.extend(parse_cloud_models_json(&val, ProviderId::Anthropic, 12));
                }
            }
        }
    }

    // Google Gemini live `/v1beta/models`
    if let Some(key) = resolve_secret_for_http(ProviderId::Gemini) {
        if let Ok(resp) = client
            .get("https://generativelanguage.googleapis.com/v1beta/models")
            .timeout(req_timeout)
            .header("x-goog-api-key", key)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    if let Some(arr) = val["models"].as_array() {
                        for m in arr.iter().take(20) {
                            let raw_name = m["name"].as_str().unwrap_or("");
                            let slug = raw_name.strip_prefix("models/").unwrap_or(raw_name);
                            let supports_gen = m["supportedGenerationMethods"]
                                .as_array()
                                .map(|methods| {
                                    methods
                                        .iter()
                                        .any(|v| v.as_str() == Some("generateContent"))
                                })
                                .unwrap_or(true);
                            if supports_gen
                                && !slug.is_empty()
                                && is_chat_coding_cloud_model(slug)
                            {
                                let display = m["displayName"]
                                    .as_str()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(slug);
                                found.push(ModelRoute {
                                    id: format!("cloud-gemini-{}", slug),
                                    display_name: format!("Google Gemini ({})", display),
                                    provider: ProviderId::Gemini,
                                    model_slug: slug.to_string(),
                                    role_specialty: "Live discovered from Gemini /v1beta/models"
                                        .to_string(),
                                    supports_prompt_cache: true,
                                    custom_endpoint: None,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    found
}

/// Returns the exact requested route (applying only same-provider retired-slug migration).
/// NEVER silently falls back across cloud providers when the selected provider lacks a key.
pub fn resolve_route_with_fallback(preferred: &ModelRoute) -> ModelRoute {
    // Guard against legacy persisted EOL NVIDIA slugs from older workbench_state.json
    // while strictly staying on ProviderId::Nvidia.
    if preferred.provider == ProviderId::Nvidia
        && matches!(
            preferred.model_slug.as_str(),
            "qwen/qwen2.5-coder-32b-instruct" | "qwen/qwen3-coder-480b-a35b-instruct"
        )
    {
        return default_model_routes()
            .into_iter()
            .find(|r| r.id == "nvidia-llama-3.3-70b")
            .unwrap_or_else(|| preferred.clone());
    }
    preferred.clone()
}

/// Sends a lightweight live verification ping to validate ONLY the selected provider key & model.
pub async fn ping_model_route(route: &ModelRoute) -> Result<String> {
    if route.provider != ProviderId::OllamaUrl && resolve_secret_for_http(route.provider).is_none() {
        let msg = format!(
            "{} has no saved or unlocked API key. Save a provider API key (not an account password) in Customize -> Keys & Vault before testing.",
            route.provider.display_name()
        );
        bail!("{}", msg);
    }
    let conv = vec![ConversationTurn::UserText(
        "Reply with the single word READY.".to_string(),
    )];
    match call_provider_with_tools(
        route,
        "You are a connectivity verification probe. Reply briefly.",
        &conv,
        &[],
    )
    .await
    {
        Ok(resp) => {
            record_provider_validation(
                route.provider,
                true,
                Some(200),
                None,
                Some(resp.model_used.clone()),
            );
            Ok(format!(
                "{} ({}) validated: {} [{} in / {} out tok]",
                route.provider.display_name(),
                resp.model_used,
                resp.text.trim(),
                resp.usage.input_tokens,
                resp.usage.output_tokens
            ))
        }
        Err(err) => {
            let clean = redact_secrets(&err.to_string());
            let status_code = if clean.contains("(401)") {
                Some(401)
            } else if clean.contains("(403)") {
                Some(403)
            } else if clean.contains("(404)") {
                Some(404)
            } else if clean.contains("(429)") {
                Some(429)
            } else {
                None
            };
            record_provider_validation(
                route.provider,
                false,
                status_code,
                Some(clean.clone()),
                Some(route.model_slug.clone()),
            );
            bail!("{}", clean);
        }
    }
}

pub async fn call_provider_with_tools(
    preferred_route: &ModelRoute,
    system_instruction: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
) -> Result<NativeTurnResponse> {
    call_provider_with_tools_stream(preferred_route, system_instruction, conversation, tools, None)
        .await
}

/// Dispatches a live streaming multi-provider tool-calling turn (`StreamDelta` tokens/reasoning)
/// across Anthropic, Gemini, OpenAI, NVIDIA NIM, DeepSeek, Qwen, and offline Ollama/LM Studio.
pub async fn call_provider_with_tools_stream(
    preferred_route: &ModelRoute,
    system_instruction: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
    stream_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
) -> Result<NativeTurnResponse> {
    let route = resolve_route_with_fallback(preferred_route);
    match route.provider {
        ProviderId::Gemini => {
            call_gemini_native_tools_stream(
                &route.model_slug,
                system_instruction,
                conversation,
                tools,
                stream_tx,
            )
            .await
        }
        ProviderId::Anthropic => {
            call_anthropic_native_tools_stream(
                &route.model_slug,
                system_instruction,
                conversation,
                tools,
                stream_tx,
            )
            .await
        }
        ProviderId::OpenAi | ProviderId::DeepSeek | ProviderId::Qwen | ProviderId::Nvidia => {
            call_openai_native_tools_stream(
                route.provider,
                None,
                &route.model_slug,
                system_instruction,
                conversation,
                tools,
                stream_tx,
            )
            .await
        }
        ProviderId::OllamaUrl => {
            if let Some(ep) = route.custom_endpoint.as_deref() {
                if let Some(oa_url) = ep.strip_prefix("openai::") {
                    return call_openai_native_tools_stream(
                        ProviderId::OllamaUrl,
                        Some(oa_url),
                        &route.model_slug,
                        system_instruction,
                        conversation,
                        tools,
                        stream_tx,
                    )
                    .await;
                }
                if let Some(ol_base) = ep.strip_prefix("ollama::") {
                    return call_ollama_tools_stream(
                        Some(ol_base),
                        &route.model_slug,
                        system_instruction,
                        conversation,
                        tools,
                        stream_tx,
                    )
                    .await;
                }
            }
            let configured = resolve_secret_for_http(ProviderId::OllamaUrl)
                .unwrap_or_else(|| "http://127.0.0.1:11434".to_string());
            let trimmed = configured.trim().trim_end_matches('/');
            if trimmed.ends_with("/v1") || trimmed.ends_with("/v1/chat/completions") {
                let chat_url = if trimmed.ends_with("/chat/completions") {
                    trimmed.to_string()
                } else {
                    format!("{}/chat/completions", trimmed)
                };
                call_openai_native_tools_stream(
                    ProviderId::OllamaUrl,
                    Some(&chat_url),
                    &route.model_slug,
                    system_instruction,
                    conversation,
                    tools,
                    stream_tx,
                )
                .await
            } else {
                call_ollama_tools_stream(
                    Some(trimmed),
                    &route.model_slug,
                    system_instruction,
                    conversation,
                    tools,
                    stream_tx,
                )
                .await
            }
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

/// Stateful streaming filter separating `<think>...</think>` blocks from visible assistant text.
#[derive(Default)]
struct ThinkTagStreamFilter {
    in_think: bool,
    pending: String,
}

impl ThinkTagStreamFilter {
    fn push(&mut self, chunk: &str, out_text: &mut String, out_reason: &mut String, stream_tx: Option<&mpsc::UnboundedSender<StreamDelta>>) {
        self.pending.push_str(chunk);
        loop {
            if self.in_think {
                if let Some(end_idx) = self.pending.find("</think>") {
                    let r = &self.pending[..end_idx];
                    if !r.is_empty() {
                        out_reason.push_str(r);
                        if let Some(tx) = stream_tx {
                            let _ = tx.send(StreamDelta::Reasoning(r.to_string()));
                        }
                    }
                    self.pending.drain(..end_idx + "</think>".len());
                    self.in_think = false;
                } else {
                    let safe = self.pending.len().saturating_sub("</think>".len());
                    if safe > 0 && self.pending.is_char_boundary(safe) {
                        let r: String = self.pending.drain(..safe).collect();
                        out_reason.push_str(&r);
                        if let Some(tx) = stream_tx {
                            let _ = tx.send(StreamDelta::Reasoning(r));
                        }
                    }
                    break;
                }
            } else if let Some(start_idx) = self.pending.find("<think>") {
                let t = &self.pending[..start_idx];
                if !t.is_empty() {
                    out_text.push_str(t);
                    if let Some(tx) = stream_tx {
                        let _ = tx.send(StreamDelta::Text(t.to_string()));
                    }
                }
                self.pending.drain(..start_idx + "<think>".len());
                self.in_think = true;
            } else {
                let safe = self.pending.len().saturating_sub("<think>".len());
                if safe > 0 && self.pending.is_char_boundary(safe) {
                    let t: String = self.pending.drain(..safe).collect();
                    out_text.push_str(&t);
                    if let Some(tx) = stream_tx {
                        let _ = tx.send(StreamDelta::Text(t));
                    }
                }
                break;
            }
        }
    }

    fn flush(&mut self, out_text: &mut String, out_reason: &mut String, stream_tx: Option<&mpsc::UnboundedSender<StreamDelta>>) {
        if self.pending.is_empty() {
            return;
        }
        let rem = std::mem::take(&mut self.pending);
        if self.in_think {
            out_reason.push_str(&rem);
            if let Some(tx) = stream_tx {
                let _ = tx.send(StreamDelta::Reasoning(rem));
            }
        } else {
            out_text.push_str(&rem);
            if let Some(tx) = stream_tx {
                let _ = tx.send(StreamDelta::Text(rem));
            }
        }
    }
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
            ConversationTurn::UserWithImages { text, images } => {
                let mut parts = vec![serde_json::json!({ "text": text })];
                for img in images {
                    parts.push(serde_json::json!({
                        "inlineData": {
                            "mimeType": img.mime_type,
                            "data": img.base64_data
                        }
                    }));
                }
                contents.push(serde_json::json!({
                    "role": "user",
                    "parts": parts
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
            ConversationTurn::UserWithImages { text, images } => {
                let mut blocks: Vec<serde_json::Value> = images
                    .iter()
                    .map(|img| {
                        serde_json::json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": img.mime_type,
                                "data": img.base64_data
                            }
                        })
                    })
                    .collect();
                blocks.push(serde_json::json!({
                    "type": "text",
                    "text": text
                }));
                messages.push(serde_json::json!({
                    "role": "user",
                    "content": blocks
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
            ConversationTurn::UserWithImages { text, images } => {
                let mut content = vec![serde_json::json!({ "type": "text", "text": text })];
                for img in images {
                    content.push(serde_json::json!({
                        "type": "image_url",
                        "image_url": {
                            "url": format!("data:{};base64,{}", img.mime_type, img.base64_data)
                        }
                    }));
                }
                messages.push(serde_json::json!({
                    "role": "user",
                    "content": content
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

fn is_stream_eof_decode_error(err: &reqwest::Error) -> bool {
    let msg = err.to_string().to_lowercase();
    err.is_decode()
        || err.is_body()
        || msg.contains("error decoding response body")
        || msg.contains("unexpected eof")
        || msg.contains("incomplete")
        || msg.contains("chunk")
}

async fn drain_byte_lines<F>(
    resp: &mut reqwest::Response,
    done_seen: &mut bool,
    has_events: &mut bool,
    mut on_line: F,
) -> Result<()>
where
    F: FnMut(&str, &mut bool, &mut bool),
{
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                buf.extend_from_slice(&chunk);
                while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    on_line(line.trim_end_matches(['\r', '\n']), done_seen, has_events);
                }
            }
            Ok(None) => break,
            Err(e) => {
                if !buf.is_empty() {
                    let line = String::from_utf8_lossy(&buf);
                    on_line(line.trim_end_matches(['\r', '\n']), done_seen, has_events);
                    buf.clear();
                }
                if *done_seen || (*has_events && is_stream_eof_decode_error(&e)) {
                    return Ok(());
                }
                return Err(e.into());
            }
        }
    }
    if !buf.is_empty() {
        let line = String::from_utf8_lossy(&buf);
        on_line(line.trim_end_matches(['\r', '\n']), done_seen, has_events);
    }
    Ok(())
}

fn is_transient_http_status(code: u16) -> bool {
    matches!(code, 408 | 429 | 500 | 502 | 503 | 504)
}

pub fn classify_provider_error(status: u16, provider: &str, model: &str, body: &str) -> String {
    let hint = match status {
        401 | 403 => "API key invalid or unauthorized — open Customize -> Keys & Vault to verify.",
        404 | 410 => "Model endpoint retired or slug not found — click Refresh Live Cloud Models or switch model.",
        429 => "Rate limit / quota reached — wait briefly or switch provider route.",
        500 | 502 | 503 | 504 => "Upstream gateway transient error — please retry.",
        _ => "Request rejected by provider.",
    };
    let scrubbed = redact_secrets(body.trim());
    let snippet: String = scrubbed.chars().take(280).collect();
    format!(
        "{} API error ({}) on '{}': {} [{}]",
        provider, status, model, hint, snippet
    )
}

pub fn parse_tool_args_tolerant(raw: &str) -> serde_json::Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return serde_json::json!({});
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let serde_json::Value::String(ref inner) = val {
            if let Ok(parsed_inner) = serde_json::from_str::<serde_json::Value>(inner.trim()) {
                return parsed_inner;
            }
        }
        return val;
    }
    // Strip markdown code fences if a local model wrapped arguments in ```json ... ```
    let unfenced = strip_json_fences(trimmed);
    serde_json::from_str(&unfenced).unwrap_or_else(|_| serde_json::json!({}))
}

async fn call_gemini_native_tools_stream(
    model: &str,
    system: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
    stream_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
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

    let client = shared_http_client();
    let req_timeout = Duration::from_secs(120);

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?alt=sse",
        model
    );
    let mut resp = None;
    for attempt in 0..2 {
        match client
            .post(&url)
            .timeout(req_timeout)
            .header("x-goog-api-key", &api_key)
            .json(&body)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => {
                resp = Some(r);
                break;
            }
            Ok(r) => {
                let status = r.status();
                let text = r.text().await.unwrap_or_default();
                if is_transient_http_status(status.as_u16()) && attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    continue;
                }
                bail!("{}", classify_provider_error(status.as_u16(), "Gemini", model, &text));
            }
            Err(e) => {
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    continue;
                }
                return Err(e.into());
            }
        }
    }
    let mut resp = resp.context("Gemini request did not produce a response")?;

    let mut text_out = String::new();
    let mut reasoning_out = String::new();
    let mut tool_calls = Vec::new();
    let mut in_tok = 0u64;
    let mut cached_tok = 0u64;
    let mut out_tok = 0u64;
    let mut done_seen = false;
    let mut has_events = false;

    let stream_res = drain_byte_lines(&mut resp, &mut done_seen, &mut has_events, |line, done_seen, has_events| {
        let Some(data) = line.strip_prefix("data:") else {
            return;
        };
        let payload = data.trim();
        if payload == "[DONE]" {
            *done_seen = true;
            return;
        }
        if payload.is_empty() {
            return;
        }
        let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) else {
            return;
        };
        *has_events = true;
        if let Some(parts) = json["candidates"][0]["content"]["parts"].as_array() {
            for (idx, part) in parts.iter().enumerate() {
                if let Some(t) = part["text"].as_str() {
                    if !t.is_empty() {
                        if part["thought"].as_bool() == Some(true) {
                            reasoning_out.push_str(t);
                            if let Some(tx) = &stream_tx {
                                let _ = tx.send(StreamDelta::Reasoning(t.to_string()));
                            }
                        } else {
                            text_out.push_str(t);
                            if let Some(tx) = &stream_tx {
                                let _ = tx.send(StreamDelta::Text(t.to_string()));
                            }
                        }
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
        if let Some(um) = json.get("usageMetadata") {
            if let Some(v) = um["promptTokenCount"].as_u64() {
                in_tok = v;
            }
            if let Some(v) = um["cachedContentTokenCount"].as_u64() {
                cached_tok = v;
            }
            if let Some(v) = um["candidatesTokenCount"].as_u64() {
                out_tok = v;
            }
        }
    })
    .await;

    if let Err(stream_err) = stream_res {
        if !text_out.is_empty() || !reasoning_out.is_empty() || !tool_calls.is_empty() {
            return Ok(NativeTurnResponse {
                text: text_out,
                reasoning: reasoning_out,
                tool_calls,
                usage: TokenUsage {
                    input_tokens: in_tok,
                    cached_input_tokens: cached_tok,
                    output_tokens: out_tok,
                    estimated_cost_usd: estimate_cost_usd(model, in_tok, cached_tok, out_tok),
                },
                model_used: model.to_string(),
            });
        }
        // Fallback to non-streaming `:generateContent` JSON endpoint
        let non_stream_url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
            model
        );
        let fb_resp = client
            .post(&non_stream_url)
            .timeout(req_timeout)
            .header("x-goog-api-key", &api_key)
            .json(&body)
            .send()
            .await
            .map_err(|_| stream_err)?;
        if !fb_resp.status().is_success() {
            let status = fb_resp.status();
            let err_t = fb_resp.text().await.unwrap_or_default();
            bail!("{}", classify_provider_error(status.as_u16(), "Gemini", model, &err_t));
        }
        let fb_bytes = fb_resp.bytes().await?;
        let fb_json: serde_json::Value = serde_json::from_slice(&fb_bytes)?;
        if let Some(parts) = fb_json["candidates"][0]["content"]["parts"].as_array() {
            for (idx, part) in parts.iter().enumerate() {
                if let Some(t) = part["text"].as_str() {
                    if !t.is_empty() {
                        if part["thought"].as_bool() == Some(true) {
                            reasoning_out.push_str(t);
                            if let Some(tx) = &stream_tx {
                                let _ = tx.send(StreamDelta::Reasoning(t.to_string()));
                            }
                        } else {
                            text_out.push_str(t);
                            if let Some(tx) = &stream_tx {
                                let _ = tx.send(StreamDelta::Text(t.to_string()));
                            }
                        }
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
        if let Some(um) = fb_json.get("usageMetadata") {
            in_tok = um["promptTokenCount"].as_u64().unwrap_or(in_tok);
            cached_tok = um["cachedContentTokenCount"].as_u64().unwrap_or(cached_tok);
            out_tok = um["candidatesTokenCount"].as_u64().unwrap_or(out_tok);
        }
    }

    Ok(NativeTurnResponse {
        text: text_out,
        reasoning: reasoning_out,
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

async fn call_anthropic_native_tools_stream(
    model: &str,
    system: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
    stream_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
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
        "stream": true,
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

    let client = shared_http_client();
    let req_timeout = Duration::from_secs(120);

    let mut resp = None;
    for attempt in 0..2 {
        match client
            .post("https://api.anthropic.com/v1/messages")
            .timeout(req_timeout)
            .header("x-api-key", &api_key)
            .header("anthropic-version", "2023-06-01")
            .header("anthropic-beta", "prompt-caching-2024-07-31")
            .json(&body)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => {
                resp = Some(r);
                break;
            }
            Ok(r) => {
                let status = r.status();
                let text = r.text().await.unwrap_or_default();
                if is_transient_http_status(status.as_u16()) && attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    continue;
                }
                bail!("{}", classify_provider_error(status.as_u16(), "Anthropic", model, &text));
            }
            Err(e) => {
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    continue;
                }
                return Err(e.into());
            }
        }
    }
    let mut resp = resp.context("Anthropic request did not produce a response")?;

    struct PendingBlock {
        id: String,
        name: String,
        json_buf: String,
    }
    let mut text_out = String::new();
    let mut reasoning_out = String::new();
    let mut tool_blocks: BTreeMap<usize, PendingBlock> = BTreeMap::new();
    let mut in_tok = 0u64;
    let mut cached_tok = 0u64;
    let mut out_tok = 0u64;
    let mut done_seen = false;
    let mut has_events = false;

    let stream_res = drain_byte_lines(&mut resp, &mut done_seen, &mut has_events, |line, done_seen, has_events| {
        let Some(data) = line.strip_prefix("data:") else {
            return;
        };
        let payload = data.trim();
        if payload == "[DONE]" {
            *done_seen = true;
            return;
        }
        if payload.is_empty() {
            return;
        }
        let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) else {
            return;
        };
        *has_events = true;
        match json["type"].as_str() {
            Some("message_start") => {
                if let Some(u) = json["message"].get("usage") {
                    in_tok = u["input_tokens"].as_u64().unwrap_or(in_tok);
                    cached_tok = u["cache_read_input_tokens"].as_u64().unwrap_or(cached_tok);
                }
            }
            Some("message_stop") => {
                *done_seen = true;
            }
            Some("content_block_start") => {
                let idx = json["index"].as_u64().unwrap_or(0) as usize;
                let cb = &json["content_block"];
                if cb["type"].as_str() == Some("tool_use") {
                    tool_blocks.insert(
                        idx,
                        PendingBlock {
                            id: cb["id"].as_str().unwrap_or("claude-tc").to_string(),
                            name: cb["name"].as_str().unwrap_or("").to_string(),
                            json_buf: String::new(),
                        },
                    );
                }
            }
            Some("content_block_delta") => {
                let idx = json["index"].as_u64().unwrap_or(0) as usize;
                let delta = &json["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        if let Some(t) = delta["text"].as_str() {
                            text_out.push_str(t);
                            if let Some(tx) = &stream_tx {
                                let _ = tx.send(StreamDelta::Text(t.to_string()));
                            }
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(t) = delta["thinking"].as_str() {
                            reasoning_out.push_str(t);
                            if let Some(tx) = &stream_tx {
                                let _ = tx.send(StreamDelta::Reasoning(t.to_string()));
                            }
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(part) = delta["partial_json"].as_str() {
                            if let Some(b) = tool_blocks.get_mut(&idx) {
                                b.json_buf.push_str(part);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some("message_delta") => {
                if let Some(v) = json["usage"]["output_tokens"].as_u64() {
                    out_tok = v;
                }
            }
            _ => {}
        }
    })
    .await;

    let mut tool_calls = Vec::new();
    for (_idx, b) in tool_blocks {
        if !b.name.is_empty() {
            let args = parse_tool_args_tolerant(&b.json_buf);
            tool_calls.push(NativeToolCall {
                id: b.id,
                name: b.name,
                arguments: args,
                thought_signature: None,
            });
        }
    }

    if let Err(stream_err) = stream_res {
        if text_out.is_empty() && reasoning_out.is_empty() && tool_calls.is_empty() {
            body["stream"] = serde_json::Value::Bool(false);
            let fb_resp = client
                .post("https://api.anthropic.com/v1/messages")
                .timeout(req_timeout)
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01")
                .header("anthropic-beta", "prompt-caching-2024-07-31")
                .json(&body)
                .send()
                .await
                .map_err(|_| stream_err)?;
            if !fb_resp.status().is_success() {
                let status = fb_resp.status();
                let err_t = fb_resp.text().await.unwrap_or_default();
                bail!("{}", classify_provider_error(status.as_u16(), "Anthropic", model, &err_t));
            }
            let fb_bytes = fb_resp.bytes().await?;
            let fb_json: serde_json::Value = serde_json::from_slice(&fb_bytes)?;
            if let Some(blocks) = fb_json["content"].as_array() {
                for block in blocks {
                    match block["type"].as_str() {
                        Some("text") => {
                            if let Some(t) = block["text"].as_str() {
                                text_out.push_str(t);
                                if let Some(tx) = &stream_tx {
                                    let _ = tx.send(StreamDelta::Text(t.to_string()));
                                }
                            }
                        }
                        Some("thinking") => {
                            if let Some(t) = block["thinking"].as_str() {
                                reasoning_out.push_str(t);
                                if let Some(tx) = &stream_tx {
                                    let _ = tx.send(StreamDelta::Reasoning(t.to_string()));
                                }
                            }
                        }
                        Some("tool_use") => {
                            if let Some(name) = block["name"].as_str() {
                                tool_calls.push(NativeToolCall {
                                    id: block["id"].as_str().unwrap_or("claude-tc").to_string(),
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
            in_tok = fb_json["usage"]["input_tokens"].as_u64().unwrap_or(in_tok);
            cached_tok = fb_json["usage"]["cache_read_input_tokens"].as_u64().unwrap_or(cached_tok);
            out_tok = fb_json["usage"]["output_tokens"].as_u64().unwrap_or(out_tok);
        }
    }

    Ok(NativeTurnResponse {
        text: text_out,
        reasoning: reasoning_out,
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

async fn call_openai_native_tools_stream(
    provider: ProviderId,
    endpoint_override: Option<&str>,
    model: &str,
    system: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
    stream_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
) -> Result<NativeTurnResponse> {
    let api_key = if provider == ProviderId::OllamaUrl {
        resolve_secret_for_http(ProviderId::OllamaUrl).unwrap_or_else(|| "local-none".to_string())
    } else {
        resolve_secret_for_http(provider).with_context(|| {
            format!(
                "{} API key not found in Credential Vault (unlock 4-digit PIN or add key in Settings).",
                provider.display_name()
            )
        })?
    };

    let endpoint = endpoint_override.unwrap_or(match provider {
        ProviderId::OpenAi => "https://api.openai.com/v1/chat/completions",
        ProviderId::DeepSeek => "https://api.deepseek.com/chat/completions",
        ProviderId::Qwen => "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions",
        ProviderId::Nvidia => "https://integrate.api.nvidia.com/v1/chat/completions",
        _ => "https://api.openai.com/v1/chat/completions",
    });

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
    let client = shared_http_client();
    let req_timeout = Duration::from_secs(120);

    let mut active_model = model.to_string();
    let mut include_stream_usage = !matches!(provider, ProviderId::OllamaUrl);
    let mut attempted_model_recovery = false;
    let mut transient_attempts = 0u8;

    let mut resp = loop {
        let mut body = serde_json::json!({
            "model": active_model,
            "messages": messages,
            "stream": true,
        });
        if include_stream_usage {
            body["stream_options"] = serde_json::json!({ "include_usage": true });
        }
        if !oa_tools.is_empty() {
            body["tools"] = serde_json::Value::Array(oa_tools.clone());
            body["tool_choice"] = serde_json::Value::String("auto".to_string());
        }

        let mut req = client.post(endpoint).timeout(req_timeout).json(&body);
        if !api_key.is_empty() && api_key != "local-none" {
            req = req.bearer_auth(&api_key);
        }
        let candidate_resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                if transient_attempts < 1 {
                    transient_attempts += 1;
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    continue;
                }
                return Err(e.into());
            }
        };
        let status = candidate_resp.status();
        if status.is_success() {
            break candidate_resp;
        }

        let err_text = candidate_resp.text().await.unwrap_or_default();
        // 1. Some OpenAI-compatible gateways reject stream_options with 400/422: retry once without it.
        if include_stream_usage && (status.as_u16() == 400 || status.as_u16() == 422) {
            let lower = err_text.to_lowercase();
            if lower.contains("stream_options") || lower.contains("include_usage") {
                include_stream_usage = false;
                continue;
            }
        }
        // 2. Transient HTTP 429/502/503/504 backoff retry
        if is_transient_http_status(status.as_u16()) && transient_attempts < 1 {
            transient_attempts += 1;
            tokio::time::sleep(Duration::from_millis(750)).await;
            continue;
        }
        // 3. If NVIDIA NIM / OpenAI returns 410 Gone or 404 for a deprecated/retired model slug,
        // auto-recover once using a live active model from `/v1/models` (or safe fallback).
        if !attempted_model_recovery
            && matches!(provider, ProviderId::Nvidia | ProviderId::OpenAi)
            && (status.as_u16() == 410 || status.as_u16() == 404)
        {
            attempted_model_recovery = true;
            let models_url = if provider == ProviderId::Nvidia {
                "https://integrate.api.nvidia.com/v1/models"
            } else {
                "https://api.openai.com/v1/models"
            };
            let live_fallback = if let Ok(cat_resp) = client
                .get(models_url)
                .timeout(Duration::from_secs(8))
                .bearer_auth(&api_key)
                .send()
                .await
            {
                if cat_resp.status().is_success() {
                    cat_resp
                        .json::<serde_json::Value>()
                        .await
                        .ok()
                        .and_then(|v| {
                            parse_cloud_models_json(&v, provider, 8)
                                .into_iter()
                                .find(|r| r.model_slug != active_model)
                                .map(|r| r.model_slug)
                        })
                } else {
                    None
                }
            } else {
                None
            };
            let default_slug = if provider == ProviderId::Nvidia {
                "meta/llama-3.3-70b-instruct"
            } else {
                "gpt-4.1"
            };
            let next_slug = live_fallback.unwrap_or_else(|| default_slug.to_string());
            if next_slug != active_model {
                active_model = next_slug;
                continue;
            }
        }
        bail!(
            "{}",
            classify_provider_error(status.as_u16(), provider.display_name(), &active_model, &err_text)
        );
    };

    struct PendingCall {
        id: String,
        name: String,
        args_buf: String,
    }
    let mut filter = ThinkTagStreamFilter::default();
    let mut text_out = String::new();
    let mut reasoning_out = String::new();
    let mut pending_calls: BTreeMap<usize, PendingCall> = BTreeMap::new();
    let mut in_tok = 0u64;
    let mut cached_tok = 0u64;
    let mut out_tok = 0u64;
    let mut done_seen = false;
    let mut has_events = false;

    let stream_res = drain_byte_lines(&mut resp, &mut done_seen, &mut has_events, |line, done_seen, has_events| {
        let payload = if let Some(d) = line.strip_prefix("data:") {
            d.trim()
        } else if line.trim_start().starts_with('{') {
            // Non-streaming JSON fallback if a local server ignores stream:true
            line.trim()
        } else {
            return;
        };
        if payload == "[DONE]" {
            *done_seen = true;
            return;
        }
        if payload.is_empty() {
            return;
        }
        let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) else {
            return;
        };
        *has_events = true;

        if let Some(u) = json.get("usage").filter(|v| v.is_object()) {
            in_tok = u["prompt_tokens"].as_u64().unwrap_or(in_tok);
            cached_tok = u["prompt_tokens_details"]["cached_tokens"]
                .as_u64()
                .unwrap_or(cached_tok);
            out_tok = u["completion_tokens"].as_u64().unwrap_or(out_tok);
        }

        let choice = &json["choices"][0];
        let delta = if choice.get("delta").is_some() {
            &choice["delta"]
        } else {
            &choice["message"]
        };

        if let Some(r) = delta["reasoning_content"]
            .as_str()
            .or_else(|| delta["reasoning"].as_str())
        {
            if !r.is_empty() {
                reasoning_out.push_str(r);
                if let Some(tx) = &stream_tx {
                    let _ = tx.send(StreamDelta::Reasoning(r.to_string()));
                }
            }
        }

        if let Some(c) = delta["content"].as_str() {
            if !c.is_empty() {
                filter.push(c, &mut text_out, &mut reasoning_out, stream_tx.as_ref());
            }
        }

        if let Some(tc_arr) = delta["tool_calls"].as_array() {
            for (fallback_idx, tc) in tc_arr.iter().enumerate() {
                let idx = tc["index"].as_u64().unwrap_or(fallback_idx as u64) as usize;
                let entry = pending_calls.entry(idx).or_insert_with(|| PendingCall {
                    id: String::new(),
                    name: String::new(),
                    args_buf: String::new(),
                });
                if let Some(id) = tc["id"].as_str().filter(|s| !s.is_empty()) {
                    entry.id = id.to_string();
                }
                if let Some(name) = tc["function"]["name"].as_str().filter(|s| !s.is_empty()) {
                    entry.name.push_str(name);
                }
                match &tc["function"]["arguments"] {
                    serde_json::Value::String(s) => entry.args_buf.push_str(s),
                    obj if obj.is_object() => {
                        entry.args_buf = obj.to_string();
                    }
                    _ => {}
                }
            }
        }
    })
    .await;

    filter.flush(&mut text_out, &mut reasoning_out, stream_tx.as_ref());

    let mut tool_calls = Vec::new();
    for (idx, pc) in pending_calls {
        if !pc.name.is_empty() {
            let id = if pc.id.is_empty() {
                format!("call_{}_{}", idx, uuid::Uuid::new_v4().simple())
            } else {
                pc.id
            };
            let args_val = parse_tool_args_tolerant(&pc.args_buf);
            tool_calls.push(NativeToolCall {
                id,
                name: pc.name,
                arguments: args_val,
                thought_signature: None,
            });
        }
    }

    if let Err(stream_err) = stream_res {
        if text_out.is_empty() && reasoning_out.is_empty() && tool_calls.is_empty() {
            let mut fb_body = serde_json::json!({
                "model": active_model,
                "messages": messages,
                "stream": false,
            });
            if !oa_tools.is_empty() {
                fb_body["tools"] = serde_json::Value::Array(oa_tools);
                fb_body["tool_choice"] = serde_json::Value::String("auto".to_string());
            }
            let mut fb_req = client.post(endpoint).timeout(req_timeout).json(&fb_body);
            if !api_key.is_empty() && api_key != "local-none" {
                fb_req = fb_req.bearer_auth(&api_key);
            }
            let fb_resp = fb_req.send().await.map_err(|_| stream_err)?;
            if !fb_resp.status().is_success() {
                let status = fb_resp.status();
                let err_t = fb_resp.text().await.unwrap_or_default();
                bail!(
                    "{}",
                    classify_provider_error(status.as_u16(), provider.display_name(), &active_model, &err_t)
                );
            }
            let fb_bytes = fb_resp.bytes().await?;
            let fb_json: serde_json::Value = serde_json::from_slice(&fb_bytes)?;
            if let Some(u) = fb_json.get("usage").filter(|v| v.is_object()) {
                in_tok = u["prompt_tokens"].as_u64().unwrap_or(in_tok);
                cached_tok = u["prompt_tokens_details"]["cached_tokens"]
                    .as_u64()
                    .unwrap_or(cached_tok);
                out_tok = u["completion_tokens"].as_u64().unwrap_or(out_tok);
            }
            let msg = &fb_json["choices"][0]["message"];
            if let Some(r) = msg["reasoning_content"]
                .as_str()
                .or_else(|| msg["reasoning"].as_str())
            {
                if !r.is_empty() {
                    reasoning_out.push_str(r);
                    if let Some(tx) = &stream_tx {
                        let _ = tx.send(StreamDelta::Reasoning(r.to_string()));
                    }
                }
            }
            if let Some(c) = msg["content"].as_str() {
                if !c.is_empty() {
                    let mut fb_filter = ThinkTagStreamFilter::default();
                    fb_filter.push(c, &mut text_out, &mut reasoning_out, stream_tx.as_ref());
                    fb_filter.flush(&mut text_out, &mut reasoning_out, stream_tx.as_ref());
                }
            }
            if let Some(tc_arr) = msg["tool_calls"].as_array() {
                for (idx, tc) in tc_arr.iter().enumerate() {
                    if let Some(name) = tc["function"]["name"].as_str().filter(|s| !s.is_empty()) {
                        let id = tc["id"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("call_{}_{}", idx, uuid::Uuid::new_v4().simple()));
                        let args_val = match &tc["function"]["arguments"] {
                            serde_json::Value::String(s) => parse_tool_args_tolerant(s),
                            obj if obj.is_object() => obj.clone(),
                            _ => serde_json::json!({}),
                        };
                        tool_calls.push(NativeToolCall {
                            id,
                            name: name.to_string(),
                            arguments: args_val,
                            thought_signature: None,
                        });
                    }
                }
            }
        }
    }

    if tool_calls.is_empty() && !text_out.trim().is_empty() {
        let (cleaned_text, rescued) = extract_fallback_text_tool_calls(&text_out);
        if !rescued.is_empty() {
            text_out = cleaned_text;
            tool_calls = rescued;
        }
    }

    Ok(NativeTurnResponse {
        text: text_out,
        reasoning: reasoning_out,
        tool_calls,
        usage: TokenUsage {
            input_tokens: in_tok,
            cached_input_tokens: cached_tok,
            output_tokens: out_tok,
            estimated_cost_usd: estimate_cost_usd(&active_model, in_tok, cached_tok, out_tok),
        },
        model_used: active_model,
    })
}

async fn call_ollama_tools_stream(
    base_override: Option<&str>,
    model: &str,
    system: &str,
    conversation: &[ConversationTurn],
    tools: &[ToolSpec],
    stream_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
) -> Result<NativeTurnResponse> {
    let base = base_override
        .map(|s| s.to_string())
        .or_else(|| resolve_secret_for_http(ProviderId::OllamaUrl))
        .unwrap_or_else(|| "http://127.0.0.1:11434".to_string());
    let url = format!("{}/api/chat", base.trim_end_matches('/'));
    let client = shared_http_client();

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
        "stream": true
    });
    if !oa_tools.is_empty() {
        body["tools"] = serde_json::Value::Array(oa_tools);
    }

    let mut resp = client
        .post(url)
        .timeout(Duration::from_secs(180))
        .json(&body)
        .send()
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let err_txt = resp.text().await.unwrap_or_default();
        bail!("Local Ollama error ({}): {}", status, err_txt);
    }

    let mut filter = ThinkTagStreamFilter::default();
    let mut text_out = String::new();
    let mut reasoning_out = String::new();
    let mut tool_calls = Vec::new();
    let mut in_tok = 0u64;
    let mut out_tok = 0u64;
    let mut done_seen = false;
    let mut has_events = false;

    drain_byte_lines(&mut resp, &mut done_seen, &mut has_events, |line, done_seen, has_events| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            return;
        };
        *has_events = true;
        if json["done"].as_bool() == Some(true) {
            *done_seen = true;
        }
        let msg = &json["message"];
        if let Some(thinking) = msg["thinking"].as_str() {
            if !thinking.is_empty() {
                reasoning_out.push_str(thinking);
                if let Some(tx) = &stream_tx {
                    let _ = tx.send(StreamDelta::Reasoning(thinking.to_string()));
                }
            }
        }
        if let Some(c) = msg["content"].as_str() {
            if !c.is_empty() {
                filter.push(c, &mut text_out, &mut reasoning_out, stream_tx.as_ref());
            }
        }
        if let Some(arr) = msg["tool_calls"].as_array() {
            for (i, tc) in arr.iter().enumerate() {
                if let Some(name) = tc["function"]["name"].as_str() {
                    tool_calls.push(NativeToolCall {
                        id: format!("ollama-tc-{}-{}", i, uuid::Uuid::new_v4().simple()),
                        name: name.to_string(),
                        arguments: tc["function"]["arguments"].clone(),
                        thought_signature: None,
                    });
                }
            }
        }
        if let Some(v) = json["prompt_eval_count"].as_u64() {
            in_tok = v;
        }
        if let Some(v) = json["eval_count"].as_u64() {
            out_tok = v;
        }
    })
    .await?;

    filter.flush(&mut text_out, &mut reasoning_out, stream_tx.as_ref());

    if tool_calls.is_empty() && !text_out.trim().is_empty() {
        let (cleaned_text, rescued) = extract_fallback_text_tool_calls(&text_out);
        if !rescued.is_empty() {
            text_out = cleaned_text;
            tool_calls = rescued;
        }
    }

    Ok(NativeTurnResponse {
        text: text_out,
        reasoning: reasoning_out,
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

/// Rescues `<tool_call>{...}</tool_call>`, `<function_call>{...}</function_call>`, or fenced
/// ```json {"name": "...", "arguments": {...}}``` blocks emitted in plain text by small local
/// models (Qwen2.5-Coder, Llama-3.2, DeepSeek-R1-Distill, Gemma) that omit structured `tool_calls`.
pub fn extract_fallback_text_tool_calls(raw: &str) -> (String, Vec<NativeToolCall>) {
    let mut rescued = Vec::new();
    let mut cleaned = raw.to_string();

    let parse_obj = |candidate: &str, idx: usize| -> Option<NativeToolCall> {
        let v: serde_json::Value = serde_json::from_str(candidate.trim()).ok()?;
        let obj = v.as_object()?;
        let name = obj
            .get("name")
            .or_else(|| obj.get("tool"))
            .or_else(|| obj.get("function"))
            .and_then(|n| n.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let args = obj
            .get("arguments")
            .or_else(|| obj.get("args"))
            .or_else(|| obj.get("parameters"))
            .or_else(|| obj.get("input"))
            .cloned()
            .map(|a| match a {
                serde_json::Value::String(s) => parse_tool_args_tolerant(&s),
                other if other.is_object() => other,
                _ => serde_json::json!({}),
            })
            .unwrap_or_else(|| serde_json::json!({}));
        Some(NativeToolCall {
            id: format!("sm-tc-{}-{}", idx, uuid::Uuid::new_v4().simple()),
            name: name.to_string(),
            arguments: args,
            thought_signature: None,
        })
    };

    for (open_tag, close_tag) in [
        ("<tool_call>", "</tool_call>"),
        ("<function_call>", "</function_call>"),
    ] {
        loop {
            let Some(start) = cleaned.find(open_tag) else {
                break;
            };
            let after_open = start + open_tag.len();
            let Some(rel_end) = cleaned[after_open..].find(close_tag) else {
                break;
            };
            let inner = cleaned[after_open..after_open + rel_end].trim().to_string();
            let full_end = after_open + rel_end + close_tag.len();
            if let Some(tc) = parse_obj(&inner, rescued.len()) {
                rescued.push(tc);
                cleaned.replace_range(start..full_end, "");
            } else {
                break;
            }
        }
    }

    if rescued.is_empty() {
        let mut cursor = 0usize;
        while let Some(rel_fence) = cleaned[cursor..].find("```") {
            let fence_start = cursor + rel_fence;
            let Some(nl_rel) = cleaned[fence_start + 3..].find('\n') else {
                break;
            };
            let lang = cleaned[fence_start + 3..fence_start + 3 + nl_rel]
                .trim()
                .to_ascii_lowercase();
            let body_start = fence_start + 3 + nl_rel + 1;
            let Some(end_rel) = cleaned[body_start..].find("```") else {
                break;
            };
            let body = cleaned[body_start..body_start + end_rel].trim().to_string();
            let block_end = body_start + end_rel + 3;
            if (lang.is_empty() || lang == "json" || lang == "tool_call") && body.starts_with('{') {
                if let Some(tc) = parse_obj(&body, rescued.len()) {
                    rescued.push(tc);
                    cleaned.replace_range(fence_start..block_end, "");
                    cursor = fence_start;
                    continue;
                }
            }
            cursor = block_end;
        }
    }

    (cleaned.trim().to_string(), rescued)
}

fn is_transient_json_status(code: u16) -> bool {
    code == 429 || (500..=599).contains(&code)
}

async fn call_gemini_json(model: &str, system: &str, prompt: &str) -> Result<(String, TokenUsage)> {
    let api_key = resolve_secret_for_http(ProviderId::Gemini)
        .context("Google Gemini API key not found in Credential Vault.")?;
    let client = shared_http_client();
    let req_timeout = Duration::from_secs(75);
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model
    );
    let body = serde_json::json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": { "responseMimeType": "application/json" }
    });

    let mut last_err = String::new();
    for attempt in 0..3u8 {
        match client
            .post(&url)
            .timeout(req_timeout)
            .header("x-goog-api-key", &api_key)
            .json(&body)
            .send()
            .await
        {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    match resp.bytes().await {
                        Ok(bytes) => {
                            let json: serde_json::Value = serde_json::from_slice(&bytes)?;
                            let in_tok = json["usageMetadata"]["promptTokenCount"].as_u64().unwrap_or(0);
                            let out_tok = json["usageMetadata"]["candidatesTokenCount"].as_u64().unwrap_or(0);
                            let text = json["candidates"][0]["content"]["parts"]
                                .as_array()
                                .and_then(|parts| {
                                    parts.iter().find_map(|p| {
                                        if p["thought"].as_bool() == Some(true) {
                                            None
                                        } else {
                                            p["text"].as_str()
                                        }
                                    })
                                })
                                .unwrap_or("{}")
                                .to_string();
                            return Ok((
                                text,
                                TokenUsage {
                                    input_tokens: in_tok,
                                    cached_input_tokens: 0,
                                    output_tokens: out_tok,
                                    estimated_cost_usd: estimate_cost_usd(model, in_tok, 0, out_tok),
                                },
                            ));
                        }
                        Err(e) => {
                            last_err = e.to_string();
                            if attempt < 2 {
                                tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                                continue;
                            }
                            return Err(e.into());
                        }
                    }
                }
                let code = status.as_u16();
                let err_txt = resp.text().await.unwrap_or_default();
                if is_transient_json_status(code) && attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    continue;
                }
                bail!(
                    "{}",
                    classify_provider_error(code, "Google Gemini", model, &err_txt)
                );
            }
            Err(e) => {
                last_err = e.to_string();
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    continue;
                }
            }
        }
    }
    bail!("Gemini JSON request failed after retries: {}", last_err)
}

async fn call_anthropic_json(
    model: &str,
    system: &str,
    prompt: &str,
) -> Result<(String, TokenUsage)> {
    let api_key = resolve_secret_for_http(ProviderId::Anthropic)
        .context("Anthropic API key not found in Credential Vault.")?;
    let client = shared_http_client();
    let req_timeout = Duration::from_secs(75);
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

    let mut last_err = String::new();
    for attempt in 0..3u8 {
        match client
            .post("https://api.anthropic.com/v1/messages")
            .timeout(req_timeout)
            .header("x-api-key", &api_key)
            .header("anthropic-version", "2023-06-01")
            .header("anthropic-beta", "prompt-caching-2024-07-31")
            .json(&body)
            .send()
            .await
        {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    match resp.bytes().await {
                        Ok(bytes) => {
                            let json: serde_json::Value = serde_json::from_slice(&bytes)?;
                            let in_tok = json["usage"]["input_tokens"].as_u64().unwrap_or(0);
                            let cached = json["usage"]["cache_read_input_tokens"].as_u64().unwrap_or(0);
                            let out_tok = json["usage"]["output_tokens"].as_u64().unwrap_or(0);
                            let text = json["content"][0]["text"].as_str().unwrap_or("{}").to_string();
                            return Ok((
                                text,
                                TokenUsage {
                                    input_tokens: in_tok + cached,
                                    cached_input_tokens: cached,
                                    output_tokens: out_tok,
                                    estimated_cost_usd: estimate_cost_usd(model, in_tok + cached, cached, out_tok),
                                },
                            ));
                        }
                        Err(e) => {
                            last_err = e.to_string();
                            if attempt < 2 {
                                tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                                continue;
                            }
                            return Err(e.into());
                        }
                    }
                }
                let code = status.as_u16();
                let err_txt = resp.text().await.unwrap_or_default();
                if (is_transient_json_status(code) || code == 529) && attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    continue;
                }
                bail!(
                    "{}",
                    classify_provider_error(code, "Anthropic", model, &err_txt)
                );
            }
            Err(e) => {
                last_err = e.to_string();
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    continue;
                }
            }
        }
    }
    bail!("Anthropic JSON request failed after retries: {}", last_err)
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
    let client = shared_http_client();
    let req_timeout = Duration::from_secs(75);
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

    let mut last_err = String::new();
    for attempt in 0..3u8 {
        match client
            .post(endpoint)
            .timeout(req_timeout)
            .bearer_auth(&api_key)
            .json(&body)
            .send()
            .await
        {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    match resp.bytes().await {
                        Ok(bytes) => {
                            let json: serde_json::Value = serde_json::from_slice(&bytes)?;
                            let in_tok = json["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
                            let out_tok = json["usage"]["completion_tokens"].as_u64().unwrap_or(0);
                            let raw = json["choices"][0]["message"]["content"]
                                .as_str()
                                .unwrap_or("{}");
                            let text = strip_think_tags(raw);
                            return Ok((
                                text,
                                TokenUsage {
                                    input_tokens: in_tok,
                                    cached_input_tokens: 0,
                                    output_tokens: out_tok,
                                    estimated_cost_usd: estimate_cost_usd(model, in_tok, 0, out_tok),
                                },
                            ));
                        }
                        Err(e) => {
                            last_err = e.to_string();
                            if attempt < 2 {
                                tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                                continue;
                            }
                            return Err(e.into());
                        }
                    }
                }
                let code = status.as_u16();
                let err_txt = resp.text().await.unwrap_or_default();
                if is_transient_json_status(code) && attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    continue;
                }
                bail!(
                    "{}",
                    classify_provider_error(code, provider.display_name(), model, &err_txt)
                );
            }
            Err(e) => {
                last_err = e.to_string();
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    continue;
                }
            }
        }
    }
    bail!(
        "{} JSON request failed after retries: {}",
        provider.display_name(),
        last_err
    )
}

async fn call_ollama_json(model: &str, system: &str, prompt: &str) -> Result<(String, TokenUsage)> {
    let base = resolve_secret_for_http(ProviderId::OllamaUrl)
        .unwrap_or_else(|| "http://127.0.0.1:11434".to_string());
    let trimmed = base.trim().trim_end_matches('/');
    let client = shared_http_client();
    let req_timeout = Duration::from_secs(120);
    if trimmed.ends_with("/v1") || trimmed.ends_with("/v1/chat/completions") {
        let chat_url = if trimmed.ends_with("/chat/completions") {
            trimmed.to_string()
        } else {
            format!("{}/chat/completions", trimmed)
        };
        let body = serde_json::json!({
            "model": model,
            "messages": [
                { "role": "system", "content": format!("{} Return strict JSON only.", system) },
                { "role": "user", "content": prompt }
            ]
        });
        let resp = client.post(chat_url).timeout(req_timeout).json(&body).send().await?;
        if !resp.status().is_success() {
            bail!(
                "Local OpenAI-compat error ({}): {}",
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
        return Ok((
            strip_think_tags(raw),
            TokenUsage {
                input_tokens: in_tok,
                cached_input_tokens: 0,
                output_tokens: out_tok,
                estimated_cost_usd: 0.0,
            },
        ));
    }

    let url = format!("{}/api/generate", trimmed);
    let body = serde_json::json!({
        "model": model,
        "system": system,
        "prompt": prompt,
        "format": "json",
        "stream": false
    });
    let resp = client.post(url).timeout(req_timeout).json(&body).send().await?;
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
    let mut out = raw.to_string();
    while let Some(start) = out.find("<think>") {
        if let Some(end_rel) = out[start..].find("</think>") {
            let end = start + end_rel + "</think>".len();
            out.replace_range(start..end, "");
        } else {
            out.truncate(start);
            break;
        }
    }
    out.trim().to_string()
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
    fn streaming_think_filter_splits_reasoning_and_text_across_chunks() {
        let mut f = ThinkTagStreamFilter::default();
        let mut t = String::new();
        let mut r = String::new();
        f.push("<thi", &mut t, &mut r, None);
        f.push("nk>step 1</thi", &mut t, &mut r, None);
        f.push("nk>Final reply", &mut t, &mut r, None);
        f.flush(&mut t, &mut r, None);
        assert_eq!(r, "step 1");
        assert_eq!(t, "Final reply");
    }

    #[test]
    fn parses_local_ollama_and_lm_studio_models() {
        let ol = serde_json::json!({
            "models": [
                { "name": "qwen2.5-coder:14b", "details": { "parameter_size": "14.8B" } },
                { "name": "deepseek-r1:8b" }
            ]
        });
        let routes = parse_ollama_tags_json(&ol, "http://127.0.0.1:11434");
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].model_slug, "qwen2.5-coder:14b");

        let lms = serde_json::json!({ "data": [{ "id": "lmstudio-community/Qwen2.5-Coder-7B" }] });
        let lms_routes = parse_openai_models_json(&lms, "LM Studio", "http://127.0.0.1:1234/v1/chat/completions");
        assert_eq!(lms_routes.len(), 1);
        assert_eq!(
            lms_routes[0].custom_endpoint.as_deref(),
            Some("openai::http://127.0.0.1:1234/v1/chat/completions")
        );
    }

    #[test]
    fn strips_think_tags_and_json_fences() {
        let raw = "<think>let me check</think>\n```json\n{\"ok\":true}\n```";
        assert_eq!(strip_json_fences(raw), "{\"ok\":true}");
    }

    #[test]
    fn filters_and_ranks_cloud_models_cleanly() {
        assert!(!is_chat_coding_cloud_model("nvidia/nv-embedqa-e5-v5"));
        assert!(!is_chat_coding_cloud_model("openai/whisper-large-v3"));
        assert!(is_chat_coding_cloud_model("qwen/qwen3-coder-480b-a35b-instruct"));

        let catalog = serde_json::json!({
            "data": [
                { "id": "nvidia/nv-embed-v1" },
                { "id": "meta/llama-3.3-70b-instruct" },
                { "id": "qwen/qwen3-coder-480b-a35b-instruct" }
            ]
        });
        let routes = parse_cloud_models_json(&catalog, ProviderId::Nvidia, 5);
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].model_slug, "qwen/qwen3-coder-480b-a35b-instruct");
    }

    #[test]
    fn parses_double_encoded_tool_args_and_classifies_errors() {
        let double = r#""{\"path\":\"src/main.rs\"}""#;
        let parsed = parse_tool_args_tolerant(double);
        assert_eq!(parsed["path"], "src/main.rs");

        let msg = classify_provider_error(410, "NVIDIA NIM", "old-model", "Gone");
        assert!(msg.contains("Refresh Live Cloud Models"));
    }

    #[test]
    fn rescues_xml_and_json_tool_calls_from_small_model_text() {
        let xml = "Checking file now.\n<tool_call>{\"name\":\"edit_file\",\"arguments\":{\"path\":\"index.html\",\"old_str\":\"a\",\"new_str\":\"b\"}}</tool_call>";
        let (clean, calls) = extract_fallback_text_tool_calls(xml);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "edit_file");
        assert_eq!(calls[0].arguments["path"], "index.html");
        assert_eq!(clean, "Checking file now.");

        let fenced = "```json\n{\"tool\":\"write_file\",\"args\":{\"path\":\"styles.css\",\"content\":\"body{}\"}}\n```";
        let (clean2, calls2) = extract_fallback_text_tool_calls(fenced);
        assert_eq!(calls2.len(), 1);
        assert_eq!(calls2[0].name, "write_file");
        assert!(clean2.is_empty());
    }
}
