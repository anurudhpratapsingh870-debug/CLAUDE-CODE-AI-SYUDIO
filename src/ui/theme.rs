use crate::engine::sessions::ThemeMode;
use eframe::egui;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub canvas: egui::Color32,
    pub rail: egui::Color32,
    pub surface: egui::Color32,
    pub surface_subtle: egui::Color32,
    pub active_row: egui::Color32,
    pub user_bubble_bg: egui::Color32,
    pub code_chip_bg: egui::Color32,
    pub border: egui::Color32,
    pub ink: egui::Color32,
    pub ink_muted: egui::Color32,
    pub accent: egui::Color32,
    pub accent_soft: egui::Color32,
    pub teal_fg: egui::Color32,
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
                is_dark: false,
                canvas: egui::Color32::from_rgb(252, 251, 248),
                rail: egui::Color32::from_rgb(244, 241, 234),
                surface: egui::Color32::from_rgb(255, 255, 255),
                surface_subtle: egui::Color32::from_rgb(239, 235, 226),
                active_row: egui::Color32::from_rgb(227, 221, 208),
                user_bubble_bg: egui::Color32::from_rgb(255, 255, 255),
                code_chip_bg: egui::Color32::from_rgb(239, 235, 226),
                border: egui::Color32::from_rgb(231, 226, 215),
                ink: egui::Color32::from_rgb(31, 30, 27),
                ink_muted: egui::Color32::from_rgb(122, 117, 108),
                accent: egui::Color32::from_rgb(79, 70, 229),
                accent_soft: egui::Color32::from_rgb(238, 242, 255),
                teal_fg: egui::Color32::from_rgb(22, 148, 134),
                green_fg: egui::Color32::from_rgb(30, 142, 73),
                green_bg: egui::Color32::from_rgb(238, 249, 242),
                red_fg: egui::Color32::from_rgb(217, 48, 37),
                red_bg: egui::Color32::from_rgb(253, 241, 240),
                amber_fg: egui::Color32::from_rgb(180, 83, 9),
                amber_bg: egui::Color32::from_rgb(254, 247, 224),
                blue_fg: egui::Color32::from_rgb(79, 70, 229),
                blue_bg: egui::Color32::from_rgb(238, 242, 255),
            },
            ThemeMode::Dark => Self {
                is_dark: true,
                canvas: egui::Color32::from_rgb(26, 26, 29),
                rail: egui::Color32::from_rgb(20, 20, 22),
                surface: egui::Color32::from_rgb(32, 32, 36),
                surface_subtle: egui::Color32::from_rgb(40, 40, 46),
                active_row: egui::Color32::from_rgb(46, 46, 53),
                user_bubble_bg: egui::Color32::from_rgb(32, 32, 36),
                code_chip_bg: egui::Color32::from_rgb(42, 42, 49),
                border: egui::Color32::from_rgb(46, 46, 53),
                ink: egui::Color32::from_rgb(242, 242, 245),
                ink_muted: egui::Color32::from_rgb(138, 138, 148),
                accent: egui::Color32::from_rgb(110, 86, 207),
                accent_soft: egui::Color32::from_rgb(46, 42, 68),
                teal_fg: egui::Color32::from_rgb(79, 209, 197),
                green_fg: egui::Color32::from_rgb(74, 222, 128),
                green_bg: egui::Color32::from_rgb(21, 46, 30),
                red_fg: egui::Color32::from_rgb(248, 113, 113),
                red_bg: egui::Color32::from_rgb(54, 25, 27),
                amber_fg: egui::Color32::from_rgb(251, 191, 36),
                amber_bg: egui::Color32::from_rgb(50, 38, 16),
                blue_fg: egui::Color32::from_rgb(96, 165, 250),
                blue_bg: egui::Color32::from_rgb(46, 46, 53),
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
            r"C:\Windows\Fonts\seguisb.ttf",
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
    style.text_styles = [
        (egui::TextStyle::Small, egui::FontId::proportional(11.5)),
        (egui::TextStyle::Body, egui::FontId::proportional(13.5)),
        (egui::TextStyle::Button, egui::FontId::proportional(12.5)),
        (egui::TextStyle::Monospace, egui::FontId::monospace(12.0)),
        (egui::TextStyle::Heading, bold_font_id(18.0)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(7.0, 5.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.5);
    style.spacing.window_margin = egui::Margin::same(14);
    style.spacing.combo_height = 280.0;
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.floating = true;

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
    visuals.selection.bg_fill = p.blue_bg;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, p.blue_fg);

    visuals.widgets.inactive.bg_fill = p.surface;
    visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke.color = p.ink;
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.surface_subtle;
    visuals.widgets.hovered.weak_bg_fill = p.surface_subtle;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, p.border);
    visuals.widgets.hovered.fg_stroke.color = p.ink;
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.surface_subtle;
    visuals.widgets.active.weak_bg_fill = p.surface_subtle;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke.color = p.ink;
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.open.bg_fill = p.surface_subtle;
    visuals.widgets.open.weak_bg_fill = p.surface_subtle;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    visuals.widgets.open.fg_stroke.color = p.ink;
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke.color = p.ink;

    style.visuals = visuals;
    ctx.set_style(style);
}
