#[cfg(any(target_os = "windows", target_os = "macos"))]
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    OpenWorkspaceFolder,
    RunTests,
    Quit,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub struct WindowsTrayHandle {
    _tray: Option<TrayIcon>,
    show_id: MenuId,
    open_id: MenuId,
    tests_id: MenuId,
    quit_id: MenuId,
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub struct WindowsTrayHandle;

#[cfg(any(target_os = "windows", target_os = "macos"))]
impl WindowsTrayHandle {
    /// Initializes the native Windows 11 system tray icon and context menu.
    pub fn initialize() -> Self {
        let menu = Menu::new();
        let show_item = MenuItem::new("Show Castforge IDE", true, None);
        let open_item = MenuItem::new("Open Local Folder...", true, None);
        let tests_item = MenuItem::new("Run Sandbox Tests", true, None);
        let quit_item = MenuItem::new("Quit Castforge", true, None);

        let show_id = show_item.id().clone();
        let open_id = open_item.id().clone();
        let tests_id = tests_item.id().clone();
        let quit_id = quit_item.id().clone();

        let _ = menu.append(&show_item);
        let _ = menu.append(&open_item);
        let _ = menu.append(&tests_item);
        let _ = menu.append(&quit_item);

        let icon = build_castforge_rgba_icon();
        let tray = TrayIconBuilder::new()
            .with_tooltip("Castforge Native — Autonomous Windows 11 IDE")
            .with_menu(Box::new(menu))
            .with_icon(icon)
            .build()
            .ok();

        Self {
            _tray: tray,
            show_id,
            open_id,
            tests_id,
            quit_id,
        }
    }

    pub fn poll_action(&self) -> Option<TrayAction> {
        if let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.show_id {
                return Some(TrayAction::ShowWindow);
            }
            if event.id == self.open_id {
                return Some(TrayAction::OpenWorkspaceFolder);
            }
            if event.id == self.tests_id {
                return Some(TrayAction::RunTests);
            }
            if event.id == self.quit_id {
                return Some(TrayAction::Quit);
            }
        }
        None
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
impl WindowsTrayHandle {
    pub fn initialize() -> Self {
        Self
    }

    pub fn poll_action(&self) -> Option<TrayAction> {
        None
    }
}

/// Reports the active GPU presentation backend without altering DWM client margins.
pub fn detect_renderer_label(cc: &eframe::CreationContext<'_>) -> &'static str {
    if cc.wgpu_render_state.is_some() {
        if cfg!(target_os = "windows") {
            "Windows Native (WGPU / DX12)"
        } else {
            "Native (WGPU)"
        }
    } else if cfg!(target_os = "windows") {
        "Windows Native (OpenGL)"
    } else {
        "Native (OpenGL)"
    }
}

/// Generates a 32x32 RGBA window/taskbar icon for Castforge Native.
pub fn build_castforge_window_icon() -> eframe::egui::IconData {
    let size = 32usize;
    let rgba = generate_castforge_icon_rgba(size);
    eframe::egui::IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

/// Generates a clean 16x16 RGBA icon in memory for the Windows system tray.
#[cfg(any(target_os = "windows", target_os = "macos"))]
fn build_castforge_rgba_icon() -> Icon {
    let size = 16usize;
    let rgba = generate_castforge_icon_rgba(size);
    Icon::from_rgba(rgba, size as u32, size as u32).expect("valid 16x16 RGBA tray icon")
}

fn generate_castforge_icon_rgba(size: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let border = x == 0 || y == 0 || x == size - 1 || y == size - 1;
            let nx = (x as f32) / (size as f32);
            let ny = (y as f32) / (size as f32);
            let inner_mark = (nx >= 0.25 && nx <= 0.72 && (ny >= 0.24 && ny <= 0.36 || ny >= 0.64 && ny <= 0.76))
                || (nx >= 0.25 && nx <= 0.37 && ny >= 0.24 && ny <= 0.76);
            if border {
                rgba.extend_from_slice(&[217, 119, 87, 255]); // Warm copper accent border
            } else if inner_mark {
                rgba.extend_from_slice(&[244, 244, 240, 255]); // Crisp off-white 'C' glyph
            } else {
                rgba.extend_from_slice(&[24, 24, 27, 255]); // Charcoal obsidian base
            }
        }
    }
    rgba
}
