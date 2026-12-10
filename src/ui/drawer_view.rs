use super::icons::{paint_icon, StudioIcon};
use super::ide_app::{CastforgeNativeApp, DrawerTab};
use super::layout::ResponsiveLayout;
use super::markdown_view::{build_highlighted_code_job, render_markdown_message};
use super::theme::ThemePalette;
use crate::engine::checkpoints::{create_checkpoint, restore_checkpoint, CheckpointTrigger};
use crate::engine::diff_hunks::{
    accept_diff_hunk, compute_diff_hunks, reject_diff_hunk, HunkLineKind,
};
use crate::engine::pty_terminal::PtyShellKind;
use crate::engine::sessions::{compile_inline_comments_prompt, InlineDiffComment};
use crate::engine::workspace::{
    infer_language, load_workspace_from_disk, write_confined_file, WorkspaceFile,
};
use chrono::Utc;
use eframe::egui;

impl CastforgeNativeApp {
    pub(super) fn render_right_workbench_drawer(
        &mut self,
        ctx: &egui::Context,
        p: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        if !self.drawer_open {
            return;
        }

        let mut close_drawer = false;
        egui::SidePanel::right("cf_split_workbench_drawer")
            .default_width(layout.workbench_default_w)
            .min_width(layout.workbench_min_w)
            .max_width(layout.workbench_max_w)
            .resizable(true)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(layout.outer_margin_x.min(12), 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_width(ui.available_width());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("×").size(14.0).color(p.ink_muted),
                                )
                                .frame(false)
                                .min_size(egui::vec2(24.0, layout.control_min_height)),
                            )
                            .on_hover_text("Close drawer")
                            .clicked()
                        {
                            close_drawer = true;
                        }

                        let tabs_w = (ui.available_width() - 4.0).max(120.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(tabs_w, layout.control_min_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                                let tabs = [
                                    (DrawerTab::Diff, "Review"),
                                    (DrawerTab::FilesChecks, "Files"),
                                    (DrawerTab::Artifacts, "Preview"),
                                    (DrawerTab::Terminal, "Shell"),
                                    (DrawerTab::Checkpoints, "History"),
                                ];
                                for (tab, label) in tabs {
                                    let active = self.drawer_tab == tab;
                                    let btn = egui::Button::new(
                                        egui::RichText::new(label)
                                            .small()
                                            .strong()
                                            .color(if active { p.ink } else { p.ink_muted }),
                                    )
                                    .fill(if active {
                                        p.surface_subtle
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .frame(active)
                                    .min_size(egui::vec2(0.0, layout.control_min_height - 2.0))
                                    .corner_radius(egui::CornerRadius::same(6));
                                    if ui.add(btn).clicked() {
                                        self.drawer_tab = tab;
                                    }
                                }
                            },
                        );
                    });
                });
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(6.0);

                match self.drawer_tab {
                    DrawerTab::Diff => self.render_drawer_diff(ui, p),
                    DrawerTab::Terminal => self.render_drawer_terminal(ui, p),
                    DrawerTab::FilesChecks => self.render_drawer_checks(ui, p),
                    DrawerTab::Artifacts => self.render_drawer_artifacts(ui, p),
                    DrawerTab::Checkpoints => self.render_drawer_checkpoints(ui, p),
                }
            });

        if close_drawer {
            self.drawer_open = false;
        }
    }

    fn render_drawer_diff(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let modified_indices: Vec<usize> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.is_modified())
            .map(|(i, _)| i)
            .collect();

        if modified_indices.is_empty() {
            ui.add_space(16.0);
            ui.label(
                egui::RichText::new("No pending diff hunks.")
                    .strong()
                    .color(p.ink),
            );
            ui.label(
                egui::RichText::new(
                    "When Castforge edits files, surgical hunks appear here with per-hunk Accept/Reject and inline line comments.",
                )
                .small()
                .color(p.ink_muted),
            );
            return;
        }

        if self.active_diff_file_idx.is_none()
            || !modified_indices.contains(&self.active_diff_file_idx.unwrap_or(usize::MAX))
        {
            self.active_diff_file_idx = Some(modified_indices[0]);
        }

        let current_idx = self.active_diff_file_idx.unwrap_or(modified_indices[0]);

        ui.horizontal_wrapped(|ui| {
            for &idx in &modified_indices {
                let name = self.files[idx].relative_path.clone();
                if ui.selectable_label(idx == current_idx, name).clicked() {
                    self.active_diff_file_idx = Some(idx);
                }
            }
        });
        ui.add_space(6.0);

        let file_path = self.files[current_idx].relative_path.clone();
        let original = self.files[current_idx].original_content.clone();
        let modified = self.files[current_idx].content.clone();
        let hunks = compute_diff_hunks(&original, &modified);

        let active_thread_id = self.active_thread_id();
        let unresolved_comments: Vec<InlineDiffComment> = active_thread_id
            .as_ref()
            .and_then(|tid| self.sessions.iter().find(|s| s.id == *tid))
            .map(|s| {
                s.inline_comments
                    .iter()
                    .filter(|c| !c.resolved)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let mut accept_hunk_id: Option<String> = None;
        let mut reject_hunk_id: Option<String> = None;
        let mut accept_all = false;
        let mut revert_file = false;
        let mut send_comments_to_agent = false;

        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(format!("{} hunk(s)", hunks.len()))
                    .small()
                    .color(p.ink_muted),
            );
            if ui.button("Accept All").clicked() {
                accept_all = true;
            }
            if ui.button("Revert File").clicked() {
                revert_file = true;
            }
            if !unresolved_comments.is_empty() {
                let btn = egui::Button::new(
                    egui::RichText::new(format!(
                        "Send {} Comment(s) to Agent",
                        unresolved_comments.len()
                    ))
                    .color(egui::Color32::WHITE)
                    .small()
                    .strong(),
                )
                .fill(p.accent);
                if ui.add(btn).clicked() {
                    send_comments_to_agent = true;
                }
            }
        });
        ui.separator();

        if let Some((ref target_file, target_line)) = self.comment_target_line.clone() {
            egui::Frame::new()
                .fill(p.surface_subtle)
                .stroke(egui::Stroke::new(1.0_f32, p.accent))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Inline review comment on {}:{}",
                            target_file, target_line
                        ))
                        .small()
                        .strong()
                        .color(p.ink),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.comment_draft)
                            .desired_width(f32::INFINITY)
                            .hint_text("Describe what the agent should adjust on this line..."),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Add Comment").clicked()
                            && !self.comment_draft.trim().is_empty()
                        {
                            let comment = InlineDiffComment {
                                id: format!(
                                    "cmt-{}",
                                    &uuid::Uuid::new_v4().simple().to_string()[..6]
                                ),
                                file_path: target_file.clone(),
                                line_number: target_line,
                                body: self.comment_draft.trim().to_string(),
                                resolved: false,
                                created_at: Utc::now().format("%H:%M").to_string(),
                            };
                            if let Some(tid) = self.active_thread_id() {
                                if let Some(t) = self.sessions.iter_mut().find(|s| s.id == tid) {
                                    t.inline_comments.push(comment);
                                }
                                self.persist_sessions();
                            }
                            self.comment_draft.clear();
                            self.comment_target_line = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.comment_draft.clear();
                            self.comment_target_line = None;
                        }
                    });
                });
            ui.add_space(6.0);
        }

        egui::ScrollArea::both()
            .id_salt("cf_diff_hunks_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for hunk in &hunks {
                    egui::Frame::new()
                        .fill(p.canvas)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                let hunk_adds = hunk
                                    .lines
                                    .iter()
                                    .filter(|l| matches!(l.kind, HunkLineKind::Added))
                                    .count();
                                let hunk_rems = hunk
                                    .lines
                                    .iter()
                                    .filter(|l| matches!(l.kind, HunkLineKind::Removed))
                                    .count();
                                ui.label(
                                    egui::RichText::new(&hunk.header)
                                        .small()
                                        .monospace()
                                        .color(p.ink_muted),
                                );
                                ui.label(
                                    egui::RichText::new(format!("+{}", hunk_adds))
                                        .small()
                                        .monospace()
                                        .color(p.green_fg),
                                );
                                ui.label(
                                    egui::RichText::new(format!("-{}", hunk_rems))
                                        .small()
                                        .monospace()
                                        .color(p.red_fg),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Reject")
                                                        .small()
                                                        .color(p.red_fg),
                                                )
                                                .fill(p.red_bg)
                                                .corner_radius(egui::CornerRadius::same(5)),
                                            )
                                            .clicked()
                                        {
                                            reject_hunk_id = Some(hunk.id.clone());
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Accept")
                                                        .small()
                                                        .color(p.green_fg),
                                                )
                                                .fill(p.green_bg)
                                                .corner_radius(egui::CornerRadius::same(5)),
                                            )
                                            .clicked()
                                        {
                                            accept_hunk_id = Some(hunk.id.clone());
                                        }
                                        if ui.small_button("+ Comment").clicked() {
                                            self.comment_target_line =
                                                Some((file_path.clone(), hunk.new_start));
                                        }
                                    },
                                );
                            });
                            ui.separator();
                            for line in &hunk.lines {
                                let (prefix, fg, bg) = match line.kind {
                                    HunkLineKind::Added => ("+", p.green_fg, Some(p.green_bg)),
                                    HunkLineKind::Removed => ("-", p.red_fg, Some(p.red_bg)),
                                    HunkLineKind::Context => (" ", p.ink_muted, None),
                                };
                                let ln = line
                                    .new_line
                                    .or(line.old_line)
                                    .map(|n| format!("{:4}", n))
                                    .unwrap_or_else(|| "    ".to_string());
                                let row_text = format!("{} {} {}", ln, prefix, line.text);
                                let rt = egui::RichText::new(row_text)
                                    .small()
                                    .monospace()
                                    .color(fg);
                                let rt = if let Some(b) = bg {
                                    rt.background_color(b)
                                } else {
                                    rt
                                };
                                if ui.add(egui::Label::new(rt).sense(egui::Sense::click())).clicked()
                                {
                                    if let Some(target_ln) = line.new_line.or(line.old_line) {
                                        self.comment_target_line =
                                            Some((file_path.clone(), target_ln));
                                    }
                                }
                            }
                        });
                    ui.add_space(8.0);
                }

                let file_comments: Vec<&InlineDiffComment> = unresolved_comments
                    .iter()
                    .filter(|c| c.file_path == file_path)
                    .collect();
                if !file_comments.is_empty() {
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Pending Inline Review Comments")
                            .small()
                            .strong()
                            .color(p.accent),
                    );
                    for c in file_comments {
                        ui.label(
                            egui::RichText::new(format!(
                                "L{}: {} ({})",
                                c.line_number, c.body, c.created_at
                            ))
                            .small()
                            .color(p.ink),
                        );
                    }
                }
            });

        if let Some(root) = &self.workspace_root {
            if accept_all {
                let content = self.files[current_idx].content.clone();
                if let Err(e) = write_confined_file(root, &file_path, &content) {
                    self.app_notice = Some((format!("Write failed: {}", e), true));
                } else {
                    self.files[current_idx].original_content = content;
                }
            } else if revert_file {
                let orig = self.files[current_idx].original_content.clone();
                if let Err(e) = write_confined_file(root, &file_path, &orig) {
                    self.app_notice = Some((format!("Revert failed: {}", e), true));
                } else {
                    self.files[current_idx].content = orig;
                }
            } else if let Some(hid) = accept_hunk_id {
                let (next_orig, next_mod) = accept_diff_hunk(&original, &modified, &hid);
                if let Err(e) = write_confined_file(root, &file_path, &next_mod) {
                    self.app_notice = Some((format!("Write failed: {}", e), true));
                } else {
                    self.files[current_idx].original_content = next_orig;
                    self.files[current_idx].content = next_mod;
                }
            } else if let Some(hid) = reject_hunk_id {
                let next_mod = reject_diff_hunk(&original, &modified, &hid);
                if let Err(e) = write_confined_file(root, &file_path, &next_mod) {
                    self.app_notice = Some((format!("Write failed: {}", e), true));
                } else {
                    self.files[current_idx].content = next_mod;
                }
            }
        }

        if send_comments_to_agent {
            if let Some(prompt) = compile_inline_comments_prompt(&unresolved_comments) {
                if let Some(tid) = active_thread_id {
                    if let Some(t) = self.sessions.iter_mut().find(|s| s.id == tid) {
                        for c in &mut t.inline_comments {
                            c.resolved = true;
                        }
                    }
                    self.persist_sessions();
                }
                self.handle_composer_submit(Some(prompt));
            }
        }
    }

    fn render_drawer_terminal(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
            let shell_label = self
                .pty_session
                .as_ref()
                .map(|s| s.shell_label().to_string())
                .unwrap_or_else(|| "Shell offline".to_string());
            ui.label(egui::RichText::new(shell_label).small().strong().color(p.ink));

            if cfg!(target_os = "windows") {
                let mut switch_kind: Option<PtyShellKind> = None;
                for (kind, label) in [
                    (PtyShellKind::PowerShell, "PS"),
                    (PtyShellKind::Cmd, "CMD"),
                    (PtyShellKind::Wsl, "WSL"),
                ] {
                    let active = self.pty_shell_kind == kind;
                    let btn = egui::Button::new(
                        egui::RichText::new(label)
                            .small()
                            .color(if active { p.ink } else { p.ink_muted }),
                    )
                    .fill(if active {
                        p.surface_subtle
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .frame(active);
                    if ui.add(btn).clicked() && !active {
                        switch_kind = Some(kind);
                    }
                }
                if let Some(k) = switch_kind {
                    self.pty_shell_kind = k;
                    self.pty_use_wsl = k == PtyShellKind::Wsl;
                    self.restart_pty();
                }
            }

            if ui.small_button("Clear").clicked() {
                if let Some(pty) = &self.pty_session {
                    let _ = pty.clear_screen();
                }
            }
            if ui.small_button("Ctrl+C").clicked() {
                if let Some(pty) = &self.pty_session {
                    let _ = pty.send_ctrl_c();
                }
            }
            if ui.small_button("Copy").clicked() {
                if let Some(pty) = &self.pty_session {
                    let text: String = pty
                        .snapshot_rows()
                        .into_iter()
                        .map(|r| {
                            r.spans
                                .into_iter()
                                .map(|s| s.text)
                                .collect::<Vec<_>>()
                                .join("")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.ctx().copy_text(text);
                    self.pty_status_notice =
                        Some("Copied terminal buffer to clipboard.".to_string());
                }
            }
            if ui.small_button("Restart").clicked() {
                self.restart_pty();
            }
            ui.checkbox(&mut self.pty_safe_guard, "Guard")
                .on_hover_text("When checked, prompt before destructive or chained shell commands");
        });

        if let Some(notice) = &self.pty_status_notice {
            ui.label(egui::RichText::new(notice).small().color(p.amber_fg));
        }

        // Render any pending shell approval items right inside the terminal drawer
        if !self.pending_approvals.is_empty() {
            ui.add_space(4.0);
            let mut approve_idx: Option<usize> = None;
            let mut deny_idx: Option<usize> = None;
            for (idx, item) in self.pending_approvals.iter().enumerate() {
                egui::Frame::new()
                    .fill(p.amber_bg)
                    .stroke(egui::Stroke::new(1.0_f32, p.amber_fg))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Approve ({}): {}",
                                    item.operation, item.command
                                ))
                                .small()
                                .strong()
                                .color(p.amber_fg),
                            );
                            if ui.small_button("Approve & Run").clicked() {
                                approve_idx = Some(idx);
                            }
                            if ui.small_button("Deny").clicked() {
                                deny_idx = Some(idx);
                            }
                        });
                    });
            }
            if let Some(i) = approve_idx {
                let item = self.pending_approvals.remove(i);
                self.send_pty_command(item.command, true);
            } else if let Some(i) = deny_idx {
                self.pending_approvals.remove(i);
                self.pty_status_notice = Some("Shell command denied.".to_string());
            }
        }
        ui.add_space(6.0);

        // Dock terminal input at bottom of drawer FIRST so terminal box never overflows!
        egui::TopBottomPanel::bottom("cf_pty_input_dock")
            .frame(egui::Frame::new().fill(p.surface))
            .show_inside(ui, |ui| {
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let run_clicked = ui
                        .add(egui::Button::new("Run").min_size(egui::vec2(52.0, 28.0)))
                        .clicked();
                    let input_w = ui.available_width().max(100.0);
                    let input_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.pty_command_input)
                            .desired_width(input_w)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("Run any command (cd, dir, ls, npm, cargo, python, git)..."),
                    );
                    if input_resp.has_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::ArrowUp))
                        && !self.pty_history.is_empty()
                    {
                        let next = match self.pty_history_idx {
                            None => self.pty_history.len() - 1,
                            Some(0) => 0,
                            Some(i) => i - 1,
                        };
                        self.pty_history_idx = Some(next);
                        self.pty_command_input = self.pty_history[next].clone();
                    } else if input_resp.has_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::ArrowDown))
                        && !self.pty_history.is_empty()
                    {
                        if let Some(i) = self.pty_history_idx {
                            if i + 1 < self.pty_history.len() {
                                let next = i + 1;
                                self.pty_history_idx = Some(next);
                                self.pty_command_input = self.pty_history[next].clone();
                            } else {
                                self.pty_history_idx = None;
                                self.pty_command_input.clear();
                            }
                        }
                    }
                    let enter = (input_resp.has_focus() || input_resp.lost_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if enter || run_clicked {
                        let cmd = std::mem::take(&mut self.pty_command_input);
                        self.send_pty_command(cmd, false);
                        input_resp.request_focus();
                    }
                });
            });

        // Dynamically resize ConPTY grid to fit available drawer dimensions
        let avail = ui.available_size();
        let target_cols = (((avail.x - 24.0) / 7.4).floor() as u16).clamp(40, 220);
        let target_rows = (((avail.y - 24.0) / 16.0).floor() as u16).clamp(10, 80);
        if (target_rows, target_cols) != self.pty_last_size {
            self.pty_last_size = (target_rows, target_cols);
            if let Some(pty) = &self.pty_session {
                pty.resize(target_rows, target_cols);
            }
        }

        let term_id = egui::Id::new("cf_pty_surface");
        let term_focused = ui.ctx().memory(|m| m.has_focus(term_id));

        if term_focused {
            if let Some(pty) = &self.pty_session {
                let events = ui.input(|i| i.events.clone());
                for ev in events {
                    match ev {
                        egui::Event::Paste(txt) => {
                            if !txt.is_empty() {
                                let normalized = if cfg!(target_os = "windows") {
                                    txt.replace("\r\n", "\r").replace('\n', "\r")
                                } else {
                                    txt
                                };
                                let _ = pty.write_raw(normalized.as_bytes());
                            }
                        }
                        egui::Event::Text(txt) => {
                            if !txt.is_empty() {
                                let _ = pty.write_raw(txt.as_bytes());
                            }
                        }
                        egui::Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            ..
                        } => {
                            if modifiers.ctrl && !modifiers.alt {
                                let ctrl_byte: Option<u8> = match key {
                                    egui::Key::C => Some(0x03),
                                    egui::Key::D => Some(0x04),
                                    egui::Key::L => Some(0x0c),
                                    egui::Key::Z => Some(0x1a),
                                    egui::Key::A => Some(0x01),
                                    egui::Key::E => Some(0x05),
                                    egui::Key::U => Some(0x15),
                                    egui::Key::W => Some(0x17),
                                    _ => None,
                                };
                                if let Some(b) = ctrl_byte {
                                    let _ = pty.write_raw(&[b]);
                                }
                            } else {
                                let seq: Option<&[u8]> = match key {
                                    egui::Key::Enter => Some(if cfg!(target_os = "windows") {
                                        b"\r"
                                    } else {
                                        b"\n"
                                    }),
                                    egui::Key::Backspace => Some(if cfg!(target_os = "windows") {
                                        &[0x08]
                                    } else {
                                        &[0x7f]
                                    }),
                                    egui::Key::Tab => Some(b"\t"),
                                    egui::Key::Escape => Some(b"\x1b"),
                                    egui::Key::ArrowUp => Some(b"\x1b[A"),
                                    egui::Key::ArrowDown => Some(b"\x1b[B"),
                                    egui::Key::ArrowRight => Some(b"\x1b[C"),
                                    egui::Key::ArrowLeft => Some(b"\x1b[D"),
                                    egui::Key::Home => Some(b"\x1b[H"),
                                    egui::Key::End => Some(b"\x1b[F"),
                                    egui::Key::Delete => Some(b"\x1b[3~"),
                                    egui::Key::PageUp => Some(b"\x1b[5~"),
                                    egui::Key::PageDown => Some(b"\x1b[6~"),
                                    _ => None,
                                };
                                if let Some(bytes) = seq {
                                    let _ = pty.write_raw(bytes);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        let term_frame_resp = egui::Frame::new()
            .fill(egui::Color32::from_rgb(16, 17, 20))
            .stroke(egui::Stroke::new(
                1.0_f32,
                if term_focused { p.accent } else { p.border },
            ))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_height(ui.available_height());
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(if term_focused {
                            "Interactive PTY Focused (direct keystrokes, paste & Ctrl+C active)"
                        } else {
                            "Click terminal to type directly, or use command bar below"
                        })
                        .small()
                        .color(if term_focused {
                            p.green_fg
                        } else {
                            egui::Color32::from_rgb(138, 146, 160)
                        }),
                    );
                });
                ui.add_space(4.0);
                egui::ScrollArea::both()
                    .id_salt("cf_pty_rows")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if let Some(pty) = &self.pty_session {
                            let (cur_r, cur_c) = pty.cursor_position();
                            let rows = pty.snapshot_rows();
                            for (r_idx, row) in rows.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    for span in &row.spans {
                                        let (r, g, b) = span.fg_rgb;
                                        let mut rt = egui::RichText::new(&span.text)
                                            .small()
                                            .monospace()
                                            .color(egui::Color32::from_rgb(r, g, b));
                                        if let Some((br, bg, bb)) = span.bg_rgb {
                                            rt = rt.background_color(egui::Color32::from_rgb(
                                                br, bg, bb,
                                            ));
                                        }
                                        ui.label(rt);
                                    }
                                    if term_focused && r_idx == cur_r as usize {
                                        let _ = cur_c;
                                        ui.label(
                                            egui::RichText::new("_")
                                                .small()
                                                .monospace()
                                                .color(p.accent),
                                        );
                                    }
                                });
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "Starting interactive shell... click Restart if needed.",
                                )
                                .small()
                                .monospace()
                                .color(egui::Color32::from_rgb(180, 180, 170)),
                            );
                        }
                    });
            });

        let click_resp = ui.interact(
            term_frame_resp.response.rect,
            term_id,
            egui::Sense::click(),
        );
        if click_resp.clicked() {
            ui.ctx().memory_mut(|m| m.request_focus(term_id));
        }
    }

    fn render_drawer_checks(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut jump_file_line: Option<(String, usize)> = None;
        let mut save_edited_path: Option<(usize, String)> = None;
        let mut preview_in_browser_path: Option<String> = None;

        if self.diagnostics_report.error_count > 0 {
            egui::Frame::new()
                .fill(p.canvas)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let label = format!(
                            "{} · {} error(s)",
                            self.diagnostics_report.tool_used,
                            self.diagnostics_report.error_count
                        );
                        ui.label(egui::RichText::new(label).small().color(p.red_fg));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    self.workspace_root.is_some() && !self.is_running_diagnostics,
                                    egui::Button::new(egui::RichText::new("Re-Check").small()),
                                )
                                .clicked()
                            {
                                self.trigger_diagnostics();
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }

        ui.add_sized(
            egui::vec2(ui.available_width(), 30.0),
            egui::TextEdit::singleline(&mut self.file_filter_query)
                .desired_width(f32::INFINITY)
                .hint_text("Filter files or folders..."),
        );
        ui.add_space(6.0);

        // Inline New File creation row (matches web-preview `New file path (e.g. notes/plan.md)` + `+ File`)
        let mut create_new_file_now = false;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let add_btn = egui::Button::new(
                    egui::RichText::new("+ File")
                        .size(12.0)
                        .strong()
                        .color(p.ink),
                )
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .min_size(egui::vec2(54.0, 30.0))
                .corner_radius(egui::CornerRadius::same(8));
                if ui.add(add_btn).clicked() {
                    create_new_file_now = true;
                }
                let input_w = (ui.available_width() - 6.0).max(80.0);
                let resp = ui.add_sized(
                    egui::vec2(input_w, 30.0),
                    egui::TextEdit::singleline(&mut self.new_file_path_input)
                        .hint_text("New file path (e.g. notes/plan.md)"),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    create_new_file_now = true;
                }
            });
        });
        if create_new_file_now {
            let rel = self
                .new_file_path_input
                .trim()
                .trim_start_matches('/')
                .replace('\\', "/");
            if !rel.is_empty() {
                if let Some(root) = &self.workspace_root {
                    match write_confined_file(root, &rel, "") {
                        Ok(_) => {
                            self.new_file_path_input.clear();
                            if let Ok(reloaded) = load_workspace_from_disk(root) {
                                self.files = reloaded;
                            }
                            if let Some(pos) =
                                self.files.iter().position(|f| f.relative_path == rel)
                            {
                                self.active_preview_file_idx = Some(pos);
                                self.editing_preview_file = true;
                            }
                            self.set_notice(format!("Created {}", rel), false);
                        }
                        Err(e) => self.set_notice(format!("Create file failed: {}", e), true),
                    }
                }
            }
        }
        ui.add_space(8.0);

        // Auto-select first visible root file so the top row of Workspace Explorer is highlighted and shown in code viewer
        if (self.active_preview_file_idx.is_none()
            || self
                .active_preview_file_idx
                .and_then(|i| self.files.get(i))
                .map(|f| f.relative_path.starts_with(".aistudio/"))
                .unwrap_or(false))
            && !self.files.is_empty()
        {
            self.active_preview_file_idx = self
                .files
                .iter()
                .position(|f| !f.relative_path.contains('/'))
                .or(Some(0));
        }

        // Upper Pane: Workspace Explorer Card (matches web-preview `Workspace Explorer (N files)` + rounded card)
        ui.label(
            egui::RichText::new(format!("Workspace Explorer ({} files)", self.files.len()))
                .small()
                .strong()
                .color(p.ink_muted),
        );
        ui.add_space(4.0);

        let tree_max_h = if self.active_preview_file_idx.is_some() {
            (ui.available_height() * 0.36).clamp(155.0, 235.0)
        } else {
            ui.available_height().max(240.0)
        };

        let file_icon_color = |name: &str, p: ThemePalette| -> egui::Color32 {
            let low = name.to_lowercase();
            if low.starts_with(".env") || low.starts_with(".git") {
                p.teal_fg
            } else if low.ends_with(".md") {
                egui::Color32::from_rgb(104, 118, 138)
            } else {
                egui::Color32::from_rgb(207, 118, 36)
            }
        };

        let render_tree_file_row =
            |ui: &mut egui::Ui, _idx: usize, label: &str, selected: bool, p: ThemePalette| -> bool {
                let row_w = ui.available_width();
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(row_w, 25.0), egui::Sense::click());
                if selected {
                    ui.painter()
                        .rect_filled(rect, egui::CornerRadius::same(6), p.surface_subtle);
                } else if resp.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        egui::CornerRadius::same(6),
                        egui::Color32::from_rgba_unmultiplied(
                            p.surface_subtle.r(),
                            p.surface_subtle.g(),
                            p.surface_subtle.b(),
                            140,
                        ),
                    );
                }
                let ic_center = egui::pos2(rect.min.x + 14.0, rect.center().y);
                paint_icon(
                    ui.painter(),
                    ic_center,
                    12.5,
                    StudioIcon::FileTeal,
                    file_icon_color(label, p),
                    p.is_dark,
                );
                ui.painter().text(
                    egui::pos2(rect.min.x + 28.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::monospace(12.0),
                    p.ink,
                );
                resp.clicked()
            };

        egui::Frame::new()
            .fill(p.canvas)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(6, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("cf_checks_tree_scroll")
                    .max_height(tree_max_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if !self.diagnostics_report.diagnostics.is_empty() {
                            ui.label(
                                egui::RichText::new("Diagnostics (click to jump)")
                                    .small()
                                    .strong()
                                    .color(p.ink_muted),
                            );
                            for d in &self.diagnostics_report.diagnostics {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(format!(
                                                "{}:{}:{} [{}] {}",
                                                d.file, d.line, d.column, d.code, d.message
                                            ))
                                            .small()
                                            .monospace()
                                            .color(p.red_fg),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    jump_file_line = Some((d.file.clone(), d.line));
                                }
                            }
                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);
                        }

                        let modified_files: Vec<(usize, String)> = self
                            .files
                            .iter()
                            .enumerate()
                            .filter(|(_, f)| f.is_modified())
                            .map(|(i, f)| (i, f.relative_path.clone()))
                            .collect();
                        if !modified_files.is_empty() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Changed Files ({})",
                                    modified_files.len()
                                ))
                                .small()
                                .strong()
                                .color(p.accent),
                            );
                            ui.add_space(2.0);
                            for (idx, rel_path) in &modified_files {
                                let selected = self.active_preview_file_idx == Some(*idx);
                                if render_tree_file_row(ui, *idx, rel_path, selected, p) {
                                    self.active_preview_file_idx = Some(*idx);
                                    self.preview_highlight_line = None;
                                    self.editing_preview_file = false;
                                    self.preview_renaming = false;
                                }
                            }
                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);
                        }

                        let q = self.file_filter_query.trim().to_lowercase();
                        if !q.is_empty() {
                            let mut shown = 0usize;
                            for (idx, f) in self.files.iter().enumerate() {
                                if !f.relative_path.to_lowercase().contains(&q) {
                                    continue;
                                }
                                shown += 1;
                                if shown > 80 {
                                    break;
                                }
                                let selected = self.active_preview_file_idx == Some(idx);
                                if render_tree_file_row(ui, idx, &f.relative_path, selected, p) {
                                    self.active_preview_file_idx = Some(idx);
                                    self.preview_highlight_line = None;
                                    self.editing_preview_file = false;
                                    self.preview_renaming = false;
                                }
                            }
                            if shown == 0 {
                                ui.label(
                                    egui::RichText::new("No matching files.")
                                        .small()
                                        .color(p.ink_muted),
                                );
                            }
                        } else {
                            let mut root_files: Vec<(usize, String)> = Vec::new();
                            let mut folders: std::collections::BTreeMap<
                                String,
                                Vec<(usize, String)>,
                            > = std::collections::BTreeMap::new();
                            for (idx, f) in self.files.iter().enumerate() {
                                if let Some((top, rest)) = f.relative_path.split_once('/') {
                                    folders
                                        .entry(top.to_string())
                                        .or_default()
                                        .push((idx, rest.to_string()));
                                } else {
                                    root_files.push((idx, f.relative_path.clone()));
                                }
                            }
                            for (idx, name) in root_files.iter().take(60) {
                                let selected = self.active_preview_file_idx == Some(*idx);
                                if render_tree_file_row(ui, *idx, name, selected, p) {
                                    self.active_preview_file_idx = Some(*idx);
                                    self.preview_highlight_line = None;
                                    self.editing_preview_file = false;
                                    self.preview_renaming = false;
                                }
                            }
                            for (folder_name, entries) in folders.iter().take(40) {
                                let header = format!("{}  ({})", folder_name, entries.len());
                                egui::CollapsingHeader::new(
                                    egui::RichText::new(header).small().color(p.ink),
                                )
                                .id_salt(format!("cf_tree_{}", folder_name))
                                .default_open(false)
                                .show(ui, |ui| {
                                    for (idx, rel_child) in entries.iter().take(60) {
                                        let selected = self.active_preview_file_idx == Some(*idx);
                                        if render_tree_file_row(ui, *idx, rel_child, selected, p) {
                                            self.active_preview_file_idx = Some(*idx);
                                            self.preview_highlight_line = None;
                                            self.editing_preview_file = false;
                                            self.preview_renaming = false;
                                        }
                                    }
                                });
                            }
                        }
                    });
            });

        // Lower Split Code Viewer Pane (exact web-preview parity inside rounded bordered card)
        let mut delete_file_idx: Option<usize> = None;
        let mut rename_file_action: Option<(usize, String)> = None;
        let mut ctrl_k_submit_prompt: Option<String> = None;

        if let Some(idx) = self.active_preview_file_idx {
            if idx < self.files.len() {
                let rel_path = self.files[idx].relative_path.clone();
                let lang = self.files[idx].language.clone();
                let is_mod = self.files[idx].is_modified();
                let is_html = rel_path.to_lowercase().ends_with(".html")
                    || rel_path.to_lowercase().ends_with(".htm");
                let total_lines = self.files[idx].content.lines().count().max(1);

                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(p.canvas)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // Header strip matching web-preview-linux.png (#F3F1EA / p.rail)
                        egui::Frame::new()
                            .fill(p.rail)
                            .corner_radius(egui::CornerRadius {
                                nw: 10,
                                ne: 10,
                                sw: 0,
                                se: 0,
                            })
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let (ic_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(13.0, 14.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        ic_rect.center(),
                                        12.0,
                                        StudioIcon::FileTeal,
                                        file_icon_color(&rel_path, p),
                                        p.is_dark,
                                    );
                                    ui.label(
                                        egui::RichText::new(&rel_path)
                                            .size(12.2)
                                            .strong()
                                            .color(p.ink),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!("({}L)", total_lines))
                                            .size(11.5)
                                            .color(p.ink_muted),
                                    );
                                });
                                ui.add_space(4.0);
                                ui.scope(|ui| {
                                    ui.visuals_mut().widgets.inactive.bg_fill =
                                        egui::Color32::TRANSPARENT;
                                    ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                        egui::Color32::TRANSPARENT;
                                    ui.visuals_mut().widgets.inactive.bg_stroke =
                                        egui::Stroke::NONE;
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        egui::Frame::new()
                                            .fill(p.canvas)
                                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                                            .corner_radius(egui::CornerRadius::same(6))
                                            .inner_margin(egui::Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                ui.add_sized(
                                                    egui::vec2(96.0, 18.0),
                                                    egui::TextEdit::singleline(
                                                        &mut self.preview_find_query,
                                                    )
                                                    .frame(false)
                                                    .hint_text("Find in file..."),
                                                );
                                            });
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Ctrl+K Edit")
                                                        .size(11.5)
                                                        .color(p.ink),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.preview_ctrl_k_open = !self.preview_ctrl_k_open;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(
                                                        if self.editing_preview_file {
                                                            "View"
                                                        } else {
                                                            "Edit"
                                                        },
                                                    )
                                                    .size(11.5)
                                                    .color(p.ink),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.editing_preview_file = !self.editing_preview_file;
                                        }
                                        if self.editing_preview_file {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Save")
                                                            .size(11.5)
                                                            .strong()
                                                            .color(p.accent),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                save_edited_path =
                                                    Some((idx, self.files[idx].content.clone()));
                                            }
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Rename")
                                                        .size(11.5)
                                                        .color(p.ink),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.preview_renaming = !self.preview_renaming;
                                            if self.preview_renaming {
                                                self.preview_rename_input = rel_path.clone();
                                            }
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Delete")
                                                        .size(11.5)
                                                        .color(p.ink),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            delete_file_idx = Some(idx);
                                        }
                                        if is_html
                                            && ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Preview")
                                                            .size(11.5)
                                                            .color(p.ink),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                        {
                                            preview_in_browser_path = Some(rel_path.clone());
                                        }
                                        if is_mod
                                            && ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Diff")
                                                            .size(11.5)
                                                            .color(p.ink),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                        {
                                            self.active_diff_file_idx = Some(idx);
                                            self.drawer_tab = DrawerTab::Diff;
                                        }
                                    });
                                });

                                if self.preview_ctrl_k_open {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Apply").clicked()
                                                    && !self.preview_ctrl_k_prompt.trim().is_empty()
                                                {
                                                    ctrl_k_submit_prompt = Some(format!(
                                                        "In @{}, {}",
                                                        rel_path,
                                                        self.preview_ctrl_k_prompt.trim()
                                                    ));
                                                }
                                                let w = (ui.available_width() - 4.0).max(80.0);
                                                ui.add_sized(
                                                    egui::vec2(w, 22.0),
                                                    egui::TextEdit::singleline(
                                                        &mut self.preview_ctrl_k_prompt,
                                                    )
                                                    .hint_text(
                                                        "Describe inline Ctrl+K edit for this file...",
                                                    ),
                                                );
                                            },
                                        );
                                    });
                                }

                                if self.preview_renaming {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Save Name").clicked() {
                                                    rename_file_action = Some((
                                                        idx,
                                                        self.preview_rename_input
                                                            .trim()
                                                            .to_string(),
                                                    ));
                                                }
                                                let w = (ui.available_width() - 4.0).max(80.0);
                                                ui.add_sized(
                                                    egui::vec2(w, 22.0),
                                                    egui::TextEdit::singleline(
                                                        &mut self.preview_rename_input,
                                                    )
                                                    .hint_text("New relative path..."),
                                                );
                                            },
                                        );
                                    });
                                }
                            });

                        ui.separator();

                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                egui::ScrollArea::both()
                                    .id_salt("cf_code_viewer_scroll")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                if self.editing_preview_file {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.files[idx].content)
                                            .code_editor()
                                            .desired_rows(22)
                                            .desired_width(f32::INFINITY),
                                    );
                                } else {
                                    let content_clone = self.files[idx].content.clone();
                                    let highlight_ln = self.preview_highlight_line;
                                    let find_q = self.preview_find_query.trim().to_lowercase();
                                    let mut rendered_count = 0usize;
                                    for (i, line) in content_clone.lines().take(2500).enumerate() {
                                        rendered_count = i + 1;
                                        let line_no = i + 1;
                                        let matches_find = !find_q.is_empty()
                                            && line.to_lowercase().contains(&find_q);
                                        let is_target =
                                            highlight_ln == Some(line_no) || matches_find;
                                        let row_resp = egui::Frame::new()
                                            .fill(if is_target {
                                                p.amber_bg
                                            } else {
                                                egui::Color32::TRANSPARENT
                                            })
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!("{:3}", line_no))
                                                            .small()
                                                            .monospace()
                                                            .color(if is_target {
                                                                p.amber_fg
                                                            } else {
                                                                p.ink_muted
                                                            }),
                                                    );
                                                    let job = build_highlighted_code_job(
                                                        &lang,
                                                        line,
                                                        p,
                                                        12.0,
                                                    );
                                                    ui.add(egui::Label::new(job).selectable(true));
                                                });
                                            })
                                            .response;
                                        if highlight_ln == Some(line_no)
                                            && self.scroll_preview_to_highlight
                                        {
                                            row_resp.scroll_to_me(Some(egui::Align::Center));
                                            self.scroll_preview_to_highlight = false;
                                        }
                                    }
                                    if total_lines > rendered_count {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "... ({} more lines omitted for display performance)",
                                                total_lines - rendered_count
                                            ))
                                            .small()
                                            .color(p.ink_muted),
                                        );
                                    }
                                }
                                    });
                            });
                    });
            }
        }

        if let Some(prompt) = ctrl_k_submit_prompt {
            self.preview_ctrl_k_open = false;
            self.preview_ctrl_k_prompt.clear();
            self.handle_composer_submit(Some(prompt));
        }

        if let Some((idx, new_rel)) = rename_file_action {
            let clean_new = new_rel.trim_start_matches('/').replace('\\', "/");
            if !clean_new.is_empty() && idx < self.files.len() {
                if let Some(root) = &self.workspace_root {
                    let old_rel = self.files[idx].relative_path.clone();
                    let body = self.files[idx].content.clone();
                    if write_confined_file(root, &clean_new, &body).is_ok() {
                        let _ = std::fs::remove_file(root.join(&old_rel));
                        self.preview_renaming = false;
                        if let Ok(reloaded) = load_workspace_from_disk(root) {
                            self.files = reloaded;
                        }
                        self.active_preview_file_idx =
                            self.files.iter().position(|f| f.relative_path == clean_new);
                        self.set_notice(format!("Renamed {} -> {}", old_rel, clean_new), false);
                    }
                }
            }
        }

        if let Some(idx) = delete_file_idx {
            if idx < self.files.len() {
                if let Some(root) = &self.workspace_root {
                    let old_rel = self.files[idx].relative_path.clone();
                    if std::fs::remove_file(root.join(&old_rel)).is_ok() {
                        self.files.remove(idx);
                        self.active_preview_file_idx = if self.files.is_empty() {
                            None
                        } else {
                            Some(0)
                        };
                        self.set_notice(format!("Deleted {}", old_rel), false);
                    }
                }
            }
        }

        if let Some((path, line)) = jump_file_line {
            let normalized = path.replace('\\', "/");
            let pos = if let Some(idx) = self
                .files
                .iter()
                .position(|f| f.relative_path == normalized || f.relative_path.ends_with(&normalized))
            {
                Some(idx)
            } else if let Some(root) = &self.workspace_root {
                let full = root.join(&normalized);
                if let Ok(text) = std::fs::read_to_string(&full) {
                    self.files.push(WorkspaceFile {
                        relative_path: normalized.clone(),
                        language: infer_language(&normalized),
                        content: text.clone(),
                        original_content: text,
                        owner_agent: None,
                        worktree_branch: None,
                    });
                    Some(self.files.len() - 1)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(idx) = pos {
                self.active_preview_file_idx = Some(idx);
                self.preview_highlight_line = Some(line);
                self.scroll_preview_to_highlight = true;
                self.editing_preview_file = false;
            }
        }

        if let Some((idx, updated_text)) = save_edited_path {
            if let Some(root) = &self.workspace_root {
                let rel_path = self.files[idx].relative_path.clone();
                match write_confined_file(root, &rel_path, &updated_text) {
                    Ok(_) => {
                        self.files[idx].original_content = updated_text;
                        self.set_notice(format!("Saved {}", rel_path), false);
                        self.trigger_repo_index();
                        self.trigger_diagnostics();
                    }
                    Err(e) => {
                        self.set_notice(format!("Save failed: {}", e), true);
                    }
                }
            }
        }
        if let Some(html_path) = preview_in_browser_path {
            self.open_file_in_os_browser(&html_path);
        }
    }

    fn render_drawer_artifacts(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut execute_plan: Option<String> = None;
        let mut open_diff_idx: Option<usize> = None;
        let mut open_code_idx: Option<usize> = None;

        egui::ScrollArea::vertical()
            .id_salt("cf_artifacts_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // 1. Engineering Plans produced in sessions
                ui.label(
                    egui::RichText::new("Generated Engineering Plans")
                        .strong()
                        .color(p.ink),
                );
                ui.add_space(4.0);
                let mut plan_count = 0usize;
                for sess in self.sessions.iter().take(6) {
                    for msg in sess.messages.iter().rev() {
                        if msg.is_plan {
                            plan_count += 1;
                            egui::Frame::new()
                                .fill(p.canvas)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(&sess.title)
                                                .small()
                                                .strong()
                                                .color(p.accent),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Copy MD").clicked() {
                                                    ui.ctx().copy_text(msg.content.clone());
                                                }
                                                if !self.is_running_mission
                                                    && ui.small_button("Execute ->").clicked()
                                                {
                                                    execute_plan = Some(format!(
                                                        "Execute this approved engineering plan step-by-step using surgical edits and verification:\n\n{}",
                                                        msg.content
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                    ui.separator();
                                    render_markdown_message(
                                        ui,
                                        &msg.content.chars().take(1200).collect::<String>(),
                                        p,
                                        &format!("art_plan_{}", msg.id),
                                    );
                                });
                            ui.add_space(6.0);
                        }
                    }
                }
                if plan_count == 0 {
                    ui.label(
                        egui::RichText::new("No plans generated yet. Use Plan mode or /plan <task> to capture structured architecture artifacts.")
                            .small()
                            .color(p.ink_muted),
                    );
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                // 2. Modified Workspace Files & Patch Summary
                ui.label(
                    egui::RichText::new("Modified Files & Patches")
                        .strong()
                        .color(p.ink),
                );
                ui.add_space(4.0);
                let modified: Vec<(usize, String)> = self
                    .files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.is_modified())
                    .map(|(i, f)| (i, f.relative_path.clone()))
                    .collect();
                if modified.is_empty() {
                    ui.label(
                        egui::RichText::new("No uncommitted agent/editor changes in workspace.")
                            .small()
                            .color(p.ink_muted),
                    );
                } else {
                    for (idx, rel_path) in modified {
                        let is_html = rel_path.to_lowercase().ends_with(".html")
                            || rel_path.to_lowercase().ends_with(".htm");
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(&rel_path)
                                    .small()
                                    .monospace()
                                    .color(p.ink),
                            );
                            if is_html && ui.small_button("Preview").clicked() {
                                self.open_file_in_os_browser(&rel_path);
                            }
                            if ui.small_button("Diff").clicked() {
                                open_diff_idx = Some(idx);
                            }
                            if ui.small_button("Code").clicked() {
                                open_code_idx = Some(idx);
                            }
                        });
                    }
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                // 3. Documentation & Web Artifacts
                ui.label(
                    egui::RichText::new("Web Pages, Docs & Config")
                        .strong()
                        .color(p.ink),
                );
                ui.add_space(4.0);
                let docs: Vec<(usize, String)> = self
                    .files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| {
                        let low = f.relative_path.to_lowercase();
                        low.ends_with(".html")
                            || low.ends_with(".htm")
                            || low.ends_with(".md")
                            || low.starts_with(".castforge/")
                            || low == "cargo.toml"
                            || low == "package.json"
                    })
                    .take(24)
                    .map(|(i, f)| (i, f.relative_path.clone()))
                    .collect();
                for (idx, path) in docs {
                    let is_html = path.to_lowercase().ends_with(".html")
                        || path.to_lowercase().ends_with(".htm");
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(false, egui::RichText::new(&path).small().monospace())
                            .clicked()
                        {
                            open_code_idx = Some(idx);
                        }
                        if is_html && ui.small_button("Preview").clicked() {
                            self.open_file_in_os_browser(&path);
                        }
                    });
                }
            });

        if let Some(idx) = open_diff_idx {
            self.active_diff_file_idx = Some(idx);
            self.drawer_tab = DrawerTab::Diff;
        }
        if let Some(idx) = open_code_idx {
            self.active_preview_file_idx = Some(idx);
            self.drawer_tab = DrawerTab::FilesChecks;
        }
        if let Some(plan_prompt) = execute_plan {
            self.permission_mode = crate::engine::sessions::PermissionMode::Ask;
            self.handle_composer_submit(Some(plan_prompt));
        }
    }

    fn render_drawer_checkpoints(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut restore_id: Option<String> = None;

        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 105.0).max(110.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.checkpoint_label_input)
                    .desired_width(input_w)
                    .hint_text("Snapshot label..."),
            );
            if ui
                .add_enabled(
                    self.workspace_root.is_some(),
                    egui::Button::new("+ Snapshot"),
                )
                .clicked()
            {
                if let Some(root) = &self.workspace_root {
                    match create_checkpoint(
                        root,
                        &self.checkpoint_label_input,
                        CheckpointTrigger::Manual,
                        &self.files,
                    ) {
                        Ok((_, timeline)) => {
                            self.checkpoints = timeline;
                            self.checkpoint_label_input.clear();
                            self.checkpoint_notice = Some("Captured workspace snapshot.".to_string());
                        }
                        Err(e) => {
                            self.checkpoint_notice = Some(format!("Snapshot failed: {}", e));
                        }
                    }
                }
            }
        });
        if let Some(n) = &self.checkpoint_notice {
            ui.label(egui::RichText::new(n).small().color(p.green_fg));
        }
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("cf_checkpoints_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.checkpoints.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "No checkpoints yet. Automatic snapshots are captured before every autonomous edit.",
                        )
                        .small()
                        .color(p.ink_muted),
                    );
                } else {
                    for cp in &self.checkpoints {
                        egui::Frame::new()
                            .fill(p.canvas)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new(&cp.label).strong().color(p.ink));
                                    if ui.small_button("Restore").clicked() {
                                        restore_id = Some(cp.id.clone());
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} · {} files · {}",
                                        cp.created_at,
                                        cp.file_count,
                                        cp.trigger.label()
                                    ))
                                    .small()
                                    .color(p.ink_muted),
                                );
                            });
                        ui.add_space(6.0);
                    }
                }
            });

        if let (Some(root), Some(id)) = (&self.workspace_root, restore_id) {
            if let Some(cp) = self.checkpoints.iter().find(|c| c.id == id).cloned() {
                match restore_checkpoint(root, &cp) {
                    Ok(files) => {
                        self.files = files;
                        self.checkpoint_notice = Some(format!("Restored '{}'.", cp.label));
                    }
                    Err(e) => self.checkpoint_notice = Some(e.to_string()),
                }
            }
        }
    }
}
