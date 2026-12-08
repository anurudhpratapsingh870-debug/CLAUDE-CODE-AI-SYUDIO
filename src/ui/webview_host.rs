use crate::engine::audit::TokenUsage;
use crate::engine::autonomous_agent::{
    run_autonomous_v3_mission_with_control, AgentExecutionControl, AgentTraceStep,
};
use crate::engine::checkpoints::{create_checkpoint, load_checkpoints, CheckpointTrigger};
use crate::engine::credentials::{
    inspect_encrypted_vault_summary, resolve_secret_for_http, save_secrets_to_encrypted_git_vault,
    unlock_encrypted_git_vault_with_pin, ProviderId,
};
use crate::engine::git_worktree::{
    create_agent_worktree, current_branch, list_worktrees, merge_agent_worktree,
};
use crate::engine::llm_router::{default_model_routes, discover_local_models};
use crate::engine::reliability_guard::{
    export_redacted_diagnostic_bundle, inspect_command_deep, is_workspace_trusted,
    run_prelaunch_reliability_suite, trust_workspace, DeepCommandVerdict,
};
use crate::engine::repo_index::LargeRepoIndex;
use crate::engine::sessions::{PermissionMode, ReasoningEffort};
use crate::engine::workspace::{
    load_app_preferences, load_workspace_from_disk, pick_local_folder, push_recent_workspace,
    save_app_preferences, write_confined_file,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::runtime::Handle;

// Embed all web-preview studio assets directly into the Rust binary so `cargo run --release`
// works as a standalone single-file executable from any directory while also hot-reading
// from `web-preview/` if present during development.
const EMBEDDED_INDEX_HTML: &str = include_str!("../../web-preview/index.html");
const EMBEDDED_STYLES_CSS: &str = include_str!("../../web-preview/styles.css");
const EMBEDDED_APP_JS: &str = include_str!("../../web-preview/app.js");
const EMBEDDED_LOGIC_MJS: &str = include_str!("../../web-preview/logic.mjs");
const EMBEDDED_ICONS_JS: &str = include_str!("../../web-preview/icons.js");
const EMBEDDED_TAURI_BRIDGE_JS: &str = include_str!("../../web-preview/tauri-bridge.js");

pub struct CachedRepoSnapshot {
    pub root: PathBuf,
    pub index: Arc<LargeRepoIndex>,
    pub files: Vec<DesktopFileDto>,
    pub built_at: Instant,
}

pub struct EmbeddedDesktopState {
    pub workspace_root: Mutex<Option<PathBuf>>,
    pub failed_pin_attempts: Mutex<u32>,
    pub cached_repo: Mutex<Option<CachedRepoSnapshot>>,
    pub tokio_handle: Handle,
    pub last_activity_ms: Arc<AtomicU64>,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Serialize)]
pub struct DesktopFileDto {
    pub path: String,
    pub content: String,
    #[serde(rename = "originalContent")]
    pub original_content: String,
}

#[derive(Deserialize)]
struct VaultRequest {
    provider: Option<String>,
    api_key: Option<String>,
    nvidia_key: Option<String>,
    pin: Option<String>,
    passphrase: Option<String>,
}

#[derive(Deserialize)]
struct ShellExecRequest {
    command: String,
}

#[derive(Deserialize)]
struct FileSaveRequest {
    path: String,
    content: String,
}

#[derive(Deserialize)]
struct WorktreeRequest {
    branch: String,
    role: Option<String>,
    action: Option<String>,
}

#[derive(Deserialize)]
struct AgentChatRequest {
    prompt: String,
    #[serde(alias = "model")]
    model_id: Option<String>,
    branch: Option<String>,
    mode: Option<String>,
    effort: Option<String>,
}

pub fn clean_display_path(p: &Path) -> String {
    let raw = p.display().to_string();
    raw.strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .unwrap_or(&raw)
        .to_string()
}

/// Starts the embedded Rust HTTP + RPC Engine Server on `127.0.0.1:0` (OS-assigned port)
/// and returns the local URL (`http://127.0.0.1:<port>`) for the native WebView2 window.
pub fn spawn_embedded_engine_server(
    initial_workspace: Option<PathBuf>,
    tokio_handle: Handle,
) -> anyhow::Result<(String, Arc<AtomicU64>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let local_addr = listener.local_addr()?;
    let base_url = format!("http://127.0.0.1:{}", local_addr.port());
    let last_activity_ms = Arc::new(AtomicU64::new(now_epoch_ms()));

    let state = Arc::new(EmbeddedDesktopState {
        workspace_root: Mutex::new(initial_workspace),
        failed_pin_attempts: Mutex::new(0),
        cached_repo: Mutex::new(None),
        tokio_handle,
        last_activity_ms: Arc::clone(&last_activity_ms),
    });

    std::thread::Builder::new()
        .name("castforge-webview-engine".to_string())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let st = Arc::clone(&state);
                std::thread::spawn(move || {
                    let _ = handle_http_connection(stream, st);
                });
            }
        })?;

    Ok((base_url, last_activity_ms))
}

fn handle_http_connection(
    mut stream: std::net::TcpStream,
    state: Arc<EmbeddedDesktopState>,
) -> anyhow::Result<()> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let mut buf = vec![0u8; 65536];
    let mut total_read = 0usize;
    let mut header_end = None;

    loop {
        let n = stream.read(&mut buf[total_read..])?;
        if n == 0 {
            break;
        }
        total_read += n;
        if let Some(pos) = find_subslice(&buf[..total_read], b"\r\n\r\n") {
            header_end = Some(pos + 4);
            break;
        }
        if total_read >= buf.len() {
            break;
        }
    }

    if total_read == 0 {
        return Ok(());
    }

    let hdr_end = header_end.unwrap_or(total_read);
    let header_str = String::from_utf8_lossy(&buf[..hdr_end]).to_string();
    let first_line = header_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_path = parts.next().unwrap_or("/");
    let url_path = raw_path.split('?').next().unwrap_or("/");

    let content_length = header_str
        .lines()
        .find_map(|line| {
            let low = line.to_ascii_lowercase();
            if low.starts_with("content-length:") {
                line.split(':').nth(1)?.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);

    let mut body_bytes = buf[hdr_end..total_read].to_vec();
    while body_bytes.len() < content_length && body_bytes.len() < 512 * 1024 {
        let mut chunk = vec![0u8; (content_length - body_bytes.len()).min(16384)];
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => body_bytes.extend_from_slice(&chunk[..n]),
        }
    }
    let body_str = String::from_utf8_lossy(&body_bytes).to_string();

    state
        .last_activity_ms
        .store(now_epoch_ms(), Ordering::Relaxed);

    if method == "HEAD" {
        return write_response(&mut stream, 200, "text/html; charset=utf-8", b"");
    }

    // ---------------------------------------------------------
    // Native Rust Engine RPC Endpoints (`/api/*`)
    // ---------------------------------------------------------
    if url_path == "/api/heartbeat" {
        return write_json(&mut stream, 200, &json!({ "ok": true }));
    }

    if url_path == "/api/desktop-state" && method == "GET" {
        let payload = build_desktop_state_json(&state, false);
        return write_json(&mut stream, 200, &payload);
    }

    if url_path == "/api/pick-folder" && method == "POST" {
        let picked = pick_local_folder();
        if let Some(dir) = picked {
            let mut prefs = load_app_preferences();
            push_recent_workspace(&mut prefs, &dir);
            let _ = save_app_preferences(&prefs);
            if let Ok(mut guard) = state.workspace_root.lock() {
                *guard = Some(dir);
            }
            if let Ok(mut cache) = state.cached_repo.lock() {
                *cache = None;
            }
            let payload = build_desktop_state_json(&state, true);
            return write_json(&mut stream, 200, &payload);
        }
        return write_json(
            &mut stream,
            200,
            &json!({ "ok": false, "picked": false, "cancelled": true }),
        );
    }

    if url_path == "/api/vault-status" && method == "GET" {
        let root = active_workspace_or_cwd(&state);
        let payload = match inspect_encrypted_vault_summary(&root) {
            Some(s) if s.exists => json!({
                "exists": true,
                "cipher": "AES-256-GCM",
                "kdf": "PBKDF2-HMAC-SHA256-600000",
                "has_passphrase": s.has_passphrase,
                "providers_present": s.provider_labels,
                "updated_at": s.updated_at,
            }),
            _ => json!({ "exists": false }),
        };
        return write_json(&mut stream, 200, &payload);
    }

    if (url_path == "/api/vault-encrypt" || url_path == "/api/vault-verify-pin") && method == "POST"
    {
        let req: VaultRequest = serde_json::from_str(&body_str).unwrap_or(VaultRequest {
            provider: None,
            api_key: None,
            nvidia_key: None,
            pin: None,
            passphrase: None,
        });
        let pin = req.pin.unwrap_or_default().trim().to_string();
        let passphrase = req.passphrase.unwrap_or_default().trim().to_string();
        if pin.len() != 4 || !pin.chars().all(|c| c.is_ascii_digit()) {
            return write_json(
                &mut stream,
                400,
                &json!({ "ok": false, "error": "PIN must be exactly 4 numeric digits." }),
            );
        }
        let root = active_workspace_or_cwd(&state);

        if url_path == "/api/vault-verify-pin" {
            let mut attempts = state
                .failed_pin_attempts
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *attempts >= 8 {
                return write_json(
                    &mut stream,
                    429,
                    &json!({ "ok": false, "error": "Too many failed PIN attempts. Cooldown active." }),
                );
            }
            match unlock_encrypted_git_vault_with_pin(&root, &pin, &passphrase) {
                Ok(unlocked) => {
                    *attempts = 0;
                    let names: Vec<&str> = unlocked.iter().map(|p| p.display_name()).collect();
                    return write_json(
                        &mut stream,
                        200,
                        &json!({
                            "ok": true,
                            "message": format!("Unlocked {} encrypted provider key(s) ({}) with AES-256-GCM.", names.len(), names.join(", "))
                        }),
                    );
                }
                Err(e) => {
                    *attempts += 1;
                    return write_json(
                        &mut stream,
                        403,
                        &json!({
                            "ok": false,
                            "error": format!("{} (attempt {}/8)", e, *attempts)
                        }),
                    );
                }
            }
        }

        let provider_raw = req
            .provider
            .unwrap_or_else(|| "nvidia_api_key".to_string());
        let api_key = req
            .api_key
            .or(req.nvidia_key)
            .unwrap_or_default()
            .trim()
            .to_string();
        if api_key.is_empty() {
            return write_json(
                &mut stream,
                400,
                &json!({ "ok": false, "error": "Enter an API key before encrypting." }),
            );
        }
        let pid = map_provider_id(&provider_raw);
        match save_secrets_to_encrypted_git_vault(&root, &pin, &passphrase, &[(pid, api_key)]) {
            Ok(count) => {
                return write_json(
                    &mut stream,
                    200,
                    &json!({
                        "ok": true,
                        "message": format!("Encrypted {} key(s) into .castforge-vault.enc.json (AES-256-GCM).", count)
                    }),
                );
            }
            Err(e) => {
                return write_json(
                    &mut stream,
                    500,
                    &json!({ "ok": false, "error": e.to_string() }),
                );
            }
        }
    }

    if url_path == "/api/shell-exec" && method == "POST" {
        let req: ShellExecRequest =
            serde_json::from_str(&body_str).unwrap_or(ShellExecRequest {
                command: String::new(),
            });
        let cmd_str = req.command.trim();
        if cmd_str.is_empty() {
            return write_json(
                &mut stream,
                400,
                &json!({ "ok": false, "lines": ["Empty command."] }),
            );
        }
        let root = active_workspace_or_cwd(&state);

        // Enforce 100-item reliability & security command guard before executing
        match inspect_command_deep(cmd_str) {
            DeepCommandVerdict::HardDeny { rule_id, reason } => {
                let msg = format!("[BLOCKED {}] {}", rule_id, reason);
                return write_json(
                    &mut stream,
                    200,
                    &json!({
                        "ok": false,
                        "blocked": true,
                        "output": msg,
                        "lines": [format!("$ {}", cmd_str), msg],
                    }),
                );
            }
            DeepCommandVerdict::RequireApproval {
                rule_id,
                operation,
                reason,
            } => {
                let msg = format!(
                    "[GUARD {}] '{}' requires explicit confirmation: {}",
                    rule_id, operation, reason
                );
                return write_json(
                    &mut stream,
                    200,
                    &json!({
                        "ok": false,
                        "blocked": true,
                        "output": msg,
                        "lines": [format!("$ {}", cmd_str), msg],
                    }),
                );
            }
            DeepCommandVerdict::Pass => {}
        }

        let output = execute_workspace_shell_command(&root, cmd_str);
        let mut lines = vec![format!("$ {}", cmd_str)];
        lines.extend(output.lines().map(|l| l.to_string()));
        return write_json(
            &mut stream,
            200,
            &json!({ "ok": true, "output": output, "lines": lines }),
        );
    }

    if url_path == "/api/file-save" && method == "POST" {
        if let Ok(req) = serde_json::from_str::<FileSaveRequest>(&body_str) {
            let root = active_workspace_or_cwd(&state);
            match write_confined_file(&root, &req.path, &req.content) {
                Ok(_) => {
                    if let Ok(mut cache) = state.cached_repo.lock() {
                        *cache = None;
                    }
                    return write_json(
                        &mut stream,
                        200,
                        &json!({ "ok": true, "message": format!("Saved {} atomically.", req.path) }),
                    );
                }
                Err(e) => {
                    return write_json(
                        &mut stream,
                        400,
                        &json!({ "ok": false, "error": e.to_string() }),
                    );
                }
            }
        }
    }

    if url_path == "/api/worktrees" && method == "GET" {
        let root = active_workspace_or_cwd(&state);
        let worktrees = build_worktrees_dto(&root);
        return write_json(&mut stream, 200, &json!({ "ok": true, "worktrees": worktrees }));
    }

    if url_path == "/api/worktrees" && method == "POST" {
        if let Ok(req) = serde_json::from_str::<WorktreeRequest>(&body_str) {
            let root = active_workspace_or_cwd(&state);
            let action = req.action.unwrap_or_else(|| "create".to_string());
            if action == "merge" {
                if let Ok(files) = load_workspace_from_disk(&root) {
                    let _ = create_checkpoint(
                        &root,
                        &format!("Pre-merge {}", req.branch),
                        CheckpointTrigger::PreMerge,
                        &files,
                    );
                }
                match merge_agent_worktree(&root, &req.branch) {
                    Ok(msg) => {
                        if let Ok(mut cache) = state.cached_repo.lock() {
                            *cache = None;
                        }
                        return write_json(&mut stream, 200, &json!({ "ok": true, "message": msg }))
                    }
                    Err(e) => {
                        return write_json(
                            &mut stream,
                            400,
                            &json!({ "ok": false, "error": e.to_string() }),
                        )
                    }
                }
            } else {
                let role = req.role.unwrap_or_else(|| "Engineer".to_string());
                match create_agent_worktree(&root, &req.branch, &role, Vec::new()) {
                    Ok(wt) => {
                        return write_json(
                            &mut stream,
                            200,
                            &json!({ "ok": true, "worktree": wt }),
                        )
                    }
                    Err(e) => {
                        return write_json(
                            &mut stream,
                            400,
                            &json!({ "ok": false, "error": e.to_string() }),
                        )
                    }
                }
            }
        }
    }

    if url_path == "/api/agent-chat" && method == "POST" {
        if let Ok(req) = serde_json::from_str::<AgentChatRequest>(&body_str) {
            let reply = run_live_or_local_agent_turn(&state, &req);
            return write_json(&mut stream, 200, &reply);
        }
    }

    if url_path == "/api/reliability-suite" && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        let report = run_prelaunch_reliability_suite(&root);
        return write_json(&mut stream, 200, &json!(report));
    }

    if url_path == "/api/diagnostic-bundle" && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        match export_redacted_diagnostic_bundle(&root, &TokenUsage::default()) {
            Ok(path) => {
                return write_json(
                    &mut stream,
                    200,
                    &json!({ "ok": true, "path": clean_display_path(&path) }),
                )
            }
            Err(e) => {
                return write_json(
                    &mut stream,
                    500,
                    &json!({ "ok": false, "error": e.to_string() }),
                )
            }
        }
    }

    if url_path == "/api/trust-workspace" && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        let _ = trust_workspace(&root);
        return write_json(&mut stream, 200, &json!({ "ok": true, "trusted": true }));
    }

    // ---------------------------------------------------------
    // Static Web UI Assets (hot-loaded from disk or embedded in binary)
    // ---------------------------------------------------------
    let rel = if url_path == "/" || url_path == "/index.html" {
        "index.html"
    } else {
        url_path.trim_start_matches('/')
    };

    if let Some((mime, bytes)) = load_web_preview_asset(rel) {
        return write_response(&mut stream, 200, mime, &bytes);
    }

    write_response(&mut stream, 404, "text/plain; charset=utf-8", b"Not Found")
}

fn load_web_preview_asset(rel: &str) -> Option<(&'static str, Vec<u8>)> {
    if rel.contains("..") {
        return None;
    }
    let mime = if rel.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if rel.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if rel.ends_with(".js") || rel.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if rel.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if rel.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "application/octet-stream"
    };

    // Try reading from disk `web-preview/<rel>` first if available
    let disk_candidate = PathBuf::from("web-preview").join(rel);
    if let Ok(bytes) = std::fs::read(&disk_candidate) {
        return Some((mime, bytes));
    }

    // Fallback to compile-time embedded assets inside the Rust binary
    let embedded = match rel {
        "index.html" => Some(EMBEDDED_INDEX_HTML),
        "styles.css" => Some(EMBEDDED_STYLES_CSS),
        "app.js" => Some(EMBEDDED_APP_JS),
        "logic.mjs" => Some(EMBEDDED_LOGIC_MJS),
        "icons.js" => Some(EMBEDDED_ICONS_JS),
        "tauri-bridge.js" => Some(EMBEDDED_TAURI_BRIDGE_JS),
        _ => None,
    }?;
    Some((mime, embedded.as_bytes().to_vec()))
}

fn active_workspace_or_cwd(state: &EmbeddedDesktopState) -> PathBuf {
    state
        .workspace_root
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn build_worktrees_dto(root: &Path) -> Vec<Value> {
    list_worktrees(root)
        .unwrap_or_default()
        .into_iter()
        .map(|wt| {
            json!({
                "branch": wt.branch,
                "role": wt.agent_name.unwrap_or_else(|| "Engineer".to_string()),
                "path": clean_display_path(Path::new(&wt.path)),
                "status": wt.status,
                "filesChanged": wt.owned_files.len(),
                "threadId": "usage-dashboard",
            })
        })
        .collect()
}

fn get_or_build_cached_repo(
    state: &EmbeddedDesktopState,
    root: &Path,
    force_refresh: bool,
) -> (Arc<LargeRepoIndex>, Vec<DesktopFileDto>) {
    if !force_refresh {
        if let Ok(guard) = state.cached_repo.lock() {
            if let Some(snap) = guard.as_ref() {
                if snap.root == root && snap.built_at.elapsed().as_secs() < 30 {
                    return (Arc::clone(&snap.index), snap.files.clone());
                }
            }
        }
    }

    let prev_index = state
        .cached_repo
        .lock()
        .ok()
        .and_then(|g| g.as_ref().filter(|s| s.root == root).map(|s| Arc::clone(&s.index)));

    let files_raw = load_workspace_from_disk(root).unwrap_or_default();
    let files_dto: Vec<DesktopFileDto> = files_raw
        .into_iter()
        .take(120)
        .map(|f| DesktopFileDto {
            path: f.relative_path.replace('\\', "/"),
            content: f.content,
            original_content: f.original_content,
        })
        .collect();

    let index = Arc::new(LargeRepoIndex::build(root, prev_index.as_deref()));

    if let Ok(mut guard) = state.cached_repo.lock() {
        *guard = Some(CachedRepoSnapshot {
            root: root.to_path_buf(),
            index: Arc::clone(&index),
            files: files_dto.clone(),
            built_at: Instant::now(),
        });
    }

    (index, files_dto)
}

fn build_desktop_state_json(state: &EmbeddedDesktopState, picked: bool) -> Value {
    let root = active_workspace_or_cwd(state);
    let ws_name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "workspace".to_string());
    let branch = current_branch(&root);
    let trusted = is_workspace_trusted(&root);
    let (index, files_dto) = get_or_build_cached_repo(state, &root, picked);
    let worktrees = build_worktrees_dto(&root);
    let checkpoints: Vec<Value> = load_checkpoints(&root)
        .into_iter()
        .map(|cp| {
            json!({
                "id": cp.id,
                "label": cp.label,
                "time": cp.created_at,
                "files": cp.file_count,
            })
        })
        .collect();

    let file_count = files_dto.len();
    json!({
        "ok": true,
        "picked": picked,
        "native_desktop": true,
        "workspace_root": clean_display_path(&root),
        "workspace_name": ws_name,
        "branch": branch,
        "trusted": trusted,
        "file_count": file_count,
        "indexed_file_count": index.files.len(),
        "index_duration_ms": index.index_duration_ms,
        "files": files_dto,
        "worktrees": worktrees,
        "checkpoints": checkpoints,
    })
}

fn map_provider_id(raw: &str) -> ProviderId {
    match raw {
        "anthropic_api_key" | "anthropic" => ProviderId::Anthropic,
        "openai_api_key" | "openai" => ProviderId::OpenAi,
        "gemini_api_key" | "gemini" => ProviderId::Gemini,
        "deepseek_api_key" | "deepseek" => ProviderId::DeepSeek,
        "qwen_api_key" | "qwen" => ProviderId::Qwen,
        _ => ProviderId::Nvidia,
    }
}

fn execute_workspace_shell_command(root: &Path, command_str: &str) -> String {
    let (shell_bin, shell_arg) = if cfg!(target_os = "windows") {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    match Command::new(shell_bin)
        .arg(shell_arg)
        .arg(command_str)
        .current_dir(root)
        .output()
    {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let mut combined = String::new();
            if !stdout.trim().is_empty() {
                combined.push_str(stdout.trim_end());
            }
            if !stderr.trim().is_empty() {
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(stderr.trim_end());
            }
            if combined.is_empty() {
                format!(
                    "Executed '{}' (exit {})",
                    command_str,
                    out.status.code().unwrap_or(0)
                )
            } else {
                combined
            }
        }
        Err(e) => format!("Failed to spawn command: {}", e),
    }
}

fn run_live_or_local_agent_turn(state: &EmbeddedDesktopState, req: &AgentChatRequest) -> Value {
    let root = active_workspace_or_cwd(state);
    let branch = req
        .branch
        .clone()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| current_branch(&root));
    let mut routes = default_model_routes();

    let requested_local = req
        .model_id
        .as_deref()
        .map(|m| {
            let low = m.to_lowercase();
            low.contains("ollama") || low.contains("local") || low.contains("lmstudio")
        })
        .unwrap_or(false);

    // Avoid blocking 2.5s on local port discovery unless a local route is explicitly requested or no cloud key exists
    let any_cloud_key = routes.iter().any(|r| {
        r.provider != ProviderId::OllamaUrl
            && resolve_secret_for_http(r.provider)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
    });
    if requested_local || !any_cloud_key {
        let local_routes = state.tokio_handle.block_on(discover_local_models());
        routes.extend(local_routes);
    }

    let chosen_route = req
        .model_id
        .as_ref()
        .and_then(|id| {
            routes
                .iter()
                .find(|r| &r.model_slug == id || &r.id == id)
                .cloned()
        })
        .or_else(|| {
            routes.iter().find(|r| {
                r.provider != ProviderId::OllamaUrl
                    && resolve_secret_for_http(r.provider)
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false)
            }).cloned()
        })
        .or_else(|| routes.into_iter().next());

    let (cached_index, _) = get_or_build_cached_repo(state, &root, false);

    if let Some(route) = chosen_route {
        let has_cred = route.provider == ProviderId::OllamaUrl
            || resolve_secret_for_http(route.provider)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        if has_cred {
            let effort = match req.effort.as_deref().unwrap_or("Medium") {
                "Low" => ReasoningEffort::Low,
                "High" => ReasoningEffort::High,
                "ExtraHigh" => ReasoningEffort::ExtraHigh,
                _ => ReasoningEffort::Medium,
            };
            let plan_only = matches!(req.mode.as_deref(), Some("Plan"));
            let mut control = AgentExecutionControl::default();
            control.permission_mode = if plan_only {
                PermissionMode::Plan
            } else {
                PermissionMode::Auto
            };
            let (trace_tx, mut trace_rx) = tokio::sync::mpsc::unbounded_channel::<AgentTraceStep>();
            let res = state.tokio_handle.block_on(run_autonomous_v3_mission_with_control(
                &root,
                &cached_index,
                &req.prompt,
                &route,
                effort,
                false,
                plan_only,
                false,
                trace_tx,
                control,
            ));

            let mut captured_traces: Vec<Value> = Vec::new();
            while let Ok(step) = trace_rx.try_recv() {
                if step.status == "running" {
                    continue;
                }
                captured_traces.push(json!({
                    "verb": step.tool.to_uppercase(),
                    "arg": step.file_path.unwrap_or_else(|| step.summary.clone()),
                    "detail": step.summary,
                }));
            }

            match res {
                Ok(outcome) => {
                    if !outcome.edited_files.is_empty() {
                        if let Ok(mut cache) = state.cached_repo.lock() {
                            *cache = None;
                        }
                    }
                    if captured_traces.is_empty() {
                        captured_traces.push(json!({
                            "verb": "Streamed",
                            "arg": outcome.model_used,
                            "detail": format!("Completed via {}", route.provider.display_name()),
                        }));
                    }
                    return json!({
                        "ok": true,
                        "live": true,
                        "prose": outcome.architecture_summary,
                        "model": outcome.model_used,
                        "editedFiles": outcome.edited_files.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
                        "meta": format!(
                            "{} / {} tok · ${:.4} · {} edit(s)",
                            outcome.total_usage.input_tokens,
                            outcome.total_usage.output_tokens,
                            outcome.total_usage.estimated_cost_usd,
                            outcome.edited_files.len()
                        ),
                        "traces": captured_traces,
                    });
                }
                Err(err) => {
                    return json!({
                        "ok": true,
                        "live": true,
                        "prose": format!("Agent stopped: {}", err),
                        "model": route.model_slug,
                        "meta": format!("Error via {}", route.provider.display_name()),
                        "traces": captured_traces,
                    });
                }
            }
        }
    }

    // Offline / zero-key deterministic fallback so the UI always responds cleanly
    let top_hits = cached_index.query_bm25(&req.prompt, 3);
    let matched_files: Vec<String> = top_hits.into_iter().map(|h| h.relative_path).collect();
    json!({
        "ok": true,
        "live": false,
        "prose": format!(
            "Analyzed **`{}`** on branch `{}` across **{} indexed files** ({}ms BM25 scan). Configure an API key in **Customize -> Models & Vault** or start **Ollama / LM Studio** locally for live LLM token streaming.",
            req.prompt,
            branch,
            cached_index.files.len(),
            cached_index.index_duration_ms
        ),
        "model": req.model_id.clone().unwrap_or_else(|| "Castforge Local Engine".to_string()),
        "meta": format!("{} files indexed · {}ms BM25 · Local Rust Engine", cached_index.files.len(), cached_index.index_duration_ms),
        "traces": [
            { "verb": "Scanned", "arg": format!("{} workspace files", cached_index.files.len()), "detail": format!("BM25 index completed in {}ms.", cached_index.index_duration_ms) },
            { "verb": "Matched", "arg": if matched_files.is_empty() { "workspace root".to_string() } else { matched_files.join(", ") }, "detail": "Ranked top relevant files via Rust BM25." }
        ]
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn write_json(stream: &mut std::net::TcpStream, status: u16, value: &Value) -> anyhow::Result<()> {
    let body = serde_json::to_vec(value)?;
    write_response(stream, status, "application/json; charset=utf-8", &body)
}

fn write_response(
    stream: &mut std::net::TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> anyhow::Result<()> {
    let status_text = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        status_text,
        content_type,
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}
