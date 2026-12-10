use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportBreakpoint {
    Compact,
    Medium,
    Expanded,
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResponsiveLayout {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub dpi_scale: f32,
    pub breakpoint: ViewportBreakpoint,
    pub sidebar_ratio: f32,
    pub workbench_ratio: f32,
    pub workspace_ratio: f32,
    pub sidebar_default_w: f32,
    pub sidebar_min_w: f32,
    pub sidebar_max_w: f32,
    pub workbench_default_w: f32,
    pub workbench_min_w: f32,
    pub workbench_max_w: f32,
    pub workspace_width: f32,
    pub content_max_w: f32,
    pub outer_margin_x: i8,
    pub outer_margin_y: i8,
    pub control_min_height: f32,
    pub compact_chrome: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlexRowMode {
    /// Sufficient horizontal room to keep leading flex text and trailing controls on one line.
    Inline { flex_width: f32 },
    /// Narrow container: stack the primary flex element above the action bar to avoid squishing.
    Stacked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopologyLayoutSpec {
    pub inline_labels: bool,
    pub label_width: f32,
    pub columns: usize,
    pub shared_ctx_cols: usize,
}

impl ResponsiveLayout {
    pub fn compute(
        viewport_width: f32,
        viewport_height: f32,
        rail_open: bool,
        drawer_open: bool,
    ) -> Self {
        Self::compute_with_dpi(viewport_width, viewport_height, 1.0, rail_open, drawer_open)
    }

    pub fn compute_with_dpi(
        viewport_width: f32,
        viewport_height: f32,
        dpi_scale: f32,
        rail_open: bool,
        drawer_open: bool,
    ) -> Self {
        let w = viewport_width.max(360.0);
        let h = viewport_height.max(240.0);
        let dpi = dpi_scale.clamp(0.75, 3.0);

        let breakpoint = if w < 760.0 {
            ViewportBreakpoint::Compact
        } else if w < 1120.0 {
            ViewportBreakpoint::Medium
        } else if w < 1520.0 {
            ViewportBreakpoint::Expanded
        } else {
            ViewportBreakpoint::Wide
        };

        // Relative target ratios for Sidebar, Workbench, and Workspace across window resolutions
        let (target_sb_ratio, sb_min_ratio, sb_max_ratio) = match breakpoint {
            ViewportBreakpoint::Compact => (0.25, 0.22, 0.32),
            ViewportBreakpoint::Medium => (0.21, 0.17, 0.26),
            ViewportBreakpoint::Expanded => (0.18, 0.15, 0.23),
            ViewportBreakpoint::Wide => (0.16, 0.13, 0.21),
        };

        let sb_floor = if w < 640.0 { 112.0 } else { 168.0 };
        let sidebar_min_w = (w * sb_min_ratio).clamp(sb_floor, 220.0);
        let sidebar_default_w = (w * target_sb_ratio).clamp(sidebar_min_w, 290.0);
        let sidebar_max_w = (w * sb_max_ratio).clamp(sidebar_default_w, (w * 0.34).max(sidebar_min_w));

        let actual_sidebar_w = if rail_open { sidebar_default_w } else { 0.0 };
        let remaining_after_rail = (w - actual_sidebar_w).max(240.0);

        // Guaranteed minimum workspace share so central canvas is never crushed
        let min_workspace_target = match breakpoint {
            ViewportBreakpoint::Compact => (w * 0.42).clamp(200.0, 320.0),
            ViewportBreakpoint::Medium => (w * 0.42).clamp(360.0, 460.0),
            ViewportBreakpoint::Expanded => (w * 0.44).clamp(480.0, 620.0),
            ViewportBreakpoint::Wide => (w * 0.46).clamp(580.0, 760.0),
        };

        let wb_floor = if w < 640.0 { 150.0 } else { 220.0 };
        let max_allowed_workbench = (remaining_after_rail - min_workspace_target).max(wb_floor);
        let workbench_min_w = match breakpoint {
            ViewportBreakpoint::Compact => wb_floor.min(max_allowed_workbench),
            ViewportBreakpoint::Medium => 260.0_f32.min(max_allowed_workbench),
            ViewportBreakpoint::Expanded | ViewportBreakpoint::Wide => {
                310.0_f32.min(max_allowed_workbench)
            }
        };

        let target_wb_ratio = match breakpoint {
            ViewportBreakpoint::Compact => 0.44,
            ViewportBreakpoint::Medium => 0.36,
            ViewportBreakpoint::Expanded => 0.34,
            ViewportBreakpoint::Wide => 0.32,
        };

        let workbench_max_w = max_allowed_workbench
            .clamp(workbench_min_w, (w * 0.48).max(workbench_min_w));
        let workbench_default_w = (w * target_wb_ratio).clamp(workbench_min_w, workbench_max_w);

        let actual_workbench_w = if drawer_open {
            workbench_default_w
        } else {
            0.0
        };
        let workspace_width = (w - actual_sidebar_w - actual_workbench_w).max(200.0);

        let sidebar_ratio = (actual_sidebar_w / w).clamp(0.0, 0.45);
        let workbench_ratio = (actual_workbench_w / w).clamp(0.0, 0.52);
        let workspace_ratio = (1.0 - sidebar_ratio - workbench_ratio).clamp(0.25, 1.0);

        let (outer_margin_x, outer_margin_y): (i8, i8) = match breakpoint {
            ViewportBreakpoint::Compact => (8, 6),
            ViewportBreakpoint::Medium => (12, 8),
            ViewportBreakpoint::Expanded => (16, 10),
            ViewportBreakpoint::Wide => (20, 12),
        };

        let horizontal_pad = (outer_margin_x as f32) * 2.0 + 8.0;
        let content_max_w = (workspace_width - horizontal_pad).clamp(180.0, 960.0);

        // Slightly scale interaction targets on high-DPI or compact screens for effortless clicking
        let base_control_h = match breakpoint {
            ViewportBreakpoint::Compact => 30.0,
            _ => 28.0,
        };
        let control_min_height = if dpi > 1.35 {
            base_control_h + 2.0
        } else {
            base_control_h
        };
        let compact_chrome = matches!(breakpoint, ViewportBreakpoint::Compact) || workspace_width < 520.0;

        Self {
            viewport_width: w,
            viewport_height: h,
            dpi_scale: dpi,
            breakpoint,
            sidebar_ratio,
            workbench_ratio,
            workspace_ratio,
            sidebar_default_w,
            sidebar_min_w,
            sidebar_max_w,
            workbench_default_w,
            workbench_min_w,
            workbench_max_w,
            workspace_width,
            content_max_w,
            outer_margin_x,
            outer_margin_y,
            control_min_height,
            compact_chrome,
        }
    }

    pub fn modal_width(&self, preferred_max: f32) -> f32 {
        (self.viewport_width * 0.88)
            .clamp(240.0, preferred_max)
            .min((self.viewport_width - 24.0).max(220.0))
    }

    pub fn modal_max_height(&self, preferred_ratio: f32) -> f32 {
        (self.viewport_height * preferred_ratio.clamp(0.35, 0.85)).clamp(200.0, 620.0)
    }

    pub fn relative_column_width(&self, available_width: f32, ratio: f32, max_cap: f32) -> f32 {
        (available_width * ratio.clamp(0.5, 1.0))
            .min(max_cap)
            .min(available_width)
            .max(180.0_f32.min(available_width))
    }

    /// Computes whether a horizontal flex row has enough room to stay inline or should stack.
    pub fn resolve_flex_row(
        available_width: f32,
        fixed_controls_width: f32,
        min_flex_width: f32,
        gap: f32,
    ) -> FlexRowMode {
        let remaining = available_width - fixed_controls_width - gap;
        if remaining >= min_flex_width {
            FlexRowMode::Inline {
                flex_width: remaining,
            }
        } else {
            FlexRowMode::Stacked
        }
    }

    /// Computes responsive column and label rules for the coordinator topology view.
    pub fn topology_layout_spec(available_width: f32) -> TopologyLayoutSpec {
        if available_width >= 640.0 {
            TopologyLayoutSpec {
                inline_labels: true,
                label_width: (available_width * 0.13).clamp(80.0, 108.0),
                columns: 3,
                shared_ctx_cols: 6,
            }
        } else if available_width >= 440.0 {
            TopologyLayoutSpec {
                inline_labels: false,
                label_width: 0.0,
                columns: 3,
                shared_ctx_cols: 3,
            }
        } else {
            TopologyLayoutSpec {
                inline_labels: false,
                label_width: 0.0,
                columns: 1,
                shared_ctx_cols: 2,
            }
        }
    }
}

/// Allocates a proportional child UI region using relative width/height ratios of the parent UI,
/// built directly on `ui.allocate_ui` and `ui.vertical`.
pub fn allocate_relative_pane(
    ui: &mut egui::Ui,
    width_ratio: f32,
    height_ratio: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_size();
    let target_w = (avail.x * width_ratio.clamp(0.1, 1.0)).max(64.0).min(avail.x.max(64.0));
    let target_h = if height_ratio <= 0.0 {
        0.0
    } else {
        (avail.y * height_ratio.clamp(0.05, 1.0)).max(0.0)
    };
    ui.allocate_ui(egui::vec2(target_w, target_h), |ui| {
        ui.vertical(|ui| {
            ui.set_width(target_w);
            add_contents(ui);
        });
    });
}

/// Responsive centered flex container built on `ui.horizontal`, `ui.allocate_ui`, and `ui.vertical`.
pub fn flex_centered_container(
    ui: &mut egui::Ui,
    max_w: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_width();
    if avail <= 1.0 {
        return;
    }
    let target_w = avail.min(max_w).max(160.0_f32.min(avail));
    let side_pad = ((avail - target_w) * 0.5).max(0.0);

    ui.horizontal(|ui| {
        if side_pad > 0.5 {
            ui.add_space(side_pad);
        }
        ui.allocate_ui(egui::vec2(target_w, 0.0), |ui| {
            ui.vertical(|ui| {
                ui.set_width(target_w);
                add_contents(ui);
            });
        });
    });
}

/// Responsive two-end flex bar (`justify-content: space-between`) that automatically wraps
/// into a clean vertical stack when `available_width < wrap_threshold`.
pub fn flex_space_between(
    ui: &mut egui::Ui,
    wrap_threshold: f32,
    left_contents: impl FnOnce(&mut egui::Ui),
    right_contents: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_width();
    if avail < wrap_threshold {
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                left_contents(ui);
            });
            ui.horizontal_wrapped(|ui| {
                right_contents(ui);
            });
        });
    } else {
        ui.horizontal(|ui| {
            left_contents(ui);
            let right_avail = ui.available_width().max(0.0);
            ui.allocate_ui_with_layout(
                egui::vec2(right_avail, ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    right_contents(ui);
                },
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_responsive_layout_prevents_workbench_overlap_at_all_sizes() {
        for (w, h) in [
            (480.0, 640.0),
            (720.0, 800.0),
            (1024.0, 768.0),
            (1280.0, 800.0),
            (1920.0, 1080.0),
        ] {
            let layout = ResponsiveLayout::compute(w, h, true, true);
            assert!(
                layout.workspace_width >= 200.0,
                "Workspace width collapsed at {}x{}: {}",
                w,
                h,
                layout.workspace_width
            );
            assert!(
                layout.sidebar_default_w + layout.workbench_default_w < layout.viewport_width,
                "Sidebar + workbench exceeded viewport at {}x{}",
                w,
                h
            );
            assert!(
                layout.content_max_w <= layout.workspace_width,
                "Content max width exceeded workspace width at {}x{}",
                w,
                h
            );
            let sum_ratios = layout.sidebar_ratio + layout.workbench_ratio + layout.workspace_ratio;
            assert!(
                (sum_ratios - 1.0).abs() < 0.02,
                "Relative pane ratios must sum to ~1.0 at {}x{}, got {}",
                w,
                h,
                sum_ratios
            );
        }
    }

    #[test]
    fn test_dpi_aware_relative_sizing_consistency() {
        for dpi in [1.0, 1.25, 1.5, 2.0] {
            let l = ResponsiveLayout::compute_with_dpi(1440.0, 900.0, dpi, true, true);
            assert_eq!(l.dpi_scale, dpi);
            assert!(l.sidebar_ratio >= 0.13 && l.sidebar_ratio <= 0.25);
            assert!(l.workbench_ratio >= 0.25 && l.workbench_ratio <= 0.45);
            assert!(l.workspace_ratio >= 0.35);
        }
    }

    #[test]
    fn test_flex_row_mode_switches_to_stacked_when_narrow() {
        assert_eq!(
            ResponsiveLayout::resolve_flex_row(700.0, 220.0, 180.0, 16.0),
            FlexRowMode::Inline { flex_width: 464.0 }
        );
        assert_eq!(
            ResponsiveLayout::resolve_flex_row(340.0, 220.0, 180.0, 16.0),
            FlexRowMode::Stacked
        );
    }

    #[test]
    fn test_topology_layout_adapts_columns_and_labels() {
        let wide = ResponsiveLayout::topology_layout_spec(820.0);
        assert!(wide.inline_labels);
        assert_eq!(wide.columns, 3);
        assert_eq!(wide.shared_ctx_cols, 6);

        let med = ResponsiveLayout::topology_layout_spec(520.0);
        assert!(!med.inline_labels);
        assert_eq!(med.columns, 3);
        assert_eq!(med.shared_ctx_cols, 3);

        let compact = ResponsiveLayout::topology_layout_spec(360.0);
        assert!(!compact.inline_labels);
        assert_eq!(compact.columns, 1);
        assert_eq!(compact.shared_ctx_cols, 2);
    }
}
