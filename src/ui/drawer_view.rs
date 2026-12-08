use super::ide_app::{CastforgeNativeApp, DrawerTab};
use super::theme::ThemePalette;
use crate::engine::checkpoints::{create_checkpoint, restore_checkpoint, CheckpointTrigger};
use crate::engine::diff_hunks::{
    accept_diff_hunk, compute_diff_hunks, reject_diff_hunk, HunkLineKind,
};
use crate::engine::sessions::{compile_inline_comments_prompt, InlineDiffComment};
use crate::engine::workspace::write_confined_file;
use chrono::Utc;
use eframe::egui;

impl CastforgeNativeApp {
    pub(super) fn render_right_workbench_drawer(&mut self, ctx: &egui::Context, p: ThemePalette) {
        if !self.drawer_open {
            return;
        }

        let max_drawer = (ctx.screen_rect().width() * 0.55).max(340.0);
        egui::SidePanel::right("cf_split_workbench_drawer")
            .default_width(480.0_f32.min(max_drawer))
            .min_width(300.0)
            .max_width(max_drawer)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.drawer_tab, DrawerTab::Diff, "Diff Review");
                    ui.selectable_value(&mut self.drawer_tab, DrawerTab::Terminal, "Shell (ConPTY)");
                    ui.selectable_value(
                        &mut self.drawer_tab,
                        DrawerTab::FilesChecks,
                        "Checks & Files",
                    );
                    ui.selectable_value(
                        &mut self.drawer_tab,
                        DrawerTab::Checkpoints,
                        "Checkpoints",
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            self.drawer_open = false;
                        }
                    });
                });
                ui.separator();
                ui.add_space(6.0);

                match self.drawer_tab {
                    DrawerTab::Diff => self.render_drawer_diff(ui, p),
                    DrawerTab::Terminal => self.render_drawer_terminal(ui, p),
                    DrawerTab::FilesChecks => self.render_drawer_checks(ui, p),
                    DrawerTab::Checkpoints => self.render_drawer_checkpoints(ui, p),
                }
            });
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
                                ui.label(
                                    egui::RichText::new(&hunk.header)
                                        .small()
                                        .monospace()
                                        .color(p.ink_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Reject").clicked() {
                                            reject_hunk_id = Some(hunk.id.clone());
                                        }
                                        if ui.small_button("Accept").clicked() {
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
            let shell_label = self
                .pty_session
                .as_ref()
                .map(|s| s.shell_label().to_string())
                .unwrap_or_else(|| "Shell offline".to_string());
            ui.label(egui::RichText::new(shell_label).small().strong().color(p.ink));

            if ui.checkbox(&mut self.pty_use_wsl, "WSL").changed() {
                self.restart_pty();
            }
            if ui.small_button("git status").clicked() {
                self.send_pty_command("git status".to_string(), false);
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
                    self.pty_status_notice = Some("Copied terminal buffer to clipboard.".to_string());
                }
            }
            if ui.small_button("Restart").clicked() {
                self.restart_pty();
            }
        });
        if let Some(notice) = &self.pty_status_notice {
            ui.label(egui::RichText::new(notice).small().color(p.amber_fg));
        }
        ui.add_space(6.0);

        // Dock terminal input at bottom of drawer FIRST so terminal box never overflows!
        egui::TopBottomPanel::bottom("cf_pty_input_dock")
            .frame(egui::Frame::new().fill(p.surface))
            .show_inside(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 60.0).max(120.0);
                    let input_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.pty_command_input)
                            .desired_width(input_w)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("Type shell command (e.g., cargo test, git status)..."),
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
                    if enter || ui.button("Run").clicked() {
                        let cmd = std::mem::take(&mut self.pty_command_input);
                        self.send_pty_command(cmd, false);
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

        egui::Frame::new()
            .fill(egui::Color32::from_rgb(16, 17, 20))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_height(ui.available_height());
                egui::ScrollArea::both()
                    .id_salt("cf_pty_rows")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if let Some(pty) = &self.pty_session {
                            for row in pty.snapshot_rows() {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    for span in row.spans {
                                        let (r, g, b) = span.fg_rgb;
                                        ui.label(
                                            egui::RichText::new(span.text)
                                                .small()
                                                .monospace()
                                                .color(egui::Color32::from_rgb(r, g, b)),
                                        );
                                    }
                                });
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "ConPTY session offline. Open a project folder or click Restart.",
                                )
                                .small()
                                .monospace()
                                .color(egui::Color32::from_rgb(180, 180, 170)),
                            );
                        }
                    });
            });
    }

    fn render_drawer_checks(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(format!(
                    "Compiler [{}]: {}",
                    self.diagnostics_report.tool_used, self.diagnostics_report.raw_summary
                ))
                .small()
                .strong()
                .color(if self.diagnostics_report.error_count == 0 {
                    p.green_fg
                } else {
                    p.red_fg
                }),
            );
            if ui
                .add_enabled(
                    self.workspace_root.is_some() && !self.is_running_diagnostics,
                    egui::Button::new("Re-Check"),
                )
                .clicked()
            {
                self.trigger_diagnostics();
            }
        });
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.file_filter_query)
                .desired_width(f32::INFINITY)
                .hint_text("Filter workspace files..."),
        );
        ui.add_space(6.0);

        egui::ScrollArea::both()
            .id_salt("cf_checks_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !self.diagnostics_report.diagnostics.is_empty() {
                    for d in &self.diagnostics_report.diagnostics {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}:{}:{} [{}] {}",
                                d.file, d.line, d.column, d.code, d.message
                            ))
                            .small()
                            .monospace()
                            .color(p.red_fg),
                        );
                    }
                    ui.add_space(10.0);
                    ui.separator();
                }

                ui.label(
                    egui::RichText::new(format!(
                        "Workspace Files ({} loaded)",
                        self.files.len()
                    ))
                    .small()
                    .strong()
                    .color(p.ink_muted),
                );
                ui.add_space(4.0);
                let q = self.file_filter_query.trim().to_lowercase();
                for (idx, f) in self.files.iter().enumerate() {
                    if !q.is_empty() && !f.relative_path.to_lowercase().contains(&q) {
                        continue;
                    }
                    let selected = self.active_preview_file_idx == Some(idx);
                    if ui
                        .selectable_label(selected, egui::RichText::new(&f.relative_path).small())
                        .clicked()
                    {
                        self.active_preview_file_idx = Some(idx);
                    }
                }
                if let Some(idx) = self.active_preview_file_idx {
                    if let Some(file) = self.files.get(idx).cloned() {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(&file.relative_path)
                                    .small()
                                    .strong()
                                    .color(p.ink),
                            );
                            if ui.small_button("@ Attach to Prompt").clicked() {
                                if !self.composer_input.is_empty()
                                    && !self.composer_input.ends_with(' ')
                                {
                                    self.composer_input.push(' ');
                                }
                                self.composer_input
                                    .push_str(&format!("@{} ", file.relative_path));
                            }
                            if file.is_modified() && ui.small_button("Open Diff").clicked() {
                                self.active_diff_file_idx = Some(idx);
                                self.drawer_tab = DrawerTab::Diff;
                            }
                        });
                        for (i, line) in file.content.lines().take(160).enumerate() {
                            let trimmed = line.trim_start();
                            let color = if trimmed.starts_with("//")
                                || trimmed.starts_with('#')
                                || trimmed.starts_with("--")
                            {
                                p.ink_muted
                            } else if trimmed.starts_with("fn ")
                                || trimmed.starts_with("pub fn ")
                                || trimmed.starts_with("pub struct ")
                                || trimmed.starts_with("struct ")
                                || trimmed.starts_with("impl ")
                                || trimmed.starts_with("def ")
                                || trimmed.starts_with("class ")
                                || trimmed.starts_with("export ")
                                || trimmed.starts_with("function ")
                            {
                                p.blue_fg
                            } else if trimmed.starts_with("use ")
                                || trimmed.starts_with("import ")
                                || trimmed.starts_with("mod ")
                            {
                                p.accent
                            } else {
                                p.ink
                            };
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("{:4}", i + 1))
                                        .small()
                                        .monospace()
                                        .color(p.ink_muted),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(line).small().monospace().color(color),
                                    )
                                    .selectable(true),
                                );
                            });
                        }
                    }
                }
            });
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
