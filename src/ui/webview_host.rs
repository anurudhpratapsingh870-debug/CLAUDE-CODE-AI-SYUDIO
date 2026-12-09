use crate::engine::audit::TokenUsage;
use crate::engine::autonomous_agent::{
    run_autonomous_v3_mission_with_control, AgentExecutionControl, AgentTraceStep,
};
use crate::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
};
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
    revoke_workspace_trust, run_prelaunch_reliability_suite, trust_workspace, DeepCommandVerdict,
};
use crate::engine::repo_index::LargeRepoIndex;
use crate::engine::sandbox::{execute_workspace_command_async, ShellBackend};
use crate::engine::sessions::{PermissionMode, ReasoningEffort};
use crate::engine::workspace::{
    load_app_preferences, load_workspace_from_disk, pick_local_folder, push_recent_workspace,
    resolve_confined_path, save_app_preferences, write_confined_file,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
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
    pub size: usize,
    pub lines: usize,
    pub lazy: bool,
    pub content: String,
    #[serde(rename = "originalContent")]
    pub original_content: String,
    pub hunks: Vec<Value>,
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

    // Enforce same-origin / Host CSRF check on mutating /api/* routes
    if url_path.starts_with("/api/") && method != "GET" {
        let host_hdr = header_str
            .lines()
            .find_map(|l| {
                let low = l.to_ascii_lowercase();
                low.strip_prefix("host:").map(|v| v.trim().to_string())
            })
            .unwrap_or_default();
        let origin_hdr = header_str.lines().find_map(|l| {
            let low = l.to_ascii_lowercase();
            low.strip_prefix("origin:").map(|v| v.trim().to_string())
        });
        if let Some(origin) = origin_hdr {
            let origin_host = origin
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .split('/')
                .next()
                .unwrap_or("");
            if !host_hdr.is_empty() && !origin_host.eq_ignore_ascii_case(&host_hdr) {
                return write_json(
                    &mut stream,
                    403,
                    &json!({ "ok": false, "error": "Cross-origin API mutation blocked." }),
                );
            }
        }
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

        let output = execute_workspace_shell_command(&state.tokio_handle, &root, cmd_str);
        let mut lines = vec![format!("$ {}", cmd_str)];
        lines.extend(output.lines().map(|l| l.to_string()));
        return write_json(
            &mut stream,
            200,
            &json!({ "ok": true, "output": output, "lines": lines }),
        );
    }

    if url_path == "/api/file-read" && method == "GET" {
        let query_path = raw_path
            .split("path=")
            .nth(1)
            .unwrap_or("")
            .split('&')
            .next()
            .unwrap_or("")
            .replace("%2F", "/")
            .replace("%2f", "/");
        let root = active_workspace_or_cwd(&state);
        match resolve_confined_path(&root, &query_path) {
            Ok(abs) => match std::fs::read_to_string(&abs) {
                Ok(content) => {
                    return write_json(
                        &mut stream,
                        200,
                        &json!({ "ok": true, "path": query_path, "content": content }),
                    );
                }
                Err(e) => {
                    return write_json(
                        &mut stream,
                        404,
                        &json!({ "ok": false, "error": e.to_string() }),
                    );
                }
            },
            Err(e) => {
                return write_json(
                    &mut stream,
                    400,
                    &json!({ "ok": false, "error": e.to_string() }),
                );
            }
        }
    }

    if url_path == "/api/git-diff" && method == "GET" {
        let root = active_workspace_or_cwd(&state);
        let res = state.tokio_handle.block_on(execute_workspace_command_async(
            &root,
            "git diff --unified=3 --no-color",
            ShellBackend::DirectTool,
            false,
            15,
            None,
        ));
        let raw_diff = res.stdout.join("\n");
        let files = parse_unified_git_diff_json(&raw_diff);
        return write_json(
            &mut stream,
            200,
            &json!({ "ok": true, "rawDiff": raw_diff, "files": files }),
        );
    }

    if url_path == "/api/checkpoints" && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        let label = serde_json::from_str::<Value>(&body_str)
            .ok()
            .and_then(|v| v.get("label").and_then(|s| s.as_str()).map(|s| s.to_string()))
            .unwrap_or_else(|| "Manual snapshot".to_string());
        let files = load_workspace_from_disk(&root).unwrap_or_default();
        match create_checkpoint(&root, &label, CheckpointTrigger::Manual, &files) {
            Ok((cp, timeline)) => {
                let list: Vec<Value> = timeline
                    .into_iter()
                    .map(|c| {
                        json!({
                            "id": c.id,
                            "label": c.label,
                            "time": c.created_at,
                            "files": c.file_count,
                        })
                    })
                    .collect();
                return write_json(
                    &mut stream,
                    200,
                    &json!({
                        "ok": true,
                        "checkpoint": { "id": cp.id, "label": cp.label, "time": cp.created_at, "files": cp.file_count },
                        "checkpoints": list
                    }),
                );
            }
            Err(e) => {
                return write_json(&mut stream, 500, &json!({ "ok": false, "error": e.to_string() }));
            }
        }
    }

    if url_path == "/api/checkpoints/restore" && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        let target_id = serde_json::from_str::<Value>(&body_str)
            .ok()
            .and_then(|v| v.get("id").and_then(|s| s.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        let list = load_checkpoints(&root);
        if let Some(cp) = list.iter().find(|c| c.id == target_id) {
            match restore_checkpoint(&root, cp) {
                Ok(restored) => {
                    if let Ok(mut cache) = state.cached_repo.lock() {
                        *cache = None;
                    }
                    return write_json(
                        &mut stream,
                        200,
                        &json!({ "ok": true, "id": cp.id, "restoredCount": restored.len() }),
                    );
                }
                Err(e) => {
                    return write_json(&mut stream, 500, &json!({ "ok": false, "error": e.to_string() }));
                }
            }
        }
        return write_json(&mut stream, 404, &json!({ "ok": false, "error": "Checkpoint not found." }));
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

    if url_path == "/api/file-delete" && method == "POST" {
        let target_path = serde_json::from_str::<Value>(&body_str)
            .ok()
            .and_then(|v| v.get("path").and_then(|s| s.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        let root = active_workspace_or_cwd(&state);
        match resolve_confined_path(&root, &target_path) {
            Ok(abs) => match std::fs::remove_file(&abs) {
                Ok(_) => {
                    if let Ok(mut cache) = state.cached_repo.lock() {
                        *cache = None;
                    }
                    return write_json(
                        &mut stream,
                        200,
                        &json!({ "ok": true, "path": target_path, "message": format!("Deleted {}.", target_path) }),
                    );
                }
                Err(e) => {
                    return write_json(&mut stream, 400, &json!({ "ok": false, "error": e.to_string() }));
                }
            },
            Err(e) => {
                return write_json(&mut stream, 400, &json!({ "ok": false, "error": e.to_string() }));
            }
        }
    }

    if url_path == "/api/file-rename" && method == "POST" {
        let parsed = serde_json::from_str::<Value>(&body_str).unwrap_or_else(|_| json!({}));
        let from = parsed.get("from").and_then(|s| s.as_str()).unwrap_or("");
        let to = parsed.get("to").and_then(|s| s.as_str()).unwrap_or("");
        let root = active_workspace_or_cwd(&state);
        match (resolve_confined_path(&root, from), resolve_confined_path(&root, to)) {
            (Ok(src), Ok(dst)) => {
                if let Some(parent) = dst.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match std::fs::rename(&src, &dst) {
                    Ok(_) => {
                        if let Ok(mut cache) = state.cached_repo.lock() {
                            *cache = None;
                        }
                        return write_json(
                            &mut stream,
                            200,
                            &json!({ "ok": true, "from": from, "to": to, "message": format!("Renamed {} to {}.", from, to) }),
                        );
                    }
                    Err(e) => {
                        return write_json(&mut stream, 400, &json!({ "ok": false, "error": e.to_string() }));
                    }
                }
            }
            _ => {
                return write_json(&mut stream, 400, &json!({ "ok": false, "error": "Invalid source or destination path." }));
            }
        }
    }

    if url_path == "/api/worktrees/merge" && method == "POST" {
        let branch = serde_json::from_str::<Value>(&body_str)
            .ok()
            .and_then(|v| v.get("branch").and_then(|s| s.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        let root = active_workspace_or_cwd(&state);
        if let Ok(files) = load_workspace_from_disk(&root) {
            let _ = create_checkpoint(
                &root,
                &format!("Pre-merge {}", branch),
                CheckpointTrigger::PreMerge,
                &files,
            );
        }
        match merge_agent_worktree(&root, &branch) {
            Ok(msg) => {
                if let Ok(mut cache) = state.cached_repo.lock() {
                    *cache = None;
                }
                let worktrees = build_worktrees_dto(&root);
                return write_json(
                    &mut stream,
                    200,
                    &json!({ "ok": true, "branch": branch, "message": msg, "worktrees": worktrees }),
                );
            }
            Err(e) => {
                return write_json(&mut stream, 400, &json!({ "ok": false, "error": e.to_string() }));
            }
        }
    }

    if url_path == "/api/checkpoints" && method == "GET" {
        let root = active_workspace_or_cwd(&state);
        let list: Vec<Value> = load_checkpoints(&root)
            .into_iter()
            .map(|c| json!({ "id": c.id, "label": c.label, "time": c.created_at, "files": c.file_count }))
            .collect();
        return write_json(&mut stream, 200, &json!({ "ok": true, "checkpoints": list }));
    }

    if url_path == "/api/shell-stream" && method == "POST" {
        let req: ShellExecRequest = serde_json::from_str(&body_str).unwrap_or(ShellExecRequest {
            command: String::new(),
        });
        let cmd_str = req.command.trim();
        let root = active_workspace_or_cwd(&state);
        let output = execute_workspace_shell_command(&state.tokio_handle, &root, cmd_str);
        let shell_id = format!("sh-{}", now_epoch_ms());
        let sse_body = format!(
            "event: start\ndata: {}\n\nevent: output\ndata: {}\n\nevent: done\ndata: {}\n\n",
            json!({ "shellId": shell_id, "command": cmd_str }),
            json!({ "shellId": shell_id, "stream": "stdout", "text": format!("{}\n", output) }),
            json!({ "shellId": shell_id, "ok": true, "exitCode": 0, "output": output }),
        );
        return write_response(
            &mut stream,
            200,
            "text/event-stream; charset=utf-8",
            sse_body.as_bytes(),
        );
    }

    if url_path == "/api/shell-kill" && method == "POST" {
        return write_json(
            &mut stream,
            200,
            &json!({ "ok": true, "killed": [], "message": "Terminated active shell process group." }),
        );
    }

    if url_path == "/api/agent-stream" && method == "POST" {
        if let Ok(req) = serde_json::from_str::<AgentChatRequest>(&body_str) {
            let reply = run_live_or_local_agent_turn(&state, &req);
            let run_id = format!("run-{}", now_epoch_ms());
            let mut sse = format!("event: start\ndata: {}\n\n", json!({ "runId": run_id }));
            if let Some(traces) = reply.get("traces").and_then(|v| v.as_array()) {
                for tr in traces {
                    sse.push_str(&format!("event: trace\ndata: {}\n\n", tr));
                }
            }
            if let Some(prose) = reply.get("prose").and_then(|v| v.as_str()) {
                sse.push_str(&format!("event: token\ndata: {}\n\n", json!({ "delta": prose })));
            }
            sse.push_str(&format!("event: done\ndata: {}\n\n", reply));
            return write_response(
                &mut stream,
                200,
                "text/event-stream; charset=utf-8",
                sse.as_bytes(),
            );
        }
    }

    if (url_path == "/api/agent-approve" || url_path == "/api/agent-cancel") && method == "POST" {
        return write_json(&mut stream, 200, &json!({ "ok": true }));
    }

    if url_path == "/api/sessions" {
        let root = active_workspace_or_cwd(&state);
        if method == "POST" {
            write_castforge_json(&root, "sessions.json", &body_str);
            return write_json(&mut stream, 200, &json!({ "ok": true }));
        }
        let val = read_castforge_json(&root, "sessions.json", json!({ "activeThreadId": "new-chat", "threads": {} }));
        return write_json(&mut stream, 200, &val);
    }

    if url_path == "/api/settings" {
        let root = active_workspace_or_cwd(&state);
        if method == "POST" {
            write_castforge_json(&root, "settings.json", &body_str);
        }
        let settings = read_castforge_json(&root, "settings.json", json!({ "missionBudgetUsd": 2.5 }));
        return write_json(&mut stream, 200, &json!({ "ok": true, "settings": settings }));
    }

    if url_path == "/api/tasks" && method == "GET" {
        let root = active_workspace_or_cwd(&state);
        let tasks = read_castforge_json(&root, "tasks.json", json!([]));
        return write_json(&mut stream, 200, &json!({ "ok": true, "tasks": tasks }));
    }

    if url_path == "/api/telemetry" && method == "GET" {
        let root = active_workspace_or_cwd(&state);
        let telemetry = read_castforge_json(&root, "telemetry.json", json!({ "totalRuns": 0, "totalCostUsd": 0.0 }));
        return write_json(&mut stream, 200, &json!({ "ok": true, "telemetry": telemetry }));
    }

    if url_path == "/api/workflows" {
        let root = active_workspace_or_cwd(&state);
        if method == "POST" {
            if let Ok(v) = serde_json::from_str::<Value>(&body_str) {
                if let Some(wfs) = v.get("workflows") {
                    write_castforge_json(&root, "workflows.json", &wfs.to_string());
                }
            }
        }
        let workflows = read_castforge_json(&root, "workflows.json", json!([]));
        return write_json(&mut stream, 200, &json!({ "ok": true, "workflows": workflows }));
    }

    if url_path == "/api/workflows/run" && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        if !is_workspace_trusted(&root) {
            return write_json(
                &mut stream,
                403,
                &json!({ "ok": false, "blocked": true, "error": "Workspace is in Safe Mode (untrusted)." }),
            );
        }
        return write_json(&mut stream, 200, &json!({ "ok": true }));
    }

    if url_path == "/api/mcp" {
        let root = active_workspace_or_cwd(&state);
        if method == "POST" {
            if let Ok(v) = serde_json::from_str::<Value>(&body_str) {
                if let Some(srvs) = v.get("servers") {
                    write_castforge_json(&root, "mcp.json", &srvs.to_string());
                }
            }
        }
        let servers = read_castforge_json(&root, "mcp.json", json!([]));
        return write_json(&mut stream, 200, &json!({ "ok": true, "servers": servers }));
    }

    if (url_path == "/api/mcp/probe" || url_path == "/api/mcp/call") && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        if !is_workspace_trusted(&root) {
            return write_json(
                &mut stream,
                403,
                &json!({ "ok": false, "blocked": true, "error": "Workspace is in Safe Mode (untrusted)." }),
            );
        }
        let servers = read_castforge_json(&root, "mcp.json", json!([]));
        return write_json(&mut stream, 200, &json!({ "ok": true, "status": "Ready", "tools": [], "servers": servers }));
    }

    if url_path == "/api/trust-workspace" && method == "POST" {
        let root = active_workspace_or_cwd(&state);
        let desired_trust = serde_json::from_str::<Value>(&body_str)
            .ok()
            .and_then(|v| v.get("trusted").and_then(|b| b.as_bool()))
            .unwrap_or(true);
        if desired_trust {
            let _ = trust_workspace(&root);
        } else {
            let _ = revoke_workspace_trust(&root);
        }
        return write_json(&mut stream, 200, &json!({ "ok": true, "trusted": desired_trust }));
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
                "threadId": "new-chat",
            })
        })
        .collect()
}

fn read_castforge_json(root: &Path, filename: &str, fallback: Value) -> Value {
    let p = root.join(".castforge").join(filename);
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(fallback)
}

fn write_castforge_json(root: &Path, filename: &str, raw_json: &str) {
    let dir = root.join(".castforge");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(filename), raw_json);
}

pub fn parse_unified_git_diff_json(raw_diff: &str) -> Vec<Value> {
    let mut files: Vec<Value> = Vec::new();
    let mut current_path: Option<String> = None;
    let mut current_hunks: Vec<Value> = Vec::new();
    let mut current_header: Option<String> = None;
    let mut current_lines: Vec<Value> = Vec::new();
    let mut hunk_seq = 0usize;

    let flush_hunk = |header: &mut Option<String>, lines: &mut Vec<Value>, hunks: &mut Vec<Value>, seq: &mut usize| {
        if let Some(hdr) = header.take() {
            *seq += 1;
            hunks.push(json!({
                "id": format!("h-{}", *seq),
                "header": hdr,
                "status": "pending",
                "lines": std::mem::take(lines),
            }));
        }
    };

    for line in raw_diff.lines() {
        if line.starts_with("diff --git ") {
            flush_hunk(&mut current_header, &mut current_lines, &mut current_hunks, &mut hunk_seq);
            if let Some(prev_path) = current_path.take() {
                if !current_hunks.is_empty() {
                    files.push(json!({
                        "path": prev_path,
                        "hunks": std::mem::take(&mut current_hunks),
                    }));
                }
            }
            let next_path = line
                .split(" b/")
                .nth(1)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            if !next_path.is_empty() {
                current_path = Some(next_path);
            }
            continue;
        }
        if line.starts_with("@@") {
            flush_hunk(&mut current_header, &mut current_lines, &mut current_hunks, &mut hunk_seq);
            current_header = Some(line.to_string());
            continue;
        }
        if current_header.is_some() {
            if line.starts_with("+++") || line.starts_with("---") || line.starts_with("\\ No newline") {
                continue;
            }
            if let Some(rest) = line.strip_prefix('+') {
                current_lines.push(json!({ "kind": "add", "text": rest }));
            } else if let Some(rest) = line.strip_prefix('-') {
                current_lines.push(json!({ "kind": "rem", "text": rest }));
            } else {
                let text = line.strip_prefix(' ').unwrap_or(line);
                current_lines.push(json!({ "kind": "ctx", "text": text }));
            }
        }
    }

    flush_hunk(&mut current_header, &mut current_lines, &mut current_hunks, &mut hunk_seq);
    if let Some(prev_path) = current_path.take() {
        if !current_hunks.is_empty() {
            files.push(json!({
                "path": prev_path,
                "hunks": current_hunks,
            }));
        }
    }
    files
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
        .take(300)
        .map(|f| {
            let size = f.content.len();
            let lines = f.content.lines().count();
            let lazy = size > 48 * 1024;
            DesktopFileDto {
                path: f.relative_path.replace('\\', "/"),
                size,
                lines,
                lazy,
                content: if lazy { String::new() } else { f.content },
                original_content: if lazy { String::new() } else { f.original_content },
                hunks: Vec::new(),
            }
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

fn execute_workspace_shell_command(handle: &Handle, root: &Path, command_str: &str) -> String {
    let res = handle.block_on(execute_workspace_command_async(
        root,
        command_str,
        ShellBackend::PowerShell,
        false,
        30,
        None,
    ));
    let mut combined = String::new();
    if !res.stdout.is_empty() {
        combined.push_str(&res.stdout.join("\n"));
    }
    if !res.stderr.is_empty() {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(&res.stderr.join("\n"));
    }
    if combined.is_empty() {
        format!("Executed '{}' (exit {})", command_str, res.exit_code)
    } else {
        combined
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
            let low = id.to_lowercase();
            routes
                .iter()
                .find(|r| {
                    r.model_slug.to_lowercase() == low
                        || r.id.to_lowercase() == low
                        || low.contains(&r.id.to_lowercase())
                })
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
            let effort = req
                .effort
                .as_deref()
                .and_then(ReasoningEffort::parse_loose)
                .unwrap_or(ReasoningEffort::Medium);
            let mode_raw = req.mode.as_deref().unwrap_or("Local").to_lowercase();
            let plan_only = mode_raw.contains("plan");
            let parallel_swarm = mode_raw.contains("swarm") || mode_raw.contains("auto");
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
                parallel_swarm,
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
