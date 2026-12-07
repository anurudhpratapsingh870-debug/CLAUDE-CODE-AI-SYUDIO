#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use castforge_native::ui::ide_app::CastforgeNativeApp;
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed starting Castforge Tokio async runtime");

    let initial_workspace = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Castforge v3 — Pure Rust Autonomous Agent Command Center")
            .with_inner_size([1480.0, 920.0])
            .with_min_inner_size([1080.0, 700.0])
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };

    let tokio_handle = runtime.handle().clone();
    eframe::run_native(
        "Castforge v3",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(CastforgeNativeApp::new(
                cc,
                tokio_handle.clone(),
                initial_workspace.clone(),
            )))
        }),
    )
}
