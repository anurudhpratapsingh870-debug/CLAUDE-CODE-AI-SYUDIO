#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use castforge_native::engine::workspace::{load_app_preferences, resolve_startup_workspace};
use castforge_native::platform::windows_shell::build_castforge_window_icon;
use castforge_native::ui::ide_app::CastforgeNativeApp;
use castforge_native::ui::webview_host::spawn_embedded_engine_server;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;

struct CliOptions {
    workspace: Option<PathBuf>,
    force_wgpu: bool,
    force_egui: bool,
}

fn parse_cli_args() -> CliOptions {
    let mut args = std::env::args_os().skip(1);
    let mut workspace: Option<PathBuf> = None;
    let mut force_wgpu = false;
    let mut force_egui = false;

    while let Some(arg) = args.next() {
        let s = arg.to_string_lossy();
        if s == "--wgpu" || s == "--dx12" {
            force_wgpu = true;
        } else if s == "--opengl" || s == "--glow" {
            force_wgpu = false;
        } else if s == "--egui" || s == "--gpu-canvas" {
            force_egui = true;
        } else if s == "--workspace" {
            if let Some(dir) = args.next() {
                workspace = Some(PathBuf::from(dir));
            }
        } else if !s.starts_with('-') && workspace.is_none() {
            workspace = Some(PathBuf::from(arg));
        }
    }
    CliOptions {
        workspace,
        force_wgpu,
        force_egui,
    }
}

/// Locates the native OS Chromium / Edge WebView shell binary on Windows, macOS, or Linux
/// so Castforge can open a chromeless native HTML5/CSS3/SVG desktop app window (`--app=...`)
/// with zero address bar, zero browser tabs, and full 60/120fps CSS animations.
fn find_native_webview_shell_binary() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        let candidates = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        ];
        for cand in candidates {
            let p = PathBuf::from(cand);
            if p.is_file() {
                return Some(p);
            }
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            for rel in [
                r"Microsoft\Edge\Application\msedge.exe",
                r"Google\Chrome\Application\chrome.exe",
            ] {
                let p = Path::new(&local_app).join(rel);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        for cand in [
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ] {
            let p = PathBuf::from(cand);
            if p.is_file() {
                return Some(p);
            }
        }
    } else {
        for bin in ["microsoft-edge", "google-chrome", "chromium", "chromium-browser"] {
            if let Ok(out) = Command::new("which").arg(bin).output() {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(PathBuf::from(s));
                    }
                }
            }
        }
    }
    None
}

fn try_launch_native_html_desktop_window(server_url: &str) -> Option<Child> {
    let shell_bin = find_native_webview_shell_binary()?;
    let profile_dir = std::env::temp_dir().join("castforge-studio-desktop-shell-v3");
    let _ = std::fs::create_dir_all(&profile_dir);

    let app_arg = format!("--app={}", server_url);
    let profile_arg = format!("--user-data-dir={}", profile_dir.display());

    Command::new(shell_bin)
        .arg(app_arg)
        .arg(profile_arg)
        .arg("--window-size=1440,900")
        .arg("--new-window")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-extensions")
        .arg("--disable-features=Translate,msEdgeSidebarV2")
        .spawn()
        .ok()
}

fn build_native_options(
    renderer: eframe::Renderer,
    icon: Arc<egui::IconData>,
) -> eframe::NativeOptions {
    eframe::NativeOptions {
        renderer,
        vsync: true,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        persist_window: true,
        centered: true,
        viewport: egui::ViewportBuilder::default()
            .with_title("Castforge — Autonomous Coding Studio")
            .with_inner_size([1420.0, 880.0])
            .with_min_inner_size([860.0, 560.0])
            .with_decorations(true)
            .with_transparent(false)
            .with_icon(icon),
        ..Default::default()
    }
}

fn main() -> eframe::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed starting Castforge Tokio async runtime");

    let cli = parse_cli_args();
    let cwd = std::env::current_dir().ok();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let prefs = load_app_preferences();

    let initial_workspace = resolve_startup_workspace(
        cli.workspace.as_deref(),
        cwd.as_deref(),
        exe_dir.as_deref(),
        prefs.last_workspace.as_deref(),
    );

    let tokio_handle = runtime.handle().clone();

    // 1. Always start the embedded Rust HTTP+RPC Engine Server (`src/ui/webview_host.rs`)
    //    so the 100% HTML5/CSS3/SVG/JS studio UI is backed directly by native Rust `src/engine/*`.
    if !cli.force_egui {
        if let Ok((server_url, last_activity_ms)) =
            spawn_embedded_engine_server(initial_workspace.clone(), tokio_handle.clone())
        {
            if let Some(mut child) = try_launch_native_html_desktop_window(&server_url) {
                let launched_at = std::time::Instant::now();
                let _ = child.wait();
                // On Windows/macOS, Edge may hand off `--app=` to an existing profile process
                // and exit in < 2.5s; keep the embedded Rust engine alive while heartbeats arrive.
                if launched_at.elapsed() < std::time::Duration::from_millis(2500) {
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let last = last_activity_ms.load(std::sync::atomic::Ordering::Relaxed);
                        if now_ms.saturating_sub(last) > 10_000 {
                            break;
                        }
                    }
                }
                return Ok(());
            }
        }
    }

    // 2. Fallback / `--egui` GPU Desktop Window (also styled to match the Web Studio UI)
    let icon = Arc::new(build_castforge_window_icon());
    let primary_renderer = if cli.force_wgpu {
        eframe::Renderer::Wgpu
    } else {
        eframe::Renderer::Glow
    };

    let res = eframe::run_native(
        "Castforge",
        build_native_options(primary_renderer, Arc::clone(&icon)),
        Box::new({
            let tokio_handle = tokio_handle.clone();
            let initial_workspace = initial_workspace.clone();
            move |cc| {
                Ok(Box::new(CastforgeNativeApp::new(
                    cc,
                    tokio_handle.clone(),
                    initial_workspace.clone(),
                )))
            }
        }),
    );

    if res.is_err() {
        let fallback_renderer = if primary_renderer == eframe::Renderer::Glow {
            eframe::Renderer::Wgpu
        } else {
            eframe::Renderer::Glow
        };
        return eframe::run_native(
            "Castforge",
            build_native_options(fallback_renderer, icon),
            Box::new(move |cc| {
                Ok(Box::new(CastforgeNativeApp::new(
                    cc,
                    tokio_handle.clone(),
                    initial_workspace.clone(),
                )))
            }),
        );
    }

    res
}
