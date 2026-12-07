use crate::engine::audit::{load_recent_audit_events, AuditEvent, RiskTier, TokenUsage};
use crate::engine::autonomous_agent::{
    apply_edits_preserving_baseline, run_autonomous_v3_mission, AgentTraceStep,
    AutonomousMissionOutcome,
};
use crate::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
    WorkspaceCheckpoint,
};
use crate::engine::credentials::{
    clear_secret, inspect_vault_status, store_secret, ProviderId, VaultStatus,
};
use crate::engine::diagnostics::{run_workspace_diagnostics, DiagnosticsReport};
use crate::engine::diff_hunks::{
    accept_diff_hunk, compute_diff_hunks, reject_diff_hunk, HunkLineKind,
};
use crate::engine::git_worktree::{
    clone_public_repo, create_agent_worktree, current_branch, detect_file_lock_conflicts,
    list_worktrees, merge_agent_worktree, GitWorktreeInfo,
};
use crate::engine::llm_router::{default_model_routes, ModelRoute, PlannedAgentTask};
use crate::engine::mcp_client::{
    invoke_workspace_mcp_tool, load_mcp_config, probe_all_mcp_servers, save_mcp_config,
    McpServerConfig, McpServerStatus,
};
use crate::engine::pty_terminal::PersistentPtySession;
use crate::engine::repo_index::LargeRepoIndex;
use crate::engine::sandbox::{ApprovalItem, PolicyVerdict, ShellBackend};
use crate::engine::workspace::{
    load_workspace_from_disk, pick_local_folder, write_confined_file, WorkspaceFile,
};
use crate::platform::windows_shell::{apply_windows_mica, TrayAction, WindowsTrayHandle};
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavView {
    MissionSwarm,
    PatchReview,
    PtyTerminal,
    RepoIndex,
    McpServers,
    Worktrees,
    Checkpoints,
    ModelsVault,
    AuditLog,
}

enum BgEvent {
    MissionTrace(AgentTraceStep),
    MissionDone(Result<AutonomousMissionOutcome, String>),
    DiagnosticsDone(DiagnosticsReport),
    IndexBuilt(LargeRepoIndex),
    McpProbed(Vec<McpServerStatus>),
    McpToolOutput(Result<String, String>),
    CloneDone(Result<PathBuf, String>),
}

/// Castforge v3 — 100% Pure Native Rust Autonomous Agent Command Center (Claude Code + Codex Upgrade).
/// Focused on autonomous parallel swarms, surgical per-hunk patch review, persistent ConPTY terminal,
/// 50,000-file BM25 indexing, native MCP client, checkpoints, and DPAPI security — NOT a bloated IDE clone.
pub struct CastforgeNativeApp {
    tokio_handle: Handle,
    tray: WindowsTrayHandle,
    backdrop_label: &'static str,

    workspace_root: PathBuf,
    branch: String,
    files: Vec<WorkspaceFile>,
    worktrees: Vec<GitWorktreeInfo>,
    active_diff_file_idx: Option<usize>,
    selected_hunk_idx: usize,

    active_view: NavView,
    is_maximized: bool,

    // 50,000-file BM25 + Merkle Repository Index
    repo_index: LargeRepoIndex,
    is_indexing: bool,
    index_query: String,

    // Real Persistent Windows ConPTY / Unix PTY Terminal
    pty_session: Option<PersistentPtySession>,
    pty_use_wsl: bool,
    pty_command_input: String,
    pty_history: Vec<String>,
    pty_history_idx: Option<usize>,
    pty_status_notice: Option<String>,
    pending_approvals: Vec<ApprovalItem>,

    // Real Multi-Language Compiler Diagnostics
    diagnostics_report: DiagnosticsReport,
    is_running_diagnostics: bool,

    // Autonomous Swarm Mission Engine
    mission_prompt: String,
    parallel_swarm_mode: bool,
    plan_first_mode: bool,
    enable_web_grounding: bool,
    is_running_mission: bool,
    mission_error: Option<String>,
    live_trace: Vec<AgentTraceStep>,
    last_mission: Option<AutonomousMissionOutcome>,
    tasks: Vec<PlannedAgentTask>,
    session_usage: TokenUsage,

    // MCP Client State (stdio JSON-RPC 2.0)
    mcp_statuses: Vec<McpServerStatus>,
    is_probing_mcp: bool,
    new_mcp_name: String,
    new_mcp_cmd: String,
    new_mcp_args: String,
    mcp_test_server: String,
    mcp_test_tool: String,
    mcp_test_args_json: String,
    mcp_test_output: Option<String>,

    // Git Worktrees & Clone Repo
    new_worktree_branch: String,
    clone_modal_open: bool,
    clone_url_input: String,
    is_cloning_repo: bool,
    clone_error: Option<String>,

    // Checkpoints Time-Machine & Audit Trail
    checkpoints: Vec<WorkspaceCheckpoint>,
    checkpoint_label_input: String,
    audit_events: Vec<AuditEvent>,

    // Multi-Provider Router & Windows Credential Manager (DPAPI)
    routes: Vec<ModelRoute>,
    selected_route_idx: usize,
    vault_statuses: Vec<VaultStatus>,
    vault_inputs: HashMap<ProviderId, String>,
    vault_notice: Option<String>,

    bg_tx: mpsc::UnboundedSender<BgEvent>,
    bg_rx: mpsc::UnboundedReceiver<BgEvent>,
}

impl CastforgeNativeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        tokio_handle: Handle,
        workspace_root: PathBuf,
    ) -> Self {
        apply_obsidian_theme(&cc.egui_ctx);
        let backdrop_label = apply_windows_mica(cc);
        let tray = WindowsTrayHandle::initialize();

        let files = load_workspace_from_disk(&workspace_root).unwrap_or_default();
        let branch = current_branch(&workspace_root);
        let worktrees = list_worktrees(&workspace_root).unwrap_or_default();
        let checkpoints = load_checkpoints(&workspace_root);
        let audit_events = load_recent_audit_events(&workspace_root, 80);
        let pty_session = PersistentPtySession::spawn(&workspace_root, 28, 120, false).ok();

        let (bg_tx, bg_rx) = mpsc::unbounded_channel();

        let mut app = Self {
            tokio_handle,
            tray,
            backdrop_label,
            workspace_root,
            branch,
            files,
            worktrees,
            active_diff_file_idx: None,
            selected_hunk_idx: 0,
            active_view: NavView::MissionSwarm,
            is_maximized: false,
            repo_index: LargeRepoIndex::default(),
            is_indexing: false,
            index_query: String::new(),
            pty_session,
            pty_use_wsl: false,
            pty_command_input: String::new(),
            pty_history: Vec::new(),
            pty_history_idx: None,
            pty_status_notice: None,
            pending_approvals: Vec::new(),
            diagnostics_report: DiagnosticsReport {
                tool_used: "auto".to_string(),
                error_count: 0,
                warning_count: 0,
                diagnostics: Vec::new(),
                raw_summary: "Ready. Click Check Compiler to run cargo check / tsc / go vet."
                    .to_string(),
            },
            is_running_diagnostics: false,
            mission_prompt: String::new(),
            parallel_swarm_mode: true,
            plan_first_mode: false,
            enable_web_grounding: false,
            is_running_mission: false,
            mission_error: None,
            live_trace: Vec::new(),
            last_mission: None,
            tasks: Vec::new(),
            session_usage: TokenUsage::default(),
            mcp_statuses: Vec::new(),
            is_probing_mcp: false,
            new_mcp_name: "github".to_string(),
            new_mcp_cmd: "npx".to_string(),
            new_mcp_args: "-y @modelcontextprotocol/server-github".to_string(),
            mcp_test_server: String::new(),
            mcp_test_tool: String::new(),
            mcp_test_args_json: "{}".to_string(),
            mcp_test_output: None,
            new_worktree_branch: "wt/swarm-feature".to_string(),
            clone_modal_open: false,
            clone_url_input: String::new(),
            is_cloning_repo: false,
            clone_error: None,
            checkpoints,
            checkpoint_label_input: String::new(),
            audit_events,
            routes: default_model_routes(),
            selected_route_idx: 0,
            vault_statuses: inspect_vault_status(),
            vault_inputs: HashMap::new(),
            vault_notice: None,
            bg_tx,
            bg_rx,
        };

        app.trigger_repo_index();
        app.trigger_diagnostics();
        app.trigger_mcp_probe();
        app
    }

    fn reload_workspace(&mut self, new_root: PathBuf) {
        self.workspace_root = new_root;
        self.branch = current_branch(&self.workspace_root);
        self.files = load_workspace_from_disk(&self.workspace_root).unwrap_or_default();
        self.worktrees = list_worktrees(&self.workspace_root).unwrap_or_default();
        self.checkpoints = load_checkpoints(&self.workspace_root);
        self.audit_events = load_recent_audit_events(&self.workspace_root, 80);
        self.active_diff_file_idx = None;
        self.restart_pty();
        self.trigger_repo_index();
        self.trigger_diagnostics();
        self.trigger_mcp_probe();
    }

    fn restart_pty(&mut self) {
        if let Some(mut old) = self.pty_session.take() {
            old.terminate();
        }
        self.pty_session =
            PersistentPtySession::spawn(&self.workspace_root, 28, 120, self.pty_use_wsl).ok();
        self.pty_status_notice = Some(if self.pty_session.is_some() {
            "Started fresh persistent ConPTY shell.".to_string()
        } else {
            "OS PTY initialization unavailable on this host.".to_string()
        });
    }

    fn trigger_repo_index(&mut self) {
        if self.is_indexing {
            return;
        }
        self.is_indexing = true;
        let root = self.workspace_root.clone();
        let prev = if self.repo_index.files.is_empty() {
            None
        } else {
            Some(self.repo_index.clone())
        };
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn_blocking(move || {
            let idx = LargeRepoIndex::build(&root, prev.as_ref());
            let _ = tx.send(BgEvent::IndexBuilt(idx));
        });
    }

    fn trigger_diagnostics(&mut self) {
        if self.is_running_diagnostics {
            return;
        }
        self.is_running_diagnostics = true;
        let root = self.workspace_root.clone();
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn_blocking(move || {
            let rep = run_workspace_diagnostics(&root);
            let _ = tx.send(BgEvent::DiagnosticsDone(rep));
        });
    }

    fn trigger_mcp_probe(&mut self) {
        if self.is_probing_mcp {
            return;
        }
        self.is_probing_mcp = true;
        let root = self.workspace_root.clone();
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            let statuses = probe_all_mcp_servers(&root).await;
            let _ = tx.send(BgEvent::McpProbed(statuses));
        });
    }

    fn trigger_mission(&mut self) {
        let brief = self.mission_prompt.trim().to_string();
        if brief.len() < 4 || self.is_running_mission {
            return;
        }

        if !self.plan_first_mode {
            if let Ok((_, timeline)) = create_checkpoint(
                &self.workspace_root,
                &format!("Before: {}", brief.chars().take(36).collect::<String>()),
                CheckpointTrigger::PreMission,
                &self.files,
            ) {
                self.checkpoints = timeline;
            }
        }

        self.mission_prompt.clear();
        self.mission_error = None;
        self.live_trace.clear();
        self.is_running_mission = true;

        let root = self.workspace_root.clone();
        let idx_clone = self.repo_index.clone();
        let route = self.routes[self.selected_route_idx].clone();
        let web = self.enable_web_grounding;
        let plan_only = self.plan_first_mode;
        let swarm = self.parallel_swarm_mode;
        let bg_tx = self.bg_tx.clone();

        let (trace_tx, mut trace_rx) = mpsc::unbounded_channel();
        let bg_tx_trace = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace(step));
            }
        });

        self.tokio_handle.spawn(async move {
            let res = run_autonomous_v3_mission(
                &root, &idx_clone, &brief, &route, web, plan_only, swarm, trace_tx,
            )
            .await
            .map_err(|e| e.to_string());
            let _ = bg_tx.send(BgEvent::MissionDone(res));
        });
    }

    fn send_pty_command(&mut self, cmd: String, approved_override: bool) {
        let trimmed = cmd.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if self.pty_history.last().map(|s| s.as_str()) != Some(trimmed.as_str()) {
            self.pty_history.push(trimmed.clone());
        }
        self.pty_history_idx = None;

        let Some(pty) = &self.pty_session else {
            self.pty_status_notice = Some("ConPTY shell not active; click Restart Shell.".to_string());
            return;
        };

        match pty.send_command_checked(&trimmed, approved_override) {
            Ok(PolicyVerdict::RequireApproval { operation, reason }) if !approved_override => {
                self.pending_approvals.push(ApprovalItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    command: trimmed,
                    backend: if self.pty_use_wsl {
                        ShellBackend::Wsl
                    } else {
                        ShellBackend::PowerShell
                    },
                    operation,
                    reason: reason.clone(),
                    status: "pending".to_string(),
                });
                self.pty_status_notice = Some(format!("[APPROVAL REQUIRED] {}", reason));
            }
            Ok(_) => {
                self.pty_status_notice = None;
            }
            Err(err) => {
                self.pty_status_notice = Some(format!("[POLICY BLOCKED] {}", err));
            }
        }
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        if let Some(action) = self.tray.poll_action() {
            match action {
                TrayAction::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::OpenWorkspaceFolder => {
                    if let Some(dir) = pick_local_folder() {
                        self.reload_workspace(dir);
                    }
                }
                TrayAction::RunTests => {
                    self.active_view = NavView::PtyTerminal;
                    let cmd = if self.workspace_root.join("Cargo.toml").exists() {
                        "cargo test"
                    } else {
                        "npm test"
                    };
                    self.send_pty_command(cmd.to_string(), false);
                }
                TrayAction::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }

        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                BgEvent::MissionTrace(step) => self.live_trace.push(step),
                BgEvent::MissionDone(res) => {
                    self.is_running_mission = false;
                    self.audit_events = load_recent_audit_events(&self.workspace_root, 80);
                    match res {
                        Ok(outcome) => {
                            self.session_usage.accumulate(&outcome.total_usage);
                            if !outcome.edited_files.is_empty() {
                                apply_edits_preserving_baseline(&mut self.files, &outcome.edited_files);
                                if let Some(first) = outcome.edited_files.first() {
                                    self.active_diff_file_idx = self
                                        .files
                                        .iter()
                                        .position(|f| f.relative_path == first.path);
                                }
                            }
                            self.diagnostics_report = outcome.diagnostics.clone();
                            self.tasks = outcome.tasks.clone();
                            self.worktrees = list_worktrees(&self.workspace_root).unwrap_or_default();
                            self.last_mission = Some(outcome);
                            self.trigger_repo_index();
                        }
                        Err(e) => self.mission_error = Some(e),
                    }
                }
                BgEvent::DiagnosticsDone(rep) => {
                    self.is_running_diagnostics = false;
                    self.diagnostics_report = rep;
                }
                BgEvent::IndexBuilt(idx) => {
                    self.is_indexing = false;
                    self.repo_index = idx;
                }
                BgEvent::McpProbed(list) => {
                    self.is_probing_mcp = false;
                    self.mcp_statuses = list;
                }
                BgEvent::McpToolOutput(res) => {
                    self.mcp_test_output = Some(match res {
                        Ok(s) => s,
                        Err(e) => format!("ERROR: {}", e),
                    });
                }
                BgEvent::CloneDone(res) => {
                    self.is_cloning_repo = false;
                    match res {
                        Ok(dir) => {
                            self.clone_modal_open = false;
                            self.clone_url_input.clear();
                            self.reload_workspace(dir);
                        }
                        Err(e) => self.clone_error = Some(e),
                    }
                }
            }
        }
    }

    fn render_titlebar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("cf_v3_titlebar")
            .exact_height(40.0)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(10, 13, 19))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(96, 165, 250),
                        egui::RichText::new("CASTFORGE v3").strong(),
                    );
                    ui.label(
                        egui::RichText::new("Autonomous Agent Engine (Claude Code + Codex Upgrade)")
                            .small()
                            .color(egui::Color32::from_rgb(140, 149, 166)),
                    );
                    ui.separator();
                    ui.monospace(format!(
                        "{} · {}",
                        self.workspace_root
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "repo".to_string()),
                        self.branch
                    ));

                    if ui.button("Open Repo...").clicked() {
                        if let Some(dir) = pick_local_folder() {
                            self.reload_workspace(dir);
                        }
                    }
                    if ui.button("Clone HTTPS...").clicked() {
                        self.clone_modal_open = true;
                        self.clone_error = None;
                    }

                    let drag_space = ui.available_width() - 260.0;
                    if drag_space > 20.0 {
                        let rect = ui.allocate_space(egui::vec2(drag_space, 24.0)).1;
                        let resp = ui.interact(
                            rect,
                            ui.id().with("v3_drag"),
                            egui::Sense::click_and_drag(),
                        );
                        if resp.drag_started() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if resp.double_clicked() {
                            self.is_maximized = !self.is_maximized;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
                                self.is_maximized,
                            ));
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("X").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button(if self.is_maximized { "[]" } else { "[ ]" }).clicked() {
                            self.is_maximized = !self.is_maximized;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
                                self.is_maximized,
                            ));
                        }
                        if ui.button("_").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "${:.4} · {} files · {}",
                                self.session_usage.estimated_cost_usd,
                                self.repo_index.files.len(),
                                self.backdrop_label
                            ))
                            .small()
                            .color(egui::Color32::from_rgb(130, 145, 168)),
                        );
                    });
                });
            });
    }

    fn render_left_nav(&mut self, ctx: &egui::Context) {
        let modified_count = self.files.iter().filter(|f| f.is_modified()).count();
        let mcp_tool_count: usize = self.mcp_statuses.iter().map(|s| s.tools.len()).sum();

        egui::SidePanel::left("cf_v3_nav")
            .exact_width(188.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(13, 17, 24))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                let items = [
                    (NavView::MissionSwarm, "Mission Swarm".to_string()),
                    (NavView::PatchReview, format!("Patch Review ({})", modified_count)),
                    (NavView::PtyTerminal, "ConPTY Terminal".to_string()),
                    (
                        NavView::RepoIndex,
                        format!("Repo Index ({})", self.repo_index.files.len()),
                    ),
                    (NavView::McpServers, format!("MCP Tools ({})", mcp_tool_count)),
                    (NavView::Worktrees, format!("Worktrees ({})", self.worktrees.len())),
                    (
                        NavView::Checkpoints,
                        format!("Checkpoints ({})", self.checkpoints.len()),
                    ),
                    (NavView::ModelsVault, "Models & DPAPI Vault".to_string()),
                    (NavView::AuditLog, format!("Security Audit ({})", self.audit_events.len())),
                ];

                for (view, label) in items {
                    let active = self.active_view == view;
                    let btn = egui::Button::new(egui::RichText::new(label).color(if active {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_rgb(154, 166, 184)
                    }))
                    .fill(if active {
                        egui::Color32::from_rgb(30, 48, 82)
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .min_size(egui::vec2(168.0, 32.0));

                    if ui.add(btn).clicked() {
                        self.active_view = view;
                    }
                    ui.add_space(4.0);
                }

                ui.separator();
                ui.add_space(4.0);
                let diag_color = if self.diagnostics_report.error_count == 0 {
                    egui::Color32::from_rgb(74, 222, 128)
                } else {
                    egui::Color32::from_rgb(248, 113, 113)
                };
                ui.colored_label(
                    diag_color,
                    egui::RichText::new(format!(
                        "Compiler: {} err / {} warn",
                        self.diagnostics_report.error_count,
                        self.diagnostics_report.warning_count
                    ))
                    .small(),
                );
                if ui
                    .add_enabled(!self.is_running_diagnostics, egui::Button::new("Check Compiler"))
                    .clicked()
                {
                    self.trigger_diagnostics();
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Tokens: {}k in ({}k cached)",
                        self.session_usage.input_tokens / 1000,
                        self.session_usage.cached_input_tokens / 1000
                    ))
                    .small()
                    .color(egui::Color32::from_rgb(140, 149, 166)),
                );
            });
    }

    fn render_main_view(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(14, 17, 23))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| match self.active_view {
                NavView::MissionSwarm => self.view_mission_swarm(ui),
                NavView::PatchReview => self.view_patch_review(ui),
                NavView::PtyTerminal => self.view_pty_terminal(ui),
                NavView::RepoIndex => self.view_repo_index(ui),
                NavView::McpServers => self.view_mcp_servers(ui),
                NavView::Worktrees => self.view_worktrees(ui),
                NavView::Checkpoints => self.view_checkpoints(ui),
                NavView::ModelsVault => self.view_models_vault(ui),
                NavView::AuditLog => self.view_audit_log(ui),
            });
    }

    fn view_mission_swarm(&mut self, ui: &mut egui::Ui) {
        ui.heading("Autonomous Agent Swarm & Surgical Patching");
        ui.label(
            egui::RichText::new(
                "Native provider tool-calling + surgical edit_file diffs + parallel isolated Git worktrees + automatic self-healing compiler retries.",
            )
            .color(egui::Color32::from_rgb(148, 160, 178)),
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            let current = self.routes[self.selected_route_idx].display_name.clone();
            egui::ComboBox::from_label("Model")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (i, r) in self.routes.iter().enumerate() {
                        ui.selectable_value(&mut self.selected_route_idx, i, &r.display_name);
                    }
                });
            ui.checkbox(&mut self.parallel_swarm_mode, "Parallel Worktree Swarm");
            ui.checkbox(&mut self.plan_first_mode, "Plan First");
            ui.checkbox(&mut self.enable_web_grounding, "Live Web Grounding");
        });

        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::multiline(&mut self.mission_prompt)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text(
                    "Describe an engineering task (e.g., 'Refactor billing tax calculation, add edge-case unit tests, and ensure cargo test passes')...",
                ),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let label = if self.is_running_mission {
                "Agents Running..."
            } else if self.plan_first_mode {
                "Generate Worktree Plan"
            } else if self.parallel_swarm_mode {
                "Launch Parallel Swarm"
            } else {
                "Run Autonomous Agent"
            };
            if ui
                .add_enabled(!self.is_running_mission, egui::Button::new(label))
                .clicked()
            {
                self.trigger_mission();
            }
            if let Some(err) = &self.mission_error {
                ui.colored_label(egui::Color32::from_rgb(248, 113, 113), err);
            }
        });

        ui.separator();

        let mut jump_to_diff: Option<String> = None;
        let mut merge_wt_branch: Option<String> = None;

        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(outcome) = &self.last_mission {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("Mission Summary ({})", outcome.model_used));
                        ui.colored_label(
                            egui::Color32::from_rgb(74, 222, 128),
                            format!(
                                "{} edit(s) · {} MCP tool(s) · ${:.4}",
                                outcome.edited_files.len(),
                                outcome.mcp_tools_available,
                                outcome.total_usage.estimated_cost_usd
                            ),
                        );
                    });
                    ui.label(&outcome.architecture_summary);
                    for note in &outcome.verification_notes {
                        ui.label(
                            egui::RichText::new(format!("• {}", note))
                                .small()
                                .color(egui::Color32::from_rgb(160, 174, 192)),
                        );
                    }
                });
                ui.add_space(6.0);

                if !outcome.swarm_results.is_empty() {
                    ui.strong("Parallel Worktree Swarm Lanes");
                    for sr in &outcome.swarm_results {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                ui.strong(&sr.agent_name);
                                ui.monospace(&sr.worktree_branch);
                                ui.label(format!(
                                    "{} edit(s) · {}",
                                    sr.edited_files.len(),
                                    sr.diagnostics.raw_summary
                                ));
                                if !sr.worktree_branch.starts_with("local/")
                                    && ui.small_button("Merge (--no-ff)").clicked()
                                {
                                    merge_wt_branch = Some(sr.worktree_branch.clone());
                                }
                            });
                            ui.label(egui::RichText::new(&sr.summary).small());
                        });
                    }
                    ui.add_space(6.0);
                }
            }

            ui.strong(format!(
                "Live Multi-Agent Tool-Call Timeline ({} steps)",
                self.live_trace.len()
            ));
            for step in &self.live_trace {
                let color = match step.status.as_str() {
                    "done" => egui::Color32::from_rgb(74, 222, 128),
                    "error" => egui::Color32::from_rgb(248, 113, 113),
                    _ => egui::Color32::from_rgb(96, 165, 250),
                };
                let wt = step
                    .worktree_branch
                    .as_deref()
                    .map(|b| format!(" [{}]", b))
                    .unwrap_or_default();
                let header = format!(
                    "[{}] {}{} · T{} · {} — {}",
                    step.timestamp, step.agent_name, wt, step.turn, step.tool, step.summary
                );
                egui::CollapsingHeader::new(egui::RichText::new(header).small().color(color))
                    .id_salt(&step.id)
                    .show(ui, |ui| {
                        if let Some(fp) = &step.file_path {
                            if ui.small_button(format!("Inspect Diff: {}", fp)).clicked() {
                                jump_to_diff = Some(fp.clone());
                            }
                        }
                        if let Some(detail) = &step.detail {
                            ui.label(
                                egui::RichText::new(detail)
                                    .monospace()
                                    .small()
                                    .color(egui::Color32::from_rgb(198, 208, 222)),
                            );
                        }
                    });
            }
        });

        if let Some(fp) = jump_to_diff {
            if let Some(idx) = self.files.iter().position(|f| f.relative_path == fp) {
                self.active_diff_file_idx = Some(idx);
                self.selected_hunk_idx = 0;
                self.active_view = NavView::PatchReview;
            }
        }
        if let Some(branch) = merge_wt_branch {
            if let Ok((_, tl)) = create_checkpoint(
                &self.workspace_root,
                &format!("Before merge {}", branch),
                CheckpointTrigger::PreMerge,
                &self.files,
            ) {
                self.checkpoints = tl;
            }
            if merge_agent_worktree(&self.workspace_root, &branch).is_ok() {
                let root = self.workspace_root.clone();
                self.reload_workspace(root);
            }
        }
    }

    fn view_patch_review(&mut self, ui: &mut egui::Ui) {
        ui.heading("Surgical Per-Hunk Patch Reviewer");
        let modified_indices: Vec<usize> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.is_modified())
            .map(|(i, _)| i)
            .collect();

        if modified_indices.is_empty() {
            ui.label("No modified files pending review. Run an autonomous mission or swarm to generate surgical patches.");
            return;
        }

        if self
            .active_diff_file_idx
            .map(|i| !modified_indices.contains(&i))
            .unwrap_or(true)
        {
            self.active_diff_file_idx = Some(modified_indices[0]);
            self.selected_hunk_idx = 0;
        }

        ui.horizontal_wrapped(|ui| {
            for &idx in &modified_indices {
                let active = self.active_diff_file_idx == Some(idx);
                if ui
                    .selectable_label(active, &self.files[idx].relative_path)
                    .clicked()
                {
                    self.active_diff_file_idx = Some(idx);
                    self.selected_hunk_idx = 0;
                }
            }
        });
        ui.separator();

        let Some(idx) = self.active_diff_file_idx else {
            return;
        };
        let hunks = compute_diff_hunks(&self.files[idx].original_content, &self.files[idx].content);
        if hunks.is_empty() {
            ui.label("All hunks resolved for this file.");
            return;
        }
        if self.selected_hunk_idx >= hunks.len() {
            self.selected_hunk_idx = hunks.len() - 1;
        }

        ui.horizontal(|ui| {
            ui.strong(format!("Hunk {} of {}", self.selected_hunk_idx + 1, hunks.len()));
            if ui.small_button("Prev").clicked() && self.selected_hunk_idx > 0 {
                self.selected_hunk_idx -= 1;
            }
            if ui.small_button("Next").clicked() && self.selected_hunk_idx + 1 < hunks.len() {
                self.selected_hunk_idx += 1;
            }
            ui.separator();
            let hunk_id = hunks[self.selected_hunk_idx].id.clone();
            if ui.button("Accept Hunk").clicked() {
                let (next_o, next_m) = accept_diff_hunk(
                    &self.files[idx].original_content,
                    &self.files[idx].content,
                    &hunk_id,
                );
                self.files[idx].original_content = next_o;
                self.files[idx].content = next_m;
                let _ = write_confined_file(
                    &self.workspace_root,
                    &self.files[idx].relative_path,
                    &self.files[idx].content,
                );
            }
            if ui.button("Reject Hunk").clicked() {
                let next_m = reject_diff_hunk(
                    &self.files[idx].original_content,
                    &self.files[idx].content,
                    &hunk_id,
                );
                self.files[idx].content = next_m;
                let _ = write_confined_file(
                    &self.workspace_root,
                    &self.files[idx].relative_path,
                    &self.files[idx].content,
                );
                self.trigger_diagnostics();
            }
            if ui.button("Accept All").clicked() {
                self.files[idx].original_content = self.files[idx].content.clone();
            }
            if ui.button("Revert File").clicked() {
                self.files[idx].content = self.files[idx].original_content.clone();
                let _ = write_confined_file(
                    &self.workspace_root,
                    &self.files[idx].relative_path,
                    &self.files[idx].content,
                );
                self.trigger_diagnostics();
            }
        });
        ui.separator();

        egui::ScrollArea::vertical().show(ui, |ui| {
            for (h_idx, hunk) in hunks.iter().enumerate() {
                let focused = h_idx == self.selected_hunk_idx;
                ui.group(|ui| {
                    if ui
                        .selectable_label(
                            focused,
                            egui::RichText::new(format!("{}  {}", hunk.id, hunk.header)).monospace(),
                        )
                        .clicked()
                    {
                        self.selected_hunk_idx = h_idx;
                    }
                    for line in &hunk.lines {
                        let (pfx, color) = match line.kind {
                            HunkLineKind::Context => (" ", egui::Color32::from_rgb(176, 186, 200)),
                            HunkLineKind::Added => ("+", egui::Color32::from_rgb(74, 222, 128)),
                            HunkLineKind::Removed => ("-", egui::Color32::from_rgb(248, 113, 113)),
                        };
                        let ln = line
                            .new_line
                            .or(line.old_line)
                            .map(|n| format!("{:>4}", n))
                            .unwrap_or_else(|| "    ".to_string());
                        ui.label(
                            egui::RichText::new(format!("{} {} {}", ln, pfx, line.text))
                                .monospace()
                                .small()
                                .color(color),
                        );
                    }
                });
            }
        });
    }

    fn view_pty_terminal(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Persistent Interactive ConPTY Terminal");
            if let Some(pty) = &self.pty_session {
                ui.colored_label(egui::Color32::from_rgb(74, 222, 128), pty.shell_label());
            }
            ui.checkbox(&mut self.pty_use_wsl, "WSL Mode");
            if ui.button("Restart Shell").clicked() {
                self.restart_pty();
            }
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("Send Ctrl+C").color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(185, 28, 28)),
                )
                .clicked()
            {
                if let Some(pty) = &self.pty_session {
                    let _ = pty.send_ctrl_c();
                }
            }
        });

        if let Some(notice) = &self.pty_status_notice {
            ui.colored_label(egui::Color32::from_rgb(251, 191, 36), notice);
        }

        // Human-in-the-loop approval bar for gated commands (installs, deletes, git push)
        let mut approve_i: Option<usize> = None;
        let mut deny_i: Option<usize> = None;
        for (i, item) in self.pending_approvals.iter().enumerate() {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(egui::Color32::from_rgb(251, 191, 36), "APPROVAL REQUIRED:");
                    ui.monospace(&item.command);
                    if ui.small_button("Approve & Run").clicked() {
                        approve_i = Some(i);
                    }
                    if ui.small_button("Deny").clicked() {
                        deny_i = Some(i);
                    }
                });
            });
        }
        if let Some(i) = approve_i {
            let item = self.pending_approvals.remove(i);
            self.send_pty_command(item.command, true);
        } else if let Some(i) = deny_i {
            self.pending_approvals.remove(i);
        }

        ui.separator();

        // Live ANSI VT100 2D terminal screen rendered directly on GPU
        let screen_height = (ui.available_height() - 42.0).max(200.0);
        egui::Frame::new()
            .fill(egui::Color32::from_rgb(9, 12, 18))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(screen_height)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if let Some(pty) = &self.pty_session {
                            for row in pty.snapshot_rows() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    if row.spans.is_empty() {
                                        ui.monospace(" ");
                                    }
                                    for span in row.spans {
                                        let (r, g, b) = span.fg_rgb;
                                        ui.label(
                                            egui::RichText::new(span.text)
                                                .monospace()
                                                .color(egui::Color32::from_rgb(r, g, b)),
                                        );
                                    }
                                });
                            }
                        } else {
                            ui.label("PTY session unavailable.");
                        }
                    });
            });

        ui.horizontal(|ui| {
            ui.monospace(">");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.pty_command_input)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(ui.available_width() - 80.0)
                    .hint_text("Type shell command (persistent cd/env, ANSI colors, policy-gated)..."),
            );
            if resp.has_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) && !self.pty_history.is_empty() {
                    let next = match self.pty_history_idx {
                        None => self.pty_history.len() - 1,
                        Some(c) => c.saturating_sub(1),
                    };
                    self.pty_history_idx = Some(next);
                    self.pty_command_input = self.pty_history[next].clone();
                } else if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                    if let Some(c) = self.pty_history_idx {
                        if c + 1 < self.pty_history.len() {
                            self.pty_history_idx = Some(c + 1);
                            self.pty_command_input = self.pty_history[c + 1].clone();
                        } else {
                            self.pty_history_idx = None;
                            self.pty_command_input.clear();
                        }
                    }
                }
            }
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter || ui.button("Send").clicked() {
                let cmd = std::mem::take(&mut self.pty_command_input);
                self.send_pty_command(cmd, false);
                resp.request_focus();
            }
        });
    }

    fn view_repo_index(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Large-Repo BM25 + Merkle Index (50,000-File Scale)");
            if ui
                .add_enabled(!self.is_indexing, egui::Button::new("Incremental Re-Index"))
                .clicked()
            {
                self.trigger_repo_index();
            }
        });
        ui.monospace(format!(
            "Indexed: {} files · Duration: {}ms · Merkle Root: {:016x} · Secret files skipped: {}",
            self.repo_index.files.len(),
            self.repo_index.index_duration_ms,
            self.repo_index.merkle_root_hash,
            self.repo_index.skipped_secret_files
        ));
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("Test BM25 Query:");
            ui.add(
                egui::TextEdit::singleline(&mut self.index_query)
                    .desired_width(360.0)
                    .hint_text("e.g., auth middleware invoice billing..."),
            );
        });

        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.index_query.trim().is_empty() {
                for f in self.repo_index.files.iter().take(120) {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  ({} lines · {} symbols · hash {:08x})",
                            f.relative_path,
                            f.line_count,
                            f.symbols.len(),
                            f.content_hash as u32
                        ))
                        .monospace()
                        .small(),
                    );
                }
            } else {
                for hit in self.repo_index.query_bm25(&self.index_query, 30) {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                egui::Color32::from_rgb(96, 165, 250),
                                format!("{:.2}", hit.score),
                            );
                            ui.monospace(&hit.relative_path);
                            ui.label(format!("({} lines)", hit.line_count));
                        });
                        if !hit.matched_symbols.is_empty() {
                            ui.label(
                                egui::RichText::new(hit.matched_symbols.join("  |  "))
                                    .small()
                                    .color(egui::Color32::from_rgb(74, 222, 128)),
                            );
                        }
                    });
                }
            }
        });
    }

    fn view_mcp_servers(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Model Context Protocol (MCP) — Native stdio JSON-RPC 2.0");
            if ui
                .add_enabled(!self.is_probing_mcp, egui::Button::new("Probe MCP Servers"))
                .clicked()
            {
                self.trigger_mcp_probe();
            }
        });
        ui.label(
            egui::RichText::new(
                "Reads .castforge/mcp.json or .mcp.json (Claude Code compatible). Discovered tools are exposed automatically to the Autonomous Agent.",
            )
            .small()
            .color(egui::Color32::from_rgb(148, 160, 178)),
        );
        ui.separator();

        ui.group(|ui| {
            ui.strong("Register stdio MCP Server");
            ui.horizontal(|ui| {
                ui.label("Name:");
                ui.add(egui::TextEdit::singleline(&mut self.new_mcp_name).desired_width(110.0));
                ui.label("Command:");
                ui.add(egui::TextEdit::singleline(&mut self.new_mcp_cmd).desired_width(90.0));
                ui.label("Args:");
                ui.add(egui::TextEdit::singleline(&mut self.new_mcp_args).desired_width(280.0));
                if ui.button("Save & Probe").clicked() {
                    let mut cfg = load_mcp_config(&self.workspace_root);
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
                    if save_mcp_config(&self.workspace_root, &cfg).is_ok() {
                        self.trigger_mcp_probe();
                    }
                }
            });
        });

        ui.add_space(6.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            for s in &self.mcp_statuses {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&s.name);
                        ui.monospace(&s.command);
                        ui.colored_label(
                            if s.connected {
                                egui::Color32::from_rgb(74, 222, 128)
                            } else {
                                egui::Color32::from_rgb(248, 113, 113)
                            },
                            if s.connected {
                                format!("Connected ({} tools)", s.tools.len())
                            } else {
                                s.last_error.clone().unwrap_or_else(|| "Disconnected".to_string())
                            },
                        );
                    });
                    for t in &s.tools {
                        ui.horizontal(|ui| {
                            ui.monospace(&t.name);
                            ui.label(egui::RichText::new(&t.description).small());
                            if ui.small_button("Select").clicked() {
                                self.mcp_test_server = s.name.clone();
                                self.mcp_test_tool = t.name.clone();
                            }
                        });
                    }
                });
            }

            if !self.mcp_test_server.is_empty() && !self.mcp_test_tool.is_empty() {
                ui.separator();
                ui.strong(format!(
                    "Test Invoke {}::{}",
                    self.mcp_test_server, self.mcp_test_tool
                ));
                ui.add(
                    egui::TextEdit::singleline(&mut self.mcp_test_args_json)
                        .desired_width(420.0),
                );
                if ui.button("Run MCP Tool").clicked() {
                    let root = self.workspace_root.clone();
                    let srv = self.mcp_test_server.clone();
                    let tool = self.mcp_test_tool.clone();
                    let args_val: serde_json::Value =
                        serde_json::from_str(&self.mcp_test_args_json)
                            .unwrap_or_else(|_| serde_json::json!({}));
                    let tx = self.bg_tx.clone();
                    self.tokio_handle.spawn(async move {
                        let out = invoke_workspace_mcp_tool(&root, &srv, &tool, args_val)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(BgEvent::McpToolOutput(out));
                    });
                }
                if let Some(out) = &self.mcp_test_output {
                    ui.monospace(out);
                }
            }
        });
    }

    fn view_worktrees(&mut self, ui: &mut egui::Ui) {
        ui.heading("Parallel Git Worktrees & File Ownership Locks");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_worktree_branch).desired_width(220.0));
            if ui.button("Spawn Worktree").clicked() {
                let b = self.new_worktree_branch.clone();
                if create_agent_worktree(&self.workspace_root, &b, "Operator", Vec::new()).is_ok() {
                    self.worktrees = list_worktrees(&self.workspace_root).unwrap_or_default();
                }
            }
        });

        let assignments: Vec<(String, Vec<String>)> = self
            .tasks
            .iter()
            .map(|t| (t.title.clone(), t.owned_files.clone()))
            .collect();
        let conflicts = detect_file_lock_conflicts(&assignments);
        ui.colored_label(
            if conflicts.is_empty() {
                egui::Color32::from_rgb(74, 222, 128)
            } else {
                egui::Color32::from_rgb(248, 113, 113)
            },
            format!("Parallel File Ownership Conflicts: {}", conflicts.len()),
        );
        ui.separator();

        let mut merge_target: Option<String> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for wt in &self.worktrees {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&wt.branch);
                        ui.monospace(&wt.path);
                        if wt.branch != self.branch && wt.branch != "detached" {
                            if ui.small_button("Merge (--no-ff)").clicked() {
                                merge_target = Some(wt.branch.clone());
                            }
                        }
                    });
                });
            }
        });

        if let Some(b) = merge_target {
            if merge_agent_worktree(&self.workspace_root, &b).is_ok() {
                let root = self.workspace_root.clone();
                self.reload_workspace(root);
            }
        }
    }

    fn view_checkpoints(&mut self, ui: &mut egui::Ui) {
        ui.heading("Workspace Checkpoint Time-Machine");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.checkpoint_label_input)
                    .hint_text("Manual checkpoint label...")
                    .desired_width(280.0),
            );
            if ui.button("Save Checkpoint").clicked() {
                if let Ok((_, tl)) = create_checkpoint(
                    &self.workspace_root,
                    &self.checkpoint_label_input,
                    CheckpointTrigger::Manual,
                    &self.files,
                ) {
                    self.checkpoints = tl;
                    self.checkpoint_label_input.clear();
                }
            }
        });
        ui.separator();

        let mut restore_cp: Option<WorkspaceCheckpoint> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for cp in &self.checkpoints {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&cp.label);
                        ui.label(format!(
                            "{} · {} files · {}",
                            cp.trigger.label(),
                            cp.file_count,
                            cp.created_at
                        ));
                        if ui.button("Restore Workspace").clicked() {
                            restore_cp = Some(cp.clone());
                        }
                    });
                });
            }
        });

        if let Some(cp) = restore_cp {
            if let Ok(restored) = restore_checkpoint(&self.workspace_root, &cp) {
                self.files = restored;
                self.trigger_repo_index();
                self.trigger_diagnostics();
            }
        }
    }

    fn view_models_vault(&mut self, ui: &mut egui::Ui) {
        ui.heading("Multi-Provider Gateway & Windows Credential Manager (DPAPI)");
        if let Some(note) = &self.vault_notice {
            ui.colored_label(egui::Color32::from_rgb(74, 222, 128), note);
        }
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for status in self.vault_statuses.clone() {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&status.label);
                        ui.colored_label(
                            if status.configured {
                                egui::Color32::from_rgb(74, 222, 128)
                            } else {
                                egui::Color32::from_rgb(148, 160, 178)
                            },
                            if status.configured { "Stored in OS Vault" } else { "Not configured" },
                        );
                    });
                    let entry = self.vault_inputs.entry(status.provider).or_default();
                    let is_secret = status.provider != ProviderId::OllamaUrl;
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(entry)
                                .password(is_secret)
                                .desired_width(360.0)
                                .hint_text(if is_secret {
                                    "Enter API key (encrypted via OS DPAPI)..."
                                } else {
                                    "http://127.0.0.1:11434"
                                }),
                        );
                        if ui.button("Store").clicked() {
                            let val = entry.clone();
                            match store_secret(status.provider, &val) {
                                Ok(_) => {
                                    entry.clear();
                                    self.vault_statuses = inspect_vault_status();
                                    self.vault_notice =
                                        Some(format!("Stored {} in OS Vault.", status.label));
                                }
                                Err(e) => self.vault_notice = Some(e.to_string()),
                            }
                        }
                        if status.configured && ui.button("Clear").clicked() {
                            let _ = clear_secret(status.provider);
                            self.vault_statuses = inspect_vault_status();
                        }
                    });
                });
            }
        });
    }

    fn view_audit_log(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Security Audit Log (.castforge/audit.jsonl)");
            if ui.button("Refresh").clicked() {
                self.audit_events = load_recent_audit_events(&self.workspace_root, 80);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for ev in &self.audit_events {
                let color = match ev.risk {
                    RiskTier::Blocked => egui::Color32::from_rgb(248, 113, 113),
                    RiskTier::ExternalSideEffect => egui::Color32::from_rgb(251, 191, 36),
                    RiskTier::WorkspaceWrite => egui::Color32::from_rgb(96, 165, 250),
                    RiskTier::ReadOnly => egui::Color32::from_rgb(74, 222, 128),
                };
                ui.label(
                    egui::RichText::new(format!(
                        "[{}] {} · {} ({}) -> {} — {}",
                        ev.timestamp, ev.actor, ev.action, ev.status, ev.target, ev.detail
                    ))
                    .monospace()
                    .small()
                    .color(color),
                );
            }
        });
    }

    fn render_clone_modal(&mut self, ctx: &egui::Context) {
        if !self.clone_modal_open {
            return;
        }
        let mut open = self.clone_modal_open;
        egui::Window::new("Clone Public HTTPS Git Repository")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Shallow clones a public https:// repository (SSRF-validated).");
                ui.add(
                    egui::TextEdit::singleline(&mut self.clone_url_input)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://github.com/owner/repo.git"),
                );
                if let Some(err) = &self.clone_error {
                    ui.colored_label(egui::Color32::from_rgb(248, 113, 113), err);
                }
                if ui
                    .add_enabled(!self.is_cloning_repo, egui::Button::new("Clone & Open"))
                    .clicked()
                {
                    let url = self.clone_url_input.trim().to_string();
                    if !url.is_empty() {
                        self.is_cloning_repo = true;
                        self.clone_error = None;
                        let dest = self
                            .workspace_root
                            .parent()
                            .unwrap_or(&self.workspace_root)
                            .to_path_buf();
                        let tx = self.bg_tx.clone();
                        self.tokio_handle.spawn_blocking(move || {
                            let res = clone_public_repo(&url, &dest).map_err(|e| e.to_string());
                            let _ = tx.send(BgEvent::CloneDone(res));
                        });
                    }
                }
            });
        self.clone_modal_open = open;
    }
}

impl eframe::App for CastforgeNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events(ctx);
        self.render_titlebar(ctx);
        self.render_left_nav(ctx);
        self.render_main_view(ctx);
        self.render_clone_modal(ctx);

        // Keep ConPTY screen and active background agent timelines fresh at ~16fps while active
        if self.active_view == NavView::PtyTerminal
            || self.is_running_mission
            || self.is_indexing
            || self.is_running_diagnostics
            || self.is_probing_mcp
            || self.is_cloning_repo
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
}

fn apply_obsidian_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = egui::Color32::from_rgb(25, 25, 24);
    visuals.panel_fill = egui::Color32::from_rgb(20, 20, 19);
    visuals.extreme_bg_color = egui::Color32::from_rgb(16, 16, 15);
    visuals.selection.bg_fill = egui::Color32::from_rgb(37, 99, 235);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(34, 34, 32);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(47, 47, 44);
    visuals.widgets.noninteractive.bg_stroke.color = egui::Color32::from_rgb(47, 47, 44);
    ctx.set_visuals(visuals);
}
