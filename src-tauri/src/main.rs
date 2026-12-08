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

fn main() {
    let initial_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    tauri::Builder::default()
        .manage(DesktopState {
            workspace_root: Mutex::new(initial_root),
        })
        .invoke_handler(tauri::generate_handler![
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
