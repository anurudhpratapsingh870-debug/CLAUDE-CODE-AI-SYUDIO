use crate::engine::audit::{load_recent_audit_events, AuditEvent, RiskTier, TokenUsage};
use crate::engine::autonomous_agent::{
    apply_edits_preserving_baseline, run_autonomous_v3_mission_with_effort, AgentTraceStep,
    AutonomousMissionOutcome,
};
use crate::engine::benchmarks::{run_investor_benchmark_suite, InvestorBenchmarkScorecard};
use crate::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
    WorkspaceCheckpoint,
};
use crate::engine::credentials::{
    clear_secret, inspect_encrypted_vault_summary, inspect_vault_status,
    lock_session_memory_secrets, save_secrets_to_encrypted_git_vault, store_secret,
    unlock_encrypted_git_vault_with_pin, workspace_needs_pin_unlock, ProviderId, VaultStatus,
};
use crate::engine::diagnostics::{run_workspace_diagnostics, DiagnosticsReport};
use crate::engine::diff_hunks::{
    accept_diff_hunk, compute_diff_hunks, reject_diff_hunk, HunkLineKind,
};
use crate::engine::git_worktree::{
    clone_public_repo, create_agent_worktree, current_branch, list_worktrees, merge_agent_worktree,
    GitWorktreeInfo,
};
use crate::engine::hooks_memory::{
    load_agents_md, load_hooks_config, save_agents_md, save_hooks_config, AgentsMdDocument,
    HookAction, HookEvent, LifecycleHookRule,
};
use crate::engine::llm_router::{default_model_routes, ModelRoute};
use crate::engine::mcp_client::{
    invoke_workspace_mcp_tool, load_mcp_config, probe_all_mcp_servers, save_mcp_config,
    McpServerConfig, McpServerStatus,
};
use crate::engine::pty_terminal::PersistentPtySession;
use crate::engine::repo_index::LargeRepoIndex;
use crate::engine::sandbox::{ApprovalItem, PolicyVerdict, ShellBackend};
use crate::engine::sessions::{
    compile_inline_comments_prompt, derive_thread_title, load_automations, load_sessions,
    save_automations, save_sessions, InlineDiffComment, PermissionMode, ReasoningEffort,
    ScheduledAutomation, SessionThread, ThemeMode, ThreadMessage,
};
use crate::engine::workflows::{
    evaluate_due_background_workflows, execute_workflow_pipeline, load_workflows, save_workflows,
    spawn_localhost_webhook_listener, FilterOperator, WorkflowNode, WorkflowNodeKind,
    WorkflowPipeline, WorkflowRunOutcome, WorkflowTriggerKind,
};
use crate::engine::workspace::{
    load_workspace_from_disk, pick_local_folder, write_confined_file, WorkspaceFile,
};
use crate::platform::windows_shell::{apply_windows_mica, TrayAction, WindowsTrayHandle};
use chrono::Utc;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
enum PrimaryView {
    Home,
    Thread(String),
    Projects,
    Scheduled,
    Benchmarks,
    Customize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawerTab {
    Diff,
    Terminal,
    FilesChecks,
    Checkpoints,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CustomizeTab {
    AgentsMd,
    Hooks,
    Mcp,
    ModelsVault,
    AuditLog,
}

enum BgEvent {
    MissionTrace(AgentTraceStep),
    MissionDone {
        thread_id: String,
        result: Result<AutonomousMissionOutcome, String>,
    },
    WorkflowDone(WorkflowRunOutcome),
    WebhookTriggered {
        route_slug: String,
        payload: String,
    },
    DiagnosticsDone(DiagnosticsReport),
    IndexBuilt(LargeRepoIndex),
    McpProbed(Vec<McpServerStatus>),
    McpToolOutput(Result<String, String>),
    CloneDone(Result<PathBuf, String>),
}

#[derive(Clone, Copy)]
struct ThemePalette {
    canvas: egui::Color32,
    rail: egui::Color32,
    surface: egui::Color32,
    surface_subtle: egui::Color32,
    border: egui::Color32,
    ink: egui::Color32,
    ink_muted: egui::Color32,
    accent: egui::Color32,
    green_fg: egui::Color32,
    green_bg: egui::Color32,
    red_fg: egui::Color32,
    red_bg: egui::Color32,
    amber_fg: egui::Color32,
    amber_bg: egui::Color32,
}

impl ThemePalette {
    fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self {
                canvas: egui::Color32::from_rgb(249, 249, 248),
                rail: egui::Color32::from_rgb(242, 242, 240),
                surface: egui::Color32::from_rgb(255, 255, 255),
                surface_subtle: egui::Color32::from_rgb(239, 239, 234),
                border: egui::Color32::from_rgb(229, 229, 224),
                ink: egui::Color32::from_rgb(22, 22, 21),
                ink_muted: egui::Color32::from_rgb(107, 107, 102),
                accent: egui::Color32::from_rgb(201, 100, 66),
                green_fg: egui::Color32::from_rgb(21, 128, 61),
                green_bg: egui::Color32::from_rgb(220, 252, 231),
                red_fg: egui::Color32::from_rgb(185, 28, 28),
                red_bg: egui::Color32::from_rgb(254, 226, 226),
                amber_fg: egui::Color32::from_rgb(180, 83, 9),
                amber_bg: egui::Color32::from_rgb(254, 243, 199),
            },
            ThemeMode::Dark => Self {
                canvas: egui::Color32::from_rgb(25, 25, 24),
                rail: egui::Color32::from_rgb(20, 20, 19),
                surface: egui::Color32::from_rgb(34, 34, 32),
                surface_subtle: egui::Color32::from_rgb(42, 42, 39),
                border: egui::Color32::from_rgb(47, 47, 44),
                ink: egui::Color32::from_rgb(242, 242, 238),
                ink_muted: egui::Color32::from_rgb(154, 154, 147),
                accent: egui::Color32::from_rgb(217, 119, 87),
                green_fg: egui::Color32::from_rgb(74, 222, 128),
                green_bg: egui::Color32::from_rgb(20, 48, 32),
                red_fg: egui::Color32::from_rgb(248, 113, 113),
                red_bg: egui::Color32::from_rgb(60, 24, 24),
                amber_fg: egui::Color32::from_rgb(251, 191, 36),
                amber_bg: egui::Color32::from_rgb(56, 42, 18),
            },
        }
    }
}

/// Castforge v3.5 — 100% Pure Rust Claude Code + Codex + Make/Integromat Desktop Workbench.
pub struct CastforgeNativeApp {
    tokio_handle: Handle,
    tray: WindowsTrayHandle,
    backdrop_label: &'static str,

    // Appearance & Navigation
    theme_mode: ThemeMode,
    rail_open: bool,
    primary_view: PrimaryView,
    drawer_open: bool,
    drawer_tab: DrawerTab,
    customize_tab: CustomizeTab,
    is_maximized: bool,
    search_modal_open: bool,
    search_modal_query: String,

    // Workspace & Real Git State
    workspace_root: PathBuf,
    branch: String,
    files: Vec<WorkspaceFile>,
    worktrees: Vec<GitWorktreeInfo>,
    active_diff_file_idx: Option<usize>,
    active_preview_file_idx: Option<usize>,

    // Real Persisted Sessions, Make/Integromat DAG Workflows & Automations
    sessions: Vec<SessionThread>,
    automations: Vec<ScheduledAutomation>,
    workflows: Vec<WorkflowPipeline>,
    selected_workflow_idx: usize,
    workflow_test_payload: String,
    is_running_workflow: bool,
    live_daemon_enabled: bool,
    webhook_listener_started: bool,
    last_daemon_tick: Instant,
    benchmark_scorecard: InvestorBenchmarkScorecard,
    new_auto_name: String,
    new_auto_schedule: String,
    new_auto_prompt: String,

    // Composer & Agent Execution State
    composer_input: String,
    permission_mode: PermissionMode,
    effort: ReasoningEffort,
    enable_web_grounding: bool,
    is_running_mission: bool,
    running_thread_id: Option<String>,
    mission_error: Option<String>,
    live_trace: Vec<AgentTraceStep>,
    session_usage: TokenUsage,

    // Inline Diff Review Comments Composer
    comment_target_line: Option<(String, usize)>,
    comment_draft: String,

    // Live AGENTS.md & Deterministic Lifecycle Hooks
    agents_doc: AgentsMdDocument,
    agents_notice: Option<String>,
    hooks: Vec<LifecycleHookRule>,
    hooks_notice: Option<String>,
    new_hook_name: String,
    new_hook_event: HookEvent,
    new_hook_matcher: String,
    new_hook_action: HookAction,
    new_hook_cmd: String,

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
    worktree_notice: Option<String>,
    clone_modal_open: bool,
    clone_url_input: String,
    is_cloning_repo: bool,
    clone_error: Option<String>,

    // Checkpoints Time-Machine & Audit Trail
    checkpoints: Vec<WorkspaceCheckpoint>,
    checkpoint_label_input: String,
    checkpoint_notice: Option<String>,
    audit_events: Vec<AuditEvent>,

    // Multi-Provider Router, Windows Credential Manager (DPAPI) & 4-Digit PIN Git Sync Vault
    routes: Vec<ModelRoute>,
    selected_route_idx: usize,
    vault_statuses: Vec<VaultStatus>,
    vault_inputs: HashMap<ProviderId, String>,
    vault_notice: Option<String>,
    vault_pin_input: String,
    vault_passphrase_input: String,
    vault_sync_to_git: bool,
    pin_unlock_modal_open: bool,
    pin_unlock_input: String,
    pin_unlock_passphrase: String,
    pin_unlock_error: Option<String>,
    pin_failed_attempts: u32,

    bg_tx: mpsc::UnboundedSender<BgEvent>,
    bg_rx: mpsc::UnboundedReceiver<BgEvent>,
}

impl CastforgeNativeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        tokio_handle: Handle,
        workspace_root: PathBuf,
    ) -> Self {
        let theme_mode = ThemeMode::Light;
        apply_workbench_theme(&cc.egui_ctx, theme_mode);
        let backdrop_label = apply_windows_mica(cc);
        let tray = WindowsTrayHandle::initialize();

        let files = load_workspace_from_disk(&workspace_root).unwrap_or_default();
        let branch = current_branch(&workspace_root);
        let worktrees = list_worktrees(&workspace_root).unwrap_or_default();
        let checkpoints = load_checkpoints(&workspace_root);
        let audit_events = load_recent_audit_events(&workspace_root, 80);
        let sessions = load_sessions(&workspace_root);
        let automations = load_automations(&workspace_root);
        let workflows = load_workflows(&workspace_root);
        let benchmark_scorecard = run_investor_benchmark_suite(&workspace_root);
        let agents_doc = load_agents_md(&workspace_root);
        let hooks = load_hooks_config(&workspace_root);
        let pty_session = PersistentPtySession::spawn(&workspace_root, 26, 110, false).ok();

        let (bg_tx, bg_rx) = mpsc::unbounded_channel();

        let mut app = Self {
            tokio_handle,
            tray,
            backdrop_label,
            theme_mode,
            rail_open: true,
            primary_view: PrimaryView::Home,
            drawer_open: false,
            drawer_tab: DrawerTab::Diff,
            customize_tab: CustomizeTab::AgentsMd,
            is_maximized: false,
            search_modal_open: false,
            search_modal_query: String::new(),
            workspace_root,
            branch,
            files,
            worktrees,
            active_diff_file_idx: None,
            active_preview_file_idx: None,
            sessions,
            automations,
            workflows,
            selected_workflow_idx: 0,
            workflow_test_payload: "{\"event\":\"ci_regression\",\"module\":\"src/engine\"}".to_string(),
            is_running_workflow: false,
            live_daemon_enabled: true,
            webhook_listener_started: false,
            last_daemon_tick: Instant::now(),
            benchmark_scorecard,
            new_auto_name: String::new(),
            new_auto_schedule: "Every morning 08:00".to_string(),
            new_auto_prompt: String::new(),
            composer_input: String::new(),
            permission_mode: PermissionMode::Ask,
            effort: ReasoningEffort::Medium,
            enable_web_grounding: false,
            is_running_mission: false,
            running_thread_id: None,
            mission_error: None,
            live_trace: Vec::new(),
            session_usage: TokenUsage::default(),
            comment_target_line: None,
            comment_draft: String::new(),
            agents_doc,
            agents_notice: None,
            hooks,
            hooks_notice: None,
            new_hook_name: String::new(),
            new_hook_event: HookEvent::PostToolUse,
            new_hook_matcher: "edit_file|edit_lines|create_file".to_string(),
            new_hook_action: HookAction::RunCommand,
            new_hook_cmd: "cargo check".to_string(),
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
                raw_summary: "Ready — run diagnostics to inspect compiler health.".to_string(),
            },
            is_running_diagnostics: false,
            mcp_statuses: Vec::new(),
            is_probing_mcp: false,
            new_mcp_name: "github".to_string(),
            new_mcp_cmd: "npx".to_string(),
            new_mcp_args: "-y @modelcontextprotocol/server-github".to_string(),
            mcp_test_server: String::new(),
            mcp_test_tool: String::new(),
            mcp_test_args_json: "{}".to_string(),
            mcp_test_output: None,
            new_worktree_branch: "wt/feature".to_string(),
            worktree_notice: None,
            clone_modal_open: false,
            clone_url_input: String::new(),
            is_cloning_repo: false,
            clone_error: None,
            checkpoints,
            checkpoint_label_input: String::new(),
            checkpoint_notice: None,
            audit_events,
            routes: default_model_routes(),
            selected_route_idx: 0,
            vault_statuses: inspect_vault_status(),
            vault_inputs: HashMap::new(),
            vault_notice: None,
            vault_pin_input: String::new(),
            vault_passphrase_input: String::new(),
            vault_sync_to_git: true,
            pin_unlock_modal_open: workspace_needs_pin_unlock(&workspace_root),
            pin_unlock_input: String::new(),
            pin_unlock_passphrase: String::new(),
            pin_unlock_error: None,
            pin_failed_attempts: 0,
            bg_tx,
            bg_rx,
        };

        app.trigger_repo_index();
        app.trigger_diagnostics();
        app.trigger_mcp_probe();
        app
    }

    fn workspace_name(&self) -> String {
        self.workspace_root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "workspace".to_string())
    }

    fn modified_file_count(&self) -> usize {
        self.files.iter().filter(|f| f.is_modified()).count()
    }

    fn active_thread_id(&self) -> Option<String> {
        match &self.primary_view {
            PrimaryView::Thread(id) => Some(id.clone()),
            _ => None,
        }
    }

    fn persist_sessions(&self) {
        let _ = save_sessions(&self.workspace_root, &self.sessions);
    }

    fn persist_automations(&self) {
        let _ = save_automations(&self.workspace_root, &self.automations);
    }

    fn persist_workflows(&self) {
        let _ = save_workflows(&self.workspace_root, &self.workflows);
    }

    fn launch_workflow_pipeline(&mut self, workflow_idx: usize, trigger_payload: String) {
        if self.is_running_workflow || workflow_idx >= self.workflows.len() {
            return;
        }
        self.is_running_workflow = true;
        self.workflows[workflow_idx].last_status = "running".to_string();
        let wf = self.workflows[workflow_idx].clone();
        let root = self.workspace_root.clone();
        let index = self.repo_index.clone();
        let route = self.routes[self.selected_route_idx].clone();
        let bg_tx = self.bg_tx.clone();
        let (trace_tx, mut trace_rx) = mpsc::unbounded_channel();
        let bg_tx_trace = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace(step));
            }
        });
        self.tokio_handle.spawn(async move {
            let outcome = execute_workflow_pipeline(
                &root,
                &index,
                &route,
                &wf,
                &trigger_payload,
                trace_tx,
            )
            .await;
            let _ = bg_tx.send(BgEvent::WorkflowDone(outcome));
        });
    }

    fn ensure_webhook_listener(&mut self) {
        if self.webhook_listener_started {
            return;
        }
        self.webhook_listener_started = true;
        let (wh_tx, mut wh_rx) = mpsc::unbounded_channel();
        spawn_localhost_webhook_listener(&self.tokio_handle, 7878, wh_tx);
        let bg_tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some((route_slug, payload)) = wh_rx.recv().await {
                let _ = bg_tx.send(BgEvent::WebhookTriggered { route_slug, payload });
            }
        });
    }

    fn reload_workspace(&mut self, new_root: PathBuf) {
        self.workspace_root = new_root;
        self.branch = current_branch(&self.workspace_root);
        self.files = load_workspace_from_disk(&self.workspace_root).unwrap_or_default();
        self.worktrees = list_worktrees(&self.workspace_root).unwrap_or_default();
        self.checkpoints = load_checkpoints(&self.workspace_root);
        self.audit_events = load_recent_audit_events(&self.workspace_root, 80);
        self.sessions = load_sessions(&self.workspace_root);
        self.automations = load_automations(&self.workspace_root);
        self.workflows = load_workflows(&self.workspace_root);
        self.selected_workflow_idx = 0;
        self.benchmark_scorecard = run_investor_benchmark_suite(&self.workspace_root);
        self.agents_doc = load_agents_md(&self.workspace_root);
        self.hooks = load_hooks_config(&self.workspace_root);
        self.active_diff_file_idx = None;
        self.active_preview_file_idx = None;
        self.primary_view = PrimaryView::Home;
        self.vault_statuses = inspect_vault_status();
        self.pin_unlock_modal_open = workspace_needs_pin_unlock(&self.workspace_root);
        self.pin_unlock_input.clear();
        self.pin_unlock_passphrase.clear();
        self.pin_unlock_error = None;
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
            PersistentPtySession::spawn(&self.workspace_root, 26, 110, self.pty_use_wsl).ok();
        self.pty_status_notice = Some(if self.pty_session.is_some() {
            "Started persistent ConPTY shell.".to_string()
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

    fn handle_composer_submit(&mut self, raw_override: Option<String>) {
        let raw = raw_override
            .unwrap_or_else(|| self.composer_input.clone())
            .trim()
            .to_string();
        if raw.is_empty() || self.is_running_mission {
            return;
        }

        // Instant Claude Code slash command handling inside Desktop composer
        if raw == "/bench" {
            self.composer_input.clear();
            self.benchmark_scorecard = run_investor_benchmark_suite(&self.workspace_root);
            self.primary_view = PrimaryView::Benchmarks;
            return;
        }
        if raw == "/workflows" {
            self.composer_input.clear();
            self.primary_view = PrimaryView::Scheduled;
            return;
        }
        if raw == "/check" {
            self.composer_input.clear();
            self.drawer_open = true;
            self.drawer_tab = DrawerTab::FilesChecks;
            self.trigger_diagnostics();
            return;
        }
        if raw == "/diff" {
            self.composer_input.clear();
            self.drawer_open = true;
            self.drawer_tab = DrawerTab::Diff;
            return;
        }
        if raw == "/undo" {
            self.composer_input.clear();
            if let Some(latest) = self.checkpoints.first().cloned() {
                if let Ok(restored) = restore_checkpoint(&self.workspace_root, &latest) {
                    self.files = restored;
                    self.checkpoint_notice = Some(format!("Restored '{}'", latest.label));
                }
            }
            return;
        }
        if let Some(mode_arg) = raw.strip_prefix("/mode ") {
            if let Some(m) = PermissionMode::parse_loose(mode_arg) {
                self.permission_mode = m;
                self.composer_input.clear();
                return;
            }
        }
        if let Some(eff_arg) = raw.strip_prefix("/effort ") {
            if let Some(e) = ReasoningEffort::parse_loose(eff_arg) {
                self.effort = e;
                self.composer_input.clear();
                return;
            }
        }

        let (effective_prompt, force_plan, force_swarm) = if let Some(rest) =
            raw.strip_prefix("/plan ")
        {
            (rest.trim().to_string(), true, false)
        } else if let Some(rest) = raw.strip_prefix("/swarm ") {
            (rest.trim().to_string(), false, true)
        } else {
            (
                raw.clone(),
                self.permission_mode == PermissionMode::Plan,
                self.permission_mode == PermissionMode::Auto,
            )
        };

        if effective_prompt.len() < 2 {
            return;
        }

        // Ensure an active persisted thread exists
        let thread_id = match self.active_thread_id() {
            Some(id) if self.sessions.iter().any(|s| s.id == id) => id,
            _ => {
                let route_id = self.routes[self.selected_route_idx].id.clone();
                let new_thread = SessionThread::new(
                    derive_thread_title(&effective_prompt),
                    &self.workspace_root,
                    &self.branch,
                    self.permission_mode,
                    self.effort,
                    &route_id,
                );
                let id = new_thread.id.clone();
                self.sessions.insert(0, new_thread);
                self.primary_view = PrimaryView::Thread(id.clone());
                id
            }
        };

        // Append user message to active thread
        if let Some(thread) = self.sessions.iter_mut().find(|s| s.id == thread_id) {
            thread.messages.push(ThreadMessage {
                id: format!("msg-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                role: "user".to_string(),
                content: raw.clone(),
                timestamp: Utc::now().format("%H:%M").to_string(),
                model_used: None,
                edited_paths: Vec::new(),
                trace_steps: Vec::new(),
                usage: None,
            });
            thread.status = "running".to_string();
            thread.permission_mode = self.permission_mode;
            thread.effort = self.effort;
            thread.model_route_id = self.routes[self.selected_route_idx].id.clone();
            thread.updated_at = Utc::now().format("%H:%M UTC").to_string();
        }
        self.persist_sessions();

        // Capture automatic PreMission rollback checkpoint before any edits
        if !force_plan {
            if let Ok((_, timeline)) = create_checkpoint(
                &self.workspace_root,
                &format!(
                    "Before: {}",
                    effective_prompt.chars().take(36).collect::<String>()
                ),
                CheckpointTrigger::PreMission,
                &self.files,
            ) {
                self.checkpoints = timeline;
            }
        }

        // Include brief recent thread memory for multi-turn continuity
        let context_prompt = self
            .sessions
            .iter()
            .find(|s| s.id == thread_id)
            .map(|t| {
                if t.messages.len() <= 1 {
                    effective_prompt.clone()
                } else {
                    let prior: Vec<String> = t
                        .messages
                        .iter()
                        .rev()
                        .skip(1)
                        .take(4)
                        .rev()
                        .map(|m| {
                            format!(
                                "[{}] {}",
                                m.role,
                                m.content.chars().take(350).collect::<String>()
                            )
                        })
                        .collect();
                    format!(
                        "CONVERSATION HISTORY:\n{}\n\nLATEST USER MESSAGE:\n{}",
                        prior.join("\n"),
                        effective_prompt
                    )
                }
            })
            .unwrap_or_else(|| effective_prompt.clone());

        self.composer_input.clear();
        self.mission_error = None;
        self.live_trace.clear();
        self.is_running_mission = true;
        self.running_thread_id = Some(thread_id.clone());

        let root = self.workspace_root.clone();
        let idx_clone = self.repo_index.clone();
        let route = self.routes[self.selected_route_idx].clone();
        let effort = self.effort;
        let web = self.enable_web_grounding;
        let bg_tx = self.bg_tx.clone();

        let (trace_tx, mut trace_rx) = mpsc::unbounded_channel();
        let bg_tx_trace = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace(step));
            }
        });

        self.tokio_handle.spawn(async move {
            let result = run_autonomous_v3_mission_with_effort(
                &root,
                &idx_clone,
                &context_prompt,
                &route,
                effort,
                web,
                force_plan,
                force_swarm,
                trace_tx,
            )
            .await
            .map_err(|e| e.to_string());
            let _ = bg_tx.send(BgEvent::MissionDone { thread_id, result });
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
            self.pty_status_notice =
                Some("ConPTY shell not active — click Restart Shell.".to_string());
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
                self.pty_status_notice = Some(format!("Approval required: {}", reason));
            }
            Ok(_) => {
                self.pty_status_notice = None;
            }
            Err(err) => {
                self.pty_status_notice = Some(format!("Blocked by policy: {}", err));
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
                    self.drawer_open = true;
                    self.drawer_tab = DrawerTab::Terminal;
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
                BgEvent::MissionDone { thread_id, result } => {
                    self.is_running_mission = false;
                    self.running_thread_id = None;
                    self.audit_events = load_recent_audit_events(&self.workspace_root, 80);
                    let captured_trace = std::mem::take(&mut self.live_trace);

                    match result {
                        Ok(outcome) => {
                            self.session_usage.accumulate(&outcome.total_usage);
                            let mut edited_paths: Vec<String> = Vec::new();
                            if !outcome.edited_files.is_empty() {
                                apply_edits_preserving_baseline(
                                    &mut self.files,
                                    &outcome.edited_files,
                                );
                                for ed in &outcome.edited_files {
                                    if !edited_paths.contains(&ed.path) {
                                        edited_paths.push(ed.path.clone());
                                    }
                                }
                                if let Some(first) = outcome.edited_files.first() {
                                    self.active_diff_file_idx = self
                                        .files
                                        .iter()
                                        .position(|f| f.relative_path == first.path);
                                    self.drawer_open = true;
                                    self.drawer_tab = DrawerTab::Diff;
                                }
                            }
                            self.diagnostics_report = outcome.diagnostics.clone();
                            self.worktrees =
                                list_worktrees(&self.workspace_root).unwrap_or_default();

                            let mut body = outcome.architecture_summary.clone();
                            if !outcome.tasks.is_empty() {
                                body.push_str("\n\nPlanned Worktree DAG:");
                                for t in &outcome.tasks {
                                    body.push_str(&format!(
                                        "\n- [{}] {} ({}) — {}",
                                        t.role, t.title, t.worktree_branch, t.summary
                                    ));
                                }
                            }
                            if !outcome.verification_notes.is_empty() {
                                body.push_str("\n\nVerification:\n");
                                body.push_str(&outcome.verification_notes.join("\n"));
                            }

                            if let Some(thread) =
                                self.sessions.iter_mut().find(|s| s.id == thread_id)
                            {
                                thread.messages.push(ThreadMessage {
                                    id: format!(
                                        "msg-{}",
                                        &uuid::Uuid::new_v4().simple().to_string()[..8]
                                    ),
                                    role: "assistant".to_string(),
                                    content: body,
                                    timestamp: Utc::now().format("%H:%M").to_string(),
                                    model_used: Some(outcome.model_used.clone()),
                                    edited_paths: edited_paths.clone(),
                                    trace_steps: captured_trace,
                                    usage: Some(outcome.total_usage.clone()),
                                });
                                thread.status = if edited_paths.is_empty() {
                                    "idle".to_string()
                                } else {
                                    "review_ready".to_string()
                                };
                                thread.updated_at = Utc::now().format("%H:%M UTC").to_string();
                            }
                            self.persist_sessions();
                            self.trigger_repo_index();
                        }
                        Err(err) => {
                            self.mission_error = Some(err.clone());
                            if let Some(thread) =
                                self.sessions.iter_mut().find(|s| s.id == thread_id)
                            {
                                thread.messages.push(ThreadMessage {
                                    id: format!(
                                        "msg-{}",
                                        &uuid::Uuid::new_v4().simple().to_string()[..8]
                                    ),
                                    role: "system".to_string(),
                                    content: format!("Agent run error: {}", err),
                                    timestamp: Utc::now().format("%H:%M").to_string(),
                                    model_used: None,
                                    edited_paths: Vec::new(),
                                    trace_steps: captured_trace,
                                    usage: None,
                                });
                                thread.status = "error".to_string();
                                thread.updated_at = Utc::now().format("%H:%M UTC").to_string();
                            }
                            self.persist_sessions();
                        }
                    }
                }
                BgEvent::WorkflowDone(outcome) => {
                    self.is_running_workflow = false;
                    if let Some(wf) = self
                        .workflows
                        .iter_mut()
                        .find(|w| w.id == outcome.workflow_id)
                    {
                        wf.last_run_at = Some(outcome.finished_at.clone());
                        wf.last_status = outcome.overall_status.clone();
                        wf.last_run_trace = outcome.node_traces.clone();
                    }
                    self.persist_workflows();
                    self.files = load_workspace_from_disk(&self.workspace_root).unwrap_or_default();
                    self.trigger_repo_index();
                    self.trigger_diagnostics();
                }
                BgEvent::WebhookTriggered {
                    route_slug,
                    payload,
                } => {
                    if let Some(pos) = self.workflows.iter().position(|w| {
                        w.enabled
                            && matches!(
                                &w.trigger,
                                WorkflowTriggerKind::LocalWebhook { route_slug: slug, .. }
                                    if slug == &route_slug
                            )
                    }) {
                        self.launch_workflow_pipeline(pos, payload);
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

        // Background Tokio daemon tick (checks cron & Merkle file-watch triggers every 15s)
        if self.live_daemon_enabled && !self.is_running_workflow {
            let elapsed = self.last_daemon_tick.elapsed().as_secs();
            if elapsed >= 15 {
                self.last_daemon_tick = Instant::now();
                let due_ids = evaluate_due_background_workflows(
                    &mut self.workflows,
                    elapsed,
                    self.repo_index.merkle_root_hash,
                );
                if let Some(first_id) = due_ids.first() {
                    if let Some(pos) = self.workflows.iter().position(|w| w.id == *first_id) {
                        self.launch_workflow_pipeline(pos, "DAEMON_AUTO_TRIGGER".to_string());
                    }
                }
            }
        }
    }

    fn render_top_chrome(&mut self, ctx: &egui::Context, p: ThemePalette) {
        let mod_count = self.modified_file_count();
        let active_title = match &self.primary_view {
            PrimaryView::Home => "New session".to_string(),
            PrimaryView::Thread(id) => self
                .sessions
                .iter()
                .find(|s| s.id == *id)
                .map(|s| s.title.clone())
                .unwrap_or_else(|| "Session".to_string()),
            PrimaryView::Projects => "Projects & Worktrees".to_string(),
            PrimaryView::Scheduled => "Make/Integromat DAG Pipelines & Scheduled".to_string(),
            PrimaryView::Benchmarks => "Investor Benchmark Scorecard".to_string(),
            PrimaryView::Customize => "Customize".to_string(),
        };

        egui::TopBottomPanel::top("cf_workbench_top")
            .exact_height(40.0)
            .frame(
                egui::Frame::new()
                    .fill(p.canvas)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(if self.rail_open { "[|]" } else { "[>]" })
                                    .color(p.ink_muted)
                                    .monospace(),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Toggle sidebar")
                        .clicked()
                    {
                        self.rail_open = !self.rail_open;
                    }

                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(&active_title)
                            .strong()
                            .color(p.ink),
                    );
                    ui.label(
                        egui::RichText::new(format!("·  {} ({})", self.workspace_name(), self.branch))
                            .small()
                            .color(p.ink_muted),
                    );

                    // Frameless drag region in the middle
                    let drag_space = (ui.available_width() - 340.0).max(20.0);
                    let rect = ui.allocate_space(egui::vec2(drag_space, 24.0)).1;
                    let resp = ui.interact(
                        rect,
                        ui.id().with("cf_top_drag"),
                        egui::Sense::click_and_drag(),
                    );
                    if resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if resp.double_clicked() {
                        self.is_maximized = !self.is_maximized;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.is_maximized));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("X").frame(false)).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui
                            .add(
                                egui::Button::new(if self.is_maximized { "[]" } else { "[ ]" })
                                    .frame(false),
                            )
                            .clicked()
                        {
                            self.is_maximized = !self.is_maximized;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
                                self.is_maximized,
                            ));
                        }
                        if ui.add(egui::Button::new("_").frame(false)).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }

                        ui.separator();

                        let drawer_label = if mod_count > 0 {
                            format!("Workbench ({} diff)", mod_count)
                        } else if self.drawer_open {
                            "Hide Workbench".to_string()
                        } else {
                            "Workbench".to_string()
                        };
                        if ui
                            .selectable_label(self.drawer_open, drawer_label)
                            .clicked()
                        {
                            self.drawer_open = !self.drawer_open;
                        }

                        if ui.button("Open Folder").clicked() {
                            if let Some(dir) = pick_local_folder() {
                                self.reload_workspace(dir);
                            }
                        }
                    });
                });
            });
    }

    fn render_left_rail(&mut self, ctx: &egui::Context, p: ThemePalette) {
        if !self.rail_open {
            return;
        }

        let mut select_thread: Option<String> = None;
        let mut delete_thread: Option<String> = None;
        let mut toggle_theme = false;

        egui::SidePanel::left("cf_workbench_rail")
            .exact_width(236.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.rail)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(12, 12)),
            )
            .show(ctx, |ui| {
                // Brand header
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("*")
                            .color(p.accent)
                            .size(18.0)
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new("Castforge")
                            .color(p.ink)
                            .size(15.0)
                            .strong(),
                    );
                });
                ui.add_space(10.0);

                // Primary Navigation (Claude Code Desktop rhythm)
                let new_btn = egui::Button::new(
                    egui::RichText::new("+  New session").color(p.ink).strong(),
                )
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(8))
                .min_size(egui::vec2(ui.available_width(), 32.0));
                if ui.add(new_btn).clicked() {
                    self.primary_view = PrimaryView::Home;
                    self.mission_error = None;
                }

                ui.add_space(6.0);
                if rail_nav_item(ui, "Search  (Ctrl+K)", false, p) {
                    self.search_modal_open = true;
                    self.search_modal_query.clear();
                }
                if rail_nav_item(
                    ui,
                    "Projects",
                    self.primary_view == PrimaryView::Projects,
                    p,
                ) {
                    self.primary_view = PrimaryView::Projects;
                }
                if rail_nav_item(
                    ui,
                    "Workflows & Scheduled",
                    self.primary_view == PrimaryView::Scheduled,
                    p,
                ) {
                    self.primary_view = PrimaryView::Scheduled;
                }
                if rail_nav_item(
                    ui,
                    "Benchmarks (100%)",
                    self.primary_view == PrimaryView::Benchmarks,
                    p,
                ) {
                    self.primary_view = PrimaryView::Benchmarks;
                }
                if rail_nav_item(
                    ui,
                    "Customize",
                    self.primary_view == PrimaryView::Customize,
                    p,
                ) {
                    self.primary_view = PrimaryView::Customize;
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Recents")
                        .small()
                        .strong()
                        .color(p.ink_muted),
                );
                ui.add_space(4.0);

                let active_id = self.active_thread_id();
                let footer_reserve = 92.0;
                let scroll_height = (ui.available_height() - footer_reserve).max(80.0);

                egui::ScrollArea::vertical()
                    .id_salt("cf_recent_threads")
                    .max_height(scroll_height)
                    .show(ui, |ui| {
                        if self.sessions.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(
                                    "No sessions yet.\nStart a prompt to create your first persisted thread.",
                                )
                                .small()
                                .color(p.ink_muted),
                            );
                        } else {
                            for sess in &self.sessions {
                                let is_selected = active_id.as_deref() == Some(sess.id.as_str());
                                let status_dot = match sess.status.as_str() {
                                    "running" => "● ",
                                    "review_ready" => "◆ ",
                                    "error" => "! ",
                                    _ => "",
                                };
                                let label = format!(
                                    "{}{}",
                                    status_dot,
                                    sess.title.chars().take(24).collect::<String>()
                                );
                                ui.horizontal(|ui| {
                                    let row_resp = ui.selectable_label(
                                        is_selected,
                                        egui::RichText::new(label).color(if is_selected {
                                            p.ink
                                        } else {
                                            p.ink_muted
                                        }),
                                    );
                                    if row_resp.clicked() {
                                        select_thread = Some(sess.id.clone());
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("x")
                                                            .small()
                                                            .color(p.ink_muted),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                delete_thread = Some(sess.id.clone());
                                            }
                                        },
                                    );
                                });
                            }
                        }
                    });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        let mode_label = match self.theme_mode {
                            ThemeMode::Light => "Dark Mode",
                            ThemeMode::Dark => "Light Mode",
                        };
                        if ui.button(mode_label).clicked() {
                            toggle_theme = true;
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "${:.4}",
                                self.session_usage.estimated_cost_usd
                            ))
                            .small()
                            .monospace()
                            .color(p.ink_muted),
                        );
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "{} files · {}",
                            self.repo_index.files.len(),
                            self.backdrop_label
                        ))
                        .small()
                        .color(p.ink_muted),
                    );
                    ui.separator();
                });
            });

        if let Some(id) = select_thread {
            self.primary_view = PrimaryView::Thread(id);
        }
        if let Some(del_id) = delete_thread {
            self.sessions.retain(|s| s.id != del_id);
            if self.active_thread_id().as_deref() == Some(del_id.as_str()) {
                self.primary_view = PrimaryView::Home;
            }
            self.persist_sessions();
        }
        if toggle_theme {
            self.theme_mode = match self.theme_mode {
                ThemeMode::Light => ThemeMode::Dark,
                ThemeMode::Dark => ThemeMode::Light,
            };
            apply_workbench_theme(ctx, self.theme_mode);
        }
    }

    fn render_floating_composer(&mut self, ui: &mut egui::Ui, p: ThemePalette, placeholder: &str) {
        let mut submit_now = false;

        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(14))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                let edit_resp = ui.add(
                    egui::TextEdit::multiline(&mut self.composer_input)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .frame(false)
                        .hint_text(placeholder),
                );
                if edit_resp.has_focus()
                    && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter))
                {
                    submit_now = true;
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    // Permission Mode dropdown
                    egui::ComboBox::from_id_salt("cf_perm_mode")
                        .width(126.0)
                        .selected_text(self.permission_mode.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.permission_mode,
                                PermissionMode::Plan,
                                PermissionMode::Plan.label(),
                            );
                            ui.selectable_value(
                                &mut self.permission_mode,
                                PermissionMode::Ask,
                                PermissionMode::Ask.label(),
                            );
                            ui.selectable_value(
                                &mut self.permission_mode,
                                PermissionMode::Auto,
                                PermissionMode::Auto.label(),
                            );
                        });

                    // Multi-Provider Model Route selector
                    let current_route_name = self.routes[self.selected_route_idx]
                        .display_name
                        .clone();
                    egui::ComboBox::from_id_salt("cf_model_route")
                        .width(185.0)
                        .selected_text(current_route_name)
                        .show_ui(ui, |ui| {
                            for (idx, r) in self.routes.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.selected_route_idx,
                                    idx,
                                    &r.display_name,
                                );
                            }
                        });

                    // Effort selector
                    egui::ComboBox::from_id_salt("cf_effort_level")
                        .width(86.0)
                        .selected_text(format!("Effort: {}", self.effort.label()))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.effort,
                                ReasoningEffort::Low,
                                "Low (Fast)",
                            );
                            ui.selectable_value(
                                &mut self.effort,
                                ReasoningEffort::Medium,
                                "Medium",
                            );
                            ui.selectable_value(
                                &mut self.effort,
                                ReasoningEffort::High,
                                "High (Deep)",
                            );
                        });

                    ui.checkbox(&mut self.enable_web_grounding, "Web");

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let send_btn = egui::Button::new(
                            egui::RichText::new(if self.is_running_mission {
                                "Running..."
                            } else {
                                "Send ->"
                            })
                            .color(egui::Color32::WHITE)
                            .strong(),
                        )
                        .fill(p.accent)
                        .corner_radius(egui::CornerRadius::same(8))
                        .min_size(egui::vec2(84.0, 28.0));

                        if ui
                            .add_enabled(
                                !self.is_running_mission
                                    && !self.composer_input.trim().is_empty(),
                                send_btn,
                            )
                            .clicked()
                        {
                            submit_now = true;
                        }
                    });
                });
            });

        if submit_now {
            self.handle_composer_submit(None);
        }
    }

    fn render_home_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let avail_w = ui.available_width();
        let col_w = avail_w.min(740.0);
        let side_pad = ((avail_w - col_w) * 0.5).max(16.0);
        let top_pad = (ui.available_height() * 0.16).clamp(36.0, 120.0);

        ui.add_space(top_pad);
        ui.horizontal(|ui| {
            ui.add_space(side_pad);
            ui.vertical(|ui| {
                ui.set_width(col_w);

                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("*")
                            .size(28.0)
                            .color(p.accent)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "What are we shipping in {}?",
                            self.workspace_name()
                        ))
                        .size(26.0)
                        .strong()
                        .color(p.ink),
                    );
                    ui.add_space(4.0);
                    let enabled_hooks = self.hooks.iter().filter(|h| h.enabled).count();
                    let contract_status = if self.agents_doc.exists_on_disk {
                        format!("{} live", self.agents_doc.filename)
                    } else {
                        "AGENTS.md unset".to_string()
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "Branch {}  ·  {}  ·  {} deterministic hook(s) active",
                            self.branch, contract_status, enabled_hooks
                        ))
                        .small()
                        .color(p.ink_muted),
                    );
                });

                ui.add_space(24.0);
                self.render_floating_composer(
                    ui,
                    p,
                    "Describe a task, attach @src/file.rs, or type /plan, /swarm, /check, /diff...",
                );

                ui.add_space(16.0);
                // Clean 3-action workflow prompts (not fake chats — just instant composer prefills)
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Quick actions:").small().color(p.ink_muted));
                    if ui.button("Diagnose compiler & fix errors").clicked() {
                        self.composer_input =
                            "Run workspace diagnostics, inspect any failing files, apply surgical fixes, and re-verify."
                                .to_string();
                    }
                    if ui.button("Plan parallel worktree refactor").clicked() {
                        self.permission_mode = PermissionMode::Plan;
                        self.composer_input =
                            "/plan Design a non-overlapping multi-worktree refactor for the highest-risk module in this repo."
                                .to_string();
                    }
                    if ui.button("Open Terminal (ConPTY)").clicked() {
                        self.drawer_open = true;
                        self.drawer_tab = DrawerTab::Terminal;
                    }
                });
            });
        });
    }

    fn render_thread_view(&mut self, ui: &mut egui::Ui, p: ThemePalette, thread_id: String) {
        let mut open_diff_path: Option<String> = None;
        let mut approve_idx: Option<usize> = None;
        let mut deny_idx: Option<usize> = None;

        let Some(thread_snapshot) = self.sessions.iter().find(|s| s.id == thread_id).cloned() else {
            self.primary_view = PrimaryView::Home;
            return;
        };

        let avail_w = ui.available_width();
        let col_w = avail_w.min(780.0);
        let side_pad = ((avail_w - col_w) * 0.5).max(12.0);
        let composer_reserve = 175.0;
        let stream_h = (ui.available_height() - composer_reserve).max(140.0);

        egui::ScrollArea::vertical()
            .id_salt("cf_thread_stream")
            .max_height(stream_h)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(side_pad);
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.add_space(10.0);

                        for msg in &thread_snapshot.messages {
                            if msg.role == "user" {
                                egui::Frame::new()
                                    .fill(p.surface_subtle)
                                    .corner_radius(egui::CornerRadius::same(12))
                                    .inner_margin(egui::Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new("You")
                                                    .small()
                                                    .strong()
                                                    .color(p.ink),
                                            );
                                            ui.label(
                                                egui::RichText::new(&msg.timestamp)
                                                    .small()
                                                    .color(p.ink_muted),
                                            );
                                        });
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new(&msg.content).color(p.ink));
                                    });
                            } else {
                                egui::Frame::new()
                                    .fill(p.surface)
                                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                                    .corner_radius(egui::CornerRadius::same(12))
                                    .inner_margin(egui::Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new("*")
                                                    .color(p.accent)
                                                    .strong(),
                                            );
                                            ui.label(
                                                egui::RichText::new(
                                                    msg.model_used
                                                        .as_deref()
                                                        .unwrap_or("Castforge Agent"),
                                                )
                                                .small()
                                                .strong()
                                                .color(p.ink),
                                            );
                                            ui.label(
                                                egui::RichText::new(&msg.timestamp)
                                                    .small()
                                                    .color(p.ink_muted),
                                            );
                                            if let Some(u) = &msg.usage {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "· {} in / {} out · ${:.4}",
                                                        u.input_tokens,
                                                        u.output_tokens,
                                                        u.estimated_cost_usd
                                                    ))
                                                    .small()
                                                    .monospace()
                                                    .color(p.ink_muted),
                                                );
                                            }
                                        });

                                        // Collapsible Tool & Hook Trace Disclosure
                                        if !msg.trace_steps.is_empty() {
                                            ui.add_space(6.0);
                                            egui::CollapsingHeader::new(
                                                egui::RichText::new(format!(
                                                    "Tool & hook trace ({} steps)",
                                                    msg.trace_steps.len()
                                                ))
                                                .small()
                                                .color(p.ink_muted),
                                            )
                                            .id_salt(format!("trace_{}", msg.id))
                                            .show(ui, |ui| {
                                                for step in &msg.trace_steps {
                                                    let c = if step.status == "error" {
                                                        p.red_fg
                                                    } else if step.tool.starts_with("hook_") {
                                                        p.amber_fg
                                                    } else {
                                                        p.green_fg
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "[{}] T{} {} — {}",
                                                            step.timestamp,
                                                            step.turn,
                                                            step.tool,
                                                            step.summary
                                                        ))
                                                        .small()
                                                        .monospace()
                                                        .color(c),
                                                    );
                                                }
                                            });
                                        }

                                        ui.add_space(6.0);
                                        ui.label(egui::RichText::new(&msg.content).color(p.ink));

                                        // Inline Edited File Strips -> jump straight to Right Split Diff Drawer
                                        if !msg.edited_paths.is_empty() {
                                            ui.add_space(10.0);
                                            for path in &msg.edited_paths {
                                                egui::Frame::new()
                                                    .fill(p.surface_subtle)
                                                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                                                    .corner_radius(egui::CornerRadius::same(8))
                                                    .inner_margin(egui::Margin::symmetric(10, 6))
                                                    .show(ui, |ui| {
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                egui::RichText::new("Edited")
                                                                    .small()
                                                                    .strong()
                                                                    .color(p.green_fg),
                                                            );
                                                            ui.label(
                                                                egui::RichText::new(path)
                                                                    .small()
                                                                    .monospace()
                                                                    .color(p.ink),
                                                            );
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if ui
                                                                        .button("Review Diff ->")
                                                                        .clicked()
                                                                    {
                                                                        open_diff_path =
                                                                            Some(path.clone());
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                ui.add_space(4.0);
                                            }
                                        }
                                    });
                            }
                            ui.add_space(10.0);
                        }

                        // Live streaming tool execution card
                        if self.is_running_mission
                            && self.running_thread_id.as_deref() == Some(thread_id.as_str())
                        {
                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.accent))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(
                                            egui::RichText::new(
                                                "Autonomous agent executing tools & hooks...",
                                            )
                                            .strong()
                                            .color(p.ink),
                                        );
                                    });
                                    for step in self.live_trace.iter().rev().take(6).rev() {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "  [{}] T{} {} -> {}",
                                                step.timestamp,
                                                step.turn,
                                                step.tool,
                                                step.summary
                                            ))
                                            .small()
                                            .monospace()
                                            .color(p.ink_muted),
                                        );
                                    }
                                });
                            ui.add_space(10.0);
                        }

                        // Inline Terminal / Command Approval Gate Banner
                        for (idx, item) in self.pending_approvals.iter().enumerate() {
                            egui::Frame::new()
                                .fill(p.amber_bg)
                                .stroke(egui::Stroke::new(1.0_f32, p.amber_fg))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Approval needed ({}): {}",
                                                item.operation, item.command
                                            ))
                                            .small()
                                            .strong()
                                            .color(p.amber_fg),
                                        );
                                        if ui.button("Approve").clicked() {
                                            approve_idx = Some(idx);
                                        }
                                        if ui.button("Deny").clicked() {
                                            deny_idx = Some(idx);
                                        }
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
                });
            });

        if let Some(path) = open_diff_path {
            self.active_diff_file_idx = self.files.iter().position(|f| f.relative_path == path);
            self.drawer_open = true;
            self.drawer_tab = DrawerTab::Diff;
        }
        if let Some(i) = approve_idx {
            let item = self.pending_approvals.remove(i);
            self.send_pty_command(item.command, true);
        }
        if let Some(i) = deny_idx {
            self.pending_approvals.remove(i);
        }

        // Bottom anchored composer
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(side_pad);
            ui.vertical(|ui| {
                ui.set_width(col_w);
                self.render_floating_composer(
                    ui,
                    p,
                    "Reply to agent, attach @file.rs, or run /diff /check /undo...",
                );
            });
        });
    }

    fn render_projects_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut merge_branch: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("cf_projects_scroll")
            .show(ui, |ui| {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 48.0).min(860.0));

                        ui.label(
                            egui::RichText::new("Projects & Parallel Git Worktrees")
                                .size(22.0)
                                .strong()
                                .color(p.ink),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Active workspace: {} (branch {})",
                                self.workspace_root.display(),
                                self.branch
                            ))
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(12.0);

                        ui.horizontal(|ui| {
                            if ui.button("Open Local Folder...").clicked() {
                                if let Some(dir) = pick_local_folder() {
                                    self.reload_workspace(dir);
                                }
                            }
                            if ui.button("Clone Public HTTPS Repo...").clicked() {
                                self.clone_modal_open = true;
                                self.clone_error = None;
                            }
                            if ui
                                .add_enabled(!self.is_indexing, egui::Button::new("Rebuild BM25 Index"))
                                .clicked()
                            {
                                self.trigger_repo_index();
                            }
                        });

                        ui.add_space(18.0);
                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    egui::RichText::new("Isolated Git Worktrees")
                                        .strong()
                                        .color(p.ink),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.new_worktree_branch)
                                            .desired_width(240.0)
                                            .hint_text("wt/agent-branch"),
                                    );
                                    if ui.button("+ Create Worktree").clicked() {
                                        let b = self.new_worktree_branch.trim().to_string();
                                        match create_agent_worktree(
                                            &self.workspace_root,
                                            &b,
                                            "User",
                                            Vec::new(),
                                        ) {
                                            Ok(wt) => {
                                                self.worktree_notice = Some(format!(
                                                    "Created worktree {} at {}",
                                                    wt.branch, wt.path
                                                ));
                                                self.worktrees =
                                                    list_worktrees(&self.workspace_root)
                                                        .unwrap_or_default();
                                            }
                                            Err(e) => self.worktree_notice = Some(e.to_string()),
                                        }
                                    }
                                    if ui.button("Refresh").clicked() {
                                        self.worktrees = list_worktrees(&self.workspace_root)
                                            .unwrap_or_default();
                                    }
                                });

                                if let Some(n) = &self.worktree_notice {
                                    ui.add_space(4.0);
                                    ui.label(egui::RichText::new(n).small().color(p.accent));
                                }

                                ui.add_space(8.0);
                                if self.worktrees.is_empty() {
                                    ui.label(
                                        egui::RichText::new(
                                            "No Git worktrees detected (open a Git repository to spawn parallel branches).",
                                        )
                                        .small()
                                        .color(p.ink_muted),
                                    );
                                } else {
                                    for wt in &self.worktrees {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&wt.branch)
                                                    .strong()
                                                    .monospace()
                                                    .color(p.ink),
                                            );
                                            ui.label(
                                                egui::RichText::new(&wt.path)
                                                    .small()
                                                    .color(p.ink_muted),
                                            );
                                            if wt.branch != self.branch
                                                && wt.branch != "detached"
                                                && ui.button("Merge --no-ff").clicked()
                                            {
                                                merge_branch = Some(wt.branch.clone());
                                            }
                                        });
                                    }
                                }
                            });

                        ui.add_space(16.0);
                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    egui::RichText::new(format!(
                                        "50k-File BM25 Symbol Index ({} files, {}ms)",
                                        self.repo_index.files.len(),
                                        self.repo_index.index_duration_ms
                                    ))
                                    .strong()
                                    .color(p.ink),
                                );
                                ui.add_space(6.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.index_query)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Search symbols, functions, or concepts across repository..."),
                                );
                                ui.add_space(6.0);
                                if !self.index_query.trim().is_empty() {
                                    for hit in self.repo_index.query_bm25(&self.index_query, 15) {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{:5.2}  {} ({}L)  {:?}",
                                                hit.score,
                                                hit.relative_path,
                                                hit.line_count,
                                                hit.matched_symbols
                                            ))
                                            .small()
                                            .monospace()
                                            .color(p.ink),
                                        );
                                    }
                                }
                            });
                    });
                });
            });

        if let Some(branch_to_merge) = merge_branch {
            let _ = create_checkpoint(
                &self.workspace_root,
                &format!("Before merge {}", branch_to_merge),
                CheckpointTrigger::PreMerge,
                &self.files,
            );
            match merge_agent_worktree(&self.workspace_root, &branch_to_merge) {
                Ok(out) => {
                    self.worktree_notice = Some(format!("Merged {}: {}", branch_to_merge, out));
                    self.files = load_workspace_from_disk(&self.workspace_root).unwrap_or_default();
                    self.checkpoints = load_checkpoints(&self.workspace_root);
                }
                Err(e) => self.worktree_notice = Some(e.to_string()),
            }
        }
    }

    fn render_scheduled_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut run_now_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        let mut changed = false;
        let mut wf_changed = false;
        let mut launch_wf_idx: Option<usize> = None;
        let mut start_webhook = false;
        let mut add_node_kind: Option<WorkflowNodeKind> = None;
        let mut remove_node_idx: Option<usize> = None;
        let mut add_new_pipeline = false;

        egui::ScrollArea::vertical()
            .id_salt("cf_scheduled_scroll")
            .show(ui, |ui| {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 48.0).min(880.0));

                        // -------------------------------------------------------------
                        // Make/Integromat Visual Multi-Node DAG Pipeline Builder
                        // -------------------------------------------------------------
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Make / Integromat Multi-Node DAG Pipelines")
                                    .size(22.0)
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
                                "Chain triggers into Agent Missions, Filter/Router gates, Shell checks, MCP tools, HTTP webhooks, and Git actions using {{trigger.payload}}, {{prev.output}}, and {{node.<id>.output}}.",
                            )
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(10.0);

                        // Pipeline Selector Tabs
                        ui.horizontal_wrapped(|ui| {
                            for (i, wf) in self.workflows.iter().enumerate() {
                                let label = format!(
                                    "{} ({})",
                                    wf.name,
                                    wf.trigger.label()
                                );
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
                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::same(14))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let wf = &mut self.workflows[sel_idx];

                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut wf.enabled, "Enabled").changed() {
                                            wf_changed = true;
                                        }
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut wf.name)
                                                    .desired_width(240.0),
                                            )
                                            .changed()
                                        {
                                            wf_changed = true;
                                        }
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "[TRIGGER: {}]  ·  Status: {}",
                                                wf.trigger.label(),
                                                wf.last_status
                                            ))
                                            .small()
                                            .strong()
                                            .color(p.accent),
                                        );
                                    });
                                    ui.add_space(8.0);

                                    // Visual DAG Node Cards
                                    for (n_idx, node) in wf.nodes.iter_mut().enumerate() {
                                        if n_idx > 0 {
                                            ui.label(
                                                egui::RichText::new("      |\n      v")
                                                    .small()
                                                    .monospace()
                                                    .color(p.ink_muted),
                                            );
                                        }
                                        egui::Frame::new()
                                            .fill(p.surface_subtle)
                                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                                            .corner_radius(egui::CornerRadius::same(10))
                                            .inner_margin(egui::Margin::same(10))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "#{} [{}]",
                                                            n_idx + 1,
                                                            node.kind.badge()
                                                        ))
                                                        .small()
                                                        .strong()
                                                        .monospace()
                                                        .color(p.accent),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(
                                                                &mut node.title,
                                                            )
                                                            .desired_width(220.0),
                                                        )
                                                        .changed()
                                                    {
                                                        wf_changed = true;
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "id: {}",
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
                                                            if ui.button("Remove Node").clicked() {
                                                                remove_node_idx = Some(n_idx);
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(4.0);
                                                match &mut node.kind {
                                                    WorkflowNodeKind::AgentMission {
                                                        prompt_template,
                                                        ..
                                                    } => {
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
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                egui::RichText::new(format!(
                                                                    "Condition: {}",
                                                                    operator.label()
                                                                ))
                                                                .small()
                                                                .color(p.ink),
                                                            );
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        target_value,
                                                                    )
                                                                    .desired_width(200.0),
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
                                                        ui.horizontal(|ui| {
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        server_name,
                                                                    )
                                                                    .desired_width(110.0),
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
                                                                    .desired_width(130.0),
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
                                                                    .desired_width(240.0),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                        });
                                                    }
                                                    WorkflowNodeKind::HttpWebhookAction {
                                                        url,
                                                        body_template,
                                                        ..
                                                    } => {
                                                        ui.horizontal(|ui| {
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(url)
                                                                        .desired_width(240.0),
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
                                                                    .desired_width(240.0),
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
                                                        ui.horizontal(|ui| {
                                                            if ui
                                                                .add(
                                                                    egui::TextEdit::singleline(
                                                                        branch_name,
                                                                    )
                                                                    .desired_width(160.0),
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
                                                                    .desired_width(260.0),
                                                                )
                                                                .changed()
                                                            {
                                                                wf_changed = true;
                                                            }
                                                        });
                                                    }
                                                }
                                            });
                                    }

                                    ui.add_space(8.0);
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
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Trigger Payload:")
                                                .small()
                                                .color(p.ink_muted),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.workflow_test_payload,
                                            )
                                            .desired_width(340.0),
                                        );
                                        if ui
                                            .add_enabled(
                                                !self.is_running_workflow,
                                                egui::Button::new("Run DAG Pipeline Now ->"),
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
                                        for nt in &wf.last_run_trace {
                                            let badge_color = match nt.status.as_str() {
                                                "passed" => p.green_fg,
                                                "filtered_out" => p.amber_fg,
                                                _ => p.red_fg,
                                            };
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "  [{} | {} ms | exit {}] {} ({}) -> {}",
                                                    nt.status.to_uppercase(),
                                                    nt.duration_ms,
                                                    nt.exit_code,
                                                    nt.node_title,
                                                    nt.kind_badge,
                                                    nt.output.lines().next().unwrap_or("")
                                                ))
                                                .small()
                                                .monospace()
                                                .color(badge_color),
                                            );
                                        }
                                    }
                                });
                        }

                        ui.add_space(22.0);
                        ui.label(
                            egui::RichText::new("Quick Single-Prompt Scheduled Automations")
                                .size(18.0)
                                .strong()
                                .color(p.ink),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Persisted in .castforge/automations.json — run recurring checks or trigger any automation immediately.",
                            )
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(10.0);

                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(egui::RichText::new("New Automation").strong().color(p.ink));
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.new_auto_name)
                                            .desired_width(220.0)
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
                                        },
                                    );
                                    self.new_auto_name.clear();
                                    self.new_auto_prompt.clear();
                                    changed = true;
                                }
                            });

                        ui.add_space(16.0);
                        if self.automations.is_empty() {
                            ui.label(
                                egui::RichText::new(
                                    "No automations configured yet. Add one above to run repeatable repository audits.",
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
                                        ui.horizontal(|ui| {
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
                }],
                last_run_at: None,
                last_status: "ready".to_string(),
                last_run_trace: Vec::new(),
                interval_elapsed_secs: 0,
                last_observed_merkle: 0,
            });
            self.selected_workflow_idx = self.workflows.len() - 1;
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
                });
                wf_changed = true;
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
            self.primary_view = PrimaryView::Home;
            self.handle_composer_submit(Some(prompt));
        }
        if changed {
            self.persist_automations();
        }
    }

    fn render_benchmarks_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut rerun_bench = false;

        egui::ScrollArea::vertical()
            .id_salt("cf_benchmarks_scroll")
            .show(ui, |ui| {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 48.0).min(880.0));

                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Investor-Grade Deterministic Evaluation Suite")
                                    .size(22.0)
                                    .strong()
                                    .color(p.ink),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Re-Run Benchmark Suite (/bench)").clicked() {
                                    rerun_bench = true;
                                }
                            });
                        });
                        ui.label(
                            egui::RichText::new(format!(
                                "Zero-mock in-process verification across all 4 core Castforge pillars · Last run: {} ({} ms total)",
                                self.benchmark_scorecard.timestamp,
                                self.benchmark_scorecard.total_duration_ms
                            ))
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(14.0);

                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(16))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{:.1}%",
                                            self.benchmark_scorecard.overall_score_pct
                                        ))
                                        .size(32.0)
                                        .strong()
                                        .color(p.green_fg),
                                    );
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{}/{} Deterministic In-Process Checks Passed",
                                                self.benchmark_scorecard.total_passed,
                                                self.benchmark_scorecard.total_checks
                                            ))
                                            .strong()
                                            .color(p.ink),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                "16 native Claude Code + Codex tools active · Pooled MCP stdio JSON-RPC 2.0 · Closed-loop Stop-hook self-heal · Multi-node Make/Integromat DAG engine",
                                            )
                                            .small()
                                            .color(p.ink_muted),
                                        );
                                    });
                                });
                            });

                        ui.add_space(14.0);
                        for dim in &self.benchmark_scorecard.dimensions {
                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "[{:.0}% · {}/{}]",
                                                dim.score_pct, dim.passed_checks, dim.total_checks
                                            ))
                                            .strong()
                                            .monospace()
                                            .color(p.green_fg),
                                        );
                                        ui.label(
                                            egui::RichText::new(&dim.category)
                                                .strong()
                                                .color(p.ink),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} µs",
                                                        dim.latency_us
                                                    ))
                                                    .small()
                                                    .monospace()
                                                    .color(p.ink_muted),
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(&dim.verdict_summary)
                                            .small()
                                            .color(p.ink_muted),
                                    );
                                });
                            ui.add_space(8.0);
                        }
                    });
                });
            });

        if rerun_bench {
            self.benchmark_scorecard = run_investor_benchmark_suite(&self.workspace_root);
        }
    }

    fn render_customize_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 48.0).min(900.0));

                ui.label(
                    egui::RichText::new("Customize Hub")
                        .size(22.0)
                        .strong()
                        .color(p.ink),
                );
                ui.add_space(8.0);

                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(
                        &mut self.customize_tab,
                        CustomizeTab::AgentsMd,
                        "AGENTS.md",
                    );
                    ui.selectable_value(&mut self.customize_tab, CustomizeTab::Hooks, "Hooks");
                    ui.selectable_value(
                        &mut self.customize_tab,
                        CustomizeTab::Mcp,
                        "MCP Connectors",
                    );
                    ui.selectable_value(
                        &mut self.customize_tab,
                        CustomizeTab::ModelsVault,
                        "Models & DPAPI Vault",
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
                    CustomizeTab::AgentsMd => self.render_customize_agents_md(ui, p),
                    CustomizeTab::Hooks => self.render_customize_hooks(ui, p),
                    CustomizeTab::Mcp => self.render_customize_mcp(ui, p),
                    CustomizeTab::ModelsVault => self.render_customize_vault(ui, p),
                    CustomizeTab::AuditLog => self.render_customize_audit(ui, p),
                }
            });
        });
    }

    fn render_customize_agents_md(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal(|ui| {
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
                    match save_agents_md(
                        &self.workspace_root,
                        &self.agents_doc.filename,
                        &self.agents_doc.content,
                    ) {
                        Ok(path) => {
                            self.agents_doc.exists_on_disk = true;
                            self.agents_notice = Some(format!("Saved {}", path.display()));
                        }
                        Err(e) => self.agents_notice = Some(e.to_string()),
                    }
                }
                if ui.button("Reload").clicked() {
                    self.agents_doc = load_agents_md(&self.workspace_root);
                    self.agents_notice = Some("Reloaded from workspace root.".to_string());
                }
            });
        });
        if let Some(n) = &self.agents_notice {
            ui.label(egui::RichText::new(n).small().color(p.green_fg));
        }
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .id_salt("cf_agents_md_editor")
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.agents_doc.content)
                        .code_editor()
                        .desired_rows(22)
                        .desired_width(f32::INFINITY),
                );
            });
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
                            .desired_width(170.0)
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
                            .desired_width(160.0)
                            .hint_text("Matcher (* or edit_file)"),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_hook_cmd)
                            .desired_width(420.0)
                            .hint_text("Command or pipe-separated forbidden patterns"),
                    );
                    if ui.button("+ Add Hook").clicked()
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
        egui::ScrollArea::vertical()
            .id_salt("cf_hooks_list")
            .show(ui, |ui| {
                for (idx, rule) in self.hooks.iter_mut().enumerate() {
                    egui::Frame::new()
                        .fill(p.surface)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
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
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Remove").clicked() {
                                            delete_idx = Some(idx);
                                        }
                                    },
                                );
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
            });

        if let Some(i) = delete_idx {
            self.hooks.remove(i);
            changed = true;
        }
        if changed {
            match save_hooks_config(&self.workspace_root, &self.hooks) {
                Ok(_) => self.hooks_notice = Some("Saved .castforge/hooks.json".to_string()),
                Err(e) => self.hooks_notice = Some(e.to_string()),
            }
        }
    }

    fn render_customize_mcp(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Native Stdio JSON-RPC 2.0 MCP Connectors (.castforge/mcp.json)")
                    .small()
                    .color(p.ink_muted),
            );
            if ui
                .add_enabled(!self.is_probing_mcp, egui::Button::new("Probe Servers"))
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
                            .desired_width(110.0)
                            .hint_text("npx / uvx"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_mcp_args)
                            .desired_width(290.0)
                            .hint_text("-y @modelcontextprotocol/server-github"),
                    );
                    if ui.button("+ Add MCP").clicked() && !self.new_mcp_name.trim().is_empty() {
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
                        let _ = save_mcp_config(&self.workspace_root, &cfg);
                        self.trigger_mcp_probe();
                    }
                });
            });

        ui.add_space(10.0);
        egui::ScrollArea::vertical()
            .id_salt("cf_mcp_list")
            .show(ui, |ui| {
                if self.mcp_statuses.is_empty() {
                    ui.label(
                        egui::RichText::new("No MCP servers configured yet.")
                            .small()
                            .color(p.ink_muted),
                    );
                } else {
                    for s in &self.mcp_statuses {
                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&s.name).strong().color(p.ink),
                                    );
                                    ui.label(
                                        egui::RichText::new(if s.connected {
                                            format!("Connected · {} tools", s.tools.len())
                                        } else {
                                            s.last_error
                                                .clone()
                                                .unwrap_or_else(|| "Offline".to_string())
                                        })
                                        .small()
                                        .color(if s.connected { p.green_fg } else { p.red_fg }),
                                    );
                                });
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
                            });
                        ui.add_space(6.0);
                    }
                }

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.mcp_test_server)
                            .desired_width(120.0)
                            .hint_text("server"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.mcp_test_tool)
                            .desired_width(140.0)
                            .hint_text("tool name"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.mcp_test_args_json)
                            .desired_width(200.0)
                            .hint_text("{}"),
                    );
                    if ui.button("Invoke MCP Tool").clicked() {
                        let root = self.workspace_root.clone();
                        let srv = self.mcp_test_server.trim().to_string();
                        let tool = self.mcp_test_tool.trim().to_string();
                        let args_val = serde_json::from_str(&self.mcp_test_args_json)
                            .unwrap_or_else(|_| serde_json::json!({}));
                        let tx = self.bg_tx.clone();
                        self.tokio_handle.spawn(async move {
                            let res = invoke_workspace_mcp_tool(&root, &srv, &tool, args_val)
                                .await
                                .map_err(|e| e.to_string());
                            let _ = tx.send(BgEvent::McpToolOutput(res));
                        });
                    }
                });
                if let Some(out) = &self.mcp_test_output {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(out).small().monospace().color(p.ink));
                }
            });
    }

    fn render_customize_vault(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        if let Some(n) = &self.vault_notice {
            ui.label(egui::RichText::new(n).small().color(p.green_fg));
            ui.add_space(4.0);
        }

        let vault_summary = inspect_encrypted_vault_summary(&self.workspace_root);
        let needs_unlock = workspace_needs_pin_unlock(&self.workspace_root);

        egui::ScrollArea::vertical()
            .id_salt("cf_vault_scroll")
            .show(ui, |ui| {
                // -------------------------------------------------------------
                // GitHub-Safe 4-Digit PIN Encrypted Sync Vault (.castforge-vault.enc.json)
                // -------------------------------------------------------------
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(egui::Stroke::new(1.0_f32, p.accent))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(
                                    "GitHub Encrypted Key Sync (.castforge-vault.enc.json · 4-Digit PIN)",
                                )
                                .strong()
                                .color(p.ink),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if vault_summary.is_some() {
                                    if ui.button("Prompt 4-Digit PIN").clicked() {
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
                                "Encrypts your NVIDIA NIM and provider API keys with PBKDF2-HMAC-SHA256 (600,000 rounds) + AES-256-GCM so .castforge-vault.enc.json can be pushed to GitHub safely. When you git pull on your computer, the app asks for your 4-digit PIN.",
                            )
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(6.0);

                        if let Some(ref sum) = vault_summary {
                            let status_txt = if needs_unlock {
                                format!(
                                    "LOCKED on this machine · Stored keys: [{}] · Updated {}",
                                    sum.provider_labels.join(", "),
                                    sum.updated_at
                                )
                            } else {
                                format!(
                                    "SYNCED & UNLOCKED · Encrypted keys in repo: [{}] · Updated {}",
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
                        }

                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new("4-Digit PIN:").small().color(p.ink));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.vault_pin_input)
                                    .password(true)
                                    .desired_width(90.0)
                                    .hint_text("e.g. 4829"),
                            );
                            self.vault_pin_input.retain(|c| c.is_ascii_digit());
                            if self.vault_pin_input.len() > 4 {
                                self.vault_pin_input.truncate(4);
                            }

                            ui.label(
                                egui::RichText::new("Optional Repo Passphrase:")
                                    .small()
                                    .color(p.ink_muted),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.vault_passphrase_input)
                                    .password(true)
                                    .desired_width(180.0)
                                    .hint_text("Recommended if repo is public"),
                            );

                            if ui.button("Encrypt & Save for GitHub Push").clicked() {
                                let mut pending = Vec::new();
                                for (prov, val) in &self.vault_inputs {
                                    if !val.trim().is_empty() {
                                        pending.push((*prov, val.clone()));
                                    }
                                }
                                match save_secrets_to_encrypted_git_vault(
                                    &self.workspace_root,
                                    &self.vault_pin_input,
                                    &self.vault_passphrase_input,
                                    &pending,
                                ) {
                                    Ok(count) => {
                                        for val in self.vault_inputs.values_mut() {
                                            val.clear();
                                        }
                                        self.vault_statuses = inspect_vault_status();
                                        self.vault_notice = Some(format!(
                                            "Encrypted {} provider key(s) into .castforge-vault.enc.json (safe to push to GitHub). Remember your 4-digit PIN to unlock after git pull.",
                                            count
                                        ));
                                    }
                                    Err(e) => {
                                        self.vault_notice = Some(format!("Vault sync error: {}", e));
                                    }
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.checkbox(
                            &mut self.vault_sync_to_git,
                            "Also update .castforge-vault.enc.json whenever storing a key below (when 4-digit PIN is entered)",
                        );
                        ui.label(
                            egui::RichText::new(
                                "Security note: For a private GitHub repo your 4-digit PIN protects the vault; if pushing to a public GitHub repo, add the optional Repo Passphrase above too so offline 4-digit PIN guessing is prevented.",
                            )
                            .small()
                            .color(p.ink_muted),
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
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&status.label).strong().color(p.ink),
                                );
                                ui.label(
                                    egui::RichText::new(if status.configured {
                                        "Stored in Vault"
                                    } else {
                                        "Not configured"
                                    })
                                    .small()
                                    .color(if status.configured {
                                        p.green_fg
                                    } else {
                                        p.ink_muted
                                    }),
                                );
                                ui.label(
                                    egui::RichText::new(format!("· {}", status.storage_backend))
                                        .small()
                                        .color(p.ink_muted),
                                );
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let entry = self.vault_inputs.entry(status.provider).or_default();
                                let is_secret = status.provider != ProviderId::OllamaUrl;
                                let hint = match status.provider {
                                    ProviderId::Nvidia => "Enter NVIDIA NIM API key (nvapi-...)...",
                                    ProviderId::OllamaUrl => "http://127.0.0.1:11434",
                                    _ => "Enter API key (encrypted via OS DPAPI)...",
                                };
                                ui.add(
                                    egui::TextEdit::singleline(entry)
                                        .password(is_secret)
                                        .desired_width(360.0)
                                        .hint_text(hint),
                                );
                                if ui.button("Store").clicked() {
                                    let val = entry.clone();
                                    match store_secret(status.provider, &val) {
                                        Ok(_) => {
                                            entry.clear();
                                            let mut sync_msg = format!(
                                                "Encrypted {} in OS Vault.",
                                                status.label
                                            );
                                            if self.vault_sync_to_git
                                                && self.vault_pin_input.len() == 4
                                            {
                                                match save_secrets_to_encrypted_git_vault(
                                                    &self.workspace_root,
                                                    &self.vault_pin_input,
                                                    &self.vault_passphrase_input,
                                                    &[],
                                                ) {
                                                    Ok(n) => {
                                                        sync_msg = format!(
                                                            "Stored {} locally & encrypted {} key(s) into .castforge-vault.enc.json for GitHub.",
                                                            status.label, n
                                                        );
                                                    }
                                                    Err(e) => {
                                                        sync_msg = format!(
                                                            "Stored {} locally (Git sync skipped: {}).",
                                                            status.label, e
                                                        );
                                                    }
                                                }
                                            }
                                            self.vault_statuses = inspect_vault_status();
                                            self.vault_notice = Some(sync_msg);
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
                    ui.add_space(8.0);
                }
            });
    }

    fn render_customize_audit(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Chronological Security Audit Trail (.castforge/audit.jsonl)")
                    .small()
                    .color(p.ink_muted),
            );
            if ui.button("Refresh").clicked() {
                self.audit_events = load_recent_audit_events(&self.workspace_root, 80);
            }
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .id_salt("cf_audit_scroll")
            .show(ui, |ui| {
                if self.audit_events.is_empty() {
                    ui.label(
                        egui::RichText::new("No security events logged yet.")
                            .small()
                            .color(p.ink_muted),
                    );
                } else {
                    for ev in &self.audit_events {
                        let color = match ev.risk {
                            RiskTier::Blocked => p.red_fg,
                            RiskTier::ExternalSideEffect => p.amber_fg,
                            RiskTier::WorkspaceWrite => p.accent,
                            RiskTier::ReadOnly => p.green_fg,
                        };
                        ui.label(
                            egui::RichText::new(format!(
                                "[{}] {} · {} ({}) -> {} — {}",
                                ev.timestamp,
                                ev.actor,
                                ev.action,
                                ev.status,
                                ev.target,
                                ev.detail
                            ))
                            .small()
                            .monospace()
                            .color(color),
                        );
                    }
                }
            });
    }

    fn render_right_workbench_drawer(&mut self, ctx: &egui::Context, p: ThemePalette) {
        if !self.drawer_open {
            return;
        }

        egui::SidePanel::right("cf_split_workbench_drawer")
            .default_width(520.0)
            .min_width(360.0)
            .max_width(820.0)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.drawer_tab, DrawerTab::Diff, "Diff Review");
                    ui.selectable_value(&mut self.drawer_tab, DrawerTab::Terminal, "Terminal");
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
                        if ui.add(egui::Button::new("x").frame(false)).clicked() {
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
            ui.add_space(20.0);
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

        // File-level actions + Send Inline Comments to Agent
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

        // Inline comment draft box when user clicked "+ Comment" on a diff line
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

        egui::ScrollArea::vertical()
            .id_salt("cf_diff_hunks_scroll")
            .show(ui, |ui| {
                for hunk in &hunks {
                    egui::Frame::new()
                        .fill(p.canvas)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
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

                // Show unresolved inline comments for this file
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

        if accept_all {
            let content = self.files[current_idx].content.clone();
            let _ = write_confined_file(&self.workspace_root, &file_path, &content);
            self.files[current_idx].original_content = content;
        } else if revert_file {
            let orig = self.files[current_idx].original_content.clone();
            let _ = write_confined_file(&self.workspace_root, &file_path, &orig);
            self.files[current_idx].content = orig;
        } else if let Some(hid) = accept_hunk_id {
            let (next_orig, next_mod) = accept_diff_hunk(&original, &modified, &hid);
            let _ = write_confined_file(&self.workspace_root, &file_path, &next_mod);
            self.files[current_idx].original_content = next_orig;
            self.files[current_idx].content = next_mod;
        } else if let Some(hid) = reject_hunk_id {
            let next_mod = reject_diff_hunk(&original, &modified, &hid);
            let _ = write_confined_file(&self.workspace_root, &file_path, &next_mod);
            self.files[current_idx].content = next_mod;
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
            if ui.small_button("Ctrl+C").clicked() {
                if let Some(pty) = &self.pty_session {
                    let _ = pty.send_ctrl_c();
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

        let term_h = (ui.available_height() - 48.0).max(180.0);
        egui::Frame::new()
            .fill(egui::Color32::from_rgb(18, 18, 17))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("cf_pty_rows")
                    .max_height(term_h)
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
                                egui::RichText::new("ConPTY session offline.")
                                    .small()
                                    .monospace()
                                    .color(egui::Color32::from_rgb(180, 180, 170)),
                            );
                        }
                    });
            });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let input_resp = ui.add(
                egui::TextEdit::singleline(&mut self.pty_command_input)
                    .desired_width(ui.available_width() - 62.0)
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
            }
            let enter =
                input_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter || ui.button("Run").clicked() {
                let cmd = std::mem::take(&mut self.pty_command_input);
                self.send_pty_command(cmd, false);
            }
        });
    }

    fn render_drawer_checks(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        ui.horizontal(|ui| {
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
                .add_enabled(!self.is_running_diagnostics, egui::Button::new("Re-Check"))
                .clicked()
            {
                self.trigger_diagnostics();
            }
        });
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .id_salt("cf_checks_scroll")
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
                        "Workspace Files ({} loaded — read-only inspector)",
                        self.files.len()
                    ))
                    .small()
                    .strong()
                    .color(p.ink_muted),
                );
                ui.add_space(4.0);
                for (idx, f) in self.files.iter().enumerate() {
                    let selected = self.active_preview_file_idx == Some(idx);
                    if ui
                        .selectable_label(selected, egui::RichText::new(&f.relative_path).small())
                        .clicked()
                    {
                        self.active_preview_file_idx = Some(idx);
                    }
                }
                if let Some(idx) = self.active_preview_file_idx {
                    if let Some(file) = self.files.get(idx) {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.label(
                            egui::RichText::new(&file.relative_path)
                                .small()
                                .strong()
                                .color(p.ink),
                        );
                        let excerpt: String = file
                            .content
                            .lines()
                            .take(120)
                            .enumerate()
                            .map(|(i, l)| format!("{:4} | {}", i + 1, l))
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.label(egui::RichText::new(excerpt).small().monospace().color(p.ink));
                    }
                }
            });
    }

    fn render_drawer_checkpoints(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut restore_id: Option<String> = None;

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.checkpoint_label_input)
                    .desired_width(ui.available_width() - 120.0)
                    .hint_text("Snapshot label..."),
            );
            if ui.button("+ Snapshot").clicked() {
                if let Ok((_, timeline)) = create_checkpoint(
                    &self.workspace_root,
                    &self.checkpoint_label_input,
                    CheckpointTrigger::Manual,
                    &self.files,
                ) {
                    self.checkpoints = timeline;
                    self.checkpoint_label_input.clear();
                    self.checkpoint_notice = Some("Captured workspace snapshot.".to_string());
                }
            }
        });
        if let Some(n) = &self.checkpoint_notice {
            ui.label(egui::RichText::new(n).small().color(p.green_fg));
        }
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("cf_checkpoints_scroll")
            .show(ui, |ui| {
                if self.checkpoints.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "No checkpoints yet. Automatic snapshots are taken before every autonomous edit.",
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
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&cp.label).strong().color(p.ink),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Restore").clicked() {
                                                restore_id = Some(cp.id.clone());
                                            }
                                        },
                                    );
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

        if let Some(id) = restore_id {
            if let Some(cp) = self.checkpoints.iter().find(|c| c.id == id).cloned() {
                match restore_checkpoint(&self.workspace_root, &cp) {
                    Ok(files) => {
                        self.files = files;
                        self.checkpoint_notice = Some(format!("Restored '{}'.", cp.label));
                    }
                    Err(e) => self.checkpoint_notice = Some(e.to_string()),
                }
            }
        }
    }

    fn render_search_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
        if !self.search_modal_open {
            return;
        }
        let mut open = self.search_modal_open;
        let mut jump_thread: Option<String> = None;
        let mut insert_at_file: Option<String> = None;

        egui::Window::new("Search Sessions & Repository (Ctrl+K)")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 90.0])
            .show(ctx, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_modal_query)
                        .desired_width(f32::INFINITY)
                        .hint_text("Search threads or BM25 symbols/files..."),
                );
                ui.add_space(8.0);
                let q = self.search_modal_query.trim().to_lowercase();

                ui.label(egui::RichText::new("Sessions").small().strong().color(p.ink_muted));
                for s in self.sessions.iter().take(8) {
                    if (q.is_empty() || s.title.to_lowercase().contains(&q))
                        && ui.selectable_label(false, &s.title).clicked()
                    {
                        jump_thread = Some(s.id.clone());
                    }
                }

                if !q.is_empty() {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Repository Files (BM25 — click to attach @file)")
                            .small()
                            .strong()
                            .color(p.ink_muted),
                    );
                    for hit in self.repo_index.query_bm25(&self.search_modal_query, 8) {
                        if ui
                            .selectable_label(
                                false,
                                format!("@{} ({}L)", hit.relative_path, hit.line_count),
                            )
                            .clicked()
                        {
                            insert_at_file = Some(hit.relative_path);
                        }
                    }
                }
            });

        self.search_modal_open = open;
        if let Some(tid) = jump_thread {
            self.primary_view = PrimaryView::Thread(tid);
            self.search_modal_open = false;
        }
        if let Some(file_ref) = insert_at_file {
            if !self.composer_input.is_empty() && !self.composer_input.ends_with(' ') {
                self.composer_input.push(' ');
            }
            self.composer_input.push_str(&format!("@{} ", file_ref));
            self.search_modal_open = false;
        }
    }

    fn render_clone_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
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
                    ui.colored_label(p.red_fg, err);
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

    fn render_pin_unlock_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
        if !self.pin_unlock_modal_open {
            return;
        }
        let Some(summary) = inspect_encrypted_vault_summary(&self.workspace_root) else {
            self.pin_unlock_modal_open = false;
            return;
        };

        let mut open = self.pin_unlock_modal_open;
        let mut try_unlock = false;
        egui::Window::new("Unlock Encrypted API Keys (4-Digit PIN)")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .fixed_size(egui::vec2(460.0, 240.0))
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Encrypted keys found in repository ({}):",
                        summary.provider_labels.join(", ")
                    ))
                    .strong()
                    .color(p.ink),
                );
                ui.label(
                    egui::RichText::new(
                        "Enter your 4-digit PIN to decrypt and load your API keys into this computer's secure vault.",
                    )
                    .small()
                    .color(p.ink_muted),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("4-Digit PIN:").strong().color(p.ink));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.pin_unlock_input)
                            .password(true)
                            .desired_width(120.0)
                            .hint_text("••••"),
                    );
                    self.pin_unlock_input.retain(|c| c.is_ascii_digit());
                    if self.pin_unlock_input.len() > 4 {
                        self.pin_unlock_input.truncate(4);
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        try_unlock = true;
                    }
                });

                if summary.has_passphrase {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Repo Passphrase:").small().color(p.ink));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.pin_unlock_passphrase)
                                .password(true)
                                .desired_width(240.0)
                                .hint_text("Enter sync passphrase"),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            try_unlock = true;
                        }
                    });
                }

                if let Some(err) = &self.pin_unlock_error {
                    ui.add_space(6.0);
                    ui.colored_label(p.red_fg, err);
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let locked_out = self.pin_failed_attempts >= 8;
                    if ui
                        .add_enabled(
                            !locked_out && self.pin_unlock_input.len() == 4,
                            egui::Button::new("Unlock Keys"),
                        )
                        .clicked()
                    {
                        try_unlock = true;
                    }
                    if ui.button("Skip for Now").clicked() {
                        open = false;
                    }
                });
            });

        if try_unlock && self.pin_failed_attempts < 8 {
            match unlock_encrypted_git_vault_with_pin(
                &self.workspace_root,
                &self.pin_unlock_input,
                &self.pin_unlock_passphrase,
            ) {
                Ok(unlocked) => {
                    self.pin_failed_attempts = 0;
                    self.pin_unlock_input.clear();
                    self.pin_unlock_passphrase.clear();
                    self.pin_unlock_error = None;
                    self.vault_statuses = inspect_vault_status();
                    self.vault_notice = Some(format!(
                        "Unlocked {} encrypted provider key(s) from .castforge-vault.enc.json.",
                        unlocked.len()
                    ));
                    open = false;
                }
                Err(err) => {
                    self.pin_failed_attempts += 1;
                    self.pin_unlock_error = Some(if self.pin_failed_attempts >= 8 {
                        "Too many failed PIN attempts. Restart app to retry.".to_string()
                    } else {
                        format!(
                            "{} (attempt {}/8)",
                            err, self.pin_failed_attempts
                        )
                    });
                }
            }
        }

        self.pin_unlock_modal_open = open;
    }
}

impl eframe::App for CastforgeNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events(ctx);

        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::K)) {
            self.search_modal_open = !self.search_modal_open;
        }

        let palette = ThemePalette::for_mode(self.theme_mode);

        self.render_top_chrome(ctx, palette);
        self.render_left_rail(ctx, palette);
        self.render_right_workbench_drawer(ctx, palette);

        let view = self.primary_view.clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.canvas).inner_margin(egui::Margin::same(10)))
            .show(ctx, |ui| match view {
                PrimaryView::Home => self.render_home_view(ui, palette),
                PrimaryView::Thread(tid) => self.render_thread_view(ui, palette, tid),
                PrimaryView::Projects => self.render_projects_view(ui, palette),
                PrimaryView::Scheduled => self.render_scheduled_view(ui, palette),
                PrimaryView::Benchmarks => self.render_benchmarks_view(ui, palette),
                PrimaryView::Customize => self.render_customize_view(ui, palette),
            });

        self.render_search_modal(ctx, palette);
        self.render_clone_modal(ctx, palette);
        self.render_pin_unlock_modal(ctx, palette);

        if (self.drawer_open && self.drawer_tab == DrawerTab::Terminal)
            || self.is_running_mission
            || self.is_running_workflow
            || self.is_indexing
            || self.is_running_diagnostics
            || self.is_probing_mcp
            || self.is_cloning_repo
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        } else if self.live_daemon_enabled {
            ctx.request_repaint_after(std::time::Duration::from_secs(5));
        }
    }
}

fn rail_nav_item(ui: &mut egui::Ui, label: &str, active: bool, p: ThemePalette) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .color(if active { p.ink } else { p.ink_muted })
            .strong(),
    )
    .fill(if active {
        p.surface_subtle
    } else {
        egui::Color32::TRANSPARENT
    })
    .frame(active)
    .corner_radius(egui::CornerRadius::same(7))
    .min_size(egui::vec2(ui.available_width(), 28.0));
    ui.add(btn).clicked()
}

fn apply_workbench_theme(ctx: &egui::Context, mode: ThemeMode) {
    let p = ThemePalette::for_mode(mode);
    let mut visuals = match mode {
        ThemeMode::Light => egui::Visuals::light(),
        ThemeMode::Dark => egui::Visuals::dark(),
    };
    visuals.window_fill = p.surface;
    visuals.panel_fill = p.canvas;
    visuals.extreme_bg_color = p.surface;
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
    visuals.widgets.inactive.bg_fill = p.surface_subtle;
    visuals.widgets.inactive.fg_stroke.color = p.ink;
    visuals.widgets.hovered.bg_fill = p.border;
    visuals.widgets.noninteractive.bg_stroke.color = p.border;
    visuals.widgets.noninteractive.fg_stroke.color = p.ink;
    ctx.set_visuals(visuals);
}
