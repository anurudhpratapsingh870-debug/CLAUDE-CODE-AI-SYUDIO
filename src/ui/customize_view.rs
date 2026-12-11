use super::icons::{paint_icon, StudioIcon};
use super::ide_app::{render_centered_column, CastforgeNativeApp, CustomizeTab};
use super::theme::{apply_workbench_theme, ThemePalette};
use crate::engine::audit::{audit_log_path, load_recent_audit_events, RiskTier};
use crate::engine::credentials::{
    clear_secret, inspect_encrypted_vault_summary, inspect_vault_status,
    lock_session_memory_secrets, save_secrets_to_encrypted_git_vault, store_secret,
    workspace_needs_pin_unlock, ProviderId,
};
use crate::engine::hooks_memory::{
    load_agents_md, save_agents_md, save_hooks_config, HookAction, HookEvent, LifecycleHookRule,
};
use crate::engine::mcp_client::{load_mcp_config, save_mcp_config, McpServerConfig};
use crate::engine::reliability_guard::{
    catalog_domains, compute_cache_hit_rate_pct, export_redacted_diagnostic_bundle,
    inspect_workspace_trust_risks, run_prelaunch_reliability_suite, AGENT_SAFETY_CATALOG,
};
use crate::engine::sessions::ThemeMode;
use eframe::egui;
use std::collections::HashMap;

impl CastforgeNativeApp {
    pub(super) fn render_customize_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        egui::ScrollArea::vertical()
            .id_salt("cf_customize_outer_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(14.0);
                render_centered_column(ui, 920.0, |ui| {

                        ui.label(
                            egui::RichText::new("Settings, Keys & Platform Controls")
                                .size(22.0)
                                .strong()
                                .color(p.ink),
                        );
                        ui.add_space(8.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(
                                &mut self.customize_tab,
                                CustomizeTab::Appearance,
                                "Appearance & Layout",
                            );
                            ui.selectable_value(
                                &mut self.customize_tab,
                                CustomizeTab::ModelsVault,
                                "Models, NVIDIA NIM & 4-Digit PIN Vault",
                            );
                            ui.selectable_value(
                                &mut self.customize_tab,
                                CustomizeTab::Mcp,
                                "MCP Connectors",
                            );
                            ui.selectable_value(
                                &mut self.customize_tab,
                                CustomizeTab::Hooks,
                                "Lifecycle Hooks",
                            );
                            ui.selectable_value(
                                &mut self.customize_tab,
                                CustomizeTab::AgentsMd,
                                "AGENTS.md",
                            );
                            ui.selectable_value(
                                &mut self.customize_tab,
                                CustomizeTab::SafetyGuard,
                                "Safety & Reliability (100)",
                            );
                            ui.selectable_value(
                                &mut self.customize_tab,
                                CustomizeTab::AuditLog,
                                "Security Audit",
                            );
                        });
                        ui.separator();
                        ui.add_space(10.0);

                        match self.customize_tab {
                            CustomizeTab::Appearance => self.render_customize_appearance(ui, p),
                            CustomizeTab::AgentsMd => self.render_customize_agents_md(ui, p),
                            CustomizeTab::Hooks => self.render_customize_hooks(ui, p),
                            CustomizeTab::Mcp => self.render_customize_mcp(ui, p),
                            CustomizeTab::ModelsVault => self.render_customize_vault(ui, p),
                            CustomizeTab::SafetyGuard => self.render_customize_safety_guard(ui, p),
                            CustomizeTab::AuditLog => self.render_customize_audit(ui, p),
                        }
                });
            });
    }

    fn render_customize_appearance(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        // 1. Surface Theme Presets (Swiss Light vs Obsidian Dark)
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Surface Theme & Color Tokens")
                        .strong()
                        .size(15.0)
                        .color(p.ink),
                );
                ui.label(
                    egui::RichText::new(
                        "Shared studio palettes synchronized between Web/Tauri and the Pure-Rust native GPU workbench.",
                    )
                    .small()
                    .color(p.ink_muted),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(
                            self.theme_mode == ThemeMode::Light,
                            "● Swiss Light (#FFFFFF / #F7F7F5)",
                        )
                        .clicked()
                    {
                        self.theme_mode = ThemeMode::Light;
                        self.prefs.theme_mode = Some("light".to_string());
                        self.save_prefs();
                        apply_workbench_theme(ui.ctx(), self.theme_mode);
                    }
                    if ui
                        .selectable_label(
                            self.theme_mode == ThemeMode::Dark,
                            "● Obsidian Dark (#1A1A1D / #141416)",
                        )
                        .clicked()
                    {
                        self.theme_mode = ThemeMode::Dark;
                        self.prefs.theme_mode = Some("dark".to_string());
                        self.save_prefs();
                        apply_workbench_theme(ui.ctx(), self.theme_mode);
                    }
                });
            });

        ui.add_space(10.0);

        // 2. Flex Layout & Workbench Panel Controls
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Responsive Flex Layout & Panels")
                        .strong()
                        .size(15.0)
                        .color(p.ink),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.rail_open, "Show Left Navigation Sidebar");
                    ui.checkbox(&mut self.drawer_open, "Show Right Code & Diff Workbench Drawer");
                });
            });

        ui.add_space(10.0);

        // 3. Live GPU Vector Icon & Typography Specimen
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new("Live GPU Vector Icon & Typography Specimen")
                        .strong()
                        .size(15.0)
                        .color(p.ink),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for (icon, label) in [
                        (StudioIcon::NewChat, "New Chat"),
                        (StudioIcon::Automations, "Automations"),
                        (StudioIcon::Customize, "Customize"),
                        (StudioIcon::CubePurple, "Workspace"),
                        (StudioIcon::CubeEmerald, "Worktrees"),
                        (StudioIcon::FileTeal, "main.rs"),
                        (StudioIcon::Branch, "main"),
                        (StudioIcon::Laptop, "Local · Ask"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (rect, _) =
                                ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                            paint_icon(ui.painter(), rect.center(), 15.0, icon, p.ink_muted, p.is_dark);
                            ui.label(egui::RichText::new(label).small().color(p.ink));
                        });
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Edited")
                            .small()
                            .color(p.ink_muted),
                    );
                    ui.label(
                        egui::RichText::new("src/main.rs")
                            .small()
                            .monospace()
                            .color(p.teal_fg),
                    );
                    ui.label(
                        egui::RichText::new("+27")
                            .small()
                            .monospace()
                            .strong()
                            .color(p.green_fg),
                    );
                    ui.label(
                        egui::RichText::new("-2")
                            .small()
                            .monospace()
                            .strong()
                            .color(p.red_fg),
                    );
                });
            });
    }

    fn render_customize_agents_md(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let Some(root) = self.workspace_root.clone() else {
            ui.label(
                egui::RichText::new("Open a workspace folder to edit its AGENTS.md contract.")
                    .color(p.ink_muted),
            );
            return;
        };

        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{} ({})",
                    self.agents_doc.filename,
                    if self.agents_doc.exists_on_disk {
                        "live on disk — injected into every agent prompt"
                    } else {
                        "starter template — click Save to create file"
                    }
                ))
                .small()
                .color(p.ink_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Save to Disk").clicked() {
                    match save_agents_md(&root, &self.agents_doc.filename, &self.agents_doc.content)
                    {
                        Ok(path) => {
                            self.agents_doc.exists_on_disk = true;
                            self.agents_notice = Some(format!(
                                "Saved {}",
                                crate::ui::webview_host::clean_display_path(&path)
                            ));
                        }
                        Err(e) => self.agents_notice = Some(e.to_string()),
                    }
                }
                if ui.button("Reload").clicked() {
                    self.agents_doc = load_agents_md(&root);
                    self.agents_notice = Some("Reloaded from workspace root.".to_string());
                }
            });
        });
        if let Some(n) = &self.agents_notice {
            ui.label(egui::RichText::new(n).small().color(p.green_fg));
        }
        ui.add_space(8.0);
        ui.add(
            egui::TextEdit::multiline(&mut self.agents_doc.content)
                .code_editor()
                .desired_rows(20)
                .desired_width(f32::INFINITY),
        );
    }

    fn render_customize_hooks(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut changed = false;
        let mut delete_idx: Option<usize> = None;

        ui.label(
            egui::RichText::new(
                "Deterministic PreToolUse, PostToolUse, and Stop hooks enforced in Rust (.castforge/hooks.json).",
            )
            .small()
            .color(p.ink_muted),
        );
        if let Some(n) = &self.hooks_notice {
            ui.label(egui::RichText::new(n).small().color(p.green_fg));
        }
        ui.add_space(8.0);

        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Add Lifecycle Hook").strong().color(p.ink));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_hook_name)
                            .desired_width(160.0)
                            .hint_text("Hook name"),
                    );
                    egui::ComboBox::from_id_salt("cf_new_hook_event")
                        .width(115.0)
                        .selected_text(self.new_hook_event.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.new_hook_event,
                                HookEvent::PreToolUse,
                                "PreToolUse",
                            );
                            ui.selectable_value(
                                &mut self.new_hook_event,
                                HookEvent::PostToolUse,
                                "PostToolUse",
                            );
                            ui.selectable_value(&mut self.new_hook_event, HookEvent::Stop, "Stop");
                        });
                    egui::ComboBox::from_id_salt("cf_new_hook_action")
                        .width(140.0)
                        .selected_text(self.new_hook_action.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.new_hook_action,
                                HookAction::RunCommand,
                                "Run Shell Command",
                            );
                            ui.selectable_value(
                                &mut self.new_hook_action,
                                HookAction::BlockPattern,
                                "Block Pattern",
                            );
                        });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_hook_matcher)
                            .desired_width(150.0)
                            .hint_text("Matcher (* or edit_file)"),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let cmd_w = (ui.available_width() - 120.0).clamp(160.0, 460.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_hook_cmd)
                            .desired_width(cmd_w)
                            .hint_text("Command or pipe-separated forbidden patterns"),
                    );
                    if ui
                        .add_enabled(self.workspace_root.is_some(), egui::Button::new("+ Add Hook"))
                        .clicked()
                        && !self.new_hook_name.trim().is_empty()
                        && !self.new_hook_cmd.trim().is_empty()
                    {
                        self.hooks.push(LifecycleHookRule {
                            id: format!(
                                "hook-{}",
                                &uuid::Uuid::new_v4().simple().to_string()[..8]
                            ),
                            name: self.new_hook_name.trim().to_string(),
                            event: self.new_hook_event,
                            matcher: self.new_hook_matcher.trim().to_string(),
                            action: self.new_hook_action,
                            command_or_pattern: self.new_hook_cmd.trim().to_string(),
                            enabled: true,
                        });
                        self.new_hook_name.clear();
                        changed = true;
                    }
                });
            });

        ui.add_space(10.0);
        for (idx, rule) in self.hooks.iter_mut().enumerate() {
            egui::Frame::new()
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        if ui.checkbox(&mut rule.enabled, "").changed() {
                            changed = true;
                        }
                        ui.label(
                            egui::RichText::new(rule.event.label())
                                .small()
                                .strong()
                                .color(p.accent),
                        );
                        ui.label(egui::RichText::new(&rule.name).strong().color(p.ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Remove").clicked() {
                                delete_idx = Some(idx);
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "matcher: {}  |  {}: {}",
                            rule.matcher,
                            rule.action.label(),
                            rule.command_or_pattern
                        ))
                        .small()
                        .monospace()
                        .color(p.ink_muted),
                    );
                });
            ui.add_space(6.0);
        }

        if let Some(i) = delete_idx {
            self.hooks.remove(i);
            changed = true;
        }
        if changed {
            if let Some(root) = &self.workspace_root {
                match save_hooks_config(root, &self.hooks) {
                    Ok(_) => self.hooks_notice = Some("Saved .castforge/hooks.json".to_string()),
                    Err(e) => self.hooks_notice = Some(e.to_string()),
                }
            }
        }
    }

    fn render_customize_mcp(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Native Stdio JSON-RPC 2.0 MCP Connectors (.castforge/mcp.json)")
                    .small()
                    .color(p.ink_muted),
            );
            if ui
                .add_enabled(
                    self.workspace_root.is_some() && !self.is_probing_mcp,
                    egui::Button::new("Probe Servers"),
                )
                .clicked()
            {
                self.trigger_mcp_probe();
            }
        });
        ui.add_space(8.0);

        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_mcp_name)
                            .desired_width(110.0)
                            .hint_text("name"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_mcp_cmd)
                            .desired_width(100.0)
                            .hint_text("npx / uvx"),
                    );
                    let args_w = (ui.available_width() - 120.0).clamp(160.0, 320.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_mcp_args)
                            .desired_width(args_w)
                            .hint_text("-y @modelcontextprotocol/server-github"),
                    );
                    if ui
                        .add_enabled(self.workspace_root.is_some(), egui::Button::new("Save MCP"))
                        .clicked()
                        && !self.new_mcp_name.trim().is_empty()
                    {
                        if let Some(root) = self.workspace_root.clone() {
                            let mut cfg = load_mcp_config(&root);
                            cfg.mcp_servers.insert(
                                self.new_mcp_name.trim().to_string(),
                                McpServerConfig {
                                    command: self.new_mcp_cmd.trim().to_string(),
                                    args: self
                                        .new_mcp_args
                                        .split_whitespace()
                                        .map(|s| s.to_string())
                                        .collect(),
                                    env: HashMap::new(),
                                    enabled: true,
                                },
                            );
                            match save_mcp_config(&root, &cfg) {
                                Ok(_) => {
                                    self.app_notice = Some((
                                        format!(
                                            "Saved MCP server '{}' to .castforge/mcp.json.",
                                            self.new_mcp_name.trim()
                                        ),
                                        false,
                                    ));
                                    self.trigger_mcp_probe();
                                }
                                Err(e) => {
                                    self.app_notice = Some((
                                        format!("Failed saving MCP config: {}", e),
                                        true,
                                    ));
                                }
                            }
                        }
                    }
                });
            });

        ui.add_space(10.0);
        if let Some(root) = self.workspace_root.clone() {
            let mut cfg = load_mcp_config(&root);
            let mut cfg_changed = false;
            let mut toggle_target: Option<(String, bool)> = None;
            let mut delete_target: Option<String> = None;
            let mut edit_target: Option<(String, String, String)> = None;

            if cfg.mcp_servers.is_empty() {
                ui.label(
                    egui::RichText::new("No MCP servers configured yet.")
                        .small()
                        .color(p.ink_muted),
                );
            } else {
                let mut names: Vec<String> = cfg.mcp_servers.keys().cloned().collect();
                names.sort();
                for srv_name in names {
                    let Some(srv_cfg) = cfg.mcp_servers.get(&srv_name).cloned() else {
                        continue;
                    };
                    let live = self.mcp_statuses.iter().find(|s| s.name == srv_name);
                    egui::Frame::new()
                        .fill(p.surface)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                let mut en = srv_cfg.enabled;
                                if ui.checkbox(&mut en, "").changed() {
                                    toggle_target = Some((srv_name.clone(), en));
                                }
                                ui.label(egui::RichText::new(&srv_name).strong().color(p.ink));
                                let (status_text, status_col) = if !srv_cfg.enabled {
                                    ("Disabled".to_string(), p.ink_muted)
                                } else if let Some(s) = live {
                                    if s.connected {
                                        (
                                            format!("Connected · {} tools", s.tools.len()),
                                            p.green_fg,
                                        )
                                    } else {
                                        (
                                            s.last_error
                                                .clone()
                                                .unwrap_or_else(|| "Offline".to_string()),
                                            p.red_fg,
                                        )
                                    }
                                } else {
                                    ("Not probed yet".to_string(), p.ink_muted)
                                };
                                ui.label(
                                    egui::RichText::new(status_text)
                                        .small()
                                        .color(status_col),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Delete").clicked() {
                                            delete_target = Some(srv_name.clone());
                                        }
                                        if ui.small_button("Edit").clicked() {
                                            edit_target = Some((
                                                srv_name.clone(),
                                                srv_cfg.command.clone(),
                                                srv_cfg.args.join(" "),
                                            ));
                                        }
                                    },
                                );
                            });
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} {}",
                                    srv_cfg.command,
                                    srv_cfg.args.join(" ")
                                ))
                                .small()
                                .monospace()
                                .color(p.ink_muted),
                            );
                            if let Some(s) = live {
                                for t in &s.tools {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "  • {} — {}",
                                            t.name, t.description
                                        ))
                                        .small()
                                        .color(p.ink_muted),
                                    );
                                }
                            }
                        });
                    ui.add_space(6.0);
                }
            }

            if let Some((name, en)) = toggle_target {
                if let Some(entry) = cfg.mcp_servers.get_mut(&name) {
                    entry.enabled = en;
                    cfg_changed = true;
                }
            }
            if let Some(name) = delete_target {
                cfg.mcp_servers.remove(&name);
                cfg_changed = true;
            }
            if let Some((name, cmd, args)) = edit_target {
                self.new_mcp_name = name;
                self.new_mcp_cmd = cmd;
                self.new_mcp_args = args;
            }
            if cfg_changed {
                match save_mcp_config(&root, &cfg) {
                    Ok(_) => self.trigger_mcp_probe(),
                    Err(e) => {
                        self.app_notice = Some((format!("MCP save failed: {}", e), true));
                    }
                }
            }
        } else {
            ui.label(
                egui::RichText::new("Open a workspace folder to configure MCP servers.")
                    .small()
                    .color(p.ink_muted),
            );
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.mcp_test_server)
                    .desired_width(115.0)
                    .hint_text("server"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.mcp_test_tool)
                    .desired_width(135.0)
                    .hint_text("tool name"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.mcp_test_args_json)
                    .desired_width(180.0)
                    .hint_text("{}"),
            );
            if ui
                .add_enabled(
                    self.workspace_root.is_some(),
                    egui::Button::new("Invoke MCP Tool"),
                )
                .clicked()
            {
                if let Some(root) = self.workspace_root.clone() {
                    let srv = self.mcp_test_server.trim().to_string();
                    let tool = self.mcp_test_tool.trim().to_string();
                    let args_val = serde_json::from_str(&self.mcp_test_args_json)
                        .unwrap_or_else(|_| serde_json::json!({}));
                    let tx = self.bg_tx.clone();
                    self.tokio_handle.spawn(async move {
                        let res = crate::engine::mcp_client::invoke_workspace_mcp_tool(
                            &root, &srv, &tool, args_val,
                        )
                        .await
                        .map_err(|e| e.to_string());
                        let _ = tx.send(super::ide_app::BgEvent::McpToolOutput(res));
                    });
                }
            }
        });
        if let Some(out) = &self.mcp_test_output {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(out).small().monospace().color(p.ink));
        }
    }

    fn render_customize_vault(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        if let Some(n) = &self.vault_notice {
            ui.label(egui::RichText::new(n).small().color(p.green_fg));
            ui.add_space(4.0);
        }

        let build_ver = env!("CARGO_PKG_VERSION");
        let build_commit = option_env!("CASTFORGE_BUILD_COMMIT").unwrap_or("unknown");
        ui.label(
            egui::RichText::new(format!(
                "Native Desktop Build v{} · commit {} · UI: Egui (separate from web-preview)",
                build_ver, build_commit
            ))
            .small()
            .monospace()
            .color(p.ink_muted),
        );
        ui.add_space(6.0);

        // Active Model Route Override & Live Connection Test
        let active_route = self.effective_active_route();
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Active Agent Model & Custom Slug Override")
                            .strong()
                            .color(p.ink),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "· {} ({})",
                            active_route.provider.display_name(),
                            active_route.model_slug
                        ))
                        .small()
                        .monospace()
                        .color(p.accent),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Custom Model Slug:")
                            .small()
                            .color(p.ink_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.custom_model_slug)
                            .desired_width(270.0)
                            .hint_text("Optional override (e.g. qwen/qwen3-coder-480b-a35b-instruct)"),
                    );
                    if !self.custom_model_slug.is_empty() && ui.small_button("Reset").clicked() {
                        self.custom_model_slug.clear();
                    }
                    let ping_btn = egui::Button::new(if self.is_pinging_model {
                        "Testing..."
                    } else {
                        "Test Active Model"
                    });
                    if ui
                        .add_enabled(!self.is_pinging_model, ping_btn)
                        .clicked()
                    {
                        self.trigger_model_ping();
                    }
                    let cloud_btn = egui::Button::new(if self.is_scanning_cloud {
                        "Fetching /v1/models..."
                    } else {
                        "Refresh Live Cloud Models"
                    });
                    if ui
                        .add_enabled(!self.is_scanning_cloud, cloud_btn)
                        .clicked()
                    {
                        self.trigger_cloud_model_discovery();
                    }
                });
                if self.cloud_routes_count > 0 {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Loaded {} active cloud model(s) live from configured provider /v1/models catalogs.",
                            self.cloud_routes_count
                        ))
                        .small()
                        .color(p.green_fg),
                    );
                }
                if let Some((msg, ok)) = &self.ping_status {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(msg)
                            .small()
                            .color(if *ok { p.green_fg } else { p.red_fg }),
                    );
                }
            });
        ui.add_space(10.0);

        // Local Offline AI Discovery Card (Ollama, LM Studio, llama.cpp)
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Local Offline Models (Ollama · LM Studio · llama.cpp)")
                            .strong()
                            .color(p.ink),
                    );
                    if ui
                        .add_enabled(
                            !self.is_scanning_local,
                            egui::Button::new(if self.is_scanning_local {
                                "Scanning localhost ports..."
                            } else {
                                "Scan Local Models"
                            })
                            .small(),
                        )
                        .clicked()
                    {
                        self.trigger_local_model_discovery();
                    }
                });
                ui.add_space(4.0);
                let local_list: Vec<(usize, String, String)> = self
                    .routes
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.id.starts_with("local-"))
                    .map(|(idx, r)| {
                        (
                            idx,
                            r.display_name.clone(),
                            r.custom_endpoint.clone().unwrap_or_default(),
                        )
                    })
                    .collect();
                if local_list.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "No local LLM servers found on ports 11434 (Ollama), 1234 (LM Studio), or 8080 (llama.cpp). Start one and click Scan Local Models for offline coding.",
                        )
                        .small()
                        .color(p.ink_muted),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for (idx, name, ep) in local_list {
                            let active = self.selected_route_idx == idx;
                            if ui
                                .selectable_label(active, name)
                                .on_hover_text(ep)
                                .clicked()
                            {
                                self.selected_route_idx = idx;
                                self.custom_model_slug.clear();
                                self.ping_status = None;
                            }
                        }
                    });
                }
            });
        ui.add_space(10.0);

        let vault_summary = self
            .workspace_root
            .as_ref()
            .and_then(|r| inspect_encrypted_vault_summary(r));
        let needs_unlock = self
            .workspace_root
            .as_ref()
            .map(|r| workspace_needs_pin_unlock(r))
            .unwrap_or(false);

        // GitHub-Safe 4-Digit PIN Encrypted Sync Vault
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.accent))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "Local Vault PIN & Encrypted Sync (.castforge-vault.enc.json)",
                        )
                        .strong()
                        .color(p.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if vault_summary.is_some() {
                            if ui.button("Unlock Vault with 4-Digit PIN").clicked() {
                                if !needs_unlock {
                                    lock_session_memory_secrets();
                                    self.vault_statuses = inspect_vault_status();
                                }
                                self.pin_unlock_input.clear();
                                self.pin_unlock_passphrase.clear();
                                self.pin_unlock_error = None;
                                self.pin_unlock_modal_open = true;
                            }
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "The 4-digit PIN only unlocks or encrypts your local vault file — it is NOT a provider API key and verifying the PIN does not save or validate any provider key. Enter provider API keys (such as nvapi-... for NVIDIA NIM, not an account password) below and click Test Key to verify live access.",
                    )
                    .small()
                    .color(p.ink_muted),
                );
                ui.add_space(6.0);

                if let Some(ref sum) = vault_summary {
                    let status_txt = if needs_unlock {
                        format!(
                            "LOCKED on this machine · Keys: [{}] · Updated {}",
                            sum.provider_labels.join(", "),
                            sum.updated_at
                        )
                    } else {
                        format!(
                            "SYNCED & UNLOCKED · Keys: [{}] · Updated {}",
                            sum.provider_labels.join(", "),
                            sum.updated_at
                        )
                    };
                    ui.label(
                        egui::RichText::new(status_txt)
                            .small()
                            .strong()
                            .color(if needs_unlock { p.amber_fg } else { p.green_fg }),
                    );
                    ui.add_space(6.0);
                } else if self.workspace_root.is_none() {
                    ui.label(
                        egui::RichText::new(
                            "Note: Keys saved below are stored in your Windows Credential Vault right now. Open a Git repository folder to export .castforge-vault.enc.json for GitHub sync.",
                        )
                        .small()
                        .color(p.amber_fg),
                    );
                    ui.add_space(6.0);
                }

                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("4-Digit PIN:").small().color(p.ink));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.vault_pin_input)
                            .password(true)
                            .desired_width(84.0)
                            .hint_text("e.g. 4829"),
                    );
                    self.vault_pin_input.retain(|c| c.is_ascii_digit());
                    if self.vault_pin_input.len() > 4 {
                        self.vault_pin_input.truncate(4);
                    }

                    ui.label(
                        egui::RichText::new("Optional Passphrase:")
                            .small()
                            .color(p.ink_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.vault_passphrase_input)
                            .password(true)
                            .desired_width(170.0)
                            .hint_text("If repo is public"),
                    );

                    if ui
                        .add_enabled(
                            self.workspace_root.is_some(),
                            egui::Button::new("Encrypt & Save for GitHub Push"),
                        )
                        .clicked()
                    {
                        if let Some(root) = &self.workspace_root {
                            let mut pending = Vec::new();
                            for (prov, val) in &self.vault_inputs {
                                if !val.trim().is_empty() {
                                    pending.push((*prov, val.clone()));
                                }
                            }
                            match save_secrets_to_encrypted_git_vault(
                                root,
                                &self.vault_pin_input,
                                &self.vault_passphrase_input,
                                &pending,
                            ) {
                                Ok(count) => {
                                    for val in self.vault_inputs.values_mut() {
                                        val.clear();
                                    }
                                    self.vault_statuses = inspect_vault_status();
                                    self.trigger_cloud_model_discovery();
                                    self.vault_notice = Some(format!(
                                        "Encrypted {} provider key(s) into .castforge-vault.enc.json.",
                                        count
                                    ));
                                }
                                Err(e) => {
                                    self.vault_notice = Some(format!("Vault sync error: {}", e));
                                }
                            }
                        }
                    }
                });
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.vault_sync_to_git,
                    "Also update .castforge-vault.enc.json when storing a key below (with 4-digit PIN entered)",
                );
            });

        ui.add_space(12.0);
        let statuses = self.vault_statuses.clone();
        for status in statuses {
            egui::Frame::new()
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(&status.label).strong().color(p.ink));
                        let (state_label, state_color) = match status.key_state.as_str() {
                            "validated" => ("Key validated", p.green_fg),
                            "saved_unvalidated" => ("Key saved (not yet validated)", p.amber_fg),
                            "validation_failed" => ("Validation failed", p.red_fg),
                            _ => ("No key saved", p.ink_muted),
                        };
                        ui.label(
                            egui::RichText::new(state_label)
                                .small()
                                .strong()
                                .color(state_color),
                        );
                        ui.label(
                            egui::RichText::new(format!("· {}", status.storage_backend))
                                .small()
                                .color(p.ink_muted),
                        );
                    });
                    if let Some(ref err_reason) = status.last_error {
                        ui.label(
                            egui::RichText::new(err_reason)
                                .small()
                                .color(p.red_fg),
                        );
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let entry = self.vault_inputs.entry(status.provider).or_default();
                        let is_secret = status.provider != ProviderId::OllamaUrl;
                        let hint = match status.provider {
                            ProviderId::Nvidia => "Provider API key (nvapi-..., NOT account password)",
                            ProviderId::OllamaUrl => "http://127.0.0.1:11434",
                            _ => "Provider API key (NOT account password)...",
                        };
                        let key_w = (ui.available_width() - 230.0).clamp(160.0, 340.0);
                        ui.add(
                            egui::TextEdit::singleline(entry)
                                .password(is_secret)
                                .desired_width(key_w)
                                .hint_text(hint),
                        );
                        if ui.button("Save Key").clicked() {
                            let val = entry.clone();
                            match store_secret(status.provider, &val) {
                                Ok(_) => {
                                    entry.clear();
                                    let mut sync_msg = format!(
                                        "Saved {} key (not yet validated — click Test Key to verify).",
                                        status.label
                                    );
                                    if let Some(root) = &self.workspace_root {
                                        if self.vault_sync_to_git
                                            && self.vault_pin_input.len() == 4
                                        {
                                            match save_secrets_to_encrypted_git_vault(
                                                root,
                                                &self.vault_pin_input,
                                                &self.vault_passphrase_input,
                                                &[],
                                            ) {
                                                Ok(n) => {
                                                    sync_msg = format!(
                                                        "Saved {} locally & encrypted {} key(s) into .castforge-vault.enc.json (not yet validated).",
                                                        status.label, n
                                                    );
                                                }
                                                Err(e) => {
                                                    sync_msg = format!(
                                                        "Saved {} locally (Git sync skipped: {}).",
                                                        status.label, e
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    self.vault_statuses = inspect_vault_status();
                                    self.trigger_cloud_model_discovery();
                                    self.vault_notice = Some(sync_msg);
                                }
                                Err(e) => self.vault_notice = Some(e.to_string()),
                            }
                        }
                        if status.configured
                            && status.provider != ProviderId::OllamaUrl
                            && ui
                                .add_enabled(!self.is_pinging_model, egui::Button::new("Test Key"))
                                .clicked()
                        {
                            if let Some(idx) = self
                                .routes
                                .iter()
                                .position(|r| r.provider == status.provider)
                            {
                                self.selected_route_idx = idx;
                                self.custom_model_slug.clear();
                                self.trigger_model_ping();
                            }
                        }
                        if status.configured && ui.button("Delete").clicked() {
                            let _ = clear_secret(status.provider);
                            self.vault_statuses = inspect_vault_status();
                            self.vault_notice = Some(format!(
                                "Deleted {} API key from local vault.",
                                status.label
                            ));
                        }
                    });
                });
            ui.add_space(8.0);
        }
    }

    fn render_customize_audit(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Chronological Security Audit Trail (.castforge/audit.jsonl)")
                    .small()
                    .color(p.ink_muted),
            );
            if ui
                .add_enabled(self.workspace_root.is_some(), egui::Button::new("Refresh"))
                .clicked()
            {
                if let Some(root) = &self.workspace_root {
                    self.audit_events = load_recent_audit_events(root, 120);
                }
            }
            if ui
                .add_enabled(!self.audit_events.is_empty(), egui::Button::new("Export JSONL"))
                .clicked()
            {
                let payload: String = self
                    .audit_events
                    .iter()
                    .filter_map(|e| serde_json::to_string(e).ok())
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(dest) = rfd::FileDialog::new()
                    .set_file_name("castforge-audit.jsonl")
                    .save_file()
                {
                    match std::fs::write(&dest, payload) {
                        Ok(_) => {
                            self.app_notice = Some((
                                format!(
                                    "Exported audit log to {}",
                                    crate::ui::webview_host::clean_display_path(&dest)
                                ),
                                false,
                            ));
                        }
                        Err(e) => {
                            self.app_notice = Some((format!("Export failed: {}", e), true));
                        }
                    }
                }
            }
            if ui
                .add_enabled(
                    self.workspace_root.is_some() && !self.audit_events.is_empty(),
                    egui::Button::new("Clear Log"),
                )
                .clicked()
            {
                if let Some(root) = &self.workspace_root {
                    let path = audit_log_path(root);
                    if let Err(e) = std::fs::write(&path, "") {
                        self.app_notice = Some((format!("Failed clearing log: {}", e), true));
                    } else {
                        self.audit_events.clear();
                        self.app_notice = Some(("Cleared .castforge/audit.jsonl.".to_string(), false));
                    }
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Risk Filter:").small().color(p.ink_muted));
            ui.selectable_value(&mut self.audit_risk_filter, None, "All");
            ui.selectable_value(
                &mut self.audit_risk_filter,
                Some(RiskTier::Blocked),
                "Blocked",
            );
            ui.selectable_value(
                &mut self.audit_risk_filter,
                Some(RiskTier::ExternalSideEffect),
                "External",
            );
            ui.selectable_value(
                &mut self.audit_risk_filter,
                Some(RiskTier::WorkspaceWrite),
                "Writes",
            );
            ui.selectable_value(
                &mut self.audit_risk_filter,
                Some(RiskTier::ReadOnly),
                "ReadOnly",
            );
        });
        ui.add_space(6.0);
        let filtered: Vec<_> = self
            .audit_events
            .iter()
            .filter(|ev| self.audit_risk_filter.map(|rf| ev.risk == rf).unwrap_or(true))
            .collect();
        if filtered.is_empty() {
            ui.label(
                egui::RichText::new("No matching security events logged.")
                    .small()
                    .color(p.ink_muted),
            );
        } else {
            for ev in filtered {
                let color = match ev.risk {
                    RiskTier::Blocked => p.red_fg,
                    RiskTier::ExternalSideEffect => p.amber_fg,
                    RiskTier::WorkspaceWrite => p.accent,
                    RiskTier::ReadOnly => p.green_fg,
                };
                ui.label(
                    egui::RichText::new(format!(
                        "[{}] {} · {} ({}) -> {} — {}",
                        ev.timestamp, ev.actor, ev.action, ev.status, ev.target, ev.detail
                    ))
                    .small()
                    .monospace()
                    .color(color),
                );
            }
        }
    }

    fn render_customize_safety_guard(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        // 1. Workspace Trust & Pre-Trust Execution Gate
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Workspace Trust & Pre-Trust Gating")
                            .strong()
                            .size(15.0)
                            .color(p.ink),
                    );
                    let (badge_text, badge_color) = if self.workspace_trusted {
                        ("Trusted Workspace", p.green_fg)
                    } else {
                        ("Safe Mode (Untrusted)", p.amber_fg)
                    };
                    ui.label(
                        egui::RichText::new(format!("· {}", badge_text))
                            .small()
                            .strong()
                            .color(badge_color),
                    );
                });
                ui.add_space(4.0);
                if let Some(root) = self.workspace_root.clone() {
                    ui.label(
                        egui::RichText::new(format!(
                            "Active folder: {}",
                            crate::ui::webview_host::clean_display_path(&root)
                        ))
                            .small()
                            .monospace()
                            .color(p.ink_muted),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if !self.workspace_trusted {
                            if ui.button("Trust This Folder").clicked() {
                                self.trust_active_workspace();
                            }
                        } else if ui.button("Revoke Trust (Return to Safe Mode)").clicked() {
                            self.revoke_active_workspace_trust();
                        }
                        if ui.button("Re-Scan Workspace Risks").clicked() {
                            self.workspace_trust_report = inspect_workspace_trust_risks(&root);
                        }
                    });
                    ui.add_space(6.0);
                    if self.workspace_trust_report.findings.is_empty() {
                        ui.label(
                            egui::RichText::new(
                                "No repo-defined MCP servers, shell RunCommand hooks, escaping symlinks, or suspicious instruction patterns found.",
                            )
                            .small()
                            .color(p.green_fg),
                        );
                    } else {
                        for finding in &self.workspace_trust_report.findings {
                            ui.label(
                                egui::RichText::new(format!("• {}", finding))
                                    .small()
                                    .color(p.amber_fg),
                            );
                        }
                    }
                } else {
                    ui.label(
                        egui::RichText::new("Open a workspace folder to inspect or change trust status.")
                            .small()
                            .color(p.ink_muted),
                    );
                }
            });

        ui.add_space(10.0);

        // 2. Mission Cost Budget Ceiling & Prompt-Cache Hit-Rate Monitor
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Mission Spend Cap & Prompt-Cache Telemetry")
                        .strong()
                        .size(15.0)
                        .color(p.ink),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Per-mission USD ceiling:")
                            .small()
                            .color(p.ink_muted),
                    );
                    for cap in [0.50_f64, 1.00, 2.50, 5.00, 10.00] {
                        let label = format!("${:.2}", cap);
                        if ui
                            .selectable_label((self.mission_budget_usd - cap).abs() < 0.01, label)
                            .clicked()
                        {
                            self.mission_budget_usd = cap;
                        }
                    }
                });
                ui.add_space(6.0);
                let cache_pct = compute_cache_hit_rate_pct(&self.session_usage);
                ui.label(
                    egui::RichText::new(format!(
                        "Session Spend: ${:.4}  ·  Input: {} ({} cached, {:.1}% cache hit)  ·  Output: {}",
                        self.session_usage.estimated_cost_usd,
                        self.session_usage.input_tokens,
                        self.session_usage.cached_input_tokens,
                        cache_pct,
                        self.session_usage.output_tokens,
                    ))
                    .small()
                    .monospace()
                    .color(p.ink_muted),
                );
            });

        ui.add_space(10.0);

        // 2b. 20-Item Pre-Launch Reliability Stress Suite & Redacted Support Diagnostic Export
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Pre-Launch Reliability Verification Suite (20 Checks)")
                            .strong()
                            .size(15.0)
                            .color(p.ink),
                    );
                    let probe_root = self
                        .workspace_root
                        .clone()
                        .unwrap_or_else(std::env::temp_dir);
                    if ui.button("Run 20-Item Reliability Suite").clicked() {
                        let rep = run_prelaunch_reliability_suite(&probe_root);
                        self.set_notice(
                            format!(
                                "Pre-Launch Reliability Suite: {}/{} checks passed.",
                                rep.passed, rep.total
                            ),
                            rep.failed > 0,
                        );
                        self.prelaunch_suite_report = Some(rep);
                    }
                    if ui
                        .add_enabled(
                            self.workspace_root.is_some(),
                            egui::Button::new("Export Redacted Support Bundle"),
                        )
                        .clicked()
                    {
                        if let Some(ws) = &self.workspace_root {
                            match export_redacted_diagnostic_bundle(ws, &self.session_usage) {
                                Ok(path) => {
                                    self.set_notice(
                                        format!(
                                            "Exported redacted support bundle to {}",
                                            crate::ui::webview_host::clean_display_path(&path)
                                        ),
                                        false,
                                    );
                                }
                                Err(err) => {
                                    self.set_notice(
                                        format!("Support bundle export failed: {}", err),
                                        true,
                                    );
                                }
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                if let Some(report) = &self.prelaunch_suite_report {
                    ui.label(
                        egui::RichText::new(format!(
                            "Score: {}/{} Passed  ({} Failed)",
                            report.passed, report.total, report.failed
                        ))
                        .small()
                        .strong()
                        .color(if report.failed == 0 {
                            p.green_fg
                        } else {
                            p.amber_fg
                        }),
                    );
                    ui.add_space(4.0);
                    for item in &report.items {
                        ui.horizontal_wrapped(|ui| {
                            let (tag, col) = if item.passed {
                                ("PASS", p.green_fg)
                            } else {
                                ("FAIL", p.red_fg)
                            };
                            ui.label(
                                egui::RichText::new(format!("#{:02} [{}]", item.index, tag))
                                    .small()
                                    .monospace()
                                    .strong()
                                    .color(col),
                            );
                            ui.label(
                                egui::RichText::new(format!("[{}]", item.category))
                                    .small()
                                    .color(p.accent),
                            );
                            ui.label(
                                egui::RichText::new(&item.title)
                                    .small()
                                    .strong()
                                    .color(p.ink),
                            );
                            ui.label(
                                egui::RichText::new(format!("— {}", item.evidence))
                                    .small()
                                    .color(p.ink_muted),
                            );
                        });
                    }
                } else {
                    ui.label(
                        egui::RichText::new(
                            "Click 'Run 20-Item Reliability Suite' to verify atomic persistence, turn-ID race isolation, queued follow-up cancel safety, sandbox confinement, circuit breakers, and secret redaction live.",
                        )
                        .small()
                        .color(p.ink_muted),
                    );
                }
            });

        ui.add_space(10.0);

        // 3. Complete 100-Rule Engineering Reliability & Safety Catalog
        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Active Reliability & Safety Guardrails ({} Rules)",
                            AGENT_SAFETY_CATALOG.len()
                        ))
                        .strong()
                        .size(15.0)
                        .color(p.ink),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.safety_catalog_query)
                            .hint_text("Filter rules (e.g. symlink, cache, rm, MCP, budget)...")
                            .desired_width(280.0),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(self.safety_catalog_domain == "All", "All (100)")
                        .clicked()
                    {
                        self.safety_catalog_domain = "All".to_string();
                    }
                    for dom in catalog_domains() {
                        if ui
                            .selectable_label(self.safety_catalog_domain == dom, dom)
                            .clicked()
                        {
                            self.safety_catalog_domain = dom.to_string();
                        }
                    }
                });
                ui.add_space(8.0);
                let q = self.safety_catalog_query.trim().to_lowercase();
                let mut shown = 0usize;
                for rule in AGENT_SAFETY_CATALOG.iter() {
                    if self.safety_catalog_domain != "All"
                        && rule.domain != self.safety_catalog_domain
                    {
                        continue;
                    }
                    if !q.is_empty()
                        && !rule.id.to_lowercase().contains(&q)
                        && !rule.title.to_lowercase().contains(&q)
                        && !rule.failure_prevented.to_lowercase().contains(&q)
                        && !rule.domain.to_lowercase().contains(&q)
                    {
                        continue;
                    }
                    shown += 1;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(rule.id)
                                .small()
                                .monospace()
                                .strong()
                                .color(p.green_fg),
                        );
                        ui.label(
                            egui::RichText::new(format!("[{}]", rule.domain))
                                .small()
                                .color(p.accent),
                        );
                        ui.label(
                            egui::RichText::new(rule.title)
                                .small()
                                .strong()
                                .color(p.ink),
                        );
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "    {}  ({})",
                            rule.failure_prevented, rule.enforcement_layer
                        ))
                        .small()
                        .color(p.ink_muted),
                    );
                    ui.add_space(3.0);
                }
                if shown == 0 {
                    ui.label(
                        egui::RichText::new("No rules matched your filter.")
                            .small()
                            .color(p.ink_muted),
                    );
                }
            });
    }
}
