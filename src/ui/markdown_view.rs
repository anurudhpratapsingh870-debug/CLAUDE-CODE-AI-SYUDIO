use super::theme::ThemePalette;
use eframe::egui;

/// Renders Markdown (fenced code blocks with Copy button, headings, lists, blockquotes,
/// horizontal rules, inline `code` and **bold**) cleanly inside egui 0.31.
pub fn render_markdown_message(ui: &mut egui::Ui, text: &str, p: ThemePalette, id_prefix: &str) {
    let blocks = parse_markdown_blocks(text);
    for (idx, block) in blocks.iter().enumerate() {
        match block {
            MdBlock::CodeBlock { lang, code } => {
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(p.rail)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let label = if lang.is_empty() { "code" } else { lang.as_str() };
                            ui.label(
                                egui::RichText::new(label)
                                    .small()
                                    .monospace()
                                    .strong()
                                    .color(p.ink_muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("Copy")
                                        .on_hover_text("Copy code block")
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(code.clone());
                                    }
                                },
                            );
                        });
                        ui.separator();
                        egui::ScrollArea::horizontal()
                            .id_salt(format!("{}_code_{}", id_prefix, idx))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(code)
                                            .monospace()
                                            .size(12.5)
                                            .color(p.ink),
                                    )
                                    .selectable(true),
                                );
                            });
                    });
                ui.add_space(4.0);
            }
            MdBlock::Heading { level, text } => {
                ui.add_space(if *level <= 2 { 6.0 } else { 4.0 });
                let size = match level {
                    1 => 18.0,
                    2 => 16.0,
                    3 => 14.5,
                    _ => 13.5,
                };
                render_inline_text(ui, text, p, size, true, p.ink);
                ui.add_space(2.0);
            }
            MdBlock::Divider => {
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
            }
            MdBlock::Blockquote(quote) => {
                egui::Frame::new()
                    .fill(p.surface_subtle)
                    .stroke(egui::Stroke::new(1.0_f32, p.accent))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        render_inline_text(ui, quote, p, 13.0, false, p.ink_muted);
                    });
            }
            MdBlock::Bullet { prefix, body } => {
                ui.horizontal_top(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(prefix)
                            .size(13.5)
                            .strong()
                            .color(p.accent),
                    );
                    let body_w = ui.available_width().max(60.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(body_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_max_width(body_w);
                            render_inline_text(ui, body, p, 13.5, false, p.ink);
                        },
                    );
                });
            }
            MdBlock::Paragraph(para) => {
                render_inline_text(ui, para, p, 13.5, false, p.ink);
                ui.add_space(3.0);
            }
        }
    }
}

/// Renders unified diff hunks (`+`, `-`, `@@`) with semantic coloring inside tool trace cards or drawers.
pub fn render_inline_diff_preview(ui: &mut egui::Ui, diff_text: &str, p: ThemePalette) {
    egui::Frame::new()
        .fill(p.rail)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in diff_text.lines().take(32) {
                let (fg, bg) = if line.starts_with('+') && !line.starts_with("+++") {
                    (p.green_fg, p.green_bg)
                } else if line.starts_with('-') && !line.starts_with("---") {
                    (p.red_fg, p.red_bg)
                } else if line.starts_with("@@") {
                    (p.blue_fg, p.blue_bg)
                } else {
                    (p.ink_muted, egui::Color32::TRANSPARENT)
                };
                egui::Frame::new()
                    .fill(bg)
                    .inner_margin(egui::Margin::symmetric(4, 1))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(line)
                                .small()
                                .monospace()
                                .color(fg),
                        );
                    });
            }
        });
}

enum MdBlock {
    CodeBlock { lang: String, code: String },
    Heading { level: u8, text: String },
    Divider,
    Blockquote(String),
    Bullet { prefix: String, body: String },
    Paragraph(String),
}

fn parse_markdown_blocks(input: &str) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_lines: Vec<String> = Vec::new();
    let mut para_lines: Vec<String> = Vec::new();

    let flush_para = |para_lines: &mut Vec<String>, blocks: &mut Vec<MdBlock>| {
        if !para_lines.is_empty() {
            blocks.push(MdBlock::Paragraph(para_lines.join(" ")));
            para_lines.clear();
        }
    };

    for raw_line in input.lines() {
        let trimmed = raw_line.trim_end();
        if let Some(rest) = trimmed.trim_start().strip_prefix("```") {
            if in_code {
                blocks.push(MdBlock::CodeBlock {
                    lang: std::mem::take(&mut code_lang),
                    code: code_lines.join("\n"),
                });
                code_lines.clear();
                in_code = false;
            } else {
                flush_para(&mut para_lines, &mut blocks);
                in_code = true;
                code_lang = rest.trim().to_string();
            }
            continue;
        }

        if in_code {
            code_lines.push(raw_line.to_string());
            continue;
        }

        let t = trimmed.trim();
        if t.is_empty() {
            flush_para(&mut para_lines, &mut blocks);
            continue;
        }

        if t == "---" || t == "***" || t == "___" {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Divider);
            continue;
        }

        if let Some(h) = parse_heading_line(t) {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(h);
            continue;
        }

        if let Some(q) = t.strip_prefix("> ") {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Blockquote(q.trim().to_string()));
            continue;
        }

        if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Bullet {
                prefix: "•".to_string(),
                body: item.trim().to_string(),
            });
            continue;
        }

        if let Some((num_prefix, body)) = parse_numbered_list_item(t) {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Bullet {
                prefix: num_prefix,
                body,
            });
            continue;
        }

        para_lines.push(t.to_string());
    }

    if in_code {
        blocks.push(MdBlock::CodeBlock {
            lang: code_lang,
            code: code_lines.join("\n"),
        });
    }
    flush_para(&mut para_lines, &mut blocks);
    blocks
}

fn parse_heading_line(line: &str) -> Option<MdBlock> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=4).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
        Some(MdBlock::Heading {
            level: hashes as u8,
            text: line[hashes + 1..].trim().to_string(),
        })
    } else {
        None
    }
}

fn parse_numbered_list_item(line: &str) -> Option<(String, String)> {
    let dot_pos = line.find(". ")?;
    if dot_pos == 0 || dot_pos > 4 {
        return None;
    }
    let num_part = &line[..dot_pos];
    if num_part.chars().all(|c| c.is_ascii_digit()) {
        Some((
            format!("{}.", num_part),
            line[dot_pos + 2..].trim().to_string(),
        ))
    } else {
        None
    }
}

fn render_inline_text(
    ui: &mut egui::Ui,
    text: &str,
    p: ThemePalette,
    size: f32,
    all_bold: bool,
    base_color: egui::Color32,
) {
    let mut job = egui::text::LayoutJob::default();
    let mut rest = text;

    while !rest.is_empty() {
        let next_tick = rest.find('`');
        let next_bold = rest.find("**");

        match (next_tick, next_bold) {
            (Some(t_idx), b_opt) if b_opt.map(|b| t_idx < b).unwrap_or(true) => {
                if t_idx > 0 {
                    append_plain_segment(&mut job, &rest[..t_idx], size, base_color);
                }
                let after = &rest[t_idx + 1..];
                if let Some(end) = after.find('`') {
                    job.append(
                        &format!(" {} ", &after[..end]),
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::monospace(size - 0.8),
                            color: p.ink,
                            background: p.code_chip_bg,
                            ..Default::default()
                        },
                    );
                    rest = &after[end + 1..];
                } else {
                    append_plain_segment(&mut job, rest, size, base_color);
                    break;
                }
            }
            (_, Some(b_idx)) => {
                if b_idx > 0 {
                    append_plain_segment(&mut job, &rest[..b_idx], size, base_color);
                }
                let after = &rest[b_idx + 2..];
                if let Some(end) = after.find("**") {
                    job.append(
                        &after[..end],
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(size + 0.3),
                            color: p.ink,
                            ..Default::default()
                        },
                    );
                    rest = &after[end + 2..];
                } else {
                    append_plain_segment(&mut job, rest, size, base_color);
                    break;
                }
            }
            _ => {
                let sz = if all_bold { size + 0.3 } else { size };
                append_plain_segment(&mut job, rest, sz, base_color);
                break;
            }
        }
    }

    ui.add(egui::Label::new(job).wrap().selectable(true));
}

fn append_plain_segment(
    job: &mut egui::text::LayoutJob,
    segment: &str,
    size: f32,
    color: egui::Color32,
) {
    if segment.is_empty() {
        return;
    }
    job.append(
        segment,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::proportional(size),
            color,
            ..Default::default()
        },
    );
}
