use super::theme::{bold_font_id, ThemePalette};
use eframe::egui;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Renders Markdown (syntax-highlighted fenced code blocks with Copy button, GFM pipe tables,
/// headings with real bold font weight, lists, blockquotes, horizontal rules, inline `code`,
/// **bold**, *italic*, ~~strikethrough~~, and clickable `[label](url)` links) cleanly in egui 0.31.
/// Contiguous prose blocks (headings, paragraphs, bullets without interactive hyperlinks) are
/// merged into a single selectable `LayoutJob` so users can drag-select across multiple blocks.
pub fn render_markdown_message(ui: &mut egui::Ui, text: &str, p: ThemePalette, id_prefix: &str) {
    let blocks = parse_markdown_blocks(text);
    let mut prose_job = egui::text::LayoutJob::default();
    let mut has_prose = false;

    let flush_prose = |ui: &mut egui::Ui, prose_job: &mut egui::text::LayoutJob, has_prose: &mut bool| {
        if *has_prose {
            let job = std::mem::take(prose_job);
            ui.add(egui::Label::new(job).wrap().selectable(true));
            ui.add_space(4.0);
            *has_prose = false;
        }
    };

    for (idx, block) in blocks.iter().enumerate() {
        let can_merge_prose = match block {
            MdBlock::Heading { text, .. } => !contains_markdown_http_link(text),
            MdBlock::Paragraph(para) => !contains_markdown_http_link(para),
            MdBlock::Bullet { body, .. } => !contains_markdown_http_link(body),
            _ => false,
        };

        if can_merge_prose {
            if has_prose {
                let spacer = match block {
                    MdBlock::Heading { level, .. } if *level <= 2 => "\n\n",
                    MdBlock::Heading { .. } => "\n\n",
                    MdBlock::Bullet { .. } => "\n",
                    _ => "\n\n",
                };
                prose_job.append(
                    spacer,
                    0.0,
                    egui::TextFormat {
                        font_id: egui::FontId::proportional(10.0),
                        color: p.ink,
                        ..Default::default()
                    },
                );
            }
            match block {
                MdBlock::Heading { level, text } => {
                    let size = match level {
                        1 => 18.0,
                        2 => 15.5,
                        3 => 14.2,
                        _ => 13.5,
                    };
                    append_inline_into_job(&mut prose_job, text, p, size, true, p.ink);
                }
                MdBlock::Bullet { prefix, body } => {
                    prose_job.append(
                        &format!("  {}  ", prefix),
                        0.0,
                        egui::TextFormat {
                            font_id: bold_font_id(13.5),
                            color: p.accent,
                            ..Default::default()
                        },
                    );
                    append_inline_into_job(&mut prose_job, body, p, 13.5, false, p.ink);
                }
                MdBlock::Paragraph(para) => {
                    append_inline_into_job(&mut prose_job, para, p, 13.5, false, p.ink);
                }
                _ => {}
            }
            has_prose = true;
            continue;
        }

        flush_prose(ui, &mut prose_job, &mut has_prose);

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
                                let job = build_highlighted_code_job(lang, code, p, 12.2);
                                ui.add(egui::Label::new(job).selectable(true));
                            });
                    });
                ui.add_space(4.0);
            }
            MdBlock::Table { headers, rows } => {
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::horizontal()
                            .id_salt(format!("{}_tbl_scroll_{}", id_prefix, idx))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                egui::Grid::new(format!("{}_tbl_{}", id_prefix, idx))
                                    .striped(true)
                                    .spacing([14.0, 6.0])
                                    .max_col_width(280.0)
                                    .show(ui, |ui| {
                                        for h in headers {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(h)
                                                        .font(bold_font_id(12.5))
                                                        .color(p.ink),
                                                )
                                                .wrap(),
                                            );
                                        }
                                        ui.end_row();
                                        for row in rows {
                                            for col_i in 0..headers.len() {
                                                let cell = row
                                                    .get(col_i)
                                                    .map(|s| s.as_str())
                                                    .unwrap_or("");
                                                render_inline_text(ui, cell, p, 12.5, false, p.ink);
                                            }
                                            ui.end_row();
                                        }
                                    });
                            });
                    });
                ui.add_space(4.0);
            }
            MdBlock::Heading { level, text } => {
                ui.add_space(if *level <= 2 { 6.0 } else { 4.0 });
                let size = match level {
                    1 => 18.0,
                    2 => 15.5,
                    3 => 14.2,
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
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        render_inline_text(ui, quote, p, 13.0, false, p.ink_muted);
                    });
                ui.add_space(4.0);
            }
            MdBlock::Bullet { prefix, body } => {
                ui.horizontal_top(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(prefix)
                            .font(bold_font_id(13.5))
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

    flush_prose(ui, &mut prose_job, &mut has_prose);
}

/// Renders unified diff hunks (`+`, `-`, `@@`) with semantic coloring and stateful expand/collapse toggle.
pub fn render_inline_diff_preview(ui: &mut egui::Ui, diff_text: &str, p: ThemePalette) {
    let mut hasher = DefaultHasher::new();
    diff_text.hash(&mut hasher);
    let diff_id = egui::Id::new(("cf_inline_diff_exp", hasher.finish()));
    let total_lines = diff_text.lines().count();
    let expanded = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(diff_id).unwrap_or(false));
    let limit = if expanded { total_lines } else { 32 };

    egui::Frame::new()
        .fill(p.rail)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in diff_text.lines().take(limit) {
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
            if total_lines > 32 {
                ui.add_space(4.0);
                let btn_label = if expanded {
                    "Collapse diff"
                } else {
                    &format!("Show all {} lines (+{} hidden)", total_lines, total_lines - 32)
                };
                if ui.small_button(btn_label).clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(diff_id, !expanded));
                }
            }
        });
}

enum MdBlock {
    CodeBlock { lang: String, code: String },
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
    Heading { level: u8, text: String },
    Divider,
    Blockquote(String),
    Bullet { prefix: String, body: String },
    Paragraph(String),
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('|') || !t.contains('-') {
        return false;
    }
    t.chars()
        .all(|c| c == '|' || c == '-' || c == ':' || c == ' ' || c == '\t')
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or(trimmed.strip_prefix('|').unwrap_or(trimmed));
    inner
        .split('|')
        .map(|c| c.trim().to_string())
        .collect()
}

fn parse_markdown_blocks(input: &str) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_lines: Vec<String> = Vec::new();
    let mut para_lines: Vec<String> = Vec::new();
    let lines: Vec<&str> = input.lines().collect();

    let flush_para = |para_lines: &mut Vec<String>, blocks: &mut Vec<MdBlock>| {
        if !para_lines.is_empty() {
            blocks.push(MdBlock::Paragraph(para_lines.join(" ")));
            para_lines.clear();
        }
    };

    let mut i = 0usize;
    while i < lines.len() {
        let raw_line = lines[i];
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
            i += 1;
            continue;
        }

        if in_code {
            code_lines.push(raw_line.to_string());
            i += 1;
            continue;
        }

        let t = trimmed.trim();
        if t.is_empty() {
            flush_para(&mut para_lines, &mut blocks);
            i += 1;
            continue;
        }

        // GFM pipe table detection (`| col1 | col2 |` followed by `| --- | --- |`)
        if t.contains('|')
            && i + 1 < lines.len()
            && is_table_separator(lines[i + 1])
        {
            flush_para(&mut para_lines, &mut blocks);
            let headers = split_table_row(t);
            let mut rows = Vec::new();
            i += 2;
            while i < lines.len() {
                let rt = lines[i].trim();
                if rt.is_empty() || !rt.contains('|') {
                    break;
                }
                rows.push(split_table_row(rt));
                i += 1;
            }
            blocks.push(MdBlock::Table { headers, rows });
            continue;
        }

        if t == "---" || t == "***" || t == "___" {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Divider);
            i += 1;
            continue;
        }

        if let Some(h) = parse_heading_line(t) {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(h);
            i += 1;
            continue;
        }

        if let Some(q) = t.strip_prefix("> ") {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Blockquote(q.trim().to_string()));
            i += 1;
            continue;
        }

        if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Bullet {
                prefix: "•".to_string(),
                body: item.trim().to_string(),
            });
            i += 1;
            continue;
        }

        if let Some((num_prefix, body)) = parse_numbered_list_item(t) {
            flush_para(&mut para_lines, &mut blocks);
            blocks.push(MdBlock::Bullet {
                prefix: num_prefix,
                body,
            });
            i += 1;
            continue;
        }

        para_lines.push(t.to_string());
        i += 1;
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

/// Renders inline Markdown formatting (`code`, **bold**, *italic*, ~~strike~~) and clickable `[label](url)` links.
fn render_inline_text(
    ui: &mut egui::Ui,
    text: &str,
    p: ThemePalette,
    size: f32,
    all_bold: bool,
    base_color: egui::Color32,
) {
    if contains_markdown_http_link(text) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut rest = text;
            while !rest.is_empty() {
                if let Some((start, label, url, consumed_len)) = find_next_markdown_link(rest) {
                    if start > 0 {
                        let job = build_inline_layout_job(
                            &rest[..start],
                            p,
                            size,
                            all_bold,
                            base_color,
                        );
                        ui.add(egui::Label::new(job).selectable(true));
                    }
                    ui.hyperlink_to(
                        egui::RichText::new(label).size(size).color(p.blue_fg),
                        url,
                    );
                    rest = &rest[consumed_len..];
                } else {
                    let job = build_inline_layout_job(rest, p, size, all_bold, base_color);
                    ui.add(egui::Label::new(job).selectable(true));
                    break;
                }
            }
        });
        return;
    }

    let job = build_inline_layout_job(text, p, size, all_bold, base_color);
    ui.add(egui::Label::new(job).wrap().selectable(true));
}

fn contains_markdown_http_link(text: &str) -> bool {
    find_next_markdown_link(text).is_some()
}

fn find_next_markdown_link(text: &str) -> Option<(usize, &str, &str, usize)> {
    let mut offset = 0usize;
    while let Some(open_b) = text[offset..].find('[') {
        let start = offset + open_b;
        let after_b = &text[start + 1..];
        if let Some(close_b) = after_b.find("](") {
            let label = &after_b[..close_b];
            let url_start = start + 1 + close_b + 2;
            if let Some(close_p) = text[url_start..].find(')') {
                let url = text[url_start..url_start + close_p].trim();
                if url.starts_with("http://") || url.starts_with("https://") {
                    return Some((start, label, url, url_start + close_p + 1));
                }
            }
        }
        offset = start + 1;
    }
    None
}

fn build_inline_layout_job(
    text: &str,
    p: ThemePalette,
    size: f32,
    all_bold: bool,
    base_color: egui::Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    append_inline_into_job(&mut job, text, p, size, all_bold, base_color);
    job
}

fn append_inline_into_job(
    job: &mut egui::text::LayoutJob,
    text: &str,
    p: ThemePalette,
    size: f32,
    all_bold: bool,
    base_color: egui::Color32,
) {
    let mut rest = text;

    while !rest.is_empty() {
        let cand_tick = rest.find('`').map(|i| (i, 0u8));
        let cand_bold = rest.find("**").map(|i| (i, 1u8));
        let cand_strike = rest.find("~~").map(|i| (i, 2u8));
        let cand_italic = find_single_asterisk(rest).map(|i| (i, 3u8));

        let next = [cand_tick, cand_bold, cand_strike, cand_italic]
            .into_iter()
            .flatten()
            .min_by_key(|(idx, prio)| (*idx, *prio));

        match next {
            Some((idx, 0)) => {
                append_styled_segment(job, &rest[..idx], size, all_bold, false, false, base_color);
                let after = &rest[idx + 1..];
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
                    append_styled_segment(job, rest, size, all_bold, false, false, base_color);
                    break;
                }
            }
            Some((idx, 1)) => {
                append_styled_segment(job, &rest[..idx], size, all_bold, false, false, base_color);
                let after = &rest[idx + 2..];
                if let Some(end) = after.find("**") {
                    // Recursively parse inline code / italics nested inside **bold** spans (e.g. **`index.html`**)
                    append_inline_into_job(job, &after[..end], p, size + 0.1, true, p.ink);
                    rest = &after[end + 2..];
                } else {
                    append_styled_segment(job, rest, size, all_bold, false, false, base_color);
                    break;
                }
            }
            Some((idx, 2)) => {
                append_styled_segment(job, &rest[..idx], size, all_bold, false, false, base_color);
                let after = &rest[idx + 2..];
                if let Some(end) = after.find("~~") {
                    append_styled_segment(
                        job,
                        &after[..end],
                        size,
                        all_bold,
                        false,
                        true,
                        p.ink_muted,
                    );
                    rest = &after[end + 2..];
                } else {
                    append_styled_segment(job, rest, size, all_bold, false, false, base_color);
                    break;
                }
            }
            Some((idx, 3)) => {
                append_styled_segment(job, &rest[..idx], size, all_bold, false, false, base_color);
                let after = &rest[idx + 1..];
                if let Some(end) = after.find('*') {
                    append_styled_segment(
                        job,
                        &after[..end],
                        size,
                        all_bold,
                        true,
                        false,
                        base_color,
                    );
                    rest = &after[end + 1..];
                } else {
                    append_styled_segment(job, rest, size, all_bold, false, false, base_color);
                    break;
                }
            }
            _ => {
                append_styled_segment(job, rest, size, all_bold, false, false, base_color);
                break;
            }
        }
    }
}

fn find_single_asterisk(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'*' {
            let next_star = bytes.get(i + 1) == Some(&b'*');
            let prev_star = i > 0 && bytes[i - 1] == b'*';
            if !next_star && !prev_star {
                return Some(i);
            }
            while i < bytes.len() && bytes[i] == b'*' {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    None
}

fn append_styled_segment(
    job: &mut egui::text::LayoutJob,
    segment: &str,
    size: f32,
    bold: bool,
    italic: bool,
    strikethrough: bool,
    color: egui::Color32,
) {
    if segment.is_empty() {
        return;
    }
    job.append(
        segment,
        0.0,
        egui::TextFormat {
            font_id: if bold {
                bold_font_id(size)
            } else {
                egui::FontId::proportional(size)
            },
            color,
            italics: italic,
            strikethrough: if strikethrough {
                egui::Stroke::new(1.0, color)
            } else {
                egui::Stroke::NONE
            },
            ..Default::default()
        },
    );
}

/// Lightweight deterministic syntax highlighter for fenced code blocks and file previews.
pub fn build_highlighted_code_job(
    lang: &str,
    code: &str,
    p: ThemePalette,
    size: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font_id = egui::FontId::monospace(size);
    let low_lang = lang.trim().to_lowercase();
    let hash_comments = matches!(
        low_lang.as_str(),
        "py" | "python" | "bash" | "sh" | "zsh" | "toml" | "yaml" | "yml" | "ps1" | "powershell"
    );

    let total_lines = code.lines().count();
    for (line_idx, line) in code.split('\n').enumerate() {
        let mut i = 0usize;
        let bytes = line.as_bytes();
        while i < bytes.len() {
            // Line comments
            if (bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/'))
                || (bytes[i] == b'-' && bytes.get(i + 1) == Some(&b'-'))
                || (hash_comments && bytes[i] == b'#')
            {
                job.append(
                    &line[i..],
                    0.0,
                    egui::TextFormat {
                        font_id: font_id.clone(),
                        color: p.ink_muted,
                        italics: true,
                        ..Default::default()
                    },
                );
                i = bytes.len();
                break;
            }

            // String literals
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(bytes.len());
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                job.append(
                    &line[start..i],
                    0.0,
                    egui::TextFormat {
                        font_id: font_id.clone(),
                        color: p.green_fg,
                        ..Default::default()
                    },
                );
                continue;
            }

            // Identifiers / Keywords / Numbers
            if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let tok = &line[start..i];
                let color = if tok.chars().all(|c| c.is_ascii_digit() || c == '_') {
                    p.amber_fg
                } else if is_code_keyword(tok) {
                    p.blue_fg
                } else if tok.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false) {
                    p.accent
                } else {
                    p.ink
                };
                job.append(
                    tok,
                    0.0,
                    egui::TextFormat {
                        font_id: font_id.clone(),
                        color,
                        ..Default::default()
                    },
                );
                continue;
            }

            // Single non-ASCII or punctuation char step cleanly at UTF-8 char boundary
            let ch_len = line[i..]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(1);
            let next_i = i + ch_len;
            job.append(
                &line[i..next_i],
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color: p.ink_muted,
                    ..Default::default()
                },
            );
            i = next_i;
        }

        if line_idx + 1 < total_lines.max(1) {
            job.append(
                "\n",
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color: p.ink,
                    ..Default::default()
                },
            );
        }
    }
    job
}

fn is_code_keyword(tok: &str) -> bool {
    matches!(
        tok,
        "fn" | "pub"
            | "let"
            | "mut"
            | "const"
            | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "use"
            | "mod"
            | "match"
            | "if"
            | "else"
            | "for"
            | "while"
            | "loop"
            | "return"
            | "async"
            | "await"
            | "move"
            | "where"
            | "type"
            | "self"
            | "Self"
            | "true"
            | "false"
            | "function"
            | "export"
            | "import"
            | "from"
            | "interface"
            | "class"
            | "def"
            | "None"
            | "True"
            | "False"
            | "func"
            | "package"
            | "select"
    )
}
