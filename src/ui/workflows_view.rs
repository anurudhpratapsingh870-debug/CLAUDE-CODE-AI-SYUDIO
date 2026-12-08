use super::icons::{paint_icon, StudioIcon};
use super::ide_app::{render_centered_column, CastforgeNativeApp};
use super::theme::ThemePalette;
use crate::engine::sessions::{PermissionMode, ReasoningEffort, ScheduledAutomation};
use crate::engine::workflows::{
    FilterOperator, WorkflowNode, WorkflowNodeKind, WorkflowPipeline, WorkflowTriggerKind,
};
use chrono::Utc;
use eframe::egui;

impl CastforgeNativeApp {
    pub(super) fn render_scheduled_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut run_now_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        let mut changed = false;
        let mut wf_changed = false;
        let mut launch_wf_idx: Option<usize> = None;
        let mut start_webhook = false;
        let mut add_node_kind: Option<WorkflowNodeKind> = None;
        let mut remove_node_idx: Option<usize> = None;
        let mut move_up_idx: Option<usize> = None;
        let mut move_down_idx: Option<usize> = None;
        let mut add_new_pipeline = false;
        let mut delete_pipeline = false;

        egui::ScrollArea::vertical()
            .id_salt("cf_scheduled_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(14.0);
                render_centered_column(ui, 920.0, |ui| {
                        // Image 3 Launch Bot & Human-in-the-Loop Approval Gate Card
                        egui::Frame::new()
                            .fill(p.rail)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(14))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                egui::Frame::new()
                                    .fill(p.surface)
                                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                                    .corner_radius(egui::CornerRadius::same(12))
                                    .inner_margin(egui::Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let (bot_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(32.0, 32.0),
                                                egui::Sense::hover(),
                                            );
                                            paint_icon(
                                                ui.painter(),
                                                bot_rect.center(),
                                                30.0,
                                                StudioIcon::BotMascot,
                                                p.teal_fg,
                                                p.is_dark,
                                            );
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    egui::RichText::new("Launch Bot · Autonomous Pipelines")
                                                        .small()
                                                        .color(p.ink_muted),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} DAG pipeline(s) configured · Tokio scheduler {}",
                                                        self.workflows.len(),
                                                        if self.live_daemon_enabled { "active" } else { "paused" }
                                                    ))
                                                    .size(13.5)
                                                    .color(p.ink),
                                                );
                                            });
                                        });
                                    });
                            });
                        ui.add_space(14.0);

                        // -------------------------------------------------------------
                        // Make/Integromat Visual Multi-Node DAG Pipeline Builder
                        // -------------------------------------------------------------
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new("Automations & DAG Pipelines")
                                    .size(20.0)
                                    .strong()
                                    .color(p.ink),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .button(if self.webhook_listener_started {
                                        "Webhook Active (127.0.0.1:7878)"
                                    } else {
                                        "Start Webhook Listener (127.0.0.1:7878)"
                                    })
                                    .clicked()
                                {
                                    start_webhook = true;
                                }
                                ui.checkbox(
                                    &mut self.live_daemon_enabled,
                                    "Live Tokio Scheduler + Merkle File-Watch",
                                );
                            });
                        });
                        ui.label(
                            egui::RichText::new(
                                "Chain Triggers -> Autonomous Agent Missions -> Filter/Router Gates -> Shell Checks -> MCP Tools -> HTTP Webhooks -> Git Branch Commits.",
                            )
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(10.0);

                        // Pipeline Selector Tabs
                        ui.horizontal_wrapped(|ui| {
                            for (i, wf) in self.workflows.iter().enumerate() {
                                let label = format!("{} ({})", wf.name, wf.trigger.label());
                                if ui
                                    .selectable_label(self.selected_workflow_idx == i, label)
                                    .clicked()
                                {
                                    self.selected_workflow_idx = i;
                                }
                            }
                            if ui.button("+ New DAG Pipeline").clicked() {
                                add_new_pipeline = true;
                            }
                        });
                        ui.add_space(8.0);

                        if self.selected_workflow_idx < self.workflows.len() {
                            let sel_idx = self.selected_workflow_idx;
                            let wf_len = self.workflows.len();

                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::same(14))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let wf = &mut self.workflows[sel_idx];

                                    ui.horizontal_wrapped(|ui| {
                                        if ui.checkbox(&mut wf.enabled, "Enabled").changed() {
                                            wf_changed = true;
                                        }
                                        let name_w = (ui.available_width() - 280.0).clamp(160.0, 280.0);
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut wf.name)
                                                    .desired_width(name_w),
                                            )
                                            .changed()
                                        {
                                            wf_changed = true;
                                        }
                                        ui.label(
                                            egui::RichText::new(format!("Status: {}", wf.last_status))
                                                .small()
                                                .strong()
                                                .color(p.accent),
                                        );
                                        if wf_len > 1 && ui.small_button("Delete Pipeline").clicked() {
                                            delete_pipeline = true;
                                        }
                                    });

                                    ui.add_space(8.0);

                                    // Interactive Trigger Configurator
                                    egui::Frame::new()
                                        .fill(p.surface_subtle)
                                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                                        .corner_radius(egui::CornerRadius::same(8))
                                        .inner_margin(egui::Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(
                                                    egui::RichText::new("TRIGGER:")
                                                        .small()
                                                        .strong()
                                                        .monospace()
                                                        .color(p.blue_fg),
                                                );

                                                let cur_trig_kind = match &wf.trigger {
                                                    WorkflowTriggerKind::ManualOnly => "Manual Only",
                                                    WorkflowTriggerKind::IntervalMinutes(_) => {
                                                        "Interval Cron (Minutes)"
                                                    }
                                                    WorkflowTriggerKind::OnFileChange { .. } => {
                                                        "File Watch (Merkle Hash)"
                                                    }
                                                    WorkflowTriggerKind::OnGitCommit => {
                                                        "On Git HEAD Commit"
                                                    }
                                                    WorkflowTriggerKind::LocalWebhook { .. } => {
                                                        "Localhost HTTP Webhook"
                                                    }
                                                };

                                                egui::ComboBox::from_id_salt("cf_wf_trigger_kind")
                                                    .width(190.0)
                                                    .selected_text(cur_trig_kind)
                                                    .show_ui(ui, |ui| {
                                                        if ui
                                                            .selectable_label(
                                                                matches!(
                                                                    wf.trigger,
                                                                    WorkflowTriggerKind::ManualOnly
                                                                ),
                                                                "Manual Only",
                                                            )
                                                            .clicked()
                                                        {
                                                            wf.trigger =
                                                                WorkflowTriggerKind::ManualOnly;
                                                            wf_changed = true;
                                                        }
                                                        if ui
                                                            .selectable_label(
                                                                matches!(
                                                                    wf.trigger,
                                                                    WorkflowTriggerKind::IntervalMinutes(_)
                                                                ),
                                                                "Interval Cron (Minutes)",
                                                            )
                                                            .clicked()
                                                        {
                                                            wf.trigger =
                                                                WorkflowTriggerKind::IntervalMinutes(
                                                                    15,
                                                                );
                                                            wf_changed = true;
                                                        }
                                                        if ui
                                                            .selectable_label(
                                                                matches!(
                                                                    wf.trigger,
                                                                    WorkflowTriggerKind::OnFileChange { .. }
                                                                ),
                                                                "File Watch (Merkle Hash)",
                                                            )
                                                            .clicked()
                                                        {
                                                            wf.trigger =
                                                                WorkflowTriggerKind::OnFileChange {
                                                                    glob_filter: "src/**/*"
                                                                        .to_string(),
                                                                };
                                                            wf_changed = true;
                                                        }
                                                        if ui
                                                            .selectable_label(
                                                                matches!(
                                                                    wf.trigger,
                                                                    WorkflowTriggerKind::OnGitCommit
                                                                ),
                                                                "On Git HEAD Commit",
                                                            )
                                                            .clicked()
                                                        {
                                                            wf.trigger =
                                                                WorkflowTriggerKind::OnGitCommit;
                                                            wf_changed = true;
                                                        }
                                                        if ui
                                                            .selectable_label(
                                                                matches!(
                                                                    wf.trigger,
                                                                    WorkflowTriggerKind::LocalWebhook { .. }
                                                                ),
                                                                "Localhost HTTP Webhook",
                                                            )
                                                            .clicked()
                                                        {
                                                            wf.trigger =
                                                                WorkflowTriggerKind::LocalWebhook {
                                                                    port: 7878,
                                                                    route_slug: "audit".to_string(),
                                                                };
                                                            wf_changed = true;
                                                        }
                                                    });

                                                match &mut wf.trigger {
                                                    WorkflowTriggerKind::IntervalMinutes(mins) => {
                                                        ui.label(
                                                            egui::RichText::new("Every (min):")
                                                                .small()
                                                                .color(p.ink_muted),
                                                        );
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(mins)
                                                                    .range(1..=1440),
                                                            )
                                                            .changed()
                                                        {
                                                            wf_changed = true;
                                                        }
                                                    }
                                                    WorkflowTriggerKind::OnFileChange {
                                                        glob_filter,
                                                    } => {
                                                        ui.label(
                                                            egui::RichText::new("Glob:")
                                                                .small()
                                                                .color(p.ink_muted),
                                                        );
                                                        if ui
                                                            .add(
                                                                egui::TextEdit::singleline(
                                                                    glob_filter,
                                                                )
                                                                .desired_width(180.0),
                                                            )
                                                            .changed()
                                                        {
                                                            wf_changed = true;
                                                        }
                                                    }
                                                    WorkflowTriggerKind::LocalWebhook {
                                                        port,
                                                        route_slug,
                                                    } => {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "POST http://127.0.0.1:{}/webhook/",
                                                                port
                                                            ))
                                                            .small()
                                                            .monospace()
                                                            .color(p.ink_muted),
                                                        );
                                                        if ui
                                                            .add(
                                                                egui::TextEdit::singleline(
                                                                    route_slug,
                                                                )
                                                                .desired_width(120.0),
                                                            )
                                                            .changed()
                                                        {
                                                            wf_changed = true;
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            });
                                        });

                                    ui.add_space(8.0);

                                    // Visual DAG Node Cards
                                    let nodes_len = wf.nodes.len();
                                    let node_targets: Vec<(String, String)> = wf
                                        .nodes
                                        .iter()
                                        .enumerate()
                                        .map(|(i, nd)| {
                                            (nd.id.clone(), format!("#{} {} ({})", i + 1, nd.title, nd.id))
                                        })
                                        .collect();
                                    for (n_idx, node) in wf.nodes.iter_mut().enumerate() {
                                        let next_pass_label = if n_idx + 1 < nodes_len {
                                            format!("PASS -> #{}", n_idx + 2)
                                        } else {
                                            "PASS -> END".to_string()
                                        };
                                        let fail_target_label = node
                                            .on_false_node_id
                                            .as_ref()
                                            .map(|id| format!("FAIL/FALSE -> {}", id))
                                            .unwrap_or_else(|| "FAIL/FALSE -> HALT".to_string());
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "      |   [{} | {}]",
                                                next_pass_label, fail_target_label
                                            ))
                                            .small()
                                            .monospace()
                                            .color(p.ink_muted),
                                        );

                                        let badge_color = match node.kind.badge() {
                                            "AGENT" => p.accent,
                                            "FILTER" => p.amber_fg,
                                            "SHELL" => p.green_fg,
                                            "MCP" | "HTTP" => p.blue_fg,
                                            _ => p.ink,
                                        };

                                        egui::Frame::new()
                                            .fill(p.surface_subtle)
                                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                                            .corner_radius(egui::CornerRadius::same(10))
                                            .inner_margin(egui::Margin::same(10))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "#{} [{}]",
                                                            n_idx + 1,
                                                            node.kind.badge()
                                                        ))
                                                        .small()
                                                        .strong()
                                                        .monospace()
                                                        .color(badge_color),
                                                    );
                                                    let title_w =
                                                        (ui.available_width() - 250.0).clamp(140.0, 240.0);
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(
                                                                &mut node.title,
                                                            )
                                                            .desired_width(title_w),
                                                        )
                                                        .changed()
                                                    {
                                                        wf_changed = true;
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "id:{}",
                                                            node.id
                                                        ))
                                                        .small()
                                                        .monospace()
                                                        .color(p.ink_muted),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui.small_button("Remove").clicked() {
                                                                remove_node_idx = Some(n_idx);
                                                            }
                                                            if n_idx + 1 < nodes_len
                                                                && ui.small_button("Down").clicked()
                                                            {
                                                                move_down_idx = Some(n_idx);
                                                            }
                                                            if n_idx > 0
                                                                && ui.small_button("Up").clicked()
                                                            {
                                                                move_up_idx = Some(n_idx);
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(4.0);
                                                match &mut node.kind {
                                                    WorkflowNodeKind::AgentMission {
                                                        prompt_template,
                                                        effort,
                                                        ..
                                                    } => {
                                                        ui.horizontal_wrapped(|ui| {
                                                            ui.label(
                                                                egui::RichText::new("Effort:")
                                                                    .small()
                                                                    .color(p.ink_muted),
                                                            );
                                                            egui::ComboBox::from_id_salt(format!(
                                                                "cf_wf_effort_{}",
                                                                n_idx
                                                            ))
                                                            .width(105.0)
                                                            .selected_text(effort.label())
                                                            .show_ui(ui, |ui| {
                                                                for opt in [
                                                                    ReasoningEffort::Low,
                                                                    ReasoningEffort::Medium,
                                                                    ReasoningEffort::High,
                                                                    ReasoningEffort::ExtraHigh,
                                                                ] {
                                                                    if ui
                                                                        .selectable_value(
                                                                            effort,
                                                                            opt,
                                                                            opt.label(),
                                                                        )
                                                                        .changed()
                                                                    {
                                                                        wf_changed = true;
                                                                    }
                                                                }
                                                            });
                                                        });
                                                        if ui
                                                            .add(
                                                                egui::TextEdit::multiline(
                                                                    prompt_template,
                                                                )
                                                                .desired_rows(2)
                                                                .desired_width(f32::INFINITY),
                                                            )
                                                            .changed()
                                                        {
                                                            wf_changed = true;
                                                        }
                                                    }
                                                    WorkflowNodeKind::FilterCondition {
                                                        operator,
                                                        target_value,
                                                    } => {
                                                        ui.horizontal_wrapped(|ui| {
                                                            egui::ComboBox::from_id_salt(format!(
                                                                "cf_filter_op_{}",
                                                                n_idx
                                                            ))
                                                            .width(175.0)
                                                            .selected_text(operator.label())
                                                            .show_ui(ui, |ui| {
                                                                for op in [
                                                                    FilterOperator::ExitCodeZero,
                                                                    FilterOperator::DiagnosticsZeroErrors,
                                                                    FilterOperator::Contains,
                                                                    FilterOperator::NotContains,
                                                                    FilterOperator::Equals,
                                                                ] {
                                                                    if ui
                                                                        .selectable_value(
                                                                            operator,
                                                                            op.clone(),
                                                                            op.label(),
                                                                        )
                                                                        .changed()
                                                                    {
                                                                        wf_changed = true;
                                                                    }
                                                                }
                                                            });
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        target_value,
                                                                    )
                                                                    .desired_width(200.0)
                                                                    .hint_text("Match value"),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                        });
                                                    }
                                                    WorkflowNodeKind::ShellVerification {
                                                        command_template,
                                                    } => {
                                                        if ui
                                                            .add(
                                                                egui::TextEdit::singleline(
                                                                    command_template,
                                                                )
                                                                .desired_width(f32::INFINITY),
                                                            )
                                                            .changed()
                                                        {
                                                            wf_changed = true;
                                                        }
                                                    }
                                                    WorkflowNodeKind::McpToolAction {
                                                        server_name,
                                                        tool_name,
                                                        arguments_json_template,
                                                    } => {
                                                        ui.horizontal_wrapped(|ui| {
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        server_name,
                                                                    )
                                                                    .desired_width(110.0)
                                                                    .hint_text("server"),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        tool_name,
                                                                    )
                                                                    .desired_width(130.0)
                                                                    .hint_text("tool"),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        arguments_json_template,
                                                                    )
                                                                    .desired_width(220.0)
                                                                    .hint_text("JSON args"),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                        });
                                                    }
                                                    WorkflowNodeKind::HttpWebhookAction {
                                                        method,
                                                        url,
                                                        body_template,
                                                    } => {
                                                        ui.horizontal_wrapped(|ui| {
                                                            egui::ComboBox::from_id_salt(format!(
                                                                "cf_http_method_{}",
                                                                n_idx
                                                            ))
                                                            .width(76.0)
                                                            .selected_text(method.as_str())
                                                            .show_ui(ui, |ui| {
                                                                for m in ["POST", "GET", "PUT"] {
                                                                    if ui
                                                                        .selectable_label(
                                                                            method == m,
                                                                            m,
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        *method = m.to_string();
                                                                        wf_changed = true;
                                                                    }
                                                                }
                                                            });
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(url)
                                                                        .desired_width(210.0)
                                                                        .hint_text("https://..."),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        body_template,
                                                                    )
                                                                    .desired_width(210.0)
                                                                    .hint_text("JSON body"),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                        });
                                                    }
                                                    WorkflowNodeKind::GitCommitBranch {
                                                        branch_name,
                                                        commit_message_template,
                                                    } => {
                                                        ui.horizontal_wrapped(|ui| {
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        branch_name,
                                                                    )
                                                                    .desired_width(150.0)
                                                                    .hint_text("branch"),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        commit_message_template,
                                                                    )
                                                                    .desired_width(240.0)
                                                                    .hint_text("commit message"),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                        });
                                                    }
                                                }
                                                ui.add_space(6.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        egui::RichText::new("Retries (0-3):")
                                                            .small()
                                                            .color(p.ink_muted),
                                                    );
                                                    let mut retries_i = node.retry_count as u8;
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut retries_i)
                                                                .range(0..=3),
                                                        )
                                                        .changed()
                                                    {
                                                        node.retry_count = retries_i;
                                                        wf_changed = true;
                                                    }
                                                    ui.label(
                                                        egui::RichText::new("On Fail / False ->")
                                                            .small()
                                                            .color(p.ink_muted),
                                                    );
                                                    let cur_branch = node
                                                        .on_false_node_id
                                                        .as_deref()
                                                        .unwrap_or("Halt pipeline");
                                                    egui::ComboBox::from_id_salt(format!(
                                                        "cf_wf_onfalse_{}_{}",
                                                        sel_idx, n_idx
                                                    ))
                                                    .width(190.0)
                                                    .selected_text(cur_branch)
                                                    .show_ui(ui, |ui| {
                                                        if ui
                                                            .selectable_label(
                                                                node.on_false_node_id.is_none(),
                                                                "Halt pipeline (default)",
                                                            )
                                                            .clicked()
                                                        {
                                                            node.on_false_node_id = None;
                                                            wf_changed = true;
                                                        }
                                                        for (cand_id, cand_label) in &node_targets {
                                                            if cand_id == &node.id {
                                                                continue;
                                                            }
                                                            let active = node
                                                                .on_false_node_id
                                                                .as_deref()
                                                                == Some(cand_id.as_str());
                                                            if ui
                                                                .selectable_label(active, cand_label)
                                                                .clicked()
                                                            {
                                                                node.on_false_node_id =
                                                                    Some(cand_id.clone());
                                                                wf_changed = true;
                                                            }
                                                        }
                                                    });
                                                });
                                            });
                                    }

                                    ui.add_space(10.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new("Append Node:")
                                                .small()
                                                .color(p.ink_muted),
                                        );
                                        if ui.button("+ Agent").clicked() {
                                            add_node_kind = Some(WorkflowNodeKind::AgentMission {
                                                prompt_template: "Inspect {{prev.output}} and apply surgical fixes.".to_string(),
                                                permission_mode: PermissionMode::Ask,
                                                effort: ReasoningEffort::Medium,
                                            });
                                        }
                                        if ui.button("+ Filter/Router").clicked() {
                                            add_node_kind =
                                                Some(WorkflowNodeKind::FilterCondition {
                                                    operator: FilterOperator::ExitCodeZero,
                                                    target_value: String::new(),
                                                });
                                        }
                                        if ui.button("+ Shell Gate").clicked() {
                                            add_node_kind =
                                                Some(WorkflowNodeKind::ShellVerification {
                                                    command_template: "cargo check".to_string(),
                                                });
                                        }
                                        if ui.button("+ MCP Action").clicked() {
                                            add_node_kind = Some(WorkflowNodeKind::McpToolAction {
                                                server_name: "github".to_string(),
                                                tool_name: "create_issue".to_string(),
                                                arguments_json_template:
                                                    "{\"title\":\"Automated finding\",\"body\":\"{{prev.output}}\"}"
                                                        .to_string(),
                                            });
                                        }
                                        if ui.button("+ HTTP Webhook").clicked() {
                                            add_node_kind =
                                                Some(WorkflowNodeKind::HttpWebhookAction {
                                                    method: "POST".to_string(),
                                                    url: "https://httpbin.org/post".to_string(),
                                                    body_template:
                                                        "{\"output\":\"{{prev.output}}\"}"
                                                            .to_string(),
                                                });
                                        }
                                        if ui.button("+ Git Commit").clicked() {
                                            add_node_kind =
                                                Some(WorkflowNodeKind::GitCommitBranch {
                                                    branch_name: "wt/auto-dag".to_string(),
                                                    commit_message_template:
                                                        "chore: automated DAG pipeline update"
                                                            .to_string(),
                                                });
                                        }
                                    });

                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new("Trigger Payload:")
                                                .small()
                                                .color(p.ink_muted),
                                        );
                                        let payload_w =
                                            (ui.available_width() - 290.0).clamp(160.0, 360.0);
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.workflow_test_payload,
                                            )
                                            .desired_width(payload_w),
                                        );
                                        let run_btn = egui::Button::new(
                                            egui::RichText::new(if self.is_running_workflow {
                                                "Running DAG..."
                                            } else {
                                                "Run DAG Pipeline ->"
                                            })
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                        )
                                        .fill(p.accent);
                                        if ui
                                            .add_enabled(
                                                !self.is_running_workflow
                                                    && self.workspace_root.is_some(),
                                                run_btn,
                                            )
                                            .clicked()
                                        {
                                            launch_wf_idx = Some(sel_idx);
                                        }
                                    });

                                    if !wf.last_run_trace.is_empty() {
                                        ui.add_space(8.0);
                                        ui.label(
                                            egui::RichText::new("Last DAG Execution Trace:")
                                                .small()
                                                .strong()
                                                .color(p.ink),
                                        );
                                        for (t_idx, nt) in wf.last_run_trace.iter().enumerate() {
                                            let badge_color = match nt.status.as_str() {
                                                "passed" => p.green_fg,
                                                "filtered_out" => p.amber_fg,
                                                _ => p.red_fg,
                                            };
                                            egui::CollapsingHeader::new(
                                                egui::RichText::new(format!(
                                                    "[{} | {} ms | exit {}] {} ({})",
                                                    nt.status.to_uppercase(),
                                                    nt.duration_ms,
                                                    nt.exit_code,
                                                    nt.node_title,
                                                    nt.kind_badge
                                                ))
                                                .small()
                                                .monospace()
                                                .color(badge_color),
                                            )
                                            .id_salt(format!("dag_trace_{}_{}", sel_idx, t_idx))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(&nt.output)
                                                        .small()
                                                        .monospace()
                                                        .color(p.ink),
                                                );
                                            });
                                        }
                                    }
                                });
                        }

                        ui.add_space(22.0);
                        ui.label(
                            egui::RichText::new("Single-Prompt Scheduled Automations")
                                .size(18.0)
                                .strong()
                                .color(p.ink),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Persisted in .castforge/automations.json — run recurring checks or trigger immediately.",
                            )
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(10.0);

                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(egui::RichText::new("New Automation").strong().color(p.ink));
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.new_auto_name)
                                            .desired_width(210.0)
                                            .hint_text("Name (e.g., Nightly Clippy Audit)"),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.new_auto_schedule)
                                            .desired_width(180.0)
                                            .hint_text("Schedule cadence"),
                                    );
                                });
                                ui.add_space(6.0);
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.new_auto_prompt)
                                        .desired_rows(2)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Engineering prompt to execute in this repository..."),
                                );
                                ui.add_space(6.0);
                                if ui.button("+ Save Automation").clicked()
                                    && !self.new_auto_name.trim().is_empty()
                                    && !self.new_auto_prompt.trim().is_empty()
                                {
                                    self.automations.insert(
                                        0,
                                        ScheduledAutomation {
                                            id: format!(
                                                "auto-{}",
                                                &uuid::Uuid::new_v4().simple().to_string()[..8]
                                            ),
                                            name: self.new_auto_name.trim().to_string(),
                                            schedule: self.new_auto_schedule.trim().to_string(),
                                            prompt: self.new_auto_prompt.trim().to_string(),
                                            permission_mode: self.permission_mode,
                                            enabled: true,
                                            last_run_at: None,
                                            last_status: "ready".to_string(),
                                            last_run_epoch_secs: Some(Utc::now().timestamp()),
                                        },
                                    );
                                    self.new_auto_name.clear();
                                    self.new_auto_prompt.clear();
                                    changed = true;
                                }
                            });

                        ui.add_space(12.0);
                        if self.automations.is_empty() {
                            ui.label(
                                egui::RichText::new(
                                    "No automations configured yet.",
                                )
                                .small()
                                .color(p.ink_muted),
                            );
                        } else {
                            for (idx, item) in self.automations.iter_mut().enumerate() {
                                egui::Frame::new()
                                    .fill(p.surface)
                                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                                    .corner_radius(egui::CornerRadius::same(10))
                                    .inner_margin(egui::Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.checkbox(&mut item.enabled, "").changed() {
                                                changed = true;
                                            }
                                            ui.label(
                                                egui::RichText::new(&item.name)
                                                    .strong()
                                                    .color(p.ink),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("· {}", item.schedule))
                                                    .small()
                                                    .color(p.ink_muted),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.button("Delete").clicked() {
                                                        delete_idx = Some(idx);
                                                    }
                                                    if ui.button("Run Now").clicked() {
                                                        run_now_idx = Some(idx);
                                                    }
                                                },
                                            );
                                        });
                                        ui.label(
                                            egui::RichText::new(&item.prompt)
                                                .small()
                                                .color(p.ink_muted),
                                        );
                                    });
                                ui.add_space(8.0);
                            }
                        }
                });
            });

        if start_webhook {
            self.ensure_webhook_listener();
        }
        if add_new_pipeline {
            self.workflows.push(WorkflowPipeline {
                id: format!("wf-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                name: format!("Custom Pipeline {}", self.workflows.len() + 1),
                description: "Custom Make/Integromat multi-node DAG".to_string(),
                enabled: true,
                trigger: WorkflowTriggerKind::IntervalMinutes(15),
                nodes: vec![WorkflowNode {
                    id: "step_1".to_string(),
                    title: "Run Compiler Check".to_string(),
                    kind: WorkflowNodeKind::ShellVerification {
                        command_template: "cargo check".to_string(),
                    },
                    on_false_node_id: None,
                    retry_count: 0,
                }],
                last_run_at: None,
                last_status: "ready".to_string(),
                last_run_trace: Vec::new(),
                interval_elapsed_secs: 0,
                last_observed_merkle: 0,
                last_observed_commit: String::new(),
            });
            self.selected_workflow_idx = self.workflows.len() - 1;
            wf_changed = true;
        }
        if delete_pipeline && self.workflows.len() > 1 && self.selected_workflow_idx < self.workflows.len() {
            self.workflows.remove(self.selected_workflow_idx);
            self.selected_workflow_idx = self.selected_workflow_idx.min(self.workflows.len() - 1);
            wf_changed = true;
        }
        if let Some(kind) = add_node_kind {
            if self.selected_workflow_idx < self.workflows.len() {
                let wf = &mut self.workflows[self.selected_workflow_idx];
                let next_num = wf.nodes.len() + 1;
                wf.nodes.push(WorkflowNode {
                    id: format!("step_{}", next_num),
                    title: format!("Step {} ({})", next_num, kind.badge()),
                    kind,
                    on_false_node_id: None,
                    retry_count: 0,
                });
                wf_changed = true;
            }
        }
        if let Some(up_idx) = move_up_idx {
            if self.selected_workflow_idx < self.workflows.len() {
                let wf = &mut self.workflows[self.selected_workflow_idx];
                if up_idx > 0 && up_idx < wf.nodes.len() {
                    wf.nodes.swap(up_idx, up_idx - 1);
                    wf_changed = true;
                }
            }
        }
        if let Some(dn_idx) = move_down_idx {
            if self.selected_workflow_idx < self.workflows.len() {
                let wf = &mut self.workflows[self.selected_workflow_idx];
                if dn_idx + 1 < wf.nodes.len() {
                    wf.nodes.swap(dn_idx, dn_idx + 1);
                    wf_changed = true;
                }
            }
        }
        if let Some(rm_idx) = remove_node_idx {
            if self.selected_workflow_idx < self.workflows.len() {
                let wf = &mut self.workflows[self.selected_workflow_idx];
                if rm_idx < wf.nodes.len() {
                    wf.nodes.remove(rm_idx);
                    wf_changed = true;
                }
            }
        }
        if let Some(wf_idx) = launch_wf_idx {
            let payload = self.workflow_test_payload.clone();
            self.launch_workflow_pipeline(wf_idx, payload);
        }
        if wf_changed {
            self.persist_workflows();
        }
        if let Some(i) = delete_idx {
            self.automations.remove(i);
            changed = true;
        }
        if let Some(i) = run_now_idx {
            let prompt = self.automations[i].prompt.clone();
            let mode = self.automations[i].permission_mode;
            self.automations[i].last_run_at = Some(Utc::now().format("%H:%M UTC").to_string());
            self.automations[i].last_status = "running".to_string();
            changed = true;
            self.permission_mode = mode;
            self.primary_view = super::ide_app::PrimaryView::Home;
            self.handle_composer_submit(Some(prompt));
        }
        if changed {
            self.persist_automations();
        }
    }
}
