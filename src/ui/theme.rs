use crate::engine::sessions::ThemeMode;
use eframe::egui;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct ThemePalette {
    pub canvas: egui::Color32,
    pub rail: egui::Color32,
    pub surface: egui::Color32,
    pub surface_subtle: egui::Color32,
    pub user_bubble_bg: egui::Color32,
    pub code_chip_bg: egui::Color32,
    pub border: egui::Color32,
    pub ink: egui::Color32,
    pub ink_muted: egui::Color32,
    pub accent: egui::Color32,
    pub accent_soft: egui::Color32,
    pub green_fg: egui::Color32,
    pub green_bg: egui::Color32,
    pub red_fg: egui::Color32,
    pub red_bg: egui::Color32,
    pub amber_fg: egui::Color32,
    pub amber_bg: egui::Color32,
    pub blue_fg: egui::Color32,
    pub blue_bg: egui::Color32,
}

impl ThemePalette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self {
                canvas: egui::Color32::from_rgb(252, 252, 250),
                rail: egui::Color32::from_rgb(243, 242, 238),
                surface: egui::Color32::from_rgb(255, 255, 255),
                surface_subtle: egui::Color32::from_rgb(235, 234, 228),
                user_bubble_bg: egui::Color32::from_rgb(218, 232, 252),
                code_chip_bg: egui::Color32::from_rgb(240, 239, 233),
                border: egui::Color32::from_rgb(225, 223, 217),
                ink: egui::Color32::from_rgb(24, 24, 23),
                ink_muted: egui::Color32::from_rgb(107, 106, 100),
                accent: egui::Color32::from_rgb(204, 102, 66),
                accent_soft: egui::Color32::from_rgb(252, 239, 234),
                green_fg: egui::Color32::from_rgb(22, 130, 62),
                green_bg: egui::Color32::from_rgb(224, 249, 233),
                red_fg: egui::Color32::from_rgb(185, 28, 28),
                red_bg: egui::Color32::from_rgb(254, 229, 229),
                amber_fg: egui::Color32::from_rgb(175, 82, 10),
                amber_bg: egui::Color32::from_rgb(254, 244, 206),
                blue_fg: egui::Color32::from_rgb(37, 99, 235),
                blue_bg: egui::Color32::from_rgb(219, 234, 254),
            },
            ThemeMode::Dark => Self {
                canvas: egui::Color32::from_rgb(22, 23, 27),
                rail: egui::Color32::from_rgb(16, 17, 20),
                surface: egui::Color32::from_rgb(30, 32, 37),
                surface_subtle: egui::Color32::from_rgb(40, 43, 50),
                user_bubble_bg: egui::Color32::from_rgb(34, 54, 82),
                code_chip_bg: egui::Color32::from_rgb(44, 47, 55),
                border: egui::Color32::from_rgb(52, 55, 64),
                ink: egui::Color32::from_rgb(241, 243, 246),
                ink_muted: egui::Color32::from_rgb(154, 160, 170),
                accent: egui::Color32::from_rgb(217, 119, 87),
                accent_soft: egui::Color32::from_rgb(54, 34, 28),
                green_fg: egui::Color32::from_rgb(74, 222, 128),
                green_bg: egui::Color32::from_rgb(20, 48, 32),
                red_fg: egui::Color32::from_rgb(248, 113, 113),
                red_bg: egui::Color32::from_rgb(60, 24, 24),
                amber_fg: egui::Color32::from_rgb(251, 191, 36),
                amber_bg: egui::Color32::from_rgb(56, 42, 18),
                blue_fg: egui::Color32::from_rgb(96, 165, 250),
                blue_bg: egui::Color32::from_rgb(23, 37, 68),
            },
        }
    }
}

pub fn bold_font_id(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

/// Loads crisp native OS system fonts (Windows Segoe UI / Bold + Cascadia Mono / Consolas, with Linux/macOS fallbacks)
/// before egui's bundled fonts so Unicode glyphs, UI typography, bold headings, and monospace code/diffs render cleanly.
pub fn install_system_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let proportional_candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
            r"C:\Windows\Fonts\seguisym.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/HelveticaNeue.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ]
    };

    let bold_candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/SFNS-Bold.ttf",
            "/System/Library/Fonts/HelveticaNeue.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ]
    };

    let monospace_candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\consola.ttf",
            r"C:\Windows\Fonts\lucon.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Menlo.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        ]
    };

    let mut prop_names = Vec::new();
    for (idx, path) in proportional_candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let key = format!("sys_prop_{}", idx);
            fonts
                .font_data
                .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
            prop_names.push(key);
        }
    }
    if !prop_names.is_empty() {
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            for (i, name) in prop_names.iter().enumerate() {
                list.insert(i, name.clone());
            }
        }
    }

    let mut bold_names = Vec::new();
    for (idx, path) in bold_candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let key = format!("sys_bold_{}", idx);
            fonts
                .font_data
                .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
            bold_names.push(key);
        }
    }
    let mut bold_family = bold_names;
    if let Some(prop_list) = fonts.families.get(&egui::FontFamily::Proportional) {
        bold_family.extend(prop_list.iter().cloned());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name("bold".into()), bold_family);

    let mut mono_names = Vec::new();
    for (idx, path) in monospace_candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let key = format!("sys_mono_{}", idx);
            fonts
                .font_data
                .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
            mono_names.push(key);
        }
    }
    if !mono_names.is_empty() {
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            for (i, name) in mono_names.into_iter().enumerate() {
                list.insert(i, name);
            }
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_workbench_theme(ctx: &egui::Context, mode: ThemeMode) {
    let p = ThemePalette::for_mode(mode);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(14);
    style.spacing.scroll.bar_width = 8.0;

    let mut visuals = match mode {
        ThemeMode::Light => egui::Visuals::light(),
        ThemeMode::Dark => egui::Visuals::dark(),
    };
    visuals.window_fill = p.surface;
    visuals.window_stroke = egui::Stroke::new(1.0_f32, p.border);
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.panel_fill = p.canvas;
    visuals.extreme_bg_color = p.surface;
    visuals.faint_bg_color = p.surface_subtle;
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);

    visuals.widgets.inactive.bg_fill = p.surface_subtle;
    visuals.widgets.inactive.weak_bg_fill = p.surface_subtle;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke.color = p.ink;
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = p.border;
    visuals.widgets.hovered.weak_bg_fill = p.border;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.fg_stroke.color = p.ink;
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(7);

    visuals.widgets.active.bg_fill = p.surface_subtle;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke.color = p.ink;
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(7);

    visuals.widgets.noninteractive.bg_stroke.color = p.border;
    visuals.widgets.noninteractive.fg_stroke.color = p.ink;

    style.visuals = visuals;
    ctx.set_style(style);
}
