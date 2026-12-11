#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use castforge_native::engine::audit::{
    append_runtime_log, install_panic_log_hook, runtime_log_path,
};
use castforge_native::engine::workspace::{load_app_preferences, resolve_startup_workspace};
use castforge_native::platform::windows_shell::{
    build_castforge_window_icon, detect_renderer_label,
};
use castforge_native::ui::ide_app::CastforgeNativeApp;
use eframe::egui;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

struct CliOptions {
    workspace: Option<PathBuf>,
    force_wgpu: bool,
}

fn parse_cli_args() -> CliOptions {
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
    CliOptions {
        workspace,
        force_wgpu,
    }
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
    install_panic_log_hook("castforge-native");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed starting Castforge Tokio async runtime");

    let cli = parse_cli_args();
    let cwd = std::env::current_dir().ok();
    let exe_path = std::env::current_exe().ok();
    let exe_dir = exe_path
        .as_ref()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let prefs = load_app_preferences();

    let initial_workspace = resolve_startup_workspace(
        cli.workspace.as_deref(),
        cwd.as_deref(),
        exe_dir.as_deref(),
        prefs.last_workspace.as_deref(),
    );

    let build_version = env!("CARGO_PKG_VERSION");
    let build_commit = option_env!("CASTFORGE_BUILD_COMMIT").unwrap_or("unknown");

    append_runtime_log(
        "INFO",
        "castforge-native",
        &format!(
            "Startup: version={} commit={} exe={:?} initial_workspace={:?} force_wgpu={} log_file={}",
            build_version,
            build_commit,
            exe_path,
            initial_workspace,
            cli.force_wgpu,
            runtime_log_path().display()
        ),
    );

    let tokio_handle = runtime.handle().clone();

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let has_x11 = std::env::var_os("DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if !has_x11 && !has_wayland {
            append_runtime_log(
                "WARN",
                "castforge-native",
                "No DISPLAY or WAYLAND_DISPLAY set on Unix; exiting cleanly with code 2.",
            );
            eprintln!(
                "Castforge GUI cannot open a native window because neither DISPLAY nor WAYLAND_DISPLAY is set in this headless environment.\nRun 'castforge' for the native terminal UI or 'castforge serve --workspace <dir>' for headless service mode."
            );
            std::process::exit(2);
        }
    }

    // 100% Pure Native Rust GPU Desktop Window (`eframe` / `egui`) — zero browser or WebView2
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
                let renderer_lbl = detect_renderer_label(cc);
                append_runtime_log(
                    "INFO",
                    "castforge-native",
                    &format!("Window created cleanly using renderer={}", renderer_lbl),
                );
                Ok(Box::new(CastforgeNativeApp::new(
                    cc,
                    tokio_handle.clone(),
                    initial_workspace.clone(),
                )))
            }
        }),
    );

    if let Err(ref err) = res {
        append_runtime_log(
            "ERROR",
            "castforge-native",
            &format!("Primary renderer {:?} exited with error: {}", primary_renderer, err),
        );
    }

    if res.is_err() && std::env::var_os("CASTFORGE_RENDERER_FALLBACK").is_none() {
        if let Ok(exe) = std::env::current_exe() {
            let fallback_flag = if primary_renderer == eframe::Renderer::Glow {
                "--wgpu"
            } else {
                "--opengl"
            };
            append_runtime_log(
                "INFO",
                "castforge-native",
                &format!("Spawning one-shot renderer fallback child with {}", fallback_flag),
            );
            let mut cmd = Command::new(exe);
            cmd.env("CASTFORGE_RENDERER_FALLBACK", "1")
                .arg(fallback_flag);
            if let Some(ws) = &cli.workspace {
                cmd.arg("--workspace").arg(ws);
            }
            if let Ok(status) = cmd.status() {
                if status.success() {
                    return Ok(());
                }
            }
        }
    }

    res
}
