use eframe::egui;

/// Native GPU vector icons painted via egui::Painter so the Windows desktop binary
/// renders crisp, DPI-independent colored icons identical to the studio reference UI
/// without depending on missing OS emoji or monochrome symbol fonts.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StudioIcon {
    SidebarToggle,
    DrawerToggle,
    Search,
    BackArrow,
    ForwardArrow,
    NewChat,
    Automations,
    Customize,
    CubePurple,
    CubeEmerald,
    Folder,
    FileTeal,
    Branch,
    Laptop,
    Cloud,
    Gear,
    Plus,
    ArrowUp,
    BotMascot,
    MoreDots,
}

pub fn icon_button(
    ui: &mut egui::Ui,
    icon: StudioIcon,
    color: egui::Color32,
    hover_bg: egui::Color32,
    tooltip: &str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(7), hover_bg);
    }
    paint_icon(ui.painter(), rect.center(), 15.0, icon, color, false);
    resp.on_hover_text(tooltip).clicked()
}

pub fn paint_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    icon: StudioIcon,
    color: egui::Color32,
    is_dark: bool,
) {
    let s = size / 16.0;
    let p = |x: f32, y: f32| -> egui::Pos2 {
        egui::pos2(center.x + (x - 8.0) * s, center.y + (y - 8.0) * s)
    };
    let stroke = egui::Stroke::new((1.4 * s).max(1.1), color);

    match icon {
        StudioIcon::SidebarToggle => {
            let r = egui::Rect::from_min_max(p(2.0, 2.5), p(14.0, 13.5));
            painter.rect_stroke(r, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Middle);
            painter.line_segment([p(6.0, 2.5), p(6.0, 13.5)], stroke);
        }
        StudioIcon::DrawerToggle => {
            let r = egui::Rect::from_min_max(p(2.0, 2.5), p(14.0, 13.5));
            painter.rect_stroke(r, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Middle);
            painter.line_segment([p(10.2, 2.5), p(10.2, 13.5)], stroke);
        }
        StudioIcon::Search => {
            painter.circle_stroke(p(7.2, 7.2), 4.3 * s, stroke);
            painter.line_segment([p(10.5, 10.5), p(13.6, 13.6)], stroke);
        }
        StudioIcon::BackArrow => {
            painter.line_segment([p(12.5, 8.0), p(3.5, 8.0)], stroke);
            painter.add(egui::Shape::line(
                vec![p(7.5, 4.0), p(3.5, 8.0), p(7.5, 12.0)],
                stroke,
            ));
        }
        StudioIcon::ForwardArrow => {
            painter.line_segment([p(3.5, 8.0), p(12.5, 8.0)], stroke);
            painter.add(egui::Shape::line(
                vec![p(8.5, 4.0), p(12.5, 8.0), p(8.5, 12.0)],
                stroke,
            ));
        }
        StudioIcon::NewChat => {
            let col = if is_dark {
                egui::Color32::from_rgb(129, 140, 248)
            } else {
                egui::Color32::from_rgb(84, 104, 212)
            };
            let st = egui::Stroke::new((1.45 * s).max(1.1), col);
            let fill = egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 26);
            painter.add(egui::Shape::convex_polygon(
                vec![p(13.5, 2.5), p(8.5, 13.2), p(6.7, 8.8), p(2.5, 7.0)],
                fill,
                st,
            ));
            painter.line_segment([p(13.5, 2.5), p(6.7, 8.8)], st);
        }
        StudioIcon::Automations => {
            let col = if is_dark {
                egui::Color32::from_rgb(45, 212, 191)
            } else {
                egui::Color32::from_rgb(22, 148, 134)
            };
            let st = egui::Stroke::new((1.45 * s).max(1.1), col);
            let fill = egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 24);
            let r = egui::Rect::from_min_max(p(3.0, 5.0), p(13.0, 12.6));
            painter.rect_filled(r, egui::CornerRadius::same(2), fill);
            painter.rect_stroke(r, egui::CornerRadius::same(2), st, egui::StrokeKind::Middle);
            painter.line_segment([p(8.0, 2.4), p(8.0, 5.0)], st);
            painter.circle_filled(p(6.2, 8.8), 1.0 * s, col);
            painter.circle_filled(p(9.8, 8.8), 1.0 * s, col);
        }
        StudioIcon::Customize => {
            let col = if is_dark {
                egui::Color32::from_rgb(167, 139, 250)
            } else {
                egui::Color32::from_rgb(124, 92, 224)
            };
            let st = egui::Stroke::new((1.4 * s).max(1.1), col);
            let fill = egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 24);
            for (x0, y0) in [(2.5, 2.5), (9.0, 2.5), (2.5, 9.0)] {
                let r = egui::Rect::from_min_max(p(x0, y0), p(x0 + 4.4, y0 + 4.4));
                painter.rect_filled(r, egui::CornerRadius::same(1), fill);
                painter.rect_stroke(r, egui::CornerRadius::same(1), st, egui::StrokeKind::Middle);
            }
            painter.line_segment([p(11.2, 9.1), p(11.2, 13.3)], st);
            painter.line_segment([p(9.1, 11.2), p(13.3, 11.2)], st);
        }
        StudioIcon::CubePurple => {
            paint_isometric_cube(
                painter,
                center,
                size,
                egui::Color32::from_rgb(144, 120, 238),
                egui::Color32::from_rgb(110, 86, 207),
                egui::Color32::from_rgb(81, 59, 168),
            );
        }
        StudioIcon::CubeEmerald => {
            paint_isometric_cube(
                painter,
                center,
                size,
                egui::Color32::from_rgb(67, 201, 130),
                egui::Color32::from_rgb(43, 138, 87),
                egui::Color32::from_rgb(30, 105, 65),
            );
        }
        StudioIcon::Folder => {
            let col = if is_dark {
                egui::Color32::from_rgb(156, 163, 175)
            } else {
                egui::Color32::from_rgb(107, 114, 128)
            };
            let fill = egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 22);
            let st = egui::Stroke::new((1.35 * s).max(1.0), col);
            let pts = vec![
                p(2.2, 4.2),
                p(3.2, 3.2),
                p(6.2, 3.2),
                p(7.5, 4.6),
                p(13.6, 4.6),
                p(13.6, 12.6),
                p(2.2, 12.6),
            ];
            painter.add(egui::Shape::convex_polygon(pts.clone(), fill, egui::Stroke::NONE));
            let mut outline = pts;
            outline.push(p(2.2, 4.2));
            painter.add(egui::Shape::line(outline, st));
        }
        StudioIcon::FileTeal => {
            let col = if is_dark {
                egui::Color32::from_rgb(79, 209, 197)
            } else {
                egui::Color32::from_rgb(31, 122, 111)
            };
            let fill = egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 28);
            let st = egui::Stroke::new((1.35 * s).max(1.0), col);
            let pts = vec![
                p(3.5, 2.4),
                p(9.2, 2.4),
                p(12.5, 5.7),
                p(12.5, 13.6),
                p(3.5, 13.6),
            ];
            painter.add(egui::Shape::convex_polygon(pts.clone(), fill, st));
            painter.add(egui::Shape::line(
                vec![p(9.1, 2.5), p(9.1, 5.8), p(12.4, 5.8)],
                st,
            ));
        }
        StudioIcon::Branch => {
            painter.circle_stroke(p(5.0, 4.0), 1.5 * s, stroke);
            painter.circle_stroke(p(5.0, 12.0), 1.5 * s, stroke);
            painter.circle_stroke(p(11.0, 6.5), 1.5 * s, stroke);
            painter.line_segment([p(5.0, 5.6), p(5.0, 10.4)], stroke);
            painter.add(egui::Shape::line(
                vec![p(5.0, 9.8), p(6.8, 8.2), p(9.6, 7.2)],
                stroke,
            ));
        }
        StudioIcon::Laptop => {
            let r = egui::Rect::from_min_max(p(2.6, 3.6), p(13.4, 10.8));
            painter.rect_stroke(r, egui::CornerRadius::same(1), stroke, egui::StrokeKind::Middle);
            painter.line_segment([p(1.5, 12.6), p(14.5, 12.6)], stroke);
        }
        StudioIcon::Cloud => {
            painter.add(egui::Shape::line(
                vec![
                    p(4.4, 11.8),
                    p(11.6, 11.8),
                    p(13.2, 10.6),
                    p(13.2, 8.6),
                    p(11.6, 7.2),
                    p(10.4, 5.4),
                    p(7.6, 4.8),
                    p(5.4, 6.2),
                    p(3.4, 7.8),
                    p(3.2, 10.4),
                    p(4.4, 11.8),
                ],
                stroke,
            ));
        }
        StudioIcon::Gear => {
            painter.circle_stroke(p(8.0, 8.0), 2.3 * s, stroke);
            painter.circle_stroke(p(8.0, 8.0), 5.0 * s, egui::Stroke::new((1.1 * s).max(0.9), color));
            for i in 0..8 {
                let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = ang.sin_cos();
                painter.line_segment(
                    [
                        egui::pos2(center.x + cs * 4.6 * s, center.y + sn * 4.6 * s),
                        egui::pos2(center.x + cs * 6.4 * s, center.y + sn * 6.4 * s),
                    ],
                    stroke,
                );
            }
        }
        StudioIcon::Plus => {
            let st = egui::Stroke::new((1.65 * s).max(1.2), color);
            painter.line_segment([p(8.0, 3.4), p(8.0, 12.6)], st);
            painter.line_segment([p(3.4, 8.0), p(12.6, 8.0)], st);
        }
        StudioIcon::ArrowUp => {
            let st = egui::Stroke::new((1.8 * s).max(1.4), color);
            painter.line_segment([p(8.0, 12.2), p(8.0, 3.8)], st);
            painter.add(egui::Shape::line(
                vec![p(4.5, 7.3), p(8.0, 3.8), p(11.5, 7.3)],
                st,
            ));
        }
        StudioIcon::BotMascot => {
            let r = egui::Rect::from_center_size(center, egui::vec2(size, size));
            painter.rect_filled(
                r,
                egui::CornerRadius::same((size * 0.3).clamp(4.0, 12.0) as u8),
                egui::Color32::from_rgb(20, 184, 166),
            );
            painter.circle_filled(p(5.8, 8.0), 1.5 * s, egui::Color32::WHITE);
            painter.circle_filled(p(10.2, 8.0), 1.5 * s, egui::Color32::WHITE);
        }
        StudioIcon::MoreDots => {
            painter.circle_filled(p(3.5, 8.0), 1.2 * s, color);
            painter.circle_filled(p(8.0, 8.0), 1.2 * s, color);
            painter.circle_filled(p(12.5, 8.0), 1.2 * s, color);
        }
    }
}

fn paint_isometric_cube(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    top: egui::Color32,
    left: egui::Color32,
    right: egui::Color32,
) {
    let s = size / 16.0;
    let p = |x: f32, y: f32| -> egui::Pos2 {
        egui::pos2(center.x + (x - 8.0) * s, center.y + (y - 8.0) * s)
    };
    painter.add(egui::Shape::convex_polygon(
        vec![p(8.0, 1.4), p(13.8, 4.7), p(8.0, 8.0), p(2.2, 4.7)],
        top,
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![p(2.2, 4.7), p(8.0, 8.0), p(8.0, 14.6), p(2.2, 11.3)],
        left,
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![p(13.8, 4.7), p(8.0, 8.0), p(8.0, 14.6), p(13.8, 11.3)],
        right,
        egui::Stroke::NONE,
    ));
}

pub fn paint_context_ring(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    pct: f32,
    track_color: egui::Color32,
    arc_color: egui::Color32,
) {
    painter.circle_stroke(center, radius, egui::Stroke::new(1.6, track_color));
    let clamped = pct.clamp(0.0, 100.0);
    if clamped <= 0.5 {
        return;
    }
    let steps = ((clamped / 100.0) * 28.0).ceil().max(3.0) as usize;
    let total_angle = std::f32::consts::TAU * (clamped / 100.0);
    let start_angle = -std::f32::consts::FRAC_PI_2;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_angle + total_angle * t;
        pts.push(egui::pos2(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.8, arc_color)));
}

pub fn paint_user_avatar(painter: &egui::Painter, center: egui::Pos2, radius: f32) {
    painter.circle_filled(center, radius, egui::Color32::from_rgb(225, 204, 186));
    painter.circle_filled(
        egui::pos2(center.x, center.y - radius * 0.22),
        radius * 0.30,
        egui::Color32::from_rgb(90, 62, 48),
    );
    painter.circle_filled(
        egui::pos2(center.x, center.y + radius * 0.44),
        radius * 0.46,
        egui::Color32::from_rgb(61, 43, 34),
    );
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 22)),
    );
}

pub fn paint_dotted_vertical(
    painter: &egui::Painter,
    x: f32,
    y0: f32,
    y1: f32,
    dot_color: egui::Color32,
    highlight_dot: Option<f32>,
) {
    let mut y = y0;
    while y <= y1 {
        painter.circle_filled(egui::pos2(x, y), 1.2, dot_color);
        y += 4.5;
    }
    if let Some(t) = highlight_dot {
        let hy = y0 + (y1 - y0) * t.clamp(0.0, 1.0);
        painter.circle_filled(egui::pos2(x, hy), 2.5, egui::Color32::from_rgb(63, 63, 70));
    }
}
