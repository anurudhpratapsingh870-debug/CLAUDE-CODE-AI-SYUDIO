#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use castforge_native::engine::workspace::{load_app_preferences, resolve_startup_workspace};
use castforge_native::platform::windows_shell::build_castforge_window_icon;
use castforge_native::ui::ide_app::CastforgeNativeApp;
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

fn parse_cli_args() -> (Option<PathBuf>, bool) {
    let mut args = std::env::args_os().skip(1);
    let mut workspace: Option<PathBuf> = None;
    let mut force_wgpu = false;

    while let Some(arg) = args.next() {
        let s = arg.to_string_lossy();
        if s == "--wgpu" || s == "--dx12" {
            force_wgpu = true;
        } else if s == "--opengl" || s == "--glow" {
            force_wgpu = false;
        } else if s == "--workspace" {
            if let Some(dir) = args.next() {
                workspace = Some(PathBuf::from(dir));
            }
        } else if !s.starts_with('-') && workspace.is_none() {
            workspace = Some(PathBuf::from(arg));
        }
    }
    (workspace, force_wgpu)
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
            .with_title("Castforge — Autonomous Coding Agent & Automation Studio")
            .with_inner_size([1360.0, 860.0])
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

    let (cli_workspace, force_wgpu) = parse_cli_args();
    let cwd = std::env::current_dir().ok();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let prefs = load_app_preferences();

    let initial_workspace = resolve_startup_workspace(
        cli_workspace.as_deref(),
        cwd.as_deref(),
        exe_dir.as_deref(),
        prefs.last_workspace.as_deref(),
    );

    let tokio_handle = runtime.handle().clone();
    let icon = Arc::new(build_castforge_window_icon());

    // Default to OpenGL (Glow) on Windows/Desktop so fractional DPI scaling (125%/150%),
    // frame presentation, and exact 1:1 mouse hit-testing remain crisp across Intel/AMD/NVIDIA GPUs.
    // Falls back to Wgpu automatically if Glow initialization fails, or when --wgpu is passed.
    let primary_renderer = if force_wgpu {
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
