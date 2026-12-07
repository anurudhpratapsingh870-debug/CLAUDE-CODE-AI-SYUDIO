#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::Command;

#[tauri::command]
fn get_host_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

#[tauri::command]
fn check_local_toolchain() -> serde_json::Value {
    let git_ok = Command::new("git").arg("--version").output().is_ok();
    let node_ok = Command::new("node").arg("--version").output().is_ok();
    let docker_ok = Command::new("docker").arg("--version").output().is_ok();
    serde_json::json!({
        "git": git_ok,
        "node": node_ok,
        "docker": docker_ok,
        "os": std::env::consts::OS
    })
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_host_platform,
            check_local_toolchain
        ])
        .run(tauri::generate_context!())
        .expect("error while running Castforge desktop runtime");
}
