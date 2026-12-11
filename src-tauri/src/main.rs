#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Mutex;

use castforge_native::engine::credentials::{
    inspect_encrypted_vault_summary, save_secrets_to_encrypted_git_vault,
    unlock_encrypted_git_vault_with_pin, ProviderId,
};
use castforge_native::engine::git_worktree::{
    create_agent_worktree, list_worktrees, GitWorktreeInfo,
};
use serde::Serialize;
use tauri::State;

struct DesktopState {
    workspace_root: Mutex<PathBuf>,
}

#[derive(Serialize)]
struct VaultStatusResponse {
    exists: bool,
    cipher: String,
    has_passphrase: bool,
    providers_present: Vec<String>,
    updated_at: String,
}

#[derive(Serialize)]
struct VaultActionResponse {
    ok: bool,
    message: Option<String>,
    error: Option<String>,
}

#[tauri::command]
fn vault_status(state: State<'_, DesktopState>) -> VaultStatusResponse {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    match inspect_encrypted_vault_summary(&root) {
        Some(summary) if summary.exists => VaultStatusResponse {
            exists: true,
            cipher: "AES-256-GCM".to_string(),
            has_passphrase: summary.has_passphrase,
            providers_present: summary.provider_labels,
            updated_at: summary.updated_at,
        },
        _ => VaultStatusResponse {
            exists: false,
            cipher: "AES-256-GCM".to_string(),
            has_passphrase: false,
            providers_present: Vec::new(),
            updated_at: String::new(),
        },
    }
}

#[tauri::command]
fn vault_encrypt(
    state: State<'_, DesktopState>,
    provider: String,
    api_key: String,
    pin: String,
    passphrase: String,
) -> VaultActionResponse {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    let pid = ProviderId::from_key_name(provider.trim()).unwrap_or(ProviderId::Nvidia);
    match save_secrets_to_encrypted_git_vault(&root, &pin, &passphrase, &[(pid, api_key)]) {
        Ok(count) => VaultActionResponse {
            ok: true,
            message: Some(format!(
                "Encrypted {} key(s) into .castforge-vault.enc.json (AES-256-GCM).",
                count
            )),
            error: None,
        },
        Err(err) => VaultActionResponse {
            ok: false,
            message: None,
            error: Some(err.to_string()),
        },
    }
}

#[tauri::command]
fn vault_verify_pin(
    state: State<'_, DesktopState>,
    pin: String,
    passphrase: String,
) -> VaultActionResponse {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    match unlock_encrypted_git_vault_with_pin(&root, &pin, &passphrase) {
        Ok(providers) => {
            let names: Vec<&str> = providers.iter().map(|p| p.display_name()).collect();
            VaultActionResponse {
                ok: true,
                message: Some(format!(
                    "Unlocked {} encrypted provider key(s): {}",
                    names.len(),
                    names.join(", ")
                )),
                error: None,
            }
        }
        Err(err) => VaultActionResponse {
            ok: false,
            message: None,
            error: Some(err.to_string()),
        },
    }
}

#[tauri::command]
fn pick_workspace_folder(state: State<'_, DesktopState>) -> Option<String> {
    let picked = rfd::FileDialog::new()
        .set_title("Open Castforge Workspace Folder")
        .pick_folder()?;
    if let Ok(mut guard) = state.workspace_root.lock() {
        *guard = picked.clone();
    }
    Some(picked.display().to_string())
}

#[tauri::command]
fn list_git_worktrees(state: State<'_, DesktopState>) -> Result<Vec<GitWorktreeInfo>, String> {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    list_worktrees(&root).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_git_worktree(
    state: State<'_, DesktopState>,
    branch: String,
) -> Result<GitWorktreeInfo, String> {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    create_agent_worktree(&root, &branch, "Coordinator", Vec::new()).map_err(|e| e.to_string())
}

use castforge_native::engine::audit::TokenUsage;
use castforge_native::engine::reliability_guard::{
    export_redacted_diagnostic_bundle, revoke_workspace_trust, run_prelaunch_reliability_suite,
    trust_workspace, PrelaunchSuiteReport,
};

#[tauri::command]
fn run_reliability_suite(state: State<'_, DesktopState>) -> PrelaunchSuiteReport {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    run_prelaunch_reliability_suite(&root)
}

#[tauri::command]
fn export_diagnostic_bundle(state: State<'_, DesktopState>) -> Result<String, String> {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    export_redacted_diagnostic_bundle(&root, &TokenUsage::default())
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_workspace_trust(state: State<'_, DesktopState>, trusted: bool) -> Result<bool, String> {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    if trusted {
        trust_workspace(&root).map_err(|e| e.to_string())?;
    } else {
        revoke_workspace_trust(&root).map_err(|e| e.to_string())?;
    }
    Ok(trusted)
}

#[tauri::command]
fn desktop_state(state: State<'_, DesktopState>) -> serde_json::Value {
    use castforge_native::engine::checkpoints::load_checkpoints;
    use castforge_native::engine::git_worktree::current_branch;
    use castforge_native::engine::reliability_guard::is_workspace_trusted;
    use castforge_native::engine::workspace::load_workspace_from_disk;

    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    let files: Vec<serde_json::Value> = load_workspace_from_disk(&root)
        .unwrap_or_default()
        .into_iter()
        .take(300)
        .map(|f| {
            let size = f.content.len();
            let lines = f.content.lines().count();
            let lazy = size > 48 * 1024;
            serde_json::json!({
                "path": f.relative_path.replace('\\', "/"),
                "size": size,
                "lines": lines,
                "lazy": lazy,
                "content": if lazy { String::new() } else { f.content },
                "originalContent": if lazy { String::new() } else { f.original_content },
                "hunks": [],
            })
        })
        .collect();
    let checkpoints: Vec<serde_json::Value> = load_checkpoints(&root)
        .into_iter()
        .map(|cp| {
            serde_json::json!({
                "id": cp.id,
                "label": cp.label,
                "time": cp.created_at,
                "files": cp.file_count,
            })
        })
        .collect();
    let worktrees = list_worktrees(&root).unwrap_or_default();
    serde_json::json!({
        "ok": true,
        "native_desktop": true,
        "workspace_root": root.display().to_string(),
        "workspace_name": root.file_name().and_then(|s| s.to_str()).unwrap_or("workspace"),
        "branch": current_branch(&root),
        "trusted": is_workspace_trusted(&root),
        "file_count": files.len(),
        "files": files,
        "worktrees": worktrees,
        "checkpoints": checkpoints,
    })
}

#[tauri::command]
fn file_read(state: State<'_, DesktopState>, path: String) -> Result<serde_json::Value, String> {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    let abs = castforge_native::engine::workspace::resolve_confined_path(&root, &path)
        .map_err(|e| e.to_string())?;
    let content = std::fs::read_to_string(&abs).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "ok": true, "path": path, "content": content }))
}

#[tauri::command]
fn file_save(
    state: State<'_, DesktopState>,
    path: String,
    content: String,
) -> Result<serde_json::Value, String> {
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    castforge_native::engine::workspace::write_confined_file(&root, &path, &content)
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "ok": true, "path": path, "message": format!("Saved {} atomically.", path) }))
}

#[tauri::command]
fn shell_exec(
    state: State<'_, DesktopState>,
    command: String,
    approved_override: Option<bool>,
) -> serde_json::Value {
    use castforge_native::engine::sandbox::{execute_workspace_command, PolicyVerdict, ShellBackend};
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    let res = execute_workspace_command(
        &root,
        &command,
        ShellBackend::PowerShell,
        approved_override.unwrap_or(false),
    );
    let requires_approval = matches!(res.verdict, PolicyVerdict::RequireApproval { .. })
        && !approved_override.unwrap_or(false);
    let mut lines = vec![format!("$ {}", command)];
    lines.extend(res.stdout.iter().cloned());
    lines.extend(res.stderr.iter().cloned());
    serde_json::json!({
        "ok": res.ok,
        "exitCode": res.exit_code,
        "requiresApproval": requires_approval,
        "blocked": !res.ok && (requires_approval || matches!(res.verdict, PolicyVerdict::Deny { .. })),
        "output": lines.iter().skip(1).cloned().collect::<Vec<_>>().join("\n"),
        "lines": lines,
    })
}

#[tauri::command]
fn git_diff(state: State<'_, DesktopState>) -> serde_json::Value {
    use castforge_native::engine::sandbox::{execute_workspace_command, ShellBackend};
    use castforge_native::ui::webview_host::parse_unified_git_diff_json;
    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    let res = execute_workspace_command(&root, "git diff --unified=3 --no-color", ShellBackend::DirectTool, false);
    let raw_diff = res.stdout.join("\n");
    let files = parse_unified_git_diff_json(&raw_diff);
    serde_json::json!({
        "ok": true,
        "rawDiff": raw_diff,
        "files": files,
    })
}

#[tauri::command]
async fn agent_chat(
    state: State<'_, DesktopState>,
    prompt: String,
    model: Option<String>,
    mode: Option<String>,
    effort: Option<String>,
    history: Option<Vec<serde_json::Value>>,
) -> Result<serde_json::Value, String> {
    use castforge_native::engine::autonomous_agent::{
        run_autonomous_v3_mission_with_control, AgentExecutionControl, AgentTraceStep,
    };
    use castforge_native::engine::credentials::{resolve_secret_for_http, ProviderId};
    use castforge_native::engine::llm_router::{default_model_routes, discover_local_models};
    use castforge_native::engine::repo_index::LargeRepoIndex;
    use castforge_native::engine::sessions::{PermissionMode, ReasoningEffort};

    let root = state
        .workspace_root
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| PathBuf::from("."));
    let mut routes = default_model_routes();
    let has_cred = |p: ProviderId| {
        p == ProviderId::OllamaUrl
            || resolve_secret_for_http(p)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
    };
    let requested_raw = model.as_deref().unwrap_or("castforge-local").trim();
    let requested_low = requested_raw.to_lowercase();
    let is_builtin_local = requested_low.is_empty()
        || matches!(
            requested_low.as_str(),
            "castforge-local" | "castforge local engine" | "local" | "local-engine" | "offline"
        );
    if !is_builtin_local && (requested_low.contains("ollama") || requested_low.contains("lmstudio")) {
        routes.extend(discover_local_models().await);
    }

    let route = if is_builtin_local {
        routes
            .iter()
            .find(|r| r.id == "castforge-local")
            .cloned()
            .unwrap_or_else(|| routes[0].clone())
    } else if let Some(matched) = routes.iter().find(|r| {
        r.id.to_lowercase() == requested_low
            || r.model_slug.to_lowercase() == requested_low
            || r.display_name.to_lowercase() == requested_low
    }) {
        matched.clone()
    } else {
        return Ok(serde_json::json!({
            "ok": false,
            "status": "FAILED",
            "errorKind": "unknown_model",
            "requestedModel": requested_raw,
            "resolvedModel": requested_raw,
            "errorSummary": format!("Unknown model '{}'. Select a model from the picker or switch explicitly to Castforge Local Engine.", requested_raw),
        }));
    };

    if route.provider != ProviderId::OllamaUrl && !has_cred(route.provider) {
        let provider_name = route.provider.display_name();
        let summary = format!(
            "No API key is saved or unlocked for {} ({}). Add a provider API key in Customize -> Keys & Vault, or switch explicitly to Castforge Local Engine.",
            provider_name, route.display_name
        );
        return Ok(serde_json::json!({
            "ok": false,
            "live": false,
            "status": "FAILED",
            "errorKind": "missing_key",
            "requestedProvider": provider_name,
            "resolvedProvider": provider_name,
            "requestedModel": route.model_slug,
            "resolvedModel": route.model_slug,
            "model": route.model_slug,
            "prose": summary,
            "errorSummary": summary,
            "errorDetails": format!(
                "Selected Provider: {}\nSelected Model ID: {}\nCross-Provider Fallback: Disabled (explicit user selection required)",
                provider_name, route.model_slug
            ),
            "editedFiles": [],
            "traces": [],
        }));
    }

    let eff = effort
        .as_deref()
        .and_then(ReasoningEffort::parse_loose)
        .unwrap_or(ReasoningEffort::Medium);
    let mode_low = mode.as_deref().unwrap_or("Local").to_lowercase();
    let plan_only = mode_low.contains("plan");
    let swarm = mode_low.contains("swarm") || mode_low.contains("auto");
    let mut control = AgentExecutionControl::default();
    control.permission_mode = if plan_only {
        PermissionMode::Plan
    } else {
        PermissionMode::Auto
    };
    if let Some(hist) = history {
        control.prior_history = hist
            .into_iter()
            .filter_map(|item| {
                let role = item.get("role")?.as_str()?.to_string();
                let text = item.get("text")?.as_str()?.to_string();
                Some((role, text))
            })
            .collect();
    }
    let index = LargeRepoIndex::build(&root, None);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AgentTraceStep>();
    let outcome = run_autonomous_v3_mission_with_control(
        &root, &index, &prompt, &route, eff, false, plan_only, swarm, tx, control,
    )
    .await
    .map_err(|e| castforge_native::engine::credentials::redact_secrets(&e.to_string()))?;
    let mut traces = Vec::new();
    while let Ok(step) = rx.try_recv() {
        traces.push(serde_json::json!({
            "verb": step.tool.to_uppercase(),
            "arg": step.file_path.unwrap_or_else(|| step.summary.clone()),
            "detail": step.summary,
        }));
    }
    Ok(serde_json::json!({
        "ok": true,
        "live": true,
        "prose": outcome.architecture_summary,
        "model": outcome.model_used,
        "requestedProvider": route.provider.display_name(),
        "resolvedProvider": route.provider.display_name(),
        "requestedModel": route.model_slug,
        "resolvedModel": outcome.model_used,
        "editedFiles": outcome.edited_files.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
        "meta": format!("{} / {} tok · {} edit(s)", outcome.total_usage.input_tokens, outcome.total_usage.output_tokens, outcome.edited_files.len()),
        "traces": traces,
    }))
}

fn main() {
    let initial_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    tauri::Builder::default()
        .manage(DesktopState {
            workspace_root: Mutex::new(initial_root),
        })
        .invoke_handler(tauri::generate_handler![
            desktop_state,
            file_read,
            file_save,
            git_diff,
            shell_exec,
            agent_chat,
            vault_status,
            vault_encrypt,
            vault_verify_pin,
            pick_workspace_folder,
            list_git_worktrees,
            create_git_worktree,
            run_reliability_suite,
            export_diagnostic_bundle,
            set_workspace_trust
        ])
        .run(tauri::generate_context!())
        .expect("error while running Castforge Studio Tauri desktop app");
}
