use crate::engine::autonomous_agent::{
    apply_edits_preserving_baseline, run_inline_code_edit, run_self_healing_mission,
    AgentTraceStep, AutonomousMissionOutcome, InlineEditOutcome,
};
use crate::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
    WorkspaceCheckpoint,
};
use crate::engine::credentials::{
    clear_secret, inspect_vault_status, store_secret, ProviderId, VaultStatus,
};
use crate::engine::diagnostics::{
    run_workspace_diagnostics, CompilerDiagnostic, DiagnosticSeverity, DiagnosticsReport,
};
use crate::engine::diff_hunks::{
    accept_diff_hunk, compute_diff_hunks, reject_diff_hunk, HunkLineKind,
};
use crate::engine::git_worktree::{
    clone_public_repo, create_agent_worktree, current_branch, detect_file_lock_conflicts,
    list_worktrees, merge_agent_worktree, GitWorktreeInfo,
};
use crate::engine::llm_router::{default_model_routes, ModelRoute, PlannedAgentTask};
use crate::engine::sandbox::{
    evaluate_command_policy, spawn_streaming_workspace_command, ApprovalItem, PolicyVerdict,
    RunningProcessHandle, ShellBackend, TerminalStreamEvent,
};
use crate::engine::search::{extract_symbols, fuzzy_filter_files, search_workspace};
use crate::engine::web_search::{search_live_web, WebSearchResponse};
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
enum ActivePanel {
    Explorer,
    SearchSymbols,
    Worktrees,
    WebSearch,
    ModelsVault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorViewMode {
    Code,
    Diff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Terminal,
    Problems,
    Approvals,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightTab {
    Composer,
    Checkpoints,
}

enum BgEvent {
    MissionTrace(AgentTraceStep),
    MissionDone(Result<AutonomousMissionOutcome, String>),
    InlineEditDone(Result<InlineEditOutcome, String>),
    DiagnosticsDone(DiagnosticsReport),
    WebSearchDone(Result<WebSearchResponse, String>),
    CloneDone(Result<PathBuf, String>),
    TerminalEvent(TerminalStreamEvent),
}

pub struct CastforgeNativeApp {
    tokio_handle: Handle,
    tray: WindowsTrayHandle,
    backdrop_label: &'static str,

    workspace_root: PathBuf,
    branch: String,
    files: Vec<WorkspaceFile>,
    worktrees: Vec<GitWorktreeInfo>,
    active_file_idx: Option<usize>,
    highlighted_line: Option<usize>,

    // Layout toggles (VS Code shortcuts Ctrl+B, Ctrl+J)
    active_panel: ActivePanel,
    show_sidebar: bool,
    show_bottom_panel: bool,
    bottom_tab: BottomTab,
    right_tab: RightTab,
    editor_mode: EditorViewMode,
    selected_hunk_idx: usize,
    is_maximized: bool,

    // Floating Ctrl+K Inline AI Edit
    inline_edit_open: bool,
    inline_prompt: String,
    inline_start_line: String,
    inline_end_line: String,
    is_running_inline: bool,
    inline_status: Option<String>,

    // Global Ctrl+P Command Palette
    palette_open: bool,
    palette_query: String,

    // Clone Public HTTPS Git Repo Modal
    clone_modal_open: bool,
    clone_url_input: String,
    is_cloning_repo: bool,
    clone_error: Option<String>,

    // Search & Symbols
    search_query: String,

    // Real Multi-Language Diagnostics
    diagnostics_report: DiagnosticsReport,
    is_running_diagnostics: bool,

    // Streaming Terminal, Command History & Policy Approval Queue
    shell_backend: ShellBackend,
    terminal_input: String,
    terminal_history: Vec<String>,
    history_cursor: Option<usize>,
    terminal_lines: Vec<(bool, String)>,
    running_process: Option<RunningProcessHandle>,
    pending_approvals: Vec<ApprovalItem>,

    // Autonomous Composer, Live Tool Timeline & Checkpoints
    composer_prompt: String,
    enable_web_grounding: bool,
    plan_first_mode: bool,
    is_running_mission: bool,
    mission_error: Option<String>,
    live_trace: Vec<AgentTraceStep>,
    last_mission: Option<AutonomousMissionOutcome>,
    tasks: Vec<PlannedAgentTask>,
    new_worktree_branch: String,
    checkpoints: Vec<WorkspaceCheckpoint>,
    checkpoint_label_input: String,

    // Model Router & Windows Credential Manager (DPAPI)
    routes: Vec<ModelRoute>,
    selected_route_idx: usize,
    vault_statuses: Vec<VaultStatus>,
    vault_inputs: HashMap<ProviderId, String>,
    vault_notice: Option<String>,

    // Live Web Search
    web_query: String,
    web_url: String,
    is_searching_web: bool,
    web_results: Vec<WebSearchResponse>,
    web_error: Option<String>,

    // Async non-blocking channel from Tokio workers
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
        let active_file_idx = if files.is_empty() { None } else { Some(0) };

        let (bg_tx, bg_rx) = mpsc::unbounded_channel();

        let mut app = Self {
            tokio_handle,
            tray,
            backdrop_label,
            workspace_root,
            branch,
            files,
            worktrees,
            active_file_idx,
            highlighted_line: None,
            active_panel: ActivePanel::Explorer,
            show_sidebar: true,
            show_bottom_panel: true,
            bottom_tab: BottomTab::Terminal,
            right_tab: RightTab::Composer,
            editor_mode: EditorViewMode::Code,
            selected_hunk_idx: 0,
            is_maximized: false,
            inline_edit_open: false,
            inline_prompt: String::new(),
            inline_start_line: String::new(),
            inline_end_line: String::new(),
            is_running_inline: false,
            inline_status: None,
            palette_open: false,
            palette_query: String::new(),
            clone_modal_open: false,
            clone_url_input: String::new(),
            is_cloning_repo: false,
            clone_error: None,
            search_query: String::new(),
            diagnostics_report: DiagnosticsReport {
                tool_used: "auto".to_string(),
                error_count: 0,
                warning_count: 0,
                diagnostics: Vec::new(),
                raw_summary: "Press Ctrl+S or click Check Compiler to run real diagnostics.".to_string(),
            },
            is_running_diagnostics: false,
            shell_backend: ShellBackend::PowerShell,
            terminal_input: String::new(),
            terminal_history: Vec::new(),
            history_cursor: None,
            terminal_lines: vec![(
                false,
                "Castforge Native v2 (100% Pure Rust GPU IDE · Zero Web). Shortcuts: Ctrl+K Inline AI · Ctrl+P Palette · Ctrl+B Sidebar · Ctrl+J Terminal · Ctrl+S Save+Check."
                    .to_string(),
            )],
            running_process: None,
            pending_approvals: Vec::new(),
            composer_prompt: String::new(),
            enable_web_grounding: true,
            plan_first_mode: false,
            is_running_mission: false,
            mission_error: None,
            live_trace: Vec::new(),
            last_mission: None,
            tasks: Vec::new(),
            new_worktree_branch: "wt/agent-feature".to_string(),
            checkpoints,
            checkpoint_label_input: String::new(),
            routes: default_model_routes(),
            selected_route_idx: 0,
            vault_statuses: inspect_vault_status(),
            vault_inputs: HashMap::new(),
            vault_notice: None,
            web_query: String::new(),
            web_url: String::new(),
            is_searching_web: false,
            web_results: Vec::new(),
            web_error: None,
            bg_tx,
            bg_rx,
        };

        app.trigger_diagnostics();
        app
    }

    fn reload_workspace(&mut self, new_root: PathBuf) {
        self.workspace_root = new_root;
        self.branch = current_branch(&self.workspace_root);
        self.files = load_workspace_from_disk(&self.workspace_root).unwrap_or_default();
        self.worktrees = list_worktrees(&self.workspace_root).unwrap_or_default();
        self.checkpoints = load_checkpoints(&self.workspace_root);
        self.active_file_idx = if self.files.is_empty() { None } else { Some(0) };
        self.highlighted_line = None;
        self.selected_hunk_idx = 0;
        self.terminal_lines.push((
            false,
            format!(
                "Opened local workspace: {} ({} files indexed)",
                self.workspace_root.display(),
                self.files.len()
            ),
        ));
        self.trigger_diagnostics();
    }

    fn open_file_by_path(&mut self, path: &str, line: Option<usize>, prefer_diff: bool) {
        let normalized = path.replace('\\', "/");
        if let Some(idx) = self.files.iter().position(|f| {
            f.relative_path == normalized
                || f.relative_path.ends_with(&normalized)
                || normalized.ends_with(&f.relative_path)
        }) {
            self.active_file_idx = Some(idx);
            self.highlighted_line = line;
            self.selected_hunk_idx = 0;
            if prefer_diff && self.files[idx].is_modified() {
                self.editor_mode = EditorViewMode::Diff;
            } else if line.is_some() {
                self.editor_mode = EditorViewMode::Code;
            }
        }
    }

    fn save_active_file_and_check(&mut self) {
        if let Some(idx) = self.active_file_idx {
            if let Some(f) = self.files.get(idx) {
                match write_confined_file(&self.workspace_root, &f.relative_path, &f.content) {
                    Ok(_) => {
                        self.terminal_lines
                            .push((false, format!("[SAVED] {}", f.relative_path)));
                        self.trigger_diagnostics();
                    }
                    Err(e) => {
                        self.terminal_lines
                            .push((true, format!("[SAVE BLOCKED] {}", e)));
                    }
                }
            }
        }
    }

    fn create_manual_checkpoint(&mut self, trigger: CheckpointTrigger, custom_label: Option<&str>) {
        let label = custom_label.unwrap_or(&self.checkpoint_label_input);
        match create_checkpoint(&self.workspace_root, label, trigger, &self.files) {
            Ok((cp, timeline)) => {
                self.checkpoints = timeline;
                self.checkpoint_label_input.clear();
                self.terminal_lines.push((
                    false,
                    format!(
                        "[CHECKPOINT] Saved '{}' ({} files) at {}",
                        cp.label, cp.file_count, cp.created_at
                    ),
                ));
            }
            Err(err) => {
                self.terminal_lines
                    .push((true, format!("[CHECKPOINT ERROR] {}", err)));
            }
        }
    }

    fn trigger_diagnostics(&mut self) {
        if self.is_running_diagnostics {
            return;
        }
        self.is_running_diagnostics = true;
        let root = self.workspace_root.clone();
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn_blocking(move || {
            let report = run_workspace_diagnostics(&root);
            let _ = tx.send(BgEvent::DiagnosticsDone(report));
        });
    }

    fn run_terminal_command(&mut self, command: String, approved_override: bool) {
        let trimmed = command.trim().to_string();
        if trimmed.is_empty() {
            return;
        }

        if self.terminal_history.last().map(|s| s.as_str()) != Some(trimmed.as_str()) {
            self.terminal_history.push(trimmed.clone());
        }
        self.history_cursor = None;
        self.terminal_lines.push((false, format!("$ {}", trimmed)));

        let verdict = evaluate_command_policy(&trimmed);
        match verdict {
            PolicyVerdict::Deny { reason } => {
                self.terminal_lines
                    .push((true, format!("[POLICY BLOCKED] {}", reason)));
                return;
            }
            PolicyVerdict::RequireApproval { operation, reason } if !approved_override => {
                self.pending_approvals.push(ApprovalItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    command: trimmed,
                    backend: self.shell_backend,
                    operation,
                    reason: reason.clone(),
                    status: "pending".to_string(),
                });
                self.terminal_lines
                    .push((true, format!("[APPROVAL REQUIRED] {}", reason)));
                self.bottom_tab = BottomTab::Approvals;
                return;
            }
            _ => {}
        }

        if let Some(mut prev) = self.running_process.take() {
            prev.stop();
        }

        let (stream_tx, mut stream_rx) = mpsc::unbounded_channel();
        let bg_tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(ev) = stream_rx.recv().await {
                let _ = bg_tx.send(BgEvent::TerminalEvent(ev));
            }
        });

        let handle = spawn_streaming_workspace_command(
            &self.tokio_handle,
            self.workspace_root.clone(),
            trimmed,
            self.shell_backend,
            stream_tx,
        );
        self.running_process = Some(handle);
        self.bottom_tab = BottomTab::Terminal;
    }

    fn trigger_autonomous_mission(&mut self) {
        let brief = self.composer_prompt.trim().to_string();
        if brief.len() < 4 || self.is_running_mission {
            return;
        }

        // Automatically snapshot workspace before any agent edits disk
        if !self.plan_first_mode {
            self.create_manual_checkpoint(
                CheckpointTrigger::PreMission,
                Some(&format!("Before: {}", brief.chars().take(36).collect::<String>())),
            );
        }

        self.composer_prompt.clear();
        self.mission_error = None;
        self.live_trace.clear();
        self.is_running_mission = true;

        let root = self.workspace_root.clone();
        let route = self.routes[self.selected_route_idx].clone();
        let web = self.enable_web_grounding;
        let plan_only = self.plan_first_mode;
        let bg_tx = self.bg_tx.clone();

        let (trace_tx, mut trace_rx) = mpsc::unbounded_channel();
        let bg_tx_trace = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace(step));
            }
        });

        self.tokio_handle.spawn(async move {
            let result =
                run_self_healing_mission(&root, &brief, &route, web, plan_only, trace_tx)
                    .await
                    .map_err(|e| e.to_string());
            let _ = bg_tx.send(BgEvent::MissionDone(result));
        });
    }

    fn trigger_inline_edit(&mut self) {
        let Some(idx) = self.active_file_idx else {
            self.inline_status = Some("Open a file first to run Ctrl+K inline edit.".to_string());
            return;
        };
        let prompt = self.inline_prompt.trim().to_string();
        if prompt.is_empty() || self.is_running_inline {
            return;
        }

        let file_path = self.files[idx].relative_path.clone();
        let file_content = self.files[idx].content.clone();
        let start = self.inline_start_line.trim().parse::<usize>().ok();
        let end = self.inline_end_line.trim().parse::<usize>().ok();
        let range = match (start, end) {
            (Some(s), Some(e)) if s > 0 && e >= s => Some((s, e)),
            _ => None,
        };

        self.create_manual_checkpoint(
            CheckpointTrigger::PreInlineEdit,
            Some(&format!("Ctrl+K {}", file_path)),
        );

        self.is_running_inline = true;
        self.inline_status = Some("Synthesizing inline edit...".to_string());
        let root = self.workspace_root.clone();
        let route = self.routes[self.selected_route_idx].clone();
        let tx = self.bg_tx.clone();

        self.tokio_handle.spawn(async move {
            let res =
                run_inline_code_edit(&root, &file_path, &file_content, &prompt, range, &route)
                    .await
                    .map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::InlineEditDone(res));
        });
    }

    fn trigger_clone_repo(&mut self) {
        let url = self.clone_url_input.trim().to_string();
        if url.is_empty() || self.is_cloning_repo {
            return;
        }
        self.is_cloning_repo = true;
        self.clone_error = None;
        let dest_parent = self
            .workspace_root
            .parent()
            .unwrap_or(&self.workspace_root)
            .to_path_buf();
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn_blocking(move || {
            let res = clone_public_repo(&url, &dest_parent).map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::CloneDone(res));
        });
    }

    fn trigger_web_search(&mut self) {
        let q = self.web_query.trim().to_string();
        if q.len() < 2 || self.is_searching_web {
            return;
        }
        let opt_url = if self.web_url.trim().is_empty() {
            None
        } else {
            Some(self.web_url.trim().to_string())
        };
        self.is_searching_web = true;
        self.web_error = None;
        let tx = self.bg_tx.clone();

        self.tokio_handle.spawn(async move {
            let res = search_live_web(&q, opt_url.as_deref())
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::WebSearchDone(res));
        });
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
                    let cmd = if self.workspace_root.join("Cargo.toml").exists() {
                        "cargo test"
                    } else {
                        "npm test"
                    };
                    self.run_terminal_command(cmd.to_string(), false);
                }
                TrayAction::Quit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        while let Ok(event) = self.bg_rx.try_recv() {
            match event {
                BgEvent::MissionTrace(step) => {
                    self.live_trace.push(step);
                }
                BgEvent::MissionDone(result) => {
                    self.is_running_mission = false;
                    match result {
                        Ok(outcome) => {
                            if !outcome.edited_files.is_empty() {
                                apply_edits_preserving_baseline(&mut self.files, &outcome.edited_files);
                                if let Some(first) = outcome.edited_files.first() {
                                    self.open_file_by_path(&first.path, None, true);
                                }
                            }
                            self.diagnostics_report = outcome.diagnostics.clone();
                            self.tasks = outcome.tasks.clone();
                            self.terminal_lines.push((
                                false,
                                format!(
                                    "[AGENT COMPLETE] {} — {} file(s) modified, {} self-heal attempt(s), {}",
                                    outcome.model_used,
                                    outcome.edited_files.len(),
                                    outcome.self_heal_attempts,
                                    outcome.diagnostics.raw_summary
                                ),
                            ));
                            self.last_mission = Some(outcome);
                        }
                        Err(err) => {
                            self.mission_error = Some(err.clone());
                            self.terminal_lines
                                .push((true, format!("[AGENT ERROR] {}", err)));
                        }
                    }
                }
                BgEvent::InlineEditDone(result) => {
                    self.is_running_inline = false;
                    match result {
                        Ok(edit) => {
                            if let Some(f) = self
                                .files
                                .iter_mut()
                                .find(|f| f.relative_path == edit.file_path)
                            {
                                f.content = edit.updated_content;
                                f.owner_agent = Some(format!("Ctrl+K ({})", edit.model_used));
                            }
                            self.diagnostics_report.diagnostics = edit.diagnostics.clone();
                            self.diagnostics_report.error_count = edit
                                .diagnostics
                                .iter()
                                .filter(|d| d.severity == DiagnosticSeverity::Error)
                                .count();
                            self.inline_status = Some(format!("Done: {}", edit.summary));
                            self.inline_prompt.clear();
                            self.inline_edit_open = false;
                            self.editor_mode = EditorViewMode::Diff;
                            self.selected_hunk_idx = 0;
                            self.terminal_lines.push((
                                false,
                                format!("[CTRL+K INLINE] {} — {}", edit.file_path, edit.summary),
                            ));
                        }
                        Err(err) => {
                            self.inline_status = Some(format!("Error: {}", err));
                        }
                    }
                }
                BgEvent::DiagnosticsDone(report) => {
                    self.is_running_diagnostics = false;
                    self.diagnostics_report = report;
                }
                BgEvent::WebSearchDone(result) => {
                    self.is_searching_web = false;
                    match result {
                        Ok(res) => self.web_results.insert(0, res),
                        Err(err) => self.web_error = Some(err),
                    }
                }
                BgEvent::CloneDone(result) => {
                    self.is_cloning_repo = false;
                    match result {
                        Ok(cloned_dir) => {
                            self.clone_modal_open = false;
                            self.clone_url_input.clear();
                            self.reload_workspace(cloned_dir);
                        }
                        Err(err) => {
                            self.clone_error = Some(err);
                        }
                    }
                }
                BgEvent::TerminalEvent(ev) => match ev {
                    TerminalStreamEvent::Line { is_stderr, text } => {
                        self.terminal_lines.push((is_stderr, text));
                    }
                    TerminalStreamEvent::Exit { exit_code, killed } => {
                        self.running_process = None;
                        if !killed {
                            self.terminal_lines
                                .push((exit_code != 0, format!("[exit {}]", exit_code)));
                        }
                    }
                },
            }
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        let mut save_triggered = false;
        ctx.input(|i| {
            let cmd = i.modifiers.command;
            if cmd && i.key_pressed(egui::Key::K) {
                self.inline_edit_open = !self.inline_edit_open;
                self.palette_open = false;
            }
            if cmd && i.key_pressed(egui::Key::P) {
                self.palette_open = !self.palette_open;
                self.inline_edit_open = false;
            }
            if cmd && i.key_pressed(egui::Key::B) {
                self.show_sidebar = !self.show_sidebar;
            }
            if cmd && i.key_pressed(egui::Key::J) {
                self.show_bottom_panel = !self.show_bottom_panel;
            }
            if cmd && i.key_pressed(egui::Key::S) {
                save_triggered = true;
            }
            if i.key_pressed(egui::Key::Escape) {
                self.inline_edit_open = false;
                self.palette_open = false;
                self.clone_modal_open = false;
            }
        });

        if save_triggered {
            self.save_active_file_and_check();
        }
    }

    fn render_titlebar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("castforge_titlebar")
            .exact_height(38.0)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(11, 14, 20))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(96, 165, 250),
                        egui::RichText::new("CASTFORGE NATIVE v2").strong(),
                    );
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  |  {}",
                            self.workspace_root
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "workspace".to_string()),
                            self.branch
                        ))
                        .color(egui::Color32::from_rgb(200, 207, 217)),
                    );

                    if ui.button("Open Folder...").clicked() {
                        if let Some(dir) = pick_local_folder() {
                            self.reload_workspace(dir);
                        }
                    }
                    if ui.button("Clone Git Repo...").clicked() {
                        self.clone_modal_open = true;
                        self.clone_error = None;
                    }
                    if ui.button("Ctrl+P Palette").clicked() {
                        self.palette_open = !self.palette_open;
                    }
                    if ui.button("Ctrl+K Inline AI").clicked() {
                        self.inline_edit_open = !self.inline_edit_open;
                    }

                    // Drag blank area to move frameless Windows 11 window
                    let drag_space = ui.available_width() - 250.0;
                    if drag_space > 24.0 {
                        let rect = ui.allocate_space(egui::vec2(drag_space, 24.0)).1;
                        let resp = ui.interact(
                            rect,
                            ui.id().with("titlebar_drag"),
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
                        if ui.button("X").on_hover_text("Close").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui
                            .button(if self.is_maximized { "[]" } else { "[ ]" })
                            .on_hover_text("Maximize / Restore")
                            .clicked()
                        {
                            self.is_maximized = !self.is_maximized;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
                                self.is_maximized,
                            ));
                        }
                        if ui.button("_").on_hover_text("Minimize").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        ui.label(
                            egui::RichText::new(format!("Pure Rust · {}", self.backdrop_label))
                                .small()
                                .color(egui::Color32::from_rgb(126, 138, 158)),
                        );
                    });
                });
            });
    }

    fn render_activity_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("castforge_rail")
            .exact_width(142.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(13, 17, 24))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    let nav_items = [
                        (ActivePanel::Explorer, "Explorer"),
                        (ActivePanel::SearchSymbols, "Search & Symbols"),
                        (ActivePanel::Worktrees, "Git Worktrees"),
                        (ActivePanel::WebSearch, "Web Research"),
                        (ActivePanel::ModelsVault, "Models & Vault"),
                    ];
                    for (panel, label) in nav_items {
                        let active = self.active_panel == panel;
                        let btn = egui::Button::new(egui::RichText::new(label).color(if active {
                            egui::Color32::WHITE
                        } else {
                            egui::Color32::from_rgb(148, 160, 178)
                        }))
                        .fill(if active {
                            egui::Color32::from_rgb(30, 48, 82)
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .min_size(egui::vec2(126.0, 30.0));

                        if ui.add(btn).clicked() {
                            self.active_panel = panel;
                            self.show_sidebar = true;
                        }
                        ui.add_space(4.0);
                    }

                    ui.separator();
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!("Files: {}", self.files.len()))
                            .small()
                            .color(egui::Color32::from_rgb(140, 149, 166)),
                    );
                    let err_color = if self.diagnostics_report.error_count > 0 {
                        egui::Color32::from_rgb(248, 113, 113)
                    } else {
                        egui::Color32::from_rgb(74, 222, 128)
                    };
                    ui.colored_label(
                        err_color,
                        egui::RichText::new(format!(
                            "Errors: {} · Warn: {}",
                            self.diagnostics_report.error_count,
                            self.diagnostics_report.warning_count
                        ))
                        .small(),
                    );
                    ui.label(
                        egui::RichText::new(format!("Checkpoints: {}", self.checkpoints.len()))
                            .small()
                            .color(egui::Color32::from_rgb(140, 149, 166)),
                    );
                });
            });
    }

    fn render_left_sidebar(&mut self, ctx: &egui::Context) {
        if !self.show_sidebar {
            return;
        }
        egui::SidePanel::left("castforge_sidebar")
            .default_width(250.0)
            .min_width(190.0)
            .max_width(420.0)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(16, 20, 29))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| match self.active_panel {
                ActivePanel::Explorer => {
                    ui.horizontal(|ui| {
                        ui.strong("WORKSPACE FILES");
                        if ui.small_button("Refresh").clicked() {
                            let root = self.workspace_root.clone();
                            self.reload_workspace(root);
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (idx, file) in self.files.iter().enumerate() {
                            let selected = self.active_file_idx == Some(idx);
                            let mut label = file.relative_path.clone();
                            if file.is_modified() {
                                label = format!("M  {}", label);
                            }
                            if ui.selectable_label(selected, label).clicked() {
                                self.active_file_idx = Some(idx);
                                self.highlighted_line = None;
                                self.selected_hunk_idx = 0;
                            }
                        }
                    });
                }
                ActivePanel::SearchSymbols => {
                    ui.strong("RIPGREP & SYMBOLS");
                    ui.separator();
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .hint_text("Search code or symbols..."),
                    );
                    ui.add_space(6.0);

                    let mut jump_target: Option<(String, usize)> = None;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if !self.search_query.trim().is_empty() {
                            let hits = search_workspace(&self.files, &self.search_query, 40);
                            ui.label(
                                egui::RichText::new(format!("{} text match(es)", hits.len()))
                                    .small()
                                    .color(egui::Color32::from_rgb(147, 197, 253)),
                            );
                            for hit in hits {
                                let label =
                                    format!("{}:{}  {}", hit.file, hit.line, hit.preview);
                                if ui.selectable_label(false, label).clicked() {
                                    jump_target = Some((hit.file, hit.line));
                                }
                            }
                            ui.separator();
                        }

                        let symbols = extract_symbols(&self.files);
                        let q = self.search_query.trim().to_lowercase();
                        ui.label(
                            egui::RichText::new("Workspace Symbols")
                                .small()
                                .color(egui::Color32::from_rgb(148, 160, 178)),
                        );
                        for sym in symbols
                            .into_iter()
                            .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q))
                            .take(60)
                        {
                            let txt = format!("[{}] {}  ({}:{})", sym.kind, sym.name, sym.file, sym.line);
                            if ui.selectable_label(false, txt).clicked() {
                                jump_target = Some((sym.file, sym.line));
                            }
                        }
                    });

                    if let Some((file, line)) = jump_target {
                        self.open_file_by_path(&file, Some(line), false);
                    }
                }
                ActivePanel::Worktrees => {
                    ui.strong("GIT WORKTREE ISOLATION");
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_worktree_branch)
                                .desired_width(140.0),
                        );
                        if ui.button("Spawn").clicked() {
                            let b = self.new_worktree_branch.clone();
                            match create_agent_worktree(
                                &self.workspace_root,
                                &b,
                                "Specialist Agent",
                                Vec::new(),
                            ) {
                                Ok(wt) => {
                                    self.terminal_lines.push((
                                        false,
                                        format!("[WORKTREE] Created {} at {}", wt.branch, wt.path),
                                    ));
                                    self.worktrees =
                                        list_worktrees(&self.workspace_root).unwrap_or_default();
                                }
                                Err(err) => {
                                    self.terminal_lines
                                        .push((true, format!("[WORKTREE ERROR] {}", err)));
                                }
                            }
                        }
                    });

                    let assignments: Vec<(String, Vec<String>)> = self
                        .tasks
                        .iter()
                        .map(|t| (t.title.clone(), t.owned_files.clone()))
                        .collect();
                    let conflicts = detect_file_lock_conflicts(&assignments);
                    if conflicts.is_empty() {
                        ui.colored_label(
                            egui::Color32::from_rgb(74, 222, 128),
                            "File ownership locks: 0 conflicts",
                        );
                    } else {
                        for c in conflicts {
                            ui.colored_label(
                                egui::Color32::from_rgb(248, 113, 113),
                                format!("Conflict: {} ({:?})", c.file_path, c.agents),
                            );
                        }
                    }

                    ui.separator();
                    let mut merge_branch: Option<String> = None;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for wt in &self.worktrees {
                            ui.group(|ui| {
                                ui.strong(&wt.branch);
                                ui.label(
                                    egui::RichText::new(&wt.path)
                                        .small()
                                        .color(egui::Color32::from_rgb(140, 149, 166)),
                                );
                                if wt.branch != self.branch && wt.branch != "detached" {
                                    if ui.small_button("Merge (--no-ff)").clicked() {
                                        merge_branch = Some(wt.branch.clone());
                                    }
                                }
                            });
                        }
                    });
                    if let Some(branch) = merge_branch {
                        self.create_manual_checkpoint(
                            CheckpointTrigger::PreMerge,
                            Some(&format!("Before merge {}", branch)),
                        );
                        match merge_agent_worktree(&self.workspace_root, &branch) {
                            Ok(msg) => {
                                self.terminal_lines
                                    .push((false, format!("[MERGED {}] {}", branch, msg)));
                                let root = self.workspace_root.clone();
                                self.reload_workspace(root);
                            }
                            Err(err) => {
                                self.terminal_lines
                                    .push((true, format!("[MERGE FAILED] {}", err)));
                            }
                        }
                    }
                }
                ActivePanel::WebSearch => {
                    ui.strong("LIVE TECHNICAL SEARCH");
                    ui.separator();
                    ui.label("Query (crates.io, npm, docs):");
                    ui.text_edit_singleline(&mut self.web_query);
                    ui.label("Optional Public URL:");
                    ui.text_edit_singleline(&mut self.web_url);
                    if ui
                        .add_enabled(!self.is_searching_web, egui::Button::new("Search Live Web"))
                        .clicked()
                    {
                        self.trigger_web_search();
                    }
                    if let Some(err) = &self.web_error {
                        ui.colored_label(egui::Color32::from_rgb(248, 113, 113), err);
                    }
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for r in &self.web_results {
                            ui.group(|ui| {
                                ui.strong(&r.query);
                                ui.label(egui::RichText::new(&r.summary).small());
                                for c in r.citations.iter().take(4) {
                                    ui.label(
                                        egui::RichText::new(format!("• {}", c.title))
                                            .small()
                                            .color(egui::Color32::from_rgb(96, 165, 250)),
                                    );
                                }
                            });
                        }
                    });
                }
                ActivePanel::ModelsVault => {
                    ui.strong("WINDOWS DPAPI VAULT");
                    ui.label(
                        egui::RichText::new(
                            "Keys are stored in OS Credential Manager, never written to disk.",
                        )
                        .small()
                        .color(egui::Color32::from_rgb(140, 149, 166)),
                    );
                    ui.separator();
                    if let Some(note) = &self.vault_notice {
                        ui.colored_label(egui::Color32::from_rgb(74, 222, 128), note);
                    }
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
                                        if status.configured { "Configured" } else { "Not set" },
                                    );
                                });
                                let entry = self.vault_inputs.entry(status.provider).or_default();
                                let is_secret = status.provider != ProviderId::OllamaUrl;
                                ui.add(
                                    egui::TextEdit::singleline(entry)
                                        .password(is_secret)
                                        .hint_text(if is_secret {
                                            "Paste API key..."
                                        } else {
                                            "http://127.0.0.1:11434"
                                        }),
                                );
                                ui.horizontal(|ui| {
                                    if ui.small_button("Store").clicked() {
                                        let val = entry.clone();
                                        match store_secret(status.provider, &val) {
                                            Ok(_) => {
                                                entry.clear();
                                                self.vault_statuses = inspect_vault_status();
                                                self.vault_notice = Some(format!(
                                                    "Stored {} in OS Vault.",
                                                    status.label
                                                ));
                                            }
                                            Err(err) => {
                                                self.vault_notice = Some(err.to_string());
                                            }
                                        }
                                    }
                                    if status.configured && ui.small_button("Clear").clicked() {
                                        let _ = clear_secret(status.provider);
                                        self.vault_statuses = inspect_vault_status();
                                        self.vault_notice =
                                            Some(format!("Cleared {}.", status.label));
                                    }
                                });
                            });
                        }
                    });
                }
            });
    }

    fn render_right_composer_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("castforge_composer")
            .default_width(350.0)
            .min_width(280.0)
            .max_width(520.0)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(16, 20, 29))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.right_tab == RightTab::Composer, "Autonomous Composer")
                        .clicked()
                    {
                        self.right_tab = RightTab::Composer;
                    }
                    if ui
                        .selectable_label(
                            self.right_tab == RightTab::Checkpoints,
                            format!("Checkpoints ({})", self.checkpoints.len()),
                        )
                        .clicked()
                    {
                        self.right_tab = RightTab::Checkpoints;
                    }
                });
                ui.separator();

                match self.right_tab {
                    RightTab::Composer => {
                        let current_name = self.routes[self.selected_route_idx].display_name.clone();
                        egui::ComboBox::from_label("Model")
                            .selected_text(current_name)
                            .show_ui(ui, |ui| {
                                for (i, r) in self.routes.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.selected_route_idx,
                                        i,
                                        &r.display_name,
                                    );
                                }
                            });

                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.plan_first_mode, "Plan First");
                            ui.checkbox(&mut self.enable_web_grounding, "Web Grounding");
                        });

                        ui.add(
                            egui::TextEdit::multiline(&mut self.composer_prompt)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY)
                                .hint_text(
                                    "Describe a multi-file feature, refactor, or bug fix. The native Rust agent inspects files, writes patches, and self-heals compiler errors...",
                                ),
                        );

                        ui.horizontal(|ui| {
                            let btn_label = if self.is_running_mission {
                                "Running Autonomous Loop..."
                            } else if self.plan_first_mode {
                                "Generate Plan"
                            } else {
                                "Run Self-Healing Agent"
                            };
                            if ui
                                .add_enabled(!self.is_running_mission, egui::Button::new(btn_label))
                                .clicked()
                            {
                                self.trigger_autonomous_mission();
                            }
                        });

                        if let Some(err) = &self.mission_error {
                            ui.colored_label(egui::Color32::from_rgb(248, 113, 113), err);
                        }

                        ui.separator();
                        ui.label(
                            egui::RichText::new("LIVE TOOL-CALL TIMELINE")
                                .small()
                                .strong()
                                .color(egui::Color32::from_rgb(147, 197, 253)),
                        );

                        let mut open_trace_file: Option<String> = None;
                        egui::ScrollArea::vertical()
                            .id_salt("trace_timeline_scroll")
                            .show(ui, |ui| {
                                for step in &self.live_trace {
                                    let status_color = match step.status.as_str() {
                                        "done" => egui::Color32::from_rgb(74, 222, 128),
                                        "error" => egui::Color32::from_rgb(248, 113, 113),
                                        _ => egui::Color32::from_rgb(96, 165, 250),
                                    };
                                    let header = format!(
                                        "[{}] T{} · {} — {}",
                                        step.timestamp, step.turn, step.tool, step.summary
                                    );
                                    egui::CollapsingHeader::new(
                                        egui::RichText::new(header).small().color(status_color),
                                    )
                                    .id_salt(&step.id)
                                    .show(ui, |ui| {
                                        if let Some(fp) = &step.file_path {
                                            if ui.small_button(format!("Open {}", fp)).clicked() {
                                                open_trace_file = Some(fp.clone());
                                            }
                                        }
                                        if let Some(detail) = &step.detail {
                                            ui.label(
                                                egui::RichText::new(detail)
                                                    .monospace()
                                                    .small()
                                                    .color(egui::Color32::from_rgb(190, 200, 215)),
                                            );
                                        }
                                    });
                                }

                                if let Some(outcome) = &self.last_mission {
                                    ui.separator();
                                    ui.strong("Mission Summary");
                                    ui.label(egui::RichText::new(&outcome.architecture_summary).small());
                                    for note in &outcome.verification_notes {
                                        ui.label(
                                            egui::RichText::new(format!("• {}", note))
                                                .small()
                                                .color(egui::Color32::from_rgb(148, 160, 178)),
                                        );
                                    }
                                }
                            });

                        if let Some(fp) = open_trace_file {
                            self.open_file_by_path(&fp, None, true);
                        }
                    }
                    RightTab::Checkpoints => {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.checkpoint_label_input)
                                    .hint_text("Snapshot label...")
                                    .desired_width(185.0),
                            );
                            if ui.button("Save Checkpoint").clicked() {
                                self.create_manual_checkpoint(CheckpointTrigger::Manual, None);
                            }
                        });
                        ui.separator();
                        let mut restore_target: Option<WorkspaceCheckpoint> = None;
                        egui::ScrollArea::vertical()
                            .id_salt("checkpoints_scroll")
                            .show(ui, |ui| {
                                for cp in &self.checkpoints {
                                    ui.group(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.strong(&cp.label);
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("Restore").clicked() {
                                                        restore_target = Some(cp.clone());
                                                    }
                                                },
                                            );
                                        });
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} · {} files · {}",
                                                cp.trigger.label(),
                                                cp.file_count,
                                                cp.created_at
                                            ))
                                            .small()
                                            .color(egui::Color32::from_rgb(140, 149, 166)),
                                        );
                                    });
                                }
                            });
                        if let Some(cp) = restore_target {
                            match restore_checkpoint(&self.workspace_root, &cp) {
                                Ok(restored_files) => {
                                    self.files = restored_files;
                                    self.active_file_idx =
                                        if self.files.is_empty() { None } else { Some(0) };
                                    self.terminal_lines.push((
                                        false,
                                        format!("[RESTORED] Rolled back workspace to '{}'", cp.label),
                                    ));
                                    self.trigger_diagnostics();
                                }
                                Err(err) => {
                                    self.terminal_lines
                                        .push((true, format!("[RESTORE FAILED] {}", err)));
                                }
                            }
                        }
                    }
                }
            });
    }

    fn render_bottom_panel(&mut self, ctx: &egui::Context) {
        if !self.show_bottom_panel {
            return;
        }
        egui::TopBottomPanel::bottom("castforge_bottom")
            .resizable(true)
            .default_height(210.0)
            .min_height(130.0)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(11, 14, 20))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.bottom_tab == BottomTab::Terminal, "Terminal")
                        .clicked()
                    {
                        self.bottom_tab = BottomTab::Terminal;
                    }
                    let prob_count = self.diagnostics_report.diagnostics.len();
                    if ui
                        .selectable_label(
                            self.bottom_tab == BottomTab::Problems,
                            format!("Problems ({})", prob_count),
                        )
                        .clicked()
                    {
                        self.bottom_tab = BottomTab::Problems;
                    }
                    if ui
                        .selectable_label(
                            self.bottom_tab == BottomTab::Approvals,
                            format!("Approvals ({})", self.pending_approvals.len()),
                        )
                        .clicked()
                    {
                        self.bottom_tab = BottomTab::Approvals;
                    }
                    ui.separator();

                    if self.bottom_tab == BottomTab::Terminal {
                        egui::ComboBox::from_id_salt("shell_backend_combo")
                            .selected_text(format!("{:?}", self.shell_backend))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.shell_backend,
                                    ShellBackend::PowerShell,
                                    "PowerShell",
                                );
                                ui.selectable_value(
                                    &mut self.shell_backend,
                                    ShellBackend::Wsl,
                                    "WSL",
                                );
                                ui.selectable_value(
                                    &mut self.shell_backend,
                                    ShellBackend::DirectTool,
                                    "DirectTool",
                                );
                            });

                        if self.running_process.is_some() {
                            let stop_btn = egui::Button::new(
                                egui::RichText::new("Stop Process").color(egui::Color32::WHITE),
                            )
                            .fill(egui::Color32::from_rgb(185, 28, 28));
                            if ui.add(stop_btn).clicked() {
                                if let Some(mut handle) = self.running_process.take() {
                                    handle.stop();
                                }
                            }
                        }
                    }

                    if ui
                        .add_enabled(
                            !self.is_running_diagnostics,
                            egui::Button::new("Check Compiler"),
                        )
                        .clicked()
                    {
                        self.trigger_diagnostics();
                    }
                });
                ui.separator();

                match self.bottom_tab {
                    BottomTab::Terminal => {
                        let avail = (ui.available_height() - 32.0).max(60.0);
                        egui::ScrollArea::vertical()
                            .max_height(avail)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                for (is_err, line) in &self.terminal_lines {
                                    ui.label(
                                        egui::RichText::new(line)
                                            .monospace()
                                            .small()
                                            .color(if *is_err {
                                                egui::Color32::from_rgb(248, 113, 113)
                                            } else {
                                                egui::Color32::from_rgb(209, 217, 229)
                                            }),
                                    );
                                }
                            });

                        ui.horizontal(|ui| {
                            ui.monospace("$");
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.terminal_input)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(ui.available_width() - 75.0)
                                    .hint_text("cargo test, git status, tsc --noEmit... (Up/Down history)"),
                            );
                            if resp.has_focus() {
                                let up = ui.input(|i| i.key_pressed(egui::Key::ArrowUp));
                                let down = ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
                                if up && !self.terminal_history.is_empty() {
                                    let next = match self.history_cursor {
                                        None => self.terminal_history.len() - 1,
                                        Some(c) => c.saturating_sub(1),
                                    };
                                    self.history_cursor = Some(next);
                                    self.terminal_input = self.terminal_history[next].clone();
                                } else if down {
                                    if let Some(c) = self.history_cursor {
                                        if c + 1 < self.terminal_history.len() {
                                            self.history_cursor = Some(c + 1);
                                            self.terminal_input =
                                                self.terminal_history[c + 1].clone();
                                        } else {
                                            self.history_cursor = None;
                                            self.terminal_input.clear();
                                        }
                                    }
                                }
                            }
                            let enter =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if enter || ui.button("Run").clicked() {
                                let cmd = std::mem::take(&mut self.terminal_input);
                                self.run_terminal_command(cmd, false);
                                resp.request_focus();
                            }
                        });
                    }
                    BottomTab::Problems => {
                        ui.label(
                            egui::RichText::new(&self.diagnostics_report.raw_summary)
                                .small()
                                .color(egui::Color32::from_rgb(148, 160, 178)),
                        );
                        let mut jump: Option<(String, usize)> = None;
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for diag in &self.diagnostics_report.diagnostics {
                                let color = match diag.severity {
                                    DiagnosticSeverity::Error => {
                                        egui::Color32::from_rgb(248, 113, 113)
                                    }
                                    DiagnosticSeverity::Warning => {
                                        egui::Color32::from_rgb(251, 191, 36)
                                    }
                                };
                                let row = format!(
                                    "[{}] {}:{} — {}",
                                    diag.code, diag.file, diag.line, diag.message
                                );
                                if ui
                                    .selectable_label(
                                        false,
                                        egui::RichText::new(row).monospace().small().color(color),
                                    )
                                    .clicked()
                                {
                                    jump = Some((diag.file.clone(), diag.line));
                                }
                            }
                        });
                        if let Some((f, l)) = jump {
                            self.open_file_by_path(&f, Some(l), false);
                        }
                    }
                    BottomTab::Approvals => {
                        let mut approved_idx: Option<usize> = None;
                        let mut rejected_idx: Option<usize> = None;
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            if self.pending_approvals.is_empty() {
                                ui.label("No commands awaiting operator approval.");
                            }
                            for (idx, item) in self.pending_approvals.iter().enumerate() {
                                ui.group(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.monospace(&item.command);
                                        if ui.small_button("Approve & Run").clicked() {
                                            approved_idx = Some(idx);
                                        }
                                        if ui.small_button("Deny").clicked() {
                                            rejected_idx = Some(idx);
                                        }
                                    });
                                    ui.label(
                                        egui::RichText::new(&item.reason)
                                            .small()
                                            .color(egui::Color32::from_rgb(251, 191, 36)),
                                    );
                                });
                            }
                        });
                        if let Some(i) = approved_idx {
                            let item = self.pending_approvals.remove(i);
                            self.run_terminal_command(item.command, true);
                        } else if let Some(i) = rejected_idx {
                            let item = self.pending_approvals.remove(i);
                            self.terminal_lines
                                .push((true, format!("[DENIED BY OPERATOR] {}", item.command)));
                        }
                    }
                }
            });
    }

    fn render_central_editor(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(14, 17, 23))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                let Some(idx) = self.active_file_idx else {
                    ui.centered_and_justified(|ui| {
                        ui.label("Open a local folder or clone a public Git repository to begin.");
                    });
                    return;
                };

                let file_path = self.files[idx].relative_path.clone();
                let is_modified = self.files[idx].is_modified();
                let owner_agent = self.files[idx].owner_agent.clone();

                // Editor header bar
                ui.horizontal(|ui| {
                    ui.monospace(egui::RichText::new(&file_path).strong());
                    if let Some(agent) = owner_agent {
                        ui.colored_label(
                            egui::Color32::from_rgb(96, 165, 250),
                            egui::RichText::new(format!("({})", agent)).small(),
                        );
                    }
                    if let Some(hl) = self.highlighted_line {
                        ui.colored_label(
                            egui::Color32::from_rgb(251, 191, 36),
                            egui::RichText::new(format!("Line {}", hl)).small(),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Save (Ctrl+S)").clicked() {
                            self.save_active_file_and_check();
                        }
                        if ui.button("Ctrl+K Edit").clicked() {
                            self.inline_edit_open = true;
                        }
                        ui.selectable_value(&mut self.editor_mode, EditorViewMode::Diff, "Per-Hunk Diff");
                        ui.selectable_value(&mut self.editor_mode, EditorViewMode::Code, "Code");
                    });
                });
                ui.separator();

                match self.editor_mode {
                    EditorViewMode::Code => {
                        let file_diags: Vec<&CompilerDiagnostic> = self
                            .diagnostics_report
                            .diagnostics
                            .iter()
                            .filter(|d| {
                                d.file == file_path
                                    || file_path.ends_with(&d.file)
                                    || d.file.ends_with(&file_path)
                            })
                            .collect();

                        if !file_diags.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                for d in file_diags.iter().take(3) {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(248, 113, 113),
                                        egui::RichText::new(format!(
                                            "L{}:{} [{}] {}",
                                            d.line, d.column, d.code, d.message
                                        ))
                                        .small()
                                        .monospace(),
                                    );
                                }
                            });
                            ui.separator();
                        }

                        egui::ScrollArea::both().show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.files[idx].content)
                                    .font(egui::TextStyle::Monospace)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(32),
                            );
                        });
                    }
                    EditorViewMode::Diff => {
                        let hunks = compute_diff_hunks(
                            &self.files[idx].original_content,
                            &self.files[idx].content,
                        );
                        if hunks.is_empty() {
                            ui.centered_and_justified(|ui| {
                                ui.label(if is_modified {
                                    "No line hunks pending."
                                } else {
                                    "Clean buffer — no pending diffs against baseline."
                                });
                            });
                            return;
                        }

                        if self.selected_hunk_idx >= hunks.len() {
                            self.selected_hunk_idx = hunks.len() - 1;
                        }

                        // Cursor/Antigravity Per-Hunk Accept & Reject Review Toolbar
                        ui.horizontal(|ui| {
                            ui.strong(format!(
                                "Hunk {} of {}",
                                self.selected_hunk_idx + 1,
                                hunks.len()
                            ));
                            if ui.small_button("Prev").clicked() && self.selected_hunk_idx > 0 {
                                self.selected_hunk_idx -= 1;
                            }
                            if ui.small_button("Next").clicked()
                                && self.selected_hunk_idx + 1 < hunks.len()
                            {
                                self.selected_hunk_idx += 1;
                            }
                            ui.separator();

                            let current_hunk_id = hunks[self.selected_hunk_idx].id.clone();
                            if ui.button("Accept Hunk").clicked() {
                                let (next_orig, next_mod) = accept_diff_hunk(
                                    &self.files[idx].original_content,
                                    &self.files[idx].content,
                                    &current_hunk_id,
                                );
                                self.files[idx].original_content = next_orig;
                                self.files[idx].content = next_mod;
                                let _ = write_confined_file(
                                    &self.workspace_root,
                                    &self.files[idx].relative_path,
                                    &self.files[idx].content,
                                );
                            }
                            if ui.button("Reject Hunk").clicked() {
                                let next_mod = reject_diff_hunk(
                                    &self.files[idx].original_content,
                                    &self.files[idx].content,
                                    &current_hunk_id,
                                );
                                self.files[idx].content = next_mod;
                                let _ = write_confined_file(
                                    &self.workspace_root,
                                    &self.files[idx].relative_path,
                                    &self.files[idx].content,
                                );
                                self.trigger_diagnostics();
                            }
                            if ui.button("Accept All").clicked() {
                                self.files[idx].original_content = self.files[idx].content.clone();
                                let _ = write_confined_file(
                                    &self.workspace_root,
                                    &self.files[idx].relative_path,
                                    &self.files[idx].content,
                                );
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
                                let is_focused = h_idx == self.selected_hunk_idx;
                                ui.group(|ui| {
                                    ui.horizontal(|ui| {
                                        let hdr_color = if is_focused {
                                            egui::Color32::from_rgb(96, 165, 250)
                                        } else {
                                            egui::Color32::from_rgb(148, 160, 178)
                                        };
                                        if ui
                                            .selectable_label(
                                                is_focused,
                                                egui::RichText::new(format!(
                                                    "{}  {}",
                                                    hunk.id, hunk.header
                                                ))
                                                .monospace()
                                                .color(hdr_color),
                                            )
                                            .clicked()
                                        {
                                            self.selected_hunk_idx = h_idx;
                                        }
                                    });
                                    for line in &hunk.lines {
                                        let (prefix, color) = match line.kind {
                                            HunkLineKind::Context => {
                                                (" ", egui::Color32::from_rgb(176, 186, 200))
                                            }
                                            HunkLineKind::Added => {
                                                ("+", egui::Color32::from_rgb(74, 222, 128))
                                            }
                                            HunkLineKind::Removed => {
                                                ("-", egui::Color32::from_rgb(248, 113, 113))
                                            }
                                        };
                                        let ln = line
                                            .new_line
                                            .or(line.old_line)
                                            .map(|n| format!("{:>4}", n))
                                            .unwrap_or_else(|| "    ".to_string());
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} {} {}",
                                                ln, prefix, line.text
                                            ))
                                            .monospace()
                                            .small()
                                            .color(color),
                                        );
                                    }
                                });
                            }
                        });
                    }
                }
            });
    }

    fn render_floating_modals(&mut self, ctx: &egui::Context) {
        // 1. Cursor-style Floating Ctrl+K Inline AI Edit Window
        if self.inline_edit_open {
            let mut open = self.inline_edit_open;
            egui::Window::new("Ctrl+K Inline AI Code Edit")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(520.0)
                .anchor(egui::Align2::CENTER_TOP, [0.0, 64.0])
                .show(ctx, |ui| {
                    let active_name = self
                        .active_file_idx
                        .and_then(|i| self.files.get(i))
                        .map(|f| f.relative_path.clone())
                        .unwrap_or_else(|| "No active file".to_string());
                    ui.label(
                        egui::RichText::new(format!("Target File: {}", active_name))
                            .monospace()
                            .color(egui::Color32::from_rgb(147, 197, 253)),
                    );
                    ui.horizontal(|ui| {
                        ui.label("Lines:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.inline_start_line)
                                .desired_width(50.0)
                                .hint_text("start"),
                        );
                        ui.label("to");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.inline_end_line)
                                .desired_width(50.0)
                                .hint_text("end"),
                        );
                        ui.label(format!(
                            "Model: {}",
                            self.routes[self.selected_route_idx].display_name
                        ));
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.inline_prompt)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("e.g., Add strict bounds checks and return Result<T, Error>..."),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.is_running_inline,
                                egui::Button::new(if self.is_running_inline {
                                    "Editing..."
                                } else {
                                    "Apply Inline Edit"
                                }),
                            )
                            .clicked()
                        {
                            self.trigger_inline_edit();
                        }
                        if let Some(status) = &self.inline_status {
                            ui.label(egui::RichText::new(status).small());
                        }
                    });
                });
            self.inline_edit_open = open;
        }

        // 2. Global Ctrl+P Command Palette
        if self.palette_open {
            let mut open = self.palette_open;
            let mut picked_file: Option<usize> = None;
            let mut action: Option<&'static str> = None;

            egui::Window::new("Command Palette (Ctrl+P)")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(500.0)
                .anchor(egui::Align2::CENTER_TOP, [0.0, 56.0])
                .show(ctx, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.palette_query)
                            .desired_width(f32::INFINITY)
                            .hint_text("Type a filename to jump or pick an action..."),
                    );
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Save + Diagnostics").clicked() {
                            action = Some("save_check");
                        }
                        if ui.small_button("Save Checkpoint").clicked() {
                            action = Some("checkpoint");
                        }
                        if ui.small_button("Toggle Per-Hunk Diff").clicked() {
                            action = Some("toggle_diff");
                        }
                        if ui.small_button("Run Tests").clicked() {
                            action = Some("run_tests");
                        }
                        if ui.small_button("Clone Git Repo").clicked() {
                            action = Some("clone");
                        }
                    });
                    ui.separator();

                    let matches = fuzzy_filter_files(&self.files, &self.palette_query);
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for (idx, f) in matches.into_iter().take(25) {
                            if ui.selectable_label(false, &f.relative_path).clicked() {
                                picked_file = Some(idx);
                            }
                        }
                    });
                });

            self.palette_open = open;
            if let Some(idx) = picked_file {
                self.active_file_idx = Some(idx);
                self.palette_open = false;
                self.palette_query.clear();
            }
            if let Some(act) = action {
                self.palette_open = false;
                match act {
                    "save_check" => self.save_active_file_and_check(),
                    "checkpoint" => {
                        self.create_manual_checkpoint(CheckpointTrigger::Manual, Some("Palette Snapshot"))
                    }
                    "toggle_diff" => {
                        self.editor_mode = match self.editor_mode {
                            EditorViewMode::Code => EditorViewMode::Diff,
                            EditorViewMode::Diff => EditorViewMode::Code,
                        };
                    }
                    "run_tests" => {
                        let cmd = if self.workspace_root.join("Cargo.toml").exists() {
                            "cargo test"
                        } else {
                            "npm test"
                        };
                        self.run_terminal_command(cmd.to_string(), false);
                    }
                    "clone" => self.clone_modal_open = true,
                    _ => {}
                }
            }
        }

        // 3. Public HTTPS Git Repository Clone Modal
        if self.clone_modal_open {
            let mut open = self.clone_modal_open;
            egui::Window::new("Clone Public HTTPS Git Repository")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(480.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Shallow clones a public https:// repository directly to local disk (SSRF-validated).");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.clone_url_input)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://github.com/owner/repository.git"),
                    );
                    if let Some(err) = &self.clone_error {
                        ui.colored_label(egui::Color32::from_rgb(248, 113, 113), err);
                    }
                    if ui
                        .add_enabled(
                            !self.is_cloning_repo,
                            egui::Button::new(if self.is_cloning_repo {
                                "Cloning..."
                            } else {
                                "Clone & Open Workspace"
                            }),
                        )
                        .clicked()
                    {
                        self.trigger_clone_repo();
                    }
                });
            self.clone_modal_open = open;
        }
    }
}

impl eframe::App for CastforgeNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events(ctx);
        self.handle_global_shortcuts(ctx);

        self.render_titlebar(ctx);
        self.render_activity_rail(ctx);
        self.render_left_sidebar(ctx);
        self.render_right_composer_panel(ctx);
        self.render_bottom_panel(ctx);
        self.render_central_editor(ctx);
        self.render_floating_modals(ctx);

        if self.is_running_mission
            || self.is_running_inline
            || self.is_running_diagnostics
            || self.is_searching_web
            || self.is_cloning_repo
            || self.running_process.is_some()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
}

fn apply_obsidian_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = egui::Color32::from_rgb(17, 21, 30);
    visuals.panel_fill = egui::Color32::from_rgb(14, 17, 23);
    visuals.extreme_bg_color = egui::Color32::from_rgb(10, 13, 19);
    visuals.selection.bg_fill = egui::Color32::from_rgb(37, 99, 235);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(22, 27, 38);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(30, 38, 56);
    ctx.set_visuals(visuals);
}
