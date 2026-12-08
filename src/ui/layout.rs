use eframe::egui;

/// Breakpoints for Castforge's responsive desktop flex layout system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportBreakpoint {
    /// Narrow or half-screen tile (< 860 logical px).
    Compact,
    /// Standard laptop window (860..1260 logical px).
    Medium,
    /// Full desktop or ultrawide monitor (>= 1260 logical px).
    Wide,
}

/// Decision for a flex row containing one flexible primary element and trailing fixed controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FlexRowMode {
    /// Place all items on a single horizontal flex line with the given flexible width.
    Inline { flex_width: f32 },
    /// Stack secondary controls cleanly on a second row so targets never crush or clip.
    Stacked,
}

/// Coordinated per-frame flex budgets for Sidebar, Central Workspace, and Right Workbench Drawer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResponsiveLayout {
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub breakpoint: ViewportBreakpoint,
    pub sidebar_default_w: f32,
    pub sidebar_min_w: f32,
    pub sidebar_max_w: f32,
    pub workbench_default_w: f32,
    pub workbench_min_w: f32,
    pub workbench_max_w: f32,
    pub workspace_min_w: f32,
    pub outer_margin_x: i8,
    pub outer_margin_y: i8,
    pub control_min_height: f32,
    pub compact_chrome: bool,
}

impl ResponsiveLayout {
    /// Minimum usable width reserved for the central workspace when panels are open.
    pub const MIN_WORKSPACE_WIDTH: f32 = 340.0;
    /// Consistent minimum interactive control height to preserve comfortable hit targets.
    pub const MIN_TARGET_HEIGHT: f32 = 28.0;

    /// Compute coordinated, overflow-safe flex dimensions for the entire application shell.
    pub fn compute(viewport_w: f32, viewport_h: f32, rail_open: bool, drawer_open: bool) -> Self {
        let vw = viewport_w.max(320.0);
        let vh = viewport_h.max(320.0);

        let breakpoint = if vw < 860.0 {
            ViewportBreakpoint::Compact
        } else if vw < 1260.0 {
            ViewportBreakpoint::Medium
        } else {
            ViewportBreakpoint::Wide
        };

        let (outer_margin_x, outer_margin_y) = match breakpoint {
            ViewportBreakpoint::Compact => (8, 6),
            ViewportBreakpoint::Medium => (14, 8),
            ViewportBreakpoint::Wide => (18, 10),
        };

        let workspace_min_w = Self::MIN_WORKSPACE_WIDTH.min((vw * 0.50).max(180.0));

        // Sidebar flex budget: proportional to viewport, never starving workspace.
        let base_sidebar_min = match breakpoint {
            ViewportBreakpoint::Compact => 188.0,
            ViewportBreakpoint::Medium => 204.0,
            ViewportBreakpoint::Wide => 216.0,
        };
        let sidebar_min_w = base_sidebar_min.min((vw - workspace_min_w).max(140.0));
        let sidebar_ideal_w = match breakpoint {
            ViewportBreakpoint::Compact => (vw * 0.28).clamp(sidebar_min_w, 232.0),
            ViewportBreakpoint::Medium => (vw * 0.20).clamp(sidebar_min_w.max(216.0), 252.0),
            ViewportBreakpoint::Wide => (vw * 0.175).clamp(236.0, 276.0),
        };
        let sidebar_cap = if drawer_open {
            (vw - workspace_min_w - 280.0).max(sidebar_min_w)
        } else {
            (vw - workspace_min_w).max(sidebar_min_w)
        };
        let sidebar_max_w = (vw * 0.36).clamp(sidebar_min_w, 320.0).min(sidebar_cap);
        let sidebar_default_w = sidebar_ideal_w.clamp(sidebar_min_w, sidebar_max_w);

        // Right workbench drawer flex budget: coordinated against active sidebar + min workspace.
        let reserved_sidebar = if rail_open { sidebar_default_w } else { 0.0 };
        let remaining_after_rail = (vw - reserved_sidebar).max(workspace_min_w);

        let base_workbench_min = match breakpoint {
            ViewportBreakpoint::Compact => 250.0,
            ViewportBreakpoint::Medium => 300.0,
            ViewportBreakpoint::Wide => 330.0,
        };
        let workbench_min_w =
            base_workbench_min.min((remaining_after_rail - workspace_min_w).max(160.0));
        let max_by_workspace = (remaining_after_rail - workspace_min_w).max(workbench_min_w);
        let workbench_max_w = (vw * 0.50).max(workbench_min_w).min(max_by_workspace);
        let workbench_ideal_w = match breakpoint {
            ViewportBreakpoint::Compact => vw * 0.44,
            ViewportBreakpoint::Medium => vw * 0.36,
            ViewportBreakpoint::Wide => (vw * 0.34).clamp(400.0, 560.0),
        };
        let workbench_default_w = workbench_ideal_w.clamp(workbench_min_w, workbench_max_w);

        Self {
            viewport_w: vw,
            viewport_h: vh,
            breakpoint,
            sidebar_default_w,
            sidebar_min_w,
            sidebar_max_w,
            workbench_default_w,
            workbench_min_w,
            workbench_max_w,
            workspace_min_w,
            outer_margin_x,
            outer_margin_y,
            control_min_height: Self::MIN_TARGET_HEIGHT,
            compact_chrome: vw < 980.0,
        }
    }

    /// Compute the width of a responsive modal dialog, guaranteed to fit inside the viewport.
    pub fn modal_width(&self, preferred: f32) -> f32 {
        let safe_max = (self.viewport_w - 32.0).max(260.0);
        preferred.min(safe_max)
    }

    /// Compute the centered flex column width and symmetric side padding without ever overflowing.
    pub fn centered_column_metrics(avail_w: f32, max_w: f32) -> (f32, f32) {
        let safe_avail = avail_w.max(0.0);
        let gutter = if safe_avail < 420.0 {
            8.0
        } else if safe_avail < 720.0 {
            16.0
        } else {
            28.0
        };
        let usable = (safe_avail - gutter).max(0.0);
        let col_w = usable.min(max_w).min(safe_avail);
        let side_pad = ((safe_avail - col_w) * 0.5).max(0.0);
        (col_w, side_pad)
    }

    /// Decide whether a flex row should keep controls inline or stack cleanly to prevent clipping.
    pub fn resolve_flex_row(
        avail_w: f32,
        fixed_controls_w: f32,
        min_flex_w: f32,
        gap: f32,
    ) -> FlexRowMode {
        let remaining = avail_w - fixed_controls_w - gap;
        if remaining >= min_flex_w {
            FlexRowMode::Inline {
                flex_width: remaining,
            }
        } else {
            FlexRowMode::Stacked
        }
    }

    /// Choose responsive column counts for multi-column cards (e.g., Coordinator Topology).
    pub fn topology_layout_spec(avail_w: f32) -> TopologyLayoutSpec {
        let inline_labels = avail_w >= 660.0;
        let columns = if avail_w >= 540.0 { 3 } else { 1 };
        let shared_ctx_cols = if avail_w >= 620.0 {
            6
        } else if avail_w >= 360.0 {
            3
        } else {
            2
        };
        TopologyLayoutSpec {
            inline_labels,
            label_width: if inline_labels { 96.0 } else { 0.0 },
            columns,
            shared_ctx_cols,
        }
    }
}

/// Responsive layout configuration for the Coordinator Topology diagram.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopologyLayoutSpec {
    pub inline_labels: bool,
    pub label_width: f32,
    pub columns: usize,
    pub shared_ctx_cols: usize,
}

/// Render a true flex-centered responsive container that fills available space up to `max_w`
/// and never overflows narrow viewports.
pub fn flex_centered_container(
    ui: &mut egui::Ui,
    max_w: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let avail_w = ui.available_width();
    let (col_w, side_pad) = ResponsiveLayout::centered_column_metrics(avail_w, max_w);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if side_pad > 0.5 {
            ui.add_space(side_pad);
        }
        ui.allocate_ui_with_layout(
            egui::vec2(col_w, 0.0),
            egui::Layout::top_down_justified(egui::Align::Min),
            |ui| {
                ui.set_width(col_w);
                ui.set_max_width(col_w);
                add_contents(ui);
            },
        );
    });
}

/// Render a space-between flex bar that keeps left and right groups cleanly separated on wide
/// viewports and wraps smoothly without overlap when horizontal space becomes tight.
pub fn flex_space_between(
    ui: &mut egui::Ui,
    min_inline_width: f32,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
) {
    if ui.available_width() >= min_inline_width {
        ui.horizontal(|ui| {
            ui.set_min_height(ResponsiveLayout::MIN_TARGET_HEIGHT);
            // Reserve right-aligned trailing controls first so leading content dynamically
            // fills and truncates within the exact remaining flex width without collisions.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                right(ui);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    left(ui);
                });
            });
        });
    } else {
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(ResponsiveLayout::MIN_TARGET_HEIGHT);
                left(ui);
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(ResponsiveLayout::MIN_TARGET_HEIGHT);
                right(ui);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_viewport_allocates_balanced_three_pane_budgets() {
        let l = ResponsiveLayout::compute(1440.0, 900.0, true, true);
        assert_eq!(l.breakpoint, ViewportBreakpoint::Wide);
        assert!(l.sidebar_default_w >= l.sidebar_min_w && l.sidebar_default_w <= l.sidebar_max_w);
        assert!(
            l.workbench_default_w >= l.workbench_min_w
                && l.workbench_default_w <= l.workbench_max_w
        );
        let remaining_workspace = l.viewport_w - l.sidebar_default_w - l.workbench_default_w;
        assert!(
            remaining_workspace >= ResponsiveLayout::MIN_WORKSPACE_WIDTH,
            "workspace width {remaining_workspace} must be >= min"
        );
    }

    #[test]
    fn compact_viewport_never_starves_workspace_or_overflows() {
        let l = ResponsiveLayout::compute(760.0, 640.0, true, false);
        assert_eq!(l.breakpoint, ViewportBreakpoint::Compact);
        assert!(l.compact_chrome);
        assert!(l.viewport_w - l.sidebar_default_w >= l.workspace_min_w);

        let (col_w, side_pad) = ResponsiveLayout::centered_column_metrics(240.0, 820.0);
        assert!(col_w + side_pad * 2.0 <= 240.01);
        assert!(col_w > 200.0);
    }

    #[test]
    fn flex_row_stacks_cleanly_when_space_tight() {
        assert_eq!(
            ResponsiveLayout::resolve_flex_row(320.0, 210.0, 140.0, 12.0),
            FlexRowMode::Stacked
        );
        match ResponsiveLayout::resolve_flex_row(680.0, 210.0, 140.0, 12.0) {
            FlexRowMode::Inline { flex_width } => assert!((flex_width - 458.0).abs() < 0.01),
            FlexRowMode::Stacked => panic!("expected inline flex mode"),
        }
    }

    #[test]
    fn topology_spec_adapts_columns_and_shared_context_grid() {
        let wide = ResponsiveLayout::topology_layout_spec(840.0);
        assert!(wide.inline_labels);
        assert_eq!(wide.columns, 3);
        assert_eq!(wide.shared_ctx_cols, 6);

        let narrow = ResponsiveLayout::topology_layout_spec(380.0);
        assert!(!narrow.inline_labels);
        assert_eq!(narrow.columns, 1);
        assert_eq!(narrow.shared_ctx_cols, 3);
    }
}
