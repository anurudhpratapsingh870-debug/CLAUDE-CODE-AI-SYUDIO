use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    OpenWorkspaceFolder,
    RunTests,
    Quit,
}

pub struct WindowsTrayHandle {
    _tray: Option<TrayIcon>,
    show_id: MenuId,
    open_id: MenuId,
    tests_id: MenuId,
    quit_id: MenuId,
}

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

/// Applies native Windows 11 DWM Mica translucency (falling back to Acrylic on Windows 10).
pub fn apply_windows_mica(cc: &eframe::CreationContext<'_>) -> &'static str {
    #[cfg(target_os = "windows")]
    {
        if window_vibrancy::apply_mica(cc, Some(true)).is_ok() {
            return "Windows 11 Mica (DWM)";
        }
        if window_vibrancy::apply_acrylic(cc, Some((11, 14, 20, 230))).is_ok() {
            return "Windows 10 Acrylic";
        }
        "Windows Standard Surface"
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cc;
        "Obsidian Surface"
    }
}

/// Generates a clean 16x16 cobalt-obsidian RGBA icon in memory so zero external .ico asset is required.
fn build_castforge_rgba_icon() -> Icon {
    let size = 16usize;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let border = x == 0 || y == 0 || x == size - 1 || y == size - 1;
            let inner_mark = (x >= 4 && x <= 11 && (y == 4 || y == 11))
                || (x == 4 && y >= 4 && y <= 11);
            if border {
                rgba.extend_from_slice(&[59, 130, 246, 255]); // #3B82F6 border
            } else if inner_mark {
                rgba.extend_from_slice(&[147, 197, 253, 255]); // #93C5FD glyph
            } else {
                rgba.extend_from_slice(&[11, 14, 20, 255]); // #0B0E14 obsidian
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).expect("valid 16x16 RGBA tray icon")
}
