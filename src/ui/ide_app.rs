use crate::engine::attachments::{
    build_file_attachment_from_bytes, build_file_attachment_from_path, build_image_attachment,
    detect_image_mime, format_attachment_summary_line, format_attachments_for_ai_context,
    parse_data_uri_image, read_os_clipboard_attachments, ComposerFileAttachment,
};
use crate::engine::audit::{load_recent_audit_events, AuditEvent, RiskTier, TokenUsage};
use crate::engine::autonomous_agent::{
    apply_edits_preserving_baseline, run_autonomous_v3_mission_with_control, AgentExecutionControl,
    AgentTodoItem, AgentTraceStep, ApprovalDecision, AutonomousMissionOutcome, PendingAgentApproval,
};
use crate::engine::benchmarks::{run_investor_benchmark_suite, InvestorBenchmarkScorecard};
use crate::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
    WorkspaceCheckpoint,
};
use crate::engine::credentials::{
    inspect_encrypted_vault_summary, inspect_vault_status, unlock_encrypted_git_vault_with_pin,
    workspace_needs_pin_unlock, ProviderId, VaultStatus,
};
use crate::engine::diagnostics::{run_workspace_diagnostics, DiagnosticsReport};
use crate::engine::diff_hunks::{compute_diff_hunks, HunkLineKind};
use crate::engine::git_worktree::{
    clone_public_repo, create_agent_worktree, current_branch, current_commit_head, list_worktrees,
    merge_agent_worktree, GitWorktreeInfo,
};
use crate::engine::hooks_memory::{
    default_agents_md_template, load_agents_md, load_hooks_config, save_agents_md, AgentsMdDocument,
    HookAction, HookEvent, LifecycleHookRule,
};
use crate::engine::llm_router::{
    default_model_routes, discover_live_cloud_models, discover_local_models,
    estimated_context_window, ping_model_route, route_has_credentials, AutonomousFileEdit,
    ImageAttachment, ModelRoute, StreamDelta,
};
use crate::engine::mcp_client::{probe_all_mcp_servers, McpServerStatus};
use crate::engine::pty_terminal::{PersistentPtySession, PtyShellKind};
use crate::engine::reliability_guard::{
    inspect_workspace_trust_risks, is_workspace_trusted, revoke_workspace_trust, trust_workspace,
    validate_turn_event_owner, MessageQueueGuard, PrelaunchSuiteReport, QueuedMessageStatus,
    WorkspaceTrustReport, DEFAULT_MISSION_BUDGET_USD,
};
use crate::engine::repo_index::LargeRepoIndex;
use crate::engine::sandbox::{ApprovalItem, PolicyVerdict, ShellBackend};
use crate::engine::sessions::{
    derive_thread_title, is_automation_due, load_automations, load_sessions, save_automations,
    save_sessions, FileDiffStat, PermissionMode, ReasoningEffort, ScheduledAutomation,
    SessionThread, ThemeMode, ThreadMessage,
};
use crate::engine::workflows::{
    default_workflow_pipelines, evaluate_workspace_background_workflows,
    execute_workflow_pipeline, load_workflows, save_workflows, spawn_localhost_webhook_listener,
    WorkflowPipeline, WorkflowRunOutcome, WorkflowTriggerKind,
};
use crate::engine::workspace::{
    default_projects_parent_dir, is_generic_user_library_without_project, load_app_preferences,
    load_workspace_from_disk, merge_disk_refresh_preserving_dirty, pick_local_folder,
    push_recent_workspace, save_app_preferences, AppPreferences, WorkspaceFile,
};
use crate::platform::windows_shell::{detect_renderer_label, TrayAction, WindowsTrayHandle};
use crate::ui::icons::{
    icon_button, paint_context_ring, paint_dotted_vertical, paint_icon, paint_user_avatar,
    StudioIcon,
};
use crate::ui::layout::{
    allocate_relative_pane, flex_centered_container, flex_space_between, FlexRowMode,
    ResponsiveLayout, TopologyLayoutSpec, ViewportBreakpoint,
};
use crate::ui::markdown_view::{render_inline_diff_preview, render_markdown_message};
use crate::ui::blitz_engine::BlitzEngineHost;
use crate::ui::theme::{apply_workbench_theme, install_system_fonts, ThemePalette};
use chrono::Utc;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PrimaryView {
    Home,
    Thread(String),
    Projects,
    Scheduled,
    Benchmarks,
    Customize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DrawerTab {
    Diff,
    Terminal,
    FilesChecks,
    Artifacts,
    Checkpoints,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CustomizeTab {
    Appearance,
    AgentsMd,
    Hooks,
    Mcp,
    ModelsVault,
    SafetyGuard,
    AuditLog,
}

pub(super) struct WorkspaceBootstrap {
    pub(super) root: PathBuf,
    pub(super) branch: String,
    pub(super) files: Vec<WorkspaceFile>,
    pub(super) worktrees: Vec<GitWorktreeInfo>,
    pub(super) checkpoints: Vec<WorkspaceCheckpoint>,
    pub(super) audit_events: Vec<AuditEvent>,
    pub(super) sessions: Vec<SessionThread>,
    pub(super) automations: Vec<ScheduledAutomation>,
    pub(super) workflows: Vec<WorkflowPipeline>,
    pub(super) agents_doc: AgentsMdDocument,
    pub(super) hooks: Vec<LifecycleHookRule>,
    pub(super) vault_statuses: Vec<VaultStatus>,
    pub(super) pin_unlock_needed: bool,
}

pub(super) enum BgEvent {
    WorkspaceBootstrapped(WorkspaceBootstrap),
    PtySpawned {
        root: PathBuf,
        session: Option<PersistentPtySession>,
        notice: String,
    },
    VaultStatusesLoaded(Vec<VaultStatus>),
    MissionTrace {
        run_id: u64,
        workspace_root: PathBuf,
        step: AgentTraceStep,
    },
    AgentTodosUpdated {
        run_id: u64,
        workspace_root: PathBuf,
        todos: Vec<AgentTodoItem>,
    },
    LiveFileEdited {
        run_id: u64,
        workspace_root: PathBuf,
        edit: AutonomousFileEdit,
    },
    AgentApprovalRequested {
        run_id: u64,
        workspace_root: PathBuf,
        req: PendingAgentApproval,
    },
    AgentPartialText {
        run_id: u64,
        workspace_root: PathBuf,
        text: String,
    },
    AgentStreamDelta {
        run_id: u64,
        workspace_root: PathBuf,
        delta: StreamDelta,
    },
    AgentContextTokens {
        run_id: u64,
        workspace_root: PathBuf,
        tokens: u64,
    },
    LocalModelsDiscovered(Vec<ModelRoute>),
    CloudModelsDiscovered(Vec<ModelRoute>),
    MissionDone {
        run_id: u64,
        workspace_root: PathBuf,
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
    ModelPingDone(Result<String, String>),
    BenchmarksDone(InvestorBenchmarkScorecard),
    CloneDone(Result<PathBuf, String>),
}

/// Castforge — 100% Pure Rust Agentic Coding & Workflow Automation Platform
/// (Claude Code + OpenAI Codex + OpenCode + Make/Integromat Desktop Experience).
pub struct CastforgeNativeApp {
    pub(super) tokio_handle: Handle,
    pub(super) tray: WindowsTrayHandle,
    #[allow(dead_code)]
    pub(super) renderer_label: &'static str,

    // Persisted User Preferences
    pub(super) prefs: AppPreferences,

    // Appearance & Navigation
    pub(super) theme_mode: ThemeMode,
    pub(super) rail_open: bool,
    #[allow(dead_code)]
    pub(super) rail_more_open: bool,
    pub(super) primary_view: PrimaryView,
    pub(super) nav_history: Vec<PrimaryView>,
    pub(super) nav_future: Vec<PrimaryView>,
    pub(super) drawer_open: bool,
    pub(super) drawer_tab: DrawerTab,
    pub(super) customize_tab: CustomizeTab,
    pub(super) search_modal_open: bool,
    pub(super) search_focus_requested: bool,
    pub(super) search_modal_query: String,
    pub(super) search_modal_tab: usize,
    pub(super) search_selected_idx: usize,
    pub(super) app_notice: Option<(String, bool)>, // (message, is_error)
    pub(super) app_notice_at: Option<Instant>,
    pub(super) thread_distance_from_bottom: f32,
    pub(super) thread_force_scroll_bottom: bool,
    pub(super) raw_select_msg_id: Option<String>,

    // Active Workspace (None when launched from Windows install/System32 with no saved project)
    pub(super) blitz_engine: BlitzEngineHost,
    pub(super) workspace_root: Option<PathBuf>,
    pub(super) workspace_trusted: bool,
    pub(super) workspace_trust_report: WorkspaceTrustReport,
    pub(super) trust_banner_dismissed: bool,
    pub(super) mission_budget_usd: f64,
    pub(super) safety_catalog_query: String,
    pub(super) safety_catalog_domain: String,
    pub(super) is_loading_workspace: bool,
    pub(super) branch: String,
    pub(super) files: Vec<WorkspaceFile>,
    pub(super) file_filter_query: String,
    pub(super) repo_filter_open: bool,
    pub(super) repo_filter_query: String,
    pub(super) new_file_path_input: String,
    pub(super) worktrees: Vec<GitWorktreeInfo>,
    pub(super) active_diff_file_idx: Option<usize>,
    pub(super) active_preview_file_idx: Option<usize>,
    pub(super) preview_highlight_line: Option<usize>,
    pub(super) scroll_preview_to_highlight: bool,
    pub(super) editing_preview_file: bool,
    pub(super) preview_find_query: String,
    pub(super) preview_ctrl_k_open: bool,
    pub(super) preview_ctrl_k_prompt: String,
    pub(super) preview_renaming: bool,
    pub(super) preview_rename_input: String,

    // Persisted Sessions, Make/Integromat DAG Workflows & Automations
    pub(super) sessions: Vec<SessionThread>,
    pub(super) automations: Vec<ScheduledAutomation>,
    pub(super) workflows: Vec<WorkflowPipeline>,
    pub(super) selected_workflow_idx: usize,
    pub(super) workflow_test_payload: String,
    pub(super) is_running_workflow: bool,
    pub(super) live_daemon_enabled: bool,
    pub(super) webhook_listener_started: bool,
    pub(super) last_daemon_tick: Instant,
    pub(super) benchmark_scorecard: Option<InvestorBenchmarkScorecard>,
    pub(super) is_running_benchmarks: bool,
    pub(super) new_auto_name: String,
    pub(super) new_auto_schedule: String,
    pub(super) new_auto_prompt: String,

    // Composer & Agent Execution State
    pub(super) composer_input: String,
    pub(super) composer_image_attachments: Vec<ImageAttachment>,
    pub(super) composer_file_attachments: Vec<ComposerFileAttachment>,
    pub(super) last_dropped_frame: u64,
    pub(super) slash_selected_idx: usize,
    pub(super) at_selected_idx: usize,
    pub(super) permission_mode: PermissionMode,
    pub(super) effort: ReasoningEffort,
    pub(super) enable_web_grounding: bool,
    pub(super) is_running_mission: bool,
    pub(super) active_mission_run_id: u64,
    pub(super) message_queue: MessageQueueGuard,
    pub(super) prelaunch_suite_report: Option<PrelaunchSuiteReport>,
    pub(super) mission_started_at: Option<Instant>,
    pub(super) running_thread_id: Option<String>,
    pub(super) mission_cancel: Option<Arc<AtomicBool>>,
    pub(super) mission_error: Option<String>,
    pub(super) live_trace: Vec<AgentTraceStep>,
    pub(super) live_todos: Vec<AgentTodoItem>,
    pub(super) live_partial_texts: Vec<String>,
    pub(super) live_streaming_text: String,
    pub(super) live_streaming_reasoning: String,
    pub(super) context_tokens_used: u64,
    pub(super) pending_agent_approvals: Vec<PendingAgentApproval>,
    pub(super) session_usage: TokenUsage,

    // Inline Diff Review Comments Composer
    pub(super) comment_target_line: Option<(String, usize)>,
    pub(super) comment_draft: String,

    // Live AGENTS.md & Deterministic Lifecycle Hooks
    pub(super) agents_doc: AgentsMdDocument,
    pub(super) agents_notice: Option<String>,
    pub(super) hooks: Vec<LifecycleHookRule>,
    pub(super) hooks_notice: Option<String>,
    pub(super) new_hook_name: String,
    pub(super) new_hook_event: HookEvent,
    pub(super) new_hook_matcher: String,
    pub(super) new_hook_action: HookAction,
    pub(super) new_hook_cmd: String,

    // 50,000-file BM25 + Merkle Repository Index
    pub(super) repo_index: LargeRepoIndex,
    pub(super) is_indexing: bool,
    pub(super) index_query: String,

    // Real Persistent Windows ConPTY / Unix PTY Terminal
    pub(super) pty_session: Option<PersistentPtySession>,
    pub(super) last_pty_seq: u64,
    pub(super) pty_last_size: (u16, u16),
    pub(super) pty_use_wsl: bool,
    pub(super) pty_shell_kind: PtyShellKind,
    pub(super) pty_safe_guard: bool,
    pub(super) pty_pending_command: Option<String>,
    pub(super) pty_command_input: String,
    pub(super) pty_history: Vec<String>,
    pub(super) pty_history_idx: Option<usize>,
    pub(super) pty_status_notice: Option<String>,
    pub(super) pending_approvals: Vec<ApprovalItem>,

    // Real Multi-Language Compiler Diagnostics
    pub(super) diagnostics_report: DiagnosticsReport,
    pub(super) is_running_diagnostics: bool,

    // MCP Client State (stdio JSON-RPC 2.0)
    pub(super) mcp_statuses: Vec<McpServerStatus>,
    pub(super) is_probing_mcp: bool,
    pub(super) new_mcp_name: String,
    pub(super) new_mcp_cmd: String,
    pub(super) new_mcp_args: String,
    pub(super) mcp_test_server: String,
    pub(super) mcp_test_tool: String,
    pub(super) mcp_test_args_json: String,
    pub(super) mcp_test_output: Option<String>,

    // Git Worktrees & Clone Repo
    pub(super) new_worktree_branch: String,
    pub(super) worktree_notice: Option<String>,
    pub(super) clone_modal_open: bool,
    pub(super) clone_url_input: String,
    pub(super) is_cloning_repo: bool,
    pub(super) clone_error: Option<String>,

    // Checkpoints Time-Machine & Audit Trail
    pub(super) checkpoints: Vec<WorkspaceCheckpoint>,
    pub(super) checkpoint_label_input: String,
    pub(super) checkpoint_notice: Option<String>,
    pub(super) audit_events: Vec<AuditEvent>,
    pub(super) audit_risk_filter: Option<RiskTier>,

    // Multi-Provider Router, Local Auto-Discovery, Windows Credential Manager (DPAPI) & 4-Digit PIN Git Sync Vault
    pub(super) routes: Vec<ModelRoute>,
    pub(super) selected_route_idx: usize,
    pub(super) custom_model_slug: String,
    pub(super) local_routes_count: usize,
    pub(super) cloud_routes_count: usize,
    pub(super) is_scanning_local: bool,
    pub(super) is_scanning_cloud: bool,
    pub(super) ping_status: Option<(String, bool)>,
    pub(super) is_pinging_model: bool,
    pub(super) vault_statuses: Vec<VaultStatus>,
    pub(super) vault_inputs: HashMap<ProviderId, String>,
    pub(super) vault_notice: Option<String>,
    pub(super) vault_pin_input: String,
    pub(super) vault_passphrase_input: String,
    pub(super) vault_sync_to_git: bool,
    pub(super) pin_unlock_modal_open: bool,
    pub(super) pin_unlock_input: String,
    pub(super) pin_unlock_passphrase: String,
    pub(super) pin_unlock_error: Option<String>,
    pub(super) pin_failed_attempts: u32,
    pub(super) pin_lockout_until: Option<Instant>,

    pub(super) bg_tx: mpsc::UnboundedSender<BgEvent>,
    pub(super) bg_rx: mpsc::UnboundedReceiver<BgEvent>,
}

impl CastforgeNativeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        tokio_handle: Handle,
        initial_workspace: Option<PathBuf>,
    ) -> Self {
        let prefs = load_app_preferences();
        let theme_mode = match prefs.theme_mode.as_deref() {
            Some("dark") => ThemeMode::Dark,
            _ => ThemeMode::Light,
        };
        install_system_fonts(&cc.egui_ctx);
        apply_workbench_theme(&cc.egui_ctx, theme_mode);
        let renderer_label = detect_renderer_label(cc);
        let tray = WindowsTrayHandle::initialize();

        let routes = default_model_routes();
        let selected_route_idx = prefs
            .selected_route_id
            .as_deref()
            .and_then(|id| {
                if id == "nvidia-qwen-coder-32b" {
                    routes.iter().position(|r| r.id == "nvidia-llama-3.3-70b")
                } else {
                    routes.iter().position(|r| r.id == id)
                }
            })
            .filter(|&idx| route_has_credentials(&routes[idx]))
            .or_else(|| {
                routes
                    .iter()
                    .position(|r| r.provider != ProviderId::OllamaUrl && route_has_credentials(r))
            })
            .or_else(|| routes.iter().position(|r| r.id == "castforge-local"))
            .unwrap_or(0);

        let (bg_tx, bg_rx) = mpsc::unbounded_channel();

        let mut app = Self {
            tokio_handle: tokio_handle.clone(),
            tray,
            renderer_label,
            prefs,
            theme_mode,
            rail_open: true,
            rail_more_open: false,
            primary_view: PrimaryView::Home,
            nav_history: Vec::new(),
            nav_future: Vec::new(),
            drawer_open: true,
            drawer_tab: DrawerTab::FilesChecks,
            customize_tab: CustomizeTab::ModelsVault,
            search_modal_open: false,
            search_focus_requested: false,
            search_modal_query: String::new(),
            search_modal_tab: 0,
            search_selected_idx: 0,
            app_notice: None,
            app_notice_at: None,
            thread_distance_from_bottom: 0.0,
            thread_force_scroll_bottom: false,
            raw_select_msg_id: None,
            blitz_engine: BlitzEngineHost::new().unwrap_or_else(|_| BlitzEngineHost::new().unwrap()),
            workspace_root: initial_workspace.clone(),
            workspace_trusted: initial_workspace
                .as_deref()
                .map(is_workspace_trusted)
                .unwrap_or(false),
            workspace_trust_report: initial_workspace
                .as_deref()
                .map(inspect_workspace_trust_risks)
                .unwrap_or_default(),
            trust_banner_dismissed: true,
            mission_budget_usd: DEFAULT_MISSION_BUDGET_USD,
            safety_catalog_query: String::new(),
            safety_catalog_domain: "All".to_string(),
            is_loading_workspace: initial_workspace.is_some(),
            branch: "-".to_string(),
            files: Vec::new(),
            file_filter_query: String::new(),
            repo_filter_open: false,
            repo_filter_query: String::new(),
            new_file_path_input: String::new(),
            worktrees: Vec::new(),
            active_diff_file_idx: None,
            active_preview_file_idx: None,
            preview_highlight_line: None,
            scroll_preview_to_highlight: false,
            editing_preview_file: false,
            preview_find_query: String::new(),
            preview_ctrl_k_open: false,
            preview_ctrl_k_prompt: String::new(),
            preview_renaming: false,
            preview_rename_input: String::new(),
            sessions: Vec::new(),
            automations: Vec::new(),
            workflows: default_workflow_pipelines(),
            selected_workflow_idx: 0,
            workflow_test_payload: "{\"event\":\"ci_regression\",\"module\":\"src/engine\"}"
                .to_string(),
            is_running_workflow: false,
            live_daemon_enabled: true,
            webhook_listener_started: false,
            last_daemon_tick: Instant::now(),
            benchmark_scorecard: None,
            is_running_benchmarks: false,
            new_auto_name: String::new(),
            new_auto_schedule: "Every morning 08:00".to_string(),
            new_auto_prompt: String::new(),
            composer_input: String::new(),
            composer_image_attachments: Vec::new(),
            composer_file_attachments: Vec::new(),
            last_dropped_frame: u64::MAX,
            slash_selected_idx: 0,
            at_selected_idx: 0,
            permission_mode: PermissionMode::Ask,
            effort: ReasoningEffort::Medium,
            enable_web_grounding: false,
            is_running_mission: false,
            active_mission_run_id: 0,
            message_queue: MessageQueueGuard::new(),
            prelaunch_suite_report: None,
            mission_started_at: None,
            running_thread_id: None,
            mission_cancel: None,
            mission_error: None,
            live_trace: Vec::new(),
            live_todos: Vec::new(),
            live_partial_texts: Vec::new(),
            live_streaming_text: String::new(),
            live_streaming_reasoning: String::new(),
            context_tokens_used: 0,
            pending_agent_approvals: Vec::new(),
            session_usage: TokenUsage::default(),
            comment_target_line: None,
            comment_draft: String::new(),
            agents_doc: AgentsMdDocument {
                filename: "AGENTS.md".to_string(),
                exists_on_disk: false,
                content: default_agents_md_template(),
            },
            agents_notice: None,
            hooks: Vec::new(),
            hooks_notice: None,
            new_hook_name: String::new(),
            new_hook_event: HookEvent::PostToolUse,
            new_hook_matcher: "edit_file|edit_lines|create_file".to_string(),
            new_hook_action: HookAction::RunCommand,
            new_hook_cmd: "cargo check".to_string(),
            repo_index: LargeRepoIndex::default(),
            is_indexing: false,
            index_query: String::new(),
            pty_session: None,
            last_pty_seq: 0,
            pty_last_size: (26, 100),
            pty_use_wsl: false,
            pty_shell_kind: PtyShellKind::default_for_os(),
            pty_safe_guard: false,
            pty_pending_command: None,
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
                raw_summary: "Open a workspace to inspect compiler health.".to_string(),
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
            checkpoints: Vec::new(),
            checkpoint_label_input: String::new(),
            checkpoint_notice: None,
            audit_events: Vec::new(),
            audit_risk_filter: None,
            routes,
            selected_route_idx,
            custom_model_slug: String::new(),
            local_routes_count: 0,
            cloud_routes_count: 0,
            is_scanning_local: false,
            is_scanning_cloud: false,
            ping_status: None,
            is_pinging_model: false,
            vault_statuses: Vec::new(),
            vault_inputs: HashMap::new(),
            vault_notice: None,
            vault_pin_input: String::new(),
            vault_passphrase_input: String::new(),
            vault_sync_to_git: true,
            pin_unlock_modal_open: false,
            pin_unlock_input: String::new(),
            pin_unlock_passphrase: String::new(),
            pin_unlock_error: None,
            pin_failed_attempts: 0,
            pin_lockout_until: None,
            bg_tx: bg_tx.clone(),
            bg_rx,
        };

        // Load OS Credential Manager statuses asynchronously so frame 1 paints immediately
        let tx_vault = bg_tx.clone();
        tokio_handle.spawn_blocking(move || {
            let statuses = inspect_vault_status();
            let _ = tx_vault.send(BgEvent::VaultStatusesLoaded(statuses));
        });

        // Probe local Ollama / LM Studio / llama.cpp AND configured cloud /v1/models in background
        app.trigger_local_model_discovery();
        app.trigger_cloud_model_discovery();

        if let Some(dir) = initial_workspace {
            app.reload_workspace(dir);
        } else {
            // Start an interactive shell immediately so terminal commands work even before opening a repo
            app.restart_pty();
        }

        app
    }

    pub(super) fn workspace_name(&self) -> String {
        self.workspace_root
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "No project open".to_string())
    }

    pub(super) fn modified_file_count(&self) -> usize {
        self.files.iter().filter(|f| f.is_modified()).count()
    }

    pub(super) fn active_thread_id(&self) -> Option<String> {
        match &self.primary_view {
            PrimaryView::Thread(id) => Some(id.clone()),
            _ => None,
        }
    }

    pub(super) fn has_any_configured_key(&self) -> bool {
        self.vault_statuses
            .iter()
            .any(|v| v.configured && v.provider != ProviderId::OllamaUrl)
    }

    pub(super) fn effective_active_route(&self) -> ModelRoute {
        let mut r = self
            .routes
            .get(self.selected_route_idx)
            .cloned()
            .unwrap_or_else(|| default_model_routes()[0].clone());
        let slug = self.custom_model_slug.trim();
        if !slug.is_empty() {
            r.model_slug = slug.to_string();
        }
        r
    }

    pub(super) fn active_route_has_key(&self) -> bool {
        let Some(route) = self.routes.get(self.selected_route_idx) else {
            return false;
        };
        if route.provider == ProviderId::OllamaUrl || route.id == "castforge-local" || route.id.starts_with("local-") {
            return true;
        }
        self.vault_statuses
            .iter()
            .any(|v| v.provider == route.provider && v.configured)
            || route_has_credentials(route)
    }

    pub(super) fn pick_and_attach_image(&mut self) {
        let Some(paths) = rfd::FileDialog::new()
            .add_filter(
                "Images (PNG, JPEG, WebP, GIF, BMP)",
                &["png", "jpg", "jpeg", "webp", "gif", "bmp"],
            )
            .pick_files()
        else {
            return;
        };
        for path in paths {
            self.attach_image_from_path(&path);
        }
    }

    pub(super) fn pick_and_attach_file(&mut self) {
        let Some(paths) = rfd::FileDialog::new().pick_files() else {
            return;
        };
        for path in paths {
            self.attach_path_auto(&path);
        }
    }

    pub(super) fn set_notice(&mut self, msg: String, is_err: bool) {
        self.app_notice = Some((msg, is_err));
        self.app_notice_at = Some(Instant::now());
    }

    pub(super) fn attach_image_from_path(&mut self, path: &std::path::Path) {
        match std::fs::read(path) {
            Ok(bytes) => {
                let label = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "screenshot.png".to_string());
                match build_image_attachment(label.clone(), None, &bytes) {
                    Ok(img) => {
                        self.composer_image_attachments.push(img);
                        self.set_notice(format!("Attached image: {}", label), false);
                    }
                    Err(e) => self.set_notice(e, true),
                }
            }
            Err(e) => {
                self.set_notice(format!("Could not read image: {}", e), true);
            }
        }
    }

    pub(super) fn attach_path_auto(&mut self, path: &std::path::Path) {
        if let Ok(bytes) = std::fs::read(path) {
            let name_str = path.to_string_lossy();
            if detect_image_mime(Some(&name_str), None, &bytes).is_some() {
                let label = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "screenshot.png".to_string());
                match build_image_attachment(label.clone(), None, &bytes) {
                    Ok(img) => {
                        self.composer_image_attachments.push(img);
                        self.set_notice(format!("Attached image: {}", label), false);
                    }
                    Err(e) => self.set_notice(e, true),
                }
                return;
            }
        }

        match build_file_attachment_from_path(path, self.workspace_root.as_deref()) {
            Ok(file_att) => {
                let disp = file_att.display_path.clone();
                // Replace duplicate attachment of same path
                self.composer_file_attachments
                    .retain(|existing| existing.display_path != disp);
                self.composer_file_attachments.push(file_att);
                self.set_notice(format!("Attached file to AI context: {}", disp), false);
            }
            Err(e) => {
                self.set_notice(e, true);
            }
        }
    }

    pub(super) fn paste_from_os_clipboard(&mut self, notify_if_empty: bool) {
        match read_os_clipboard_attachments() {
            Ok(payload) => {
                let mut attached_any = false;
                for img in payload.images {
                    let label = img.label.clone();
                    self.composer_image_attachments.push(img);
                    self.set_notice(format!("Pasted screenshot from clipboard: {}", label), false);
                    attached_any = true;
                }
                for path in payload.file_paths {
                    self.attach_path_auto(&path);
                    attached_any = true;
                }
                if !attached_any && notify_if_empty {
                    self.set_notice(
                        "No screenshot or file found in clipboard. Copy an image or file first."
                            .to_string(),
                        false,
                    );
                }
            }
            Err(e) => {
                if notify_if_empty {
                    self.set_notice(e, true);
                }
            }
        }
    }

    pub(super) fn ingest_dropped_files(
        &mut self,
        dropped: Vec<egui::DroppedFile>,
        frame_nr: u64,
    ) {
        if dropped.is_empty() || self.last_dropped_frame == frame_nr {
            return;
        }
        self.last_dropped_frame = frame_nr;

        for file in dropped {
            if let Some(path) = file.path {
                self.attach_path_auto(&path);
            } else if let Some(bytes) = file.bytes {
                let raw_name = if file.name.is_empty() {
                    "dropped_attachment".to_string()
                } else {
                    file.name.clone()
                };
                let mime_opt = if file.mime.is_empty() {
                    None
                } else {
                    Some(file.mime.as_str())
                };
                if let Some(detected_mime) =
                    detect_image_mime(Some(&raw_name), mime_opt, bytes.as_ref())
                {
                    let label = if file.name.is_empty() {
                        "dropped_screenshot.png".to_string()
                    } else {
                        file.name.clone()
                    };
                    match build_image_attachment(label.clone(), Some(detected_mime), bytes.as_ref())
                    {
                        Ok(img) => {
                            self.composer_image_attachments.push(img);
                            self.set_notice(format!("Attached image: {}", label), false);
                        }
                        Err(e) => self.set_notice(e, true),
                    }
                } else {
                    match build_file_attachment_from_bytes(
                        raw_name.clone(),
                        raw_name.clone(),
                        bytes.as_ref(),
                    ) {
                        Ok(file_att) => {
                            let disp = file_att.display_path.clone();
                            self.composer_file_attachments
                                .retain(|existing| existing.display_path != disp);
                            self.composer_file_attachments.push(file_att);
                            self.set_notice(format!("Attached file: {}", disp), false);
                        }
                        Err(e) => self.set_notice(e, true),
                    }
                }
            }
        }
    }

    pub(super) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<egui::DroppedFile> = ctx.input(|i| i.raw.dropped_files.clone());
        let frame_nr = ctx.cumulative_pass_nr();
        self.ingest_dropped_files(dropped, frame_nr);
    }

    pub(super) fn open_file_in_os_browser(&mut self, rel_path: &str) {
        let Some(root) = &self.workspace_root else {
            self.set_notice("Open a workspace folder first.".to_string(), true);
            return;
        };
        let full = root.join(rel_path);
        if !full.exists() {
            self.set_notice(format!("File not found on disk: {}", rel_path), true);
            return;
        }
        #[cfg(target_os = "windows")]
        let res = std::process::Command::new("cmd")
            .args(["/C", "start", "", &full.to_string_lossy()])
            .spawn();
        #[cfg(target_os = "macos")]
        let res = std::process::Command::new("open").arg(&full).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let res = std::process::Command::new("xdg-open").arg(&full).spawn();

        match res {
            Ok(_) => self.set_notice(format!("Opened {} in default browser.", rel_path), false),
            Err(e) => self.set_notice(format!("Could not open preview: {}", e), true),
        }
    }

    pub(super) fn trigger_local_model_discovery(&mut self) {
        if self.is_scanning_local {
            return;
        }
        self.is_scanning_local = true;
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            let found = discover_local_models().await;
            let _ = tx.send(BgEvent::LocalModelsDiscovered(found));
        });
    }

    pub(super) fn trigger_cloud_model_discovery(&mut self) {
        if self.is_scanning_cloud {
            return;
        }
        self.is_scanning_cloud = true;
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            let found = discover_live_cloud_models().await;
            let _ = tx.send(BgEvent::CloudModelsDiscovered(found));
        });
    }

    pub(super) fn navigate_to(&mut self, next: PrimaryView) {
        if self.primary_view != next {
            self.nav_history.push(self.primary_view.clone());
            if self.nav_history.len() > 30 {
                self.nav_history.remove(0);
            }
            self.nav_future.clear();
            self.primary_view = next;
        }
    }

    pub(super) fn navigate_back(&mut self) {
        if let Some(prev) = self.nav_history.pop() {
            self.nav_future.push(self.primary_view.clone());
            self.primary_view = prev;
        }
    }

    pub(super) fn navigate_forward(&mut self) {
        if let Some(next) = self.nav_future.pop() {
            self.nav_history.push(self.primary_view.clone());
            self.primary_view = next;
        }
    }

    pub(super) fn total_workspace_diff_counts(&self) -> (usize, usize) {
        let mut added = 0usize;
        let mut removed = 0usize;
        for f in &self.files {
            if f.is_modified() {
                for hunk in compute_diff_hunks(&f.original_content, &f.content) {
                    for line in hunk.lines {
                        match line.kind {
                            HunkLineKind::Added => added += 1,
                            HunkLineKind::Removed => removed += 1,
                            HunkLineKind::Context => {}
                        }
                    }
                }
            }
        }
        (added, removed)
    }

    pub(super) fn retry_last_user_prompt(&mut self, thread_id: &str) {
        if self.is_running_mission {
            return;
        }
        let prompt = self
            .sessions
            .iter()
            .find(|s| s.id == thread_id)
            .and_then(|s| s.messages.iter().rev().find(|m| m.role == "user"))
            .map(|m| m.content.clone());
        if let Some(p) = prompt {
            self.navigate_to(PrimaryView::Thread(thread_id.to_string()));
            self.handle_composer_submit(Some(p));
        }
    }

    pub(super) fn switch_to_nvidia_fallback_and_retry(&mut self, thread_id: &str) {
        if let Some(pos) = self
            .routes
            .iter()
            .position(|r| r.id == "nvidia-llama-3.3-70b")
            .or_else(|| {
                self.routes
                    .iter()
                    .position(|r| r.provider == ProviderId::Nvidia && !r.model_slug.contains("qwen2.5-coder-32b"))
            })
        {
            self.selected_route_idx = pos;
            self.custom_model_slug.clear();
            self.prefs.selected_route_id = Some(self.routes[pos].id.clone());
            self.save_prefs();
        }
        self.retry_last_user_prompt(thread_id);
    }

    pub(super) fn fork_thread_up_to(&mut self, source_id: &str, msg_idx: usize) {
        let Some(src) = self.sessions.iter().find(|s| s.id == source_id).cloned() else {
            return;
        };
        let end = (msg_idx + 1).min(src.messages.len());
        let mut forked = SessionThread::new(
            format!("Fork · {}", src.title),
            std::path::Path::new(&src.workspace_path),
            &src.worktree_branch,
            src.permission_mode,
            src.effort,
            &src.model_route_id,
        );
        forked.messages = src.messages[..end].to_vec();
        forked.status = "idle".to_string();
        let new_id = forked.id.clone();
        self.sessions.insert(0, forked);
        self.persist_sessions();
        self.navigate_to(PrimaryView::Thread(new_id));
    }

    #[allow(dead_code)]
    pub(super) fn open_offline_scratch_workspace(&mut self) {
        let scratch = default_projects_parent_dir().join("Scratch");
        match std::fs::create_dir_all(&scratch) {
            Ok(_) => {
                self.reload_workspace(scratch);
                self.app_notice = Some((
                    "Opened local offline Scratch workspace ready for immediate coding.".to_string(),
                    false,
                ));
            }
            Err(e) => {
                self.app_notice = Some((format!("Could not create Scratch workspace: {}", e), true));
            }
        }
    }

    pub(super) fn trigger_model_ping(&mut self) {
        if self.is_pinging_model {
            return;
        }
        self.is_pinging_model = true;
        self.ping_status = None;
        let route = self.effective_active_route();
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            let res = ping_model_route(&route).await.map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::ModelPingDone(res));
        });
    }

    pub(super) fn cancel_active_mission(&mut self) {
        if let Some(flag) = &self.mission_cancel {
            flag.store(true, Ordering::Relaxed);
        }
        // Advance monotonic turn ID immediately so any late in-flight events from this cancelled run are dropped
        self.active_mission_run_id = self.active_mission_run_id.wrapping_add(1);
        self.is_running_mission = false;
        self.mission_started_at = None;
        self.mission_cancel = None;
        self.live_streaming_text.clear();
        self.live_streaming_reasoning.clear();
        // Pause all queued follow-ups so a cancelled task NEVER triggers a queued message automatically
        self.message_queue.pause_all_on_cancel_or_error();
        for mut req in self.pending_agent_approvals.drain(..) {
            if let Some(tx) = req.responder.take() {
                let _ = tx.send(ApprovalDecision::Deny);
            }
        }
        if let Some(tid) = self.running_thread_id.take() {
            if let Some(thread) = self.sessions.iter_mut().find(|s| s.id == tid) {
                thread.status = "idle".to_string();
            }
            self.persist_sessions();
        }
        self.app_notice = Some((
            "Stopped active agent run cleanly (queued follow-ups paused).".to_string(),
            false,
        ));
    }

    pub(super) fn save_prefs(&self) {
        let _ = save_app_preferences(&self.prefs);
    }

    pub(super) fn persist_sessions(&mut self) {
        let Some(root) = &self.workspace_root else {
            return;
        };
        if let Err(err) = save_sessions(root, &self.sessions) {
            self.app_notice = Some((format!("Could not save session: {}", err), true));
        }
    }

    pub(super) fn persist_automations(&mut self) {
        let Some(root) = &self.workspace_root else {
            return;
        };
        if let Err(err) = save_automations(root, &self.automations) {
            self.app_notice = Some((format!("Could not save automations: {}", err), true));
        }
    }

    pub(super) fn persist_workflows(&mut self) {
        let Some(root) = &self.workspace_root else {
            self.app_notice = Some((
                "Open a workspace folder to save DAG workflows to .castforge/workflows.json."
                    .to_string(),
                true,
            ));
            return;
        };
        if let Err(err) = save_workflows(root, &self.workflows) {
            self.app_notice = Some((format!("Could not save workflows: {}", err), true));
        }
    }

    pub(super) fn launch_workflow_pipeline(
        &mut self,
        workflow_idx: usize,
        trigger_payload: String,
    ) {
        let Some(root) = self.workspace_root.clone() else {
            self.app_notice = Some((
                "Open a project folder before running a DAG pipeline.".to_string(),
                true,
            ));
            return;
        };
        if self.is_running_workflow || workflow_idx >= self.workflows.len() {
            return;
        }
        self.is_running_workflow = true;
        self.workflows[workflow_idx].last_status = "running".to_string();
        let wf = self.workflows[workflow_idx].clone();
        let index = self.repo_index.clone();
        let route = self.effective_active_route();
        let bg_tx = self.bg_tx.clone();
        let (trace_tx, mut trace_rx) = mpsc::unbounded_channel();
        let bg_tx_trace = bg_tx.clone();
        let wf_root = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace {
                    run_id: 0,
                    workspace_root: wf_root.clone(),
                    step,
                });
            }
        });
        self.tokio_handle.spawn(async move {
            let outcome =
                execute_workflow_pipeline(&root, &index, &route, &wf, &trigger_payload, trace_tx)
                    .await;
            let _ = bg_tx.send(BgEvent::WorkflowDone(outcome));
        });
    }

    pub(super) fn ensure_webhook_listener(&mut self) {
        if self.webhook_listener_started {
            return;
        }
        self.webhook_listener_started = true;
        let (wh_tx, mut wh_rx) = mpsc::unbounded_channel();
        spawn_localhost_webhook_listener(&self.tokio_handle, 7878, wh_tx);
        let bg_tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some((route_slug, payload)) = wh_rx.recv().await {
                let _ = bg_tx.send(BgEvent::WebhookTriggered {
                    route_slug,
                    payload,
                });
            }
        });
    }

    pub(super) fn trust_active_workspace(&mut self) {
        let Some(root) = self.workspace_root.clone() else {
            return;
        };
        match trust_workspace(&root) {
            Ok(()) => {
                self.workspace_trusted = true;
                self.workspace_trust_report = inspect_workspace_trust_risks(&root);
                self.trust_banner_dismissed = true;
                self.set_notice(
                    "Workspace trusted. MCP connectors, RunCommand hooks, and workflows are now enabled.".to_string(),
                    false,
                );
                self.trigger_mcp_probe();
                if self.workflows.iter().any(|w| {
                    w.enabled && matches!(w.trigger, WorkflowTriggerKind::LocalWebhook { .. })
                }) {
                    self.ensure_webhook_listener();
                }
            }
            Err(e) => self.set_notice(format!("Could not save workspace trust: {}", e), true),
        }
    }

    pub(super) fn revoke_active_workspace_trust(&mut self) {
        let Some(root) = self.workspace_root.clone() else {
            return;
        };
        match revoke_workspace_trust(&root) {
            Ok(()) => {
                self.workspace_trusted = false;
                self.workspace_trust_report = inspect_workspace_trust_risks(&root);
                self.trust_banner_dismissed = false;
                self.permission_mode = PermissionMode::Ask;
                self.mcp_statuses.clear();
                self.set_notice(
                    "Workspace trust revoked. Returned to Safe Mode (Ask before edits/commands; repo MCP & shell hooks paused).".to_string(),
                    false,
                );
            }
            Err(e) => self.set_notice(format!("Could not revoke workspace trust: {}", e), true),
        }
    }

    pub(super) fn reload_workspace(&mut self, new_root: PathBuf) {
        if self.is_running_mission {
            self.cancel_active_mission();
        } else {
            self.active_mission_run_id = self.active_mission_run_id.wrapping_add(1);
            self.message_queue.pause_all_on_cancel_or_error();
        }
        self.workspace_root = Some(new_root.clone());
        self.workspace_trusted = is_workspace_trusted(&new_root);
        self.workspace_trust_report = inspect_workspace_trust_risks(&new_root);
        self.trust_banner_dismissed = false;
        if !self.workspace_trusted {
            self.permission_mode = PermissionMode::Ask;
            self.mcp_statuses.clear();
        }
        self.is_loading_workspace = true;
        self.app_notice = None;
        self.active_diff_file_idx = None;
        self.active_preview_file_idx = None;
        self.repo_index = LargeRepoIndex::default();
        self.pin_unlock_input.clear();
        self.pin_unlock_passphrase.clear();
        self.pin_unlock_error = None;

        push_recent_workspace(&mut self.prefs, &new_root);
        self.save_prefs();

        let tx = self.bg_tx.clone();
        let root_for_boot = new_root.clone();
        self.tokio_handle.spawn_blocking(move || {
            let boot = WorkspaceBootstrap {
                branch: current_branch(&root_for_boot),
                files: load_workspace_from_disk(&root_for_boot).unwrap_or_default(),
                worktrees: list_worktrees(&root_for_boot).unwrap_or_default(),
                checkpoints: load_checkpoints(&root_for_boot),
                audit_events: load_recent_audit_events(&root_for_boot, 80),
                sessions: load_sessions(&root_for_boot),
                automations: load_automations(&root_for_boot),
                workflows: load_workflows(&root_for_boot),
                agents_doc: load_agents_md(&root_for_boot),
                hooks: load_hooks_config(&root_for_boot),
                vault_statuses: inspect_vault_status(),
                pin_unlock_needed: workspace_needs_pin_unlock(&root_for_boot),
                root: root_for_boot,
            };
            let _ = tx.send(BgEvent::WorkspaceBootstrapped(boot));
        });

        self.restart_pty();
        self.trigger_repo_index();
        self.trigger_diagnostics();
        if self.workspace_trusted {
            self.trigger_mcp_probe();
        }
    }

    pub(super) fn restart_pty(&mut self) {
        if let Some(mut old) = self.pty_session.take() {
            old.terminate();
        }
        let root = self
            .workspace_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let (rows, cols) = self.pty_last_size;
        let kind = if self.pty_use_wsl && cfg!(target_os = "windows") {
            PtyShellKind::Wsl
        } else {
            self.pty_shell_kind
        };
        let tx = self.bg_tx.clone();
        self.pty_status_notice = Some("Starting persistent shell...".to_string());
        self.tokio_handle.spawn_blocking(move || {
            match PersistentPtySession::spawn_with_kind(&root, rows, cols, kind) {
                Ok(session) => {
                    let label = session.shell_label().to_string();
                    let _ = tx.send(BgEvent::PtySpawned {
                        root,
                        session: Some(session),
                        notice: format!("{} active.", label),
                    });
                }
                Err(err) => {
                    let _ = tx.send(BgEvent::PtySpawned {
                        root,
                        session: None,
                        notice: format!("Shell init unavailable: {}", err),
                    });
                }
            }
        });
    }

    pub(super) fn trigger_repo_index(&mut self) {
        let Some(root) = self.workspace_root.clone() else {
            return;
        };
        if self.is_indexing {
            return;
        }
        self.is_indexing = true;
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

    pub(super) fn trigger_diagnostics(&mut self) {
        let Some(root) = self.workspace_root.clone() else {
            return;
        };
        if self.is_running_diagnostics {
            return;
        }
        self.is_running_diagnostics = true;
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn_blocking(move || {
            let rep = run_workspace_diagnostics(&root);
            let _ = tx.send(BgEvent::DiagnosticsDone(rep));
        });
    }

    pub(super) fn trigger_mcp_probe(&mut self) {
        let Some(root) = self.workspace_root.clone() else {
            return;
        };
        if self.is_probing_mcp {
            return;
        }
        self.is_probing_mcp = true;
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn(async move {
            let statuses = probe_all_mcp_servers(&root).await;
            let _ = tx.send(BgEvent::McpProbed(statuses));
        });
    }

    pub(super) fn trigger_benchmarks(&mut self) {
        if self.is_running_benchmarks {
            return;
        }
        self.is_running_benchmarks = true;
        let root = self
            .workspace_root
            .clone()
            .unwrap_or_else(|| PathBuf::from("."));
        let tx = self.bg_tx.clone();
        self.tokio_handle.spawn_blocking(move || {
            let scorecard = run_investor_benchmark_suite(&root);
            let _ = tx.send(BgEvent::BenchmarksDone(scorecard));
        });
    }

    pub(super) fn handle_composer_submit(&mut self, raw_override: Option<String>) {
        let raw = raw_override
            .unwrap_or_else(|| self.composer_input.clone())
            .trim()
            .to_string();
        let has_attachments = !self.composer_image_attachments.is_empty()
            || !self.composer_file_attachments.is_empty();
        if raw.is_empty() && !has_attachments {
            return;
        }
        if self.is_running_mission {
            if let Some(root) = self.workspace_root.clone() {
                let tid = self
                    .running_thread_id
                    .clone()
                    .or_else(|| self.active_thread_id())
                    .unwrap_or_else(|| "default".to_string());
                let queued_text = if raw.is_empty() {
                    "Analyze attached files/screenshots".to_string()
                } else {
                    raw
                };
                self.message_queue.enqueue(&tid, &root, queued_text);
                self.composer_input.clear();
                self.set_notice(
                    format!(
                        "Queued follow-up ({} waiting) — will run only if current task finishes cleanly.",
                        self.message_queue.len()
                    ),
                    false,
                );
            }
            return;
        }

        if raw == "/bench" {
            self.composer_input.clear();
            self.primary_view = PrimaryView::Benchmarks;
            self.trigger_benchmarks();
            return;
        }
        if raw == "/workflows" {
            self.composer_input.clear();
            self.primary_view = PrimaryView::Scheduled;
            return;
        }
        if raw == "/keys" || raw == "/vault" || raw == "/models" {
            self.composer_input.clear();
            self.primary_view = PrimaryView::Customize;
            self.customize_tab = CustomizeTab::ModelsVault;
            return;
        }
        if raw == "/clear" {
            self.composer_input.clear();
            self.composer_image_attachments.clear();
            self.composer_file_attachments.clear();
            self.live_trace.clear();
            self.live_todos.clear();
            self.live_partial_texts.clear();
            self.mission_error = None;
            self.primary_view = PrimaryView::Home;
            self.app_notice = Some(("Started a fresh agent session.".to_string(), false));
            return;
        }
        if let Some(search_q) = raw.strip_prefix("/search") {
            self.search_modal_query = search_q.trim().to_string();
            self.search_modal_open = true;
            self.search_focus_requested = true;
            self.search_selected_idx = 0;
            self.composer_input.clear();
            return;
        }
        if raw == "/compact" {
            self.composer_input.clear();
            if let Some(tid) = self.active_thread_id() {
                if let Some(thread) = self.sessions.iter_mut().find(|s| s.id == tid) {
                    if thread.messages.len() > 2 {
                        let tail = thread.messages.split_off(thread.messages.len() - 2);
                        let merged: Vec<String> = thread
                            .messages
                            .iter()
                            .map(|m| {
                                format!(
                                    "[{}] {}",
                                    m.role,
                                    m.content.chars().take(120).collect::<String>().replace('\n', " ")
                                )
                            })
                            .collect();
                        thread.messages.clear();
                        thread.messages.push(ThreadMessage {
                            id: format!("msg-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                            role: "system".to_string(),
                            content: format!("**Compacted Session Context ({} earlier turns)**\n{}", merged.len(), merged.join("\n")),
                            timestamp: Utc::now().format("%H:%M").to_string(),
                            model_used: None,
                            edited_paths: Vec::new(),
                            edited_stats: Vec::new(),
                            trace_steps: Vec::new(),
                            usage: None,
                            is_plan: false,
                            reasoning: None,
                        });
                        thread.messages.extend(tail);
                        self.persist_sessions();
                        self.app_notice = Some(("Compacted session conversation cleanly.".to_string(), false));
                    } else {
                        self.app_notice = Some(("Session is already concise.".to_string(), false));
                    }
                }
            }
            return;
        }
        if raw == "/init" {
            self.composer_input.clear();
            if let Some(root) = self.workspace_root.clone() {
                let mut stack_lines = Vec::new();
                if root.join("Cargo.toml").exists() {
                    stack_lines.push("- **Rust**: Run `cargo check` and `cargo test` after edits.");
                }
                if root.join("package.json").exists() {
                    stack_lines.push("- **Node/TypeScript**: Run `npm run build` / `npm test` after edits.");
                }
                if root.join("pyproject.toml").exists() || root.join("requirements.txt").exists() {
                    stack_lines.push("- **Python**: Run `pytest` and `ruff check` after edits.");
                }
                if root.join("go.mod").exists() {
                    stack_lines.push("- **Go**: Run `go vet ./...` and `go test ./...` after edits.");
                }
                if stack_lines.is_empty() {
                    stack_lines.push("- **Workspace**: Follow existing project formatting and add tests for all new logic.");
                }
                let sample_files: Vec<String> = self
                    .repo_index
                    .files
                    .iter()
                    .take(15)
                    .map(|f| format!("- `{}` ({}L)", f.relative_path, f.line_count))
                    .collect();
                let doc_body = format!(
                    "# AGENTS.md — {} Engineering Contract\n\n\
## Detected Toolchain & Verification\n{}\n\n\
## Rules for Autonomous Coding Agents\n\
1. Always inspect exact file lines (`read_file_lines` / `grep_files`) before patching.\n\
2. Prefer surgical edits (`edit_file`) over full-file rewrites.\n\
3. Keep all secrets in OS Credential Vault or `.castforge-vault.enc.json` (never commit plaintext keys or `.env`).\n\
4. Always run diagnostics/tests before concluding.\n\n\
## Key Indexed Files\n{}\n",
                    self.workspace_name(),
                    stack_lines.join("\n"),
                    sample_files.join("\n")
                );
                match save_agents_md(&root, "AGENTS.md", &doc_body) {
                    Ok(p) => {
                        self.agents_doc = load_agents_md(&root);
                        self.app_notice = Some((
                            format!("Generated {}", crate::ui::webview_host::clean_display_path(&p)),
                            false,
                        ));
                    }
                    Err(e) => {
                        self.app_notice = Some((format!("Could not write AGENTS.md: {}", e), true));
                    }
                }
            } else {
                self.app_notice = Some(("Open a project folder first to run /init.".to_string(), true));
            }
            return;
        }
        if raw == "/test" {
            self.composer_input.clear();
            if let Some(root) = &self.workspace_root {
                let cmd = if root.join("Cargo.toml").exists() {
                    "cargo test"
                } else if root.join("package.json").exists() {
                    "npm test"
                } else if root.join("pyproject.toml").exists() {
                    "pytest"
                } else if root.join("go.mod").exists() {
                    "go test ./..."
                } else {
                    "git status"
                };
                self.drawer_open = true;
                self.drawer_tab = DrawerTab::Terminal;
                self.send_pty_command(cmd.to_string(), false);
            }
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
            if let Some(root) = &self.workspace_root {
                if let Some(latest) = self.checkpoints.first().cloned() {
                    match restore_checkpoint(root, &latest) {
                        Ok(restored) => {
                            self.files = restored;
                            self.checkpoint_notice = Some(format!("Restored '{}'", latest.label));
                            self.app_notice = Some((
                                format!("Restored checkpoint '{}'", latest.label),
                                false,
                            ));
                        }
                        Err(e) => {
                            self.app_notice = Some((format!("Undo failed: {}", e), true));
                        }
                    }
                } else {
                    self.app_notice = Some(("No checkpoints available to restore.".to_string(), false));
                }
            }
            return;
        }
        if let Some(slug_arg) = raw.strip_prefix("/model ") {
            let arg = slug_arg.trim();
            if !arg.is_empty() {
                if let Some(idx) = self.routes.iter().position(|r| {
                    r.id.eq_ignore_ascii_case(arg)
                        || r.model_slug.eq_ignore_ascii_case(arg)
                        || r.display_name.to_lowercase().contains(&arg.to_lowercase())
                }) {
                    self.selected_route_idx = idx;
                    self.custom_model_slug.clear();
                    self.prefs.selected_route_id = Some(self.routes[idx].id.clone());
                    self.save_prefs();
                    self.app_notice = Some((
                        format!("Switched model -> {}", self.routes[idx].display_name),
                        false,
                    ));
                } else {
                    self.custom_model_slug = arg.to_string();
                    self.app_notice = Some((
                        format!(
                            "Set custom model slug override '{}' on {}",
                            arg,
                            self.routes[self.selected_route_idx].provider.display_name()
                        ),
                        false,
                    ));
                }
                self.composer_input.clear();
                return;
            }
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

        let Some(root) = self.workspace_root.clone() else {
            self.app_notice = Some((
                "Open or clone a repository folder first before running an agent task.".to_string(),
                true,
            ));
            return;
        };

        let (effective_prompt, force_plan, force_swarm) = if let Some(rest) =
            raw.strip_prefix("/plan ")
        {
            (rest.trim().to_string(), true, false)
        } else if let Some(rest) = raw.strip_prefix("/swarm ") {
            (rest.trim().to_string(), false, true)
        } else if raw.is_empty() && has_attachments {
            (
                "Analyze the attached image(s) and file(s) and help with them.".to_string(),
                self.permission_mode == PermissionMode::Plan,
                false,
            )
        } else {
            (
                raw.clone(),
                self.permission_mode == PermissionMode::Plan,
                false,
            )
        };

        if effective_prompt.is_empty() && !has_attachments {
            return;
        }

        let attachment_summary = format_attachment_summary_line(
            &self.composer_file_attachments,
            &self.composer_image_attachments,
        );
        let attachment_context = format_attachments_for_ai_context(
            &self.composer_file_attachments,
            &self.composer_image_attachments,
        );
        let display_user_msg = if attachment_summary.is_empty() {
            raw.clone()
        } else if raw.is_empty() {
            attachment_summary.clone()
        } else {
            format!("{}\n\n{}", raw, attachment_summary)
        };
        let prompt_with_attachments = if attachment_context.is_empty() {
            effective_prompt.clone()
        } else {
            format!("{}\n\n{}", effective_prompt, attachment_context)
        };

        if !self.active_route_has_key() {
            let selected = self.effective_active_route();
            if selected.provider != ProviderId::OllamaUrl {
                self.app_notice = Some((
                    format!(
                        "{} ({}) has no saved or unlocked API key. Add or unlock its key in Customize -> Models & Vault, or switch explicitly to Castforge Local Engine.",
                        selected.provider.display_name(),
                        selected.model_slug
                    ),
                    true,
                ));
                return;
            }
        }

        let route = self.effective_active_route();
        let thread_id = match self.active_thread_id() {
            Some(id) if self.sessions.iter().any(|s| s.id == id) => id,
            _ => {
                let new_thread = SessionThread::new(
                    derive_thread_title(&effective_prompt),
                    &root,
                    &self.branch,
                    self.permission_mode,
                    self.effort,
                    &route.id,
                );
                let id = new_thread.id.clone();
                self.sessions.insert(0, new_thread);
                self.navigate_to(PrimaryView::Thread(id.clone()));
                id
            }
        };

        if let Some(thread) = self.sessions.iter_mut().find(|s| s.id == thread_id) {
            thread.messages.push(ThreadMessage {
                id: format!("msg-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                role: "user".to_string(),
                content: display_user_msg,
                timestamp: Utc::now().format("%H:%M").to_string(),
                model_used: None,
                edited_paths: Vec::new(),
                edited_stats: Vec::new(),
                trace_steps: Vec::new(),
                usage: None,
                is_plan: false,
                reasoning: None,
            });
            thread.status = "running".to_string();
            thread.permission_mode = self.permission_mode;
            thread.effort = self.effort;
            thread.model_route_id = route.id.clone();
            thread.updated_at = Utc::now().format("%H:%M UTC").to_string();
        }
        self.persist_sessions();

        if !force_plan {
            if let Ok((_, timeline)) = create_checkpoint(
                &root,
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

        let prior_history_pairs: Vec<(String, String)> = self
            .sessions
            .iter()
            .find(|s| s.id == thread_id)
            .map(|t| {
                let take_len = t.messages.len().saturating_sub(1);
                let start = take_len.saturating_sub(12);
                t.messages[start..take_len]
                    .iter()
                    .map(|m| (m.role.clone(), m.content.chars().take(1800).collect()))
                    .collect()
            })
            .unwrap_or_default();

        let context_prompt = self
            .sessions
            .iter()
            .find(|s| s.id == thread_id)
            .map(|t| {
                if t.messages.len() <= 1 {
                    prompt_with_attachments.clone()
                } else {
                    let mut budget = 12_000usize;
                    let mut prior: Vec<String> = Vec::new();
                    for m in t.messages.iter().rev().skip(1).take(10) {
                        let snippet: String = m.content.chars().take(1600).collect();
                        let edits_note = if m.edited_paths.is_empty() {
                            String::new()
                        } else {
                            format!(" (edited: {})", m.edited_paths.join(", "))
                        };
                        let entry = format!("[{}]{} {}", m.role, edits_note, snippet);
                        if entry.len() > budget && !prior.is_empty() {
                            break;
                        }
                        budget = budget.saturating_sub(entry.len());
                        prior.push(entry);
                    }
                    prior.reverse();
                    format!(
                        "CONVERSATION HISTORY:\n{}\n\nLATEST USER MESSAGE:\n{}",
                        prior.join("\n\n"),
                        prompt_with_attachments
                    )
                }
            })
            .unwrap_or_else(|| prompt_with_attachments.clone());

        self.composer_input.clear();
        let attached_images = std::mem::take(&mut self.composer_image_attachments);
        self.composer_file_attachments.clear();
        self.mission_error = None;
        self.live_trace.clear();
        self.live_todos.clear();
        self.live_partial_texts.clear();
        self.live_streaming_text.clear();
        self.live_streaming_reasoning.clear();
        self.context_tokens_used = 0;
        self.pending_agent_approvals.clear();
        self.is_running_mission = true;
        self.active_mission_run_id = self.active_mission_run_id.wrapping_add(1);
        let run_id = self.active_mission_run_id;
        self.mission_started_at = Some(Instant::now());
        self.running_thread_id = Some(thread_id.clone());

        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.mission_cancel = Some(cancel_flag.clone());

        let idx_clone = self.repo_index.clone();
        let effort = self.effort;
        let web = self.enable_web_grounding;
        let perm_mode = if force_plan {
            PermissionMode::Plan
        } else {
            self.permission_mode
        };
        let bg_tx = self.bg_tx.clone();

        let (trace_tx, mut trace_rx) = mpsc::unbounded_channel();
        let bg_tx_trace = bg_tx.clone();
        let root_trace = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace {
                    run_id,
                    workspace_root: root_trace.clone(),
                    step,
                });
            }
        });

        let (approval_tx, mut approval_rx) = mpsc::unbounded_channel();
        let bg_tx_apr = bg_tx.clone();
        let root_apr = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(req) = approval_rx.recv().await {
                let _ = bg_tx_apr.send(BgEvent::AgentApprovalRequested {
                    run_id,
                    workspace_root: root_apr.clone(),
                    req,
                });
            }
        });

        let (todo_tx, mut todo_rx) = mpsc::unbounded_channel();
        let bg_tx_todo = bg_tx.clone();
        let root_todo = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(todos) = todo_rx.recv().await {
                let _ = bg_tx_todo.send(BgEvent::AgentTodosUpdated {
                    run_id,
                    workspace_root: root_todo.clone(),
                    todos,
                });
            }
        });

        let (edit_tx, mut edit_rx) = mpsc::unbounded_channel();
        let bg_tx_edit = bg_tx.clone();
        let root_edit = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(edit) = edit_rx.recv().await {
                let _ = bg_tx_edit.send(BgEvent::LiveFileEdited {
                    run_id,
                    workspace_root: root_edit.clone(),
                    edit,
                });
            }
        });

        let (partial_tx, mut partial_rx) = mpsc::unbounded_channel();
        let bg_tx_partial = bg_tx.clone();
        let root_partial = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(text) = partial_rx.recv().await {
                let _ = bg_tx_partial.send(BgEvent::AgentPartialText {
                    run_id,
                    workspace_root: root_partial.clone(),
                    text,
                });
            }
        });

        let (stream_tx, mut stream_rx) = mpsc::unbounded_channel();
        let bg_tx_stream = bg_tx.clone();
        let root_stream = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(delta) = stream_rx.recv().await {
                let _ = bg_tx_stream.send(BgEvent::AgentStreamDelta {
                    run_id,
                    workspace_root: root_stream.clone(),
                    delta,
                });
            }
        });

        let (ctx_tx, mut ctx_rx) = mpsc::unbounded_channel();
        let bg_tx_ctx = bg_tx.clone();
        let root_ctx = root.clone();
        self.tokio_handle.spawn(async move {
            while let Some(tokens) = ctx_rx.recv().await {
                let _ = bg_tx_ctx.send(BgEvent::AgentContextTokens {
                    run_id,
                    workspace_root: root_ctx.clone(),
                    tokens,
                });
            }
        });

        let control = AgentExecutionControl {
            cancel: cancel_flag,
            permission_mode: perm_mode,
            session_allowlist: Arc::new(Mutex::new(HashSet::new())),
            approval_tx: Some(approval_tx),
            todo_tx: Some(todo_tx),
            live_edit_tx: Some(edit_tx),
            assistant_text_tx: Some(partial_tx),
            stream_tx: Some(stream_tx),
            context_tokens_tx: Some(ctx_tx),
            image_attachments: attached_images,
            mission_budget_usd: self.mission_budget_usd,
            subagent_depth: 0,
            pre_shell_snapshot_taken: Arc::new(AtomicBool::new(false)),
            prior_history: prior_history_pairs,
        };

        self.tokio_handle.spawn(async move {
            let result = run_autonomous_v3_mission_with_control(
                &root,
                &idx_clone,
                &context_prompt,
                &route,
                effort,
                web,
                force_plan,
                force_swarm,
                trace_tx,
                control,
            )
            .await
            .map_err(|e| e.to_string());
            let _ = bg_tx.send(BgEvent::MissionDone {
                run_id,
                workspace_root: root,
                thread_id,
                result,
            });
        });
    }

    pub(super) fn send_pty_command(&mut self, cmd: String, approved_override: bool) {
        let trimmed = cmd.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if self.pty_history.last().map(|s| s.as_str()) != Some(trimmed.as_str()) {
            self.pty_history.push(trimmed.clone());
        }
        self.pty_history_idx = None;

        let Some(pty) = &self.pty_session else {
            // Auto-spawn shell and queue this command to run as soon as the PTY is ready
            self.pty_pending_command = Some(trimmed);
            self.restart_pty();
            return;
        };

        // In normal interactive terminal mode (or once approved), execute all user shell commands directly.
        if !self.pty_safe_guard || approved_override {
            match pty.send_user_command(&trimmed) {
                Ok(()) => {
                    self.pty_status_notice = None;
                }
                Err(err) => {
                    self.pty_status_notice = Some(format!("Shell write failed: {} — restarting...", err));
                    self.pty_pending_command = Some(trimmed);
                    self.restart_pty();
                }
            }
            return;
        }

        match pty.send_command_checked(&trimmed, approved_override) {
            Ok(PolicyVerdict::RequireApproval { operation, reason }) if !approved_override => {
                self.pending_approvals.push(ApprovalItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    command: trimmed,
                    backend: if self.pty_use_wsl || self.pty_shell_kind == PtyShellKind::Wsl {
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
                self.pty_status_notice = Some(format!("Blocked by Safe Guard: {}", err));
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
                    let is_rust = self
                        .workspace_root
                        .as_ref()
                        .map(|r| r.join("Cargo.toml").exists())
                        .unwrap_or(false);
                    let cmd = if is_rust { "cargo test" } else { "npm test" };
                    self.send_pty_command(cmd.to_string(), false);
                }
                TrayAction::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }

        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                BgEvent::WorkspaceBootstrapped(boot) => {
                    if self.workspace_root.as_ref() == Some(&boot.root) {
                        self.is_loading_workspace = false;
                        self.branch = boot.branch;
                        self.files = boot.files;
                        if self.active_preview_file_idx.is_none() && !self.files.is_empty() {
                            self.active_preview_file_idx = Some(0);
                        }
                        self.worktrees = boot.worktrees;
                        self.checkpoints = boot.checkpoints;
                        self.audit_events = boot.audit_events;
                        self.sessions = boot.sessions;
                        self.automations = boot.automations;
                        self.workflows = boot.workflows;
                        self.selected_workflow_idx = 0;
                        self.agents_doc = boot.agents_doc;
                        self.hooks = boot.hooks;
                        self.vault_statuses = boot.vault_statuses;
                        self.pin_unlock_modal_open = boot.pin_unlock_needed;
                        if matches!(self.primary_view, PrimaryView::Thread(_)) {
                            self.primary_view = PrimaryView::Home;
                        }
                        if self.workspace_trusted
                            && self.workflows.iter().any(|w| {
                                w.enabled
                                    && matches!(w.trigger, WorkflowTriggerKind::LocalWebhook { .. })
                            })
                        {
                            self.ensure_webhook_listener();
                        }
                        if is_generic_user_library_without_project(&boot.root) {
                            self.app_notice = Some((
                                "Opened a general Windows folder without a project manifest — open a specific repo or Start Offline Scratch for fast indexing.".to_string(),
                                false,
                            ));
                        }
                    }
                }
                BgEvent::PtySpawned {
                    root,
                    session,
                    notice,
                } => {
                    let matches_target = self.workspace_root.as_ref() == Some(&root)
                        || self.workspace_root.is_none();
                    if matches_target {
                        self.pty_session = session;
                        self.pty_status_notice = Some(notice);
                        if let Some(pending_cmd) = self.pty_pending_command.take() {
                            if self.pty_session.is_some() {
                                self.send_pty_command(pending_cmd, false);
                            }
                        }
                    }
                }
                BgEvent::VaultStatusesLoaded(statuses) => {
                    self.vault_statuses = statuses;
                    if !self.active_route_has_key() {
                        if let Some(pos) = self
                            .routes
                            .iter()
                            .position(|r| r.provider != ProviderId::OllamaUrl && (route_has_credentials(r) || self.vault_statuses.iter().any(|v| v.provider == r.provider && v.configured)))
                            .or_else(|| self.routes.iter().position(|r| r.id == "castforge-local"))
                        {
                            self.selected_route_idx = pos;
                        }
                    }
                }
                BgEvent::LocalModelsDiscovered(discovered) => {
                    self.is_scanning_local = false;
                    self.local_routes_count = discovered.len();
                    let active_id = self
                        .routes
                        .get(self.selected_route_idx)
                        .map(|r| r.id.clone());
                    self.routes.retain(|r| !r.id.starts_with("local-"));
                    for r in discovered {
                        if !self.routes.iter().any(|ex| ex.id == r.id) {
                            self.routes.push(r);
                        }
                    }
                    if let Some(id) = active_id {
                        if let Some(pos) = self.routes.iter().position(|r| r.id == id) {
                            self.selected_route_idx = pos;
                        }
                    }
                    // If offline (no cloud API keys configured) and no explicit local model selected yet,
                    // auto-select the first discovered local Ollama / LM Studio / llama.cpp model!
                    if !self.has_any_configured_key() && self.local_routes_count > 0 {
                        if let Some(local_idx) =
                            self.routes.iter().position(|r| r.id.starts_with("local-"))
                        {
                            self.selected_route_idx = local_idx;
                        }
                    }
                }
                BgEvent::CloudModelsDiscovered(discovered) => {
                    self.is_scanning_cloud = false;
                    self.cloud_routes_count = discovered.len();
                    let active_id = self
                        .routes
                        .get(self.selected_route_idx)
                        .map(|r| r.id.clone());
                    self.routes.retain(|r| !r.id.starts_with("cloud-"));
                    for r in discovered {
                        if !self.routes.iter().any(|ex| ex.model_slug == r.model_slug && ex.provider == r.provider) {
                            self.routes.push(r);
                        }
                    }
                    if let Some(id) = active_id {
                        if let Some(pos) = self.routes.iter().position(|r| r.id == id) {
                            self.selected_route_idx = pos;
                        }
                    }
                }
                BgEvent::MissionTrace {
                    run_id,
                    workspace_root,
                    step,
                } => {
                    let valid = self
                        .workspace_root
                        .as_ref()
                        .map(|active_ws| {
                            (run_id == 0 && active_ws == &workspace_root)
                                || validate_turn_event_owner(
                                    self.active_mission_run_id,
                                    run_id,
                                    active_ws,
                                    &workspace_root,
                                )
                        })
                        .unwrap_or(false);
                    if valid {
                        if step.turn > 0 {
                            if !self.live_streaming_text.is_empty()
                                && !self.live_streaming_text.ends_with("\n\n")
                            {
                                self.live_streaming_text.push_str("\n\n");
                            }
                        }
                        self.live_trace.push(step);
                    }
                }
                BgEvent::AgentTodosUpdated {
                    run_id,
                    workspace_root,
                    todos,
                } => {
                    if self
                        .workspace_root
                        .as_ref()
                        .map(|ws| {
                            validate_turn_event_owner(
                                self.active_mission_run_id,
                                run_id,
                                ws,
                                &workspace_root,
                            )
                        })
                        .unwrap_or(false)
                    {
                        self.live_todos = todos;
                    }
                }
                BgEvent::LiveFileEdited {
                    run_id,
                    workspace_root,
                    edit,
                } => {
                    if self
                        .workspace_root
                        .as_ref()
                        .map(|ws| {
                            validate_turn_event_owner(
                                self.active_mission_run_id,
                                run_id,
                                ws,
                                &workspace_root,
                            )
                        })
                        .unwrap_or(false)
                    {
                        apply_edits_preserving_baseline(&mut self.files, std::slice::from_ref(&edit));
                        if self.active_diff_file_idx.is_none() {
                            self.active_diff_file_idx =
                                self.files.iter().position(|f| f.relative_path == edit.path);
                        }
                    }
                }
                BgEvent::AgentApprovalRequested {
                    run_id,
                    workspace_root,
                    mut req,
                } => {
                    if self
                        .workspace_root
                        .as_ref()
                        .map(|ws| {
                            validate_turn_event_owner(
                                self.active_mission_run_id,
                                run_id,
                                ws,
                                &workspace_root,
                            )
                        })
                        .unwrap_or(false)
                    {
                        self.pending_agent_approvals.push(req);
                    } else if let Some(tx) = req.responder.take() {
                        let _ = tx.send(ApprovalDecision::Deny);
                    }
                }
                BgEvent::AgentPartialText {
                    run_id,
                    workspace_root,
                    text,
                } => {
                    if self
                        .workspace_root
                        .as_ref()
                        .map(|ws| {
                            validate_turn_event_owner(
                                self.active_mission_run_id,
                                run_id,
                                ws,
                                &workspace_root,
                            )
                        })
                        .unwrap_or(false)
                    {
                        self.live_partial_texts.push(text);
                        if self.live_partial_texts.len() > 6 {
                            self.live_partial_texts.remove(0);
                        }
                    }
                }
                BgEvent::AgentStreamDelta {
                    run_id,
                    workspace_root,
                    delta,
                } => {
                    if self
                        .workspace_root
                        .as_ref()
                        .map(|ws| {
                            validate_turn_event_owner(
                                self.active_mission_run_id,
                                run_id,
                                ws,
                                &workspace_root,
                            )
                        })
                        .unwrap_or(false)
                    {
                        match delta {
                            StreamDelta::Text(chunk) => {
                                self.live_streaming_text.push_str(&chunk);
                            }
                            StreamDelta::Reasoning(chunk) => {
                                self.live_streaming_reasoning.push_str(&chunk);
                            }
                        }
                    }
                }
                BgEvent::AgentContextTokens {
                    run_id,
                    workspace_root,
                    tokens,
                } => {
                    if self
                        .workspace_root
                        .as_ref()
                        .map(|ws| {
                            validate_turn_event_owner(
                                self.active_mission_run_id,
                                run_id,
                                ws,
                                &workspace_root,
                            )
                        })
                        .unwrap_or(false)
                    {
                        self.context_tokens_used = tokens;
                    }
                }
                BgEvent::MissionDone {
                    run_id,
                    workspace_root,
                    thread_id,
                    result,
                } => {
                    let is_current_owner = self
                        .workspace_root
                        .as_ref()
                        .map(|ws| {
                            validate_turn_event_owner(
                                self.active_mission_run_id,
                                run_id,
                                ws,
                                &workspace_root,
                            )
                        })
                        .unwrap_or(false);
                    if !is_current_owner {
                        // Drop late MissionDone from an older cancelled turn or previous workspace
                        continue;
                    }

                    self.is_running_mission = false;
                    self.mission_started_at = None;
                    self.running_thread_id = None;
                    self.mission_cancel = None;
                    self.pending_agent_approvals.clear();
                    self.live_streaming_text.clear();
                    let streamed_reasoning = std::mem::take(&mut self.live_streaming_reasoning);
                    if let Some(root) = &self.workspace_root {
                        self.audit_events = load_recent_audit_events(root, 80);
                    }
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
                            let edited_stats: Vec<FileDiffStat> = edited_paths
                                .iter()
                                .map(|path| {
                                    let (mut added, mut removed) = (0usize, 0usize);
                                    if let Some(wf) = self.files.iter().find(|f| &f.relative_path == path) {
                                        for h in compute_diff_hunks(&wf.original_content, &wf.content) {
                                            for l in h.lines {
                                                match l.kind {
                                                    HunkLineKind::Added => added += 1,
                                                    HunkLineKind::Removed => removed += 1,
                                                    HunkLineKind::Context => {}
                                                }
                                            }
                                        }
                                    }
                                    FileDiffStat {
                                        path: path.clone(),
                                        added,
                                        removed,
                                    }
                                })
                                .collect();

                            self.diagnostics_report = outcome.diagnostics.clone();
                            if let Some(root) = &self.workspace_root {
                                self.worktrees = list_worktrees(root).unwrap_or_default();
                            }

                            let mut body = outcome.architecture_summary.clone();
                            if !outcome.tasks.is_empty() {
                                body.push_str("\n\n### Worktree Swarm Plan");
                                for t in &outcome.tasks {
                                    body.push_str(&format!(
                                        "\n- `[{}]` **{}** (`{}`) — {}",
                                        t.role, t.title, t.worktree_branch, t.summary
                                    ));
                                }
                            }
                            let real_notes: Vec<String> = outcome
                                .verification_notes
                                .iter()
                                .filter(|n| {
                                    let t = n.trim();
                                    !t.is_empty()
                                        && !t.starts_with("Tokens:")
                                        && !t.starts_with("Read-Only Plan Tokens:")
                                })
                                .cloned()
                                .collect();
                            if !real_notes.is_empty() {
                                body.push_str("\n\n### Verification\n");
                                body.push_str(&real_notes.join("\n"));
                            }

                            let reasoning = outcome.reasoning_trace.clone().or_else(|| {
                                let t = streamed_reasoning.trim();
                                if t.is_empty() {
                                    None
                                } else {
                                    Some(t.to_string())
                                }
                            });

                            let verification_clean =
                                outcome.plan_only || outcome.diagnostics.error_count == 0;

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
                                    edited_stats,
                                    trace_steps: captured_trace,
                                    usage: Some(outcome.total_usage.clone()),
                                    is_plan: outcome.plan_only,
                                    reasoning,
                                });
                                thread.status = if !verification_clean {
                                    "verification_failed".to_string()
                                } else if edited_paths.is_empty() {
                                    "idle".to_string()
                                } else {
                                    "review_ready".to_string()
                                };
                                thread.updated_at = Utc::now().format("%H:%M UTC").to_string();
                            }
                            self.persist_sessions();
                            self.trigger_repo_index();

                            // Only auto-dispatch the next queued follow-up if the current turn succeeded cleanly
                            if let Some(next_item) = self.message_queue.pop_next_if_prior_succeeded(
                                verification_clean,
                                &thread_id,
                                &workspace_root,
                            ) {
                                self.handle_composer_submit(Some(next_item.prompt));
                            }
                        }
                        Err(err) => {
                            self.mission_error = Some(err.clone());
                            // Pause any queued follow-ups on error so they never fire on a failed turn
                            self.message_queue.pause_all_on_cancel_or_error();
                            if let Some(thread) =
                                self.sessions.iter_mut().find(|s| s.id == thread_id)
                            {
                                thread.messages.push(ThreadMessage {
                                    id: format!(
                                        "msg-{}",
                                        &uuid::Uuid::new_v4().simple().to_string()[..8]
                                    ),
                                    role: "system".to_string(),
                                    content: format!("Agent stopped: {}", err),
                                    timestamp: Utc::now().format("%H:%M").to_string(),
                                    model_used: None,
                                    edited_paths: Vec::new(),
                                    edited_stats: Vec::new(),
                                    trace_steps: captured_trace,
                                    usage: None,
                                    is_plan: false,
                                    reasoning: None,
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
                    if let Some(root) = &self.workspace_root {
                        if let Ok(refreshed) = merge_disk_refresh_preserving_dirty(root, &self.files) {
                            self.files = refreshed;
                        }
                    }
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
                BgEvent::ModelPingDone(res) => {
                    self.is_pinging_model = false;
                    self.ping_status = Some(match res {
                        Ok(msg) => (msg, true),
                        Err(err) => (err, false),
                    });
                }
                BgEvent::BenchmarksDone(scorecard) => {
                    self.is_running_benchmarks = false;
                    self.benchmark_scorecard = Some(scorecard);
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

        if self.live_daemon_enabled && !self.is_running_workflow {
            if let Some(root) = self.workspace_root.clone() {
                let elapsed = self.last_daemon_tick.elapsed().as_secs();
                if elapsed >= 15 {
                    self.last_daemon_tick = Instant::now();
                    let git_head = current_commit_head(&root);
                    let due_ids = evaluate_workspace_background_workflows(
                        &root,
                        &mut self.workflows,
                        elapsed,
                        self.repo_index.merkle_root_hash,
                        git_head.as_deref(),
                    );
                    if let Some(first_id) = due_ids.first() {
                        if let Some(pos) = self.workflows.iter().position(|w| w.id == *first_id) {
                            self.launch_workflow_pipeline(pos, "DAEMON_AUTO_TRIGGER".to_string());
                        }
                    } else if !self.is_running_mission {
                        let now = Utc::now();
                        let now_epoch = now.timestamp();
                        let mut fired_auto: Option<(String, PermissionMode)> = None;
                        for item in &mut self.automations {
                            if is_automation_due(item, now) {
                                item.last_run_epoch_secs = Some(now_epoch);
                                item.last_run_at =
                                    Some(now.format("%H:%M UTC").to_string());
                                item.last_status = "running".to_string();
                                fired_auto = Some((item.prompt.clone(), item.permission_mode));
                                break;
                            }
                        }
                        if let Some((prompt, mode)) = fired_auto {
                            self.persist_automations();
                            self.permission_mode = mode;
                            self.handle_composer_submit(Some(prompt));
                        }
                    }
                }
            }
        }
    }

    fn render_top_chrome(
        &mut self,
        ctx: &egui::Context,
        p: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        let mod_count = self.modified_file_count();
        let (tot_add, tot_rem) = self.total_workspace_diff_counts();
        let active_title = match &self.primary_view {
            PrimaryView::Home => "New Chat",
            PrimaryView::Thread(id) => self
                .sessions
                .iter()
                .find(|s| s.id == *id)
                .map(|s| s.title.as_str())
                .unwrap_or("Session"),
            PrimaryView::Projects => "Projects & Worktrees",
            PrimaryView::Scheduled => "Scheduled & DAG Workflows",
            PrimaryView::Benchmarks => "Evaluation Suite",
            PrimaryView::Customize => "Customize & Keys",
        }
        .to_string();

        let pin_locked = self
            .workspace_root
            .as_ref()
            .map(|r| workspace_needs_pin_unlock(r))
            .unwrap_or(false);

        let mut toggle_theme = false;
        let mut open_folder_clicked = false;
        let mut toggle_rail_clicked = false;
        let mut toggle_drawer_clicked = false;
        let mut open_diff_clicked = false;
        let mut open_pin_clicked = false;
        let mut open_vault_clicked = false;
        let mut open_projects_clicked = false;
        let mut nav_back_clicked = false;
        let mut nav_fwd_clicked = false;

        let _ws_meta = if self.workspace_root.is_some() {
            Some(format!("{} · {}", self.workspace_name(), self.branch))
        } else {
            None
        };
        let can_back = !self.nav_history.is_empty();
        let can_fwd = !self.nav_future.is_empty();
        let needs_key_cta = !pin_locked && !self.has_any_configured_key() && self.local_routes_count == 0;
        let btn_h = layout.control_min_height;

        egui::TopBottomPanel::top("cf_workbench_top")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.canvas)
                    .inner_margin(egui::Margin::symmetric(layout.outer_margin_x, layout.outer_margin_y)),
            )
            .show(ctx, |ui| {
                flex_space_between(
                    ui,
                    620.0,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if !self.rail_open {
                            if icon_button(
                                ui,
                                StudioIcon::SidebarToggle,
                                p.ink_muted,
                                p.surface_subtle,
                                "Show Sidebar",
                            ) {
                                toggle_rail_clicked = true;
                            }
                            if can_back
                                && icon_button(
                                    ui,
                                    StudioIcon::BackArrow,
                                    p.ink_muted,
                                    p.surface_subtle,
                                    "Back",
                                )
                            {
                                nav_back_clicked = true;
                            }
                            if can_fwd
                                && icon_button(
                                    ui,
                                    StudioIcon::ForwardArrow,
                                    p.ink_muted,
                                    p.surface_subtle,
                                    "Forward",
                                )
                            {
                                nav_fwd_clicked = true;
                            }
                        }

                        // Soft-grey title pill that dynamically truncates instead of pushing controls off-screen
                        egui::Frame::new()
                            .fill(p.surface_subtle)
                            .corner_radius(egui::CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.set_min_height(btn_h - 8.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&active_title)
                                            .size(13.0)
                                            .strong()
                                            .color(p.ink),
                                    )
                                    .truncate(),
                                );
                            });

                        if self.is_loading_workspace {
                            ui.spinner();
                        }
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if icon_button(
                            ui,
                            StudioIcon::DrawerToggle,
                            if self.drawer_open { p.ink } else { p.ink_muted },
                            p.surface_subtle,
                            if self.drawer_open {
                                "Hide Diff, Files & Shell Workbench"
                            } else {
                                "Show Diff, Files & Shell Workbench"
                            },
                        ) {
                            toggle_drawer_clicked = true;
                        }

                        ui.scope(|ui| {
                            ui.visuals_mut().widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
                            ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                egui::Color32::TRANSPARENT;
                            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                            ui.menu_button(
                                egui::RichText::new("•••").size(12.5).strong().color(p.ink_muted),
                                |ui| {
                                    ui.set_min_width(210.0);
                                    let next_mode_label = match self.theme_mode {
                                        ThemeMode::Light => "Switch to Dark Mode",
                                        ThemeMode::Dark => "Switch to Light Mode",
                                    };
                                    if ui.button(next_mode_label).clicked() {
                                        toggle_theme = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("Fonts, Colors & Layout").clicked() {
                                        open_vault_clicked = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("Projects & Coordinator Map").clicked() {
                                        open_projects_clicked = true;
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui.button("Open Folder...").clicked() {
                                        open_folder_clicked = true;
                                        ui.close_menu();
                                    }
                                },
                            );
                        });

                        if tot_add > 0 || tot_rem > 0 || mod_count > 0 {
                            let diff_btn = egui::Button::new(
                                egui::RichText::new(format!("+{} -{}", tot_add, tot_rem))
                                    .small()
                                    .strong()
                                    .monospace()
                                    .color(p.green_fg),
                            )
                            .fill(p.green_bg)
                            .stroke(egui::Stroke::NONE)
                            .min_size(egui::vec2(0.0, btn_h))
                            .corner_radius(egui::CornerRadius::same(7));
                            if ui.add(diff_btn).clicked() {
                                open_diff_clicked = true;
                            }
                        }

                        if pin_locked {
                            let btn = egui::Button::new(
                                egui::RichText::new("Unlock PIN")
                                    .color(egui::Color32::WHITE)
                                    .small()
                                    .strong(),
                            )
                            .fill(p.accent)
                            .min_size(egui::vec2(0.0, btn_h))
                            .corner_radius(egui::CornerRadius::same(7));
                            if ui.add(btn).clicked() {
                                open_pin_clicked = true;
                            }
                        } else if needs_key_cta {
                            let _ = open_vault_clicked;
                        }
                    },
                );
            });

        if toggle_rail_clicked {
            self.rail_open = true;
            if layout.breakpoint == ViewportBreakpoint::Compact {
                self.drawer_open = false;
            }
        }
        if nav_back_clicked {
            self.navigate_back();
        }
        if nav_fwd_clicked {
            self.navigate_forward();
        }
        if toggle_drawer_clicked {
            self.drawer_open = !self.drawer_open;
            if self.drawer_open && layout.breakpoint == ViewportBreakpoint::Compact {
                self.rail_open = false;
            }
        }
        if open_diff_clicked {
            self.drawer_open = true;
            self.drawer_tab = DrawerTab::Diff;
            if layout.breakpoint == ViewportBreakpoint::Compact {
                self.rail_open = false;
            }
        }
        if open_pin_clicked {
            self.pin_unlock_input.clear();
            self.pin_unlock_passphrase.clear();
            self.pin_unlock_error = None;
            self.pin_unlock_modal_open = true;
        }
        if open_vault_clicked {
            self.navigate_to(PrimaryView::Customize);
            self.customize_tab = CustomizeTab::ModelsVault;
        }
        if open_projects_clicked {
            self.navigate_to(PrimaryView::Projects);
        }
        if open_folder_clicked {
            if let Some(dir) = pick_local_folder() {
                self.reload_workspace(dir);
            }
        }
        if toggle_theme {
            self.theme_mode = match self.theme_mode {
                ThemeMode::Light => ThemeMode::Dark,
                ThemeMode::Dark => ThemeMode::Light,
            };
            self.prefs.theme_mode = Some(match self.theme_mode {
                ThemeMode::Light => "light".to_string(),
                ThemeMode::Dark => "dark".to_string(),
            });
            self.save_prefs();
            apply_workbench_theme(ctx, self.theme_mode);
        }
    }

    fn render_left_rail(
        &mut self,
        ctx: &egui::Context,
        p: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        if !self.rail_open {
            return;
        }

        let mut select_thread: Option<String> = None;
        let mut toggle_pin_thread: Option<String> = None;
        let mut delete_thread: Option<String> = None;
        let mut nav_target: Option<PrimaryView> = None;
        let mut switch_ws: Option<PathBuf> = None;

        egui::SidePanel::left("cf_workbench_rail")
            .default_width(layout.sidebar_default_w)
            .min_width(layout.sidebar_min_w)
            .max_width(layout.sidebar_max_w)
            .resizable(true)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.rail)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(10, 10)),
            )
            .show(ctx, |ui| {
                // Rail Top Toolbar: flex left controls + flex right history controls
                ui.horizontal(|ui| {
                    ui.set_min_height(layout.control_min_height);
                    if icon_button(
                        ui,
                        StudioIcon::SidebarToggle,
                        p.ink_muted,
                        p.surface_subtle,
                        "Collapse sidebar",
                    ) {
                        self.rail_open = false;
                    }
                    if icon_button(
                        ui,
                        StudioIcon::Search,
                        p.ink_muted,
                        p.surface_subtle,
                        "Search files & threads (Ctrl+K)",
                    ) {
                        self.search_modal_open = true;
                        self.search_focus_requested = true;
                        self.search_selected_idx = 0;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let fwd_col = if self.nav_future.is_empty() {
                            egui::Color32::from_rgba_unmultiplied(
                                p.ink_muted.r(),
                                p.ink_muted.g(),
                                p.ink_muted.b(),
                                90,
                            )
                        } else {
                            p.ink_muted
                        };
                        if icon_button(
                            ui,
                            StudioIcon::ForwardArrow,
                            fwd_col,
                            p.surface_subtle,
                            "Forward",
                        ) && !self.nav_future.is_empty()
                        {
                            self.navigate_forward();
                        }
                        let back_col = if self.nav_history.is_empty() {
                            egui::Color32::from_rgba_unmultiplied(
                                p.ink_muted.r(),
                                p.ink_muted.g(),
                                p.ink_muted.b(),
                                90,
                            )
                        } else {
                            p.ink_muted
                        };
                        if icon_button(
                            ui,
                            StudioIcon::BackArrow,
                            back_col,
                            p.surface_subtle,
                            "Back",
                        ) && !self.nav_history.is_empty()
                        {
                            self.navigate_back();
                        }
                    });
                });

                ui.add_space(10.0);

                // Primary Nav with Semantic Colored GPU Vector Icons
                if rail_nav_item_icon(
                    ui,
                    StudioIcon::NewChat,
                    "New Chat",
                    self.primary_view == PrimaryView::Home,
                    p,
                ) {
                    nav_target = Some(PrimaryView::Home);
                    self.mission_error = None;
                }
                if rail_nav_item_icon(
                    ui,
                    StudioIcon::Automations,
                    "Automations",
                    self.primary_view == PrimaryView::Scheduled,
                    p,
                ) {
                    nav_target = Some(PrimaryView::Scheduled);
                }
                if rail_nav_item_icon(
                    ui,
                    StudioIcon::Customize,
                    "Customize",
                    self.primary_view == PrimaryView::Customize,
                    p,
                ) {
                    nav_target = Some(PrimaryView::Customize);
                }

                ui.add_space(6.0);

                // Responsive Flex Rail Footer: trailing Gear button reserves space first so title dynamically fills and truncates cleanly
                egui::TopBottomPanel::bottom("cf_rail_footer")
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(p.rail)
                            .inner_margin(egui::Margin {
                                left: 2,
                                right: 2,
                                top: 6,
                                bottom: 2,
                            }),
                    )
                    .show_inside(ui, |ui| {
                        ui.add_space(4.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                StudioIcon::Gear,
                                p.ink_muted,
                                p.surface_subtle,
                                "Customize, Keys & Vault",
                            ) {
                                nav_target = Some(PrimaryView::Customize);
                                self.customize_tab = CustomizeTab::ModelsVault;
                            }

                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                let (av_rect, av_resp) = ui.allocate_exact_size(
                                    egui::vec2(26.0, 26.0),
                                    egui::Sense::click(),
                                );
                                paint_user_avatar(ui.painter(), av_rect.center(), 11.5);
                                if av_resp.clicked() {
                                    nav_target = Some(PrimaryView::Customize);
                                    self.customize_tab = CustomizeTab::ModelsVault;
                                }

                                let ws_title = if self.workspace_root.is_some() {
                                    self.workspace_name()
                                } else {
                                    "Castforge Studio".to_string()
                                };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(ws_title)
                                            .size(12.5)
                                            .strong()
                                            .color(p.ink),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    });

                let active_id = self.active_thread_id();
                let recent_workspaces = self.prefs.recent_workspaces.clone();
                let current_ws = self.workspace_root.clone();

                egui::ScrollArea::vertical()
                    .id_salt("cf_recent_threads")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Projects & Workspaces (matches web-preview Projects section + live coordinator)
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("  Projects")
                                .size(11.5)
                                .color(p.ink_muted),
                        );
                        ui.add_space(3.0);

                        if rail_project_row(
                            ui,
                            StudioIcon::CubeEmerald,
                            "Workspace Coordinator",
                            "live",
                            self.primary_view == PrimaryView::Projects,
                            p,
                        ) {
                            nav_target = Some(PrimaryView::Projects);
                        }

                        for (idx, recent) in recent_workspaces.iter().take(5).enumerate() {
                            if current_ws.as_ref() == Some(recent) {
                                continue;
                            }
                            let name = recent
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| crate::ui::webview_host::clean_display_path(recent));
                            let cube = if idx % 2 == 0 {
                                StudioIcon::CubePurple
                            } else {
                                StudioIcon::CubeEmerald
                            };
                            if rail_project_row(
                                ui,
                                cube,
                                &name,
                                "recent",
                                false,
                                p,
                            ) {
                                switch_ws = Some(recent.clone());
                            }
                        }

                        // Repositories & Threads grouped under painted folder icon with Filter & Folder+ icon buttons
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("  Repositories")
                                    .size(11.5)
                                    .color(p.ink_muted),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (f_rect, f_resp) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 16.0),
                                    egui::Sense::click(),
                                );
                                paint_icon(
                                    ui.painter(),
                                    f_rect.center(),
                                    11.5,
                                    StudioIcon::Folder,
                                    p.ink_muted,
                                    p.is_dark,
                                );
                                if f_resp.on_hover_text("Open workspace folder").clicked() {
                                    if let Some(dir) = pick_local_folder() {
                                        switch_ws = Some(dir);
                                    }
                                }

                                let (flt_rect, flt_resp) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 16.0),
                                    egui::Sense::click(),
                                );
                                let flt_col = if self.repo_filter_open {
                                    p.accent
                                } else {
                                    p.ink_muted
                                };
                                let c = flt_rect.center();
                                let st = egui::Stroke::new(1.25_f32, flt_col);
                                ui.painter().line_segment(
                                    [egui::pos2(c.x - 4.5, c.y - 3.0), egui::pos2(c.x + 4.5, c.y - 3.0)],
                                    st,
                                );
                                ui.painter().line_segment(
                                    [egui::pos2(c.x - 2.8, c.y), egui::pos2(c.x + 2.8, c.y)],
                                    st,
                                );
                                ui.painter().line_segment(
                                    [egui::pos2(c.x - 1.2, c.y + 3.0), egui::pos2(c.x + 1.2, c.y + 3.0)],
                                    st,
                                );
                                if flt_resp.on_hover_text("Filter threads").clicked() {
                                    self.repo_filter_open = !self.repo_filter_open;
                                }
                            });
                        });
                        if self.repo_filter_open {
                            ui.add_space(2.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.repo_filter_query)
                                    .hint_text("Filter threads...")
                                    .desired_width(f32::INFINITY),
                            );
                        }
                        ui.add_space(3.0);

                        if self.workspace_root.is_some() {
                            if rail_nav_item_icon(
                                ui,
                                StudioIcon::Folder,
                                &self.workspace_name(),
                                false,
                                p,
                            ) {
                                self.drawer_open = true;
                                self.drawer_tab = DrawerTab::FilesChecks;
                                if layout.breakpoint == ViewportBreakpoint::Compact {
                                    self.rail_open = false;
                                }
                            }
                        }

                        let thread_q = self.repo_filter_query.trim().to_ascii_lowercase();
                        let pinned_sessions: Vec<SessionThread> = self
                            .sessions
                            .iter()
                            .filter(|s| {
                                s.pinned
                                    && (thread_q.is_empty()
                                        || s.title.to_ascii_lowercase().contains(&thread_q))
                            })
                            .cloned()
                            .collect();
                        for sess in &pinned_sessions {
                            let is_selected = active_id.as_deref() == Some(sess.id.as_str());
                            let (clicked, pinned_click, del_click) = rail_thread_row(
                                ui,
                                &sess.id,
                                &sess.title,
                                is_selected,
                                true,
                                p.blue_fg,
                                p,
                            );
                            if clicked {
                                select_thread = Some(sess.id.clone());
                            }
                            if pinned_click {
                                toggle_pin_thread = Some(sess.id.clone());
                            }
                            if del_click {
                                delete_thread = Some(sess.id.clone());
                            }
                        }

                        let recents: Vec<SessionThread> = self
                            .sessions
                            .iter()
                            .filter(|s| {
                                !s.pinned
                                    && (thread_q.is_empty()
                                        || s.title.to_ascii_lowercase().contains(&thread_q))
                            })
                            .cloned()
                            .collect();
                        if recents.is_empty() && pinned_sessions.is_empty() {
                            let (c_new, _, _) = rail_thread_row(
                                ui,
                                "empty-new-chat",
                                "New Chat",
                                self.primary_view == PrimaryView::Home,
                                false,
                                p.ink_muted,
                                p,
                            );
                            if c_new {
                                nav_target = Some(PrimaryView::Home);
                            }
                        } else {
                            for sess in &recents {
                                let is_selected = active_id.as_deref() == Some(sess.id.as_str());
                                let dot_col = match sess.status.as_str() {
                                    "running" => p.blue_fg,
                                    "review_ready" => p.green_fg,
                                    "error" => p.red_fg,
                                    _ => p.ink_muted,
                                };
                                let (clicked, pinned_click, del_click) = rail_thread_row(
                                    ui,
                                    &sess.id,
                                    &sess.title,
                                    is_selected,
                                    false,
                                    dot_col,
                                    p,
                                );
                                if clicked {
                                    select_thread = Some(sess.id.clone());
                                }
                                if pinned_click {
                                    toggle_pin_thread = Some(sess.id.clone());
                                }
                                if del_click {
                                    delete_thread = Some(sess.id.clone());
                                }
                            }
                        }
                    });
            });

        if let Some(dir) = switch_ws {
            self.reload_workspace(dir);
        }

        if let Some(next_view) = nav_target {
            self.navigate_to(next_view);
        }
        if let Some(id) = select_thread {
            self.navigate_to(PrimaryView::Thread(id));
        }
        if let Some(pin_id) = toggle_pin_thread {
            if let Some(sess) = self.sessions.iter_mut().find(|s| s.id == pin_id) {
                sess.pinned = !sess.pinned;
            }
            self.persist_sessions();
        }
        if let Some(del_id) = delete_thread {
            self.sessions.retain(|s| s.id != del_id);
            if self.active_thread_id().as_deref() == Some(del_id.as_str()) {
                self.primary_view = PrimaryView::Home;
            }
            self.persist_sessions();
        }
    }

    fn render_floating_composer(&mut self, ui: &mut egui::Ui, p: ThemePalette, placeholder: &str) {
        let mut submit_now = false;
        let mut route_changed = false;
        let mut immediate_slash: Option<String> = None;
        let mut cancel_now = false;
        let mut attach_image_now = false;
        let mut attach_file_now = false;
        let mut paste_clipboard_now = false;
        let mut remove_img_idx: Option<usize> = None;
        let mut remove_file_idx: Option<usize> = None;

        // Directly monitor drag-and-drop file/screenshot events in the composer
        let dropped_in_composer = ui.input(|i| i.raw.dropped_files.clone());
        if !dropped_in_composer.is_empty() {
            let frame_nr = ui.ctx().cumulative_pass_nr();
            self.ingest_dropped_files(dropped_in_composer, frame_nr);
        }
        let hovering_drop_files = ui.input(|i| !i.raw.hovered_files.is_empty());

        let composer_editor_id = ui.make_persistent_id("cf_composer_editor");
        let editor_has_focus = ui.ctx().memory(|m| m.has_focus(composer_editor_id));

        // Direct Ctrl+V / Cmd+V screenshot & file paste handling while composer is focused
        if editor_has_focus {
            let mut saw_text_paste = false;
            let mut pasted_data_uri: Option<String> = None;
            let mut pasted_image_path: Option<PathBuf> = None;
            let mut paste_shortcut_pressed = false;

            ui.input(|i| {
                for ev in &i.events {
                    match ev {
                        egui::Event::Paste(txt) if !txt.trim().is_empty() => {
                            saw_text_paste = true;
                            let t = txt.trim();
                            if t.starts_with("data:image/") {
                                pasted_data_uri = Some(t.to_string());
                            } else {
                                let unquoted = t.trim_matches('"');
                                let cand = PathBuf::from(unquoted);
                                if cand.is_file()
                                    && detect_image_mime(Some(unquoted), None, &[]).is_some()
                                {
                                    pasted_image_path = Some(cand);
                                }
                            }
                        }
                        egui::Event::Key {
                            key: egui::Key::V,
                            pressed: true,
                            modifiers,
                            ..
                        } if modifiers.command || modifiers.ctrl => {
                            paste_shortcut_pressed = true;
                        }
                        _ => {}
                    }
                }
            });

            if let Some(uri) = pasted_data_uri {
                // Consume the raw data URI paste so huge base64 doesn't flood the text input
                ui.input_mut(|i| {
                    i.events
                        .retain(|e| !matches!(e, egui::Event::Paste(t) if t.trim().starts_with("data:image/")));
                });
                if let Some(res) = parse_data_uri_image(&uri) {
                    match res {
                        Ok(img) => {
                            let label = img.label.clone();
                            self.composer_image_attachments.push(img);
                            self.set_notice(format!("Pasted image: {}", label), false);
                        }
                        Err(e) => self.set_notice(e, true),
                    }
                }
            } else if let Some(img_path) = pasted_image_path {
                ui.input_mut(|i| {
                    i.events.retain(|e| !matches!(e, egui::Event::Paste(_)));
                });
                self.attach_image_from_path(&img_path);
            } else if paste_shortcut_pressed && !saw_text_paste {
                // OS clipboard contains a screenshot bitmap or copied Explorer file (not plain text)
                self.paste_from_os_clipboard(false);
            }
        }

        // 1. Live `/` Slash Command Palette with ArrowUp/Down + Tab/Enter keyboard navigation
        if self.composer_input.starts_with('/') && !self.composer_input.contains('\n') {
            let typed = self.composer_input.trim().to_lowercase();
            let matches: Vec<(&str, &str)> = SLASH_COMMANDS
                .iter()
                .copied()
                .filter(|(cmd, _)| typed == "/" || cmd.starts_with(&typed))
                .take(8)
                .collect();
            if !matches.is_empty() {
                if self.slash_selected_idx >= matches.len() {
                    self.slash_selected_idx = 0;
                }
                let mut picked_cmd: Option<&str> = None;
                if editor_has_focus {
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                        self.slash_selected_idx = (self.slash_selected_idx + 1) % matches.len();
                    }
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                        self.slash_selected_idx = if self.slash_selected_idx == 0 {
                            matches.len() - 1
                        } else {
                            self.slash_selected_idx - 1
                        };
                    }
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
                        picked_cmd = Some(matches[self.slash_selected_idx].0);
                    } else if typed == "/"
                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                    {
                        picked_cmd = Some(matches[self.slash_selected_idx].0);
                    }
                }

                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new("Slash Commands (Up/Down + Tab/click)")
                                .small()
                                .strong()
                                .color(p.ink_muted),
                        );
                        ui.add_space(4.0);
                        for (idx, (cmd, desc)) in matches.iter().enumerate() {
                            let selected = idx == self.slash_selected_idx;
                            let resp =
                                ui.selectable_label(selected, format!("{}  —  {}", cmd, desc));
                            if resp.clicked() {
                                picked_cmd = Some(cmd);
                            }
                        }
                    });
                if let Some(cmd) = picked_cmd {
                    if cmd.ends_with(' ') {
                        self.composer_input = cmd.to_string();
                    } else {
                        immediate_slash = Some(cmd.to_string());
                    }
                }
                ui.add_space(6.0);
            }
        } else if let Some(at_q) = extract_active_at_query(&self.composer_input) {
            // 2. Live `@file` BM25 Autocomplete Popup with ArrowUp/Down + Tab/Enter keyboard navigation
            let candidates: Vec<(String, usize)> = if at_q.is_empty() {
                self.repo_index
                    .files
                    .iter()
                    .take(8)
                    .map(|f| (f.relative_path.clone(), f.line_count))
                    .collect()
            } else {
                let mut hits: Vec<(String, usize)> = self
                    .repo_index
                    .query_bm25(at_q, 8)
                    .into_iter()
                    .map(|h| (h.relative_path, h.line_count))
                    .collect();
                if hits.is_empty() {
                    let ql = at_q.to_lowercase();
                    hits = self
                        .repo_index
                        .files
                        .iter()
                        .filter(|f| f.relative_path.to_lowercase().contains(&ql))
                        .take(8)
                        .map(|f| (f.relative_path.clone(), f.line_count))
                        .collect();
                }
                hits
            };

            if !candidates.is_empty() {
                if self.at_selected_idx >= candidates.len() {
                    self.at_selected_idx = 0;
                }
                let mut picked_file: Option<String> = None;
                if editor_has_focus {
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                        self.at_selected_idx = (self.at_selected_idx + 1) % candidates.len();
                    }
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                        self.at_selected_idx = if self.at_selected_idx == 0 {
                            candidates.len() - 1
                        } else {
                            self.at_selected_idx - 1
                        };
                    }
                    if ui.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                            || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    }) {
                        picked_file = Some(candidates[self.at_selected_idx].0.clone());
                    }
                }
                egui::Frame::new()
                    .fill(p.surface)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new("@ File Context Picker (BM25 · Up/Down + Tab/Enter)")
                                .small()
                                .strong()
                                .color(p.ink_muted),
                        );
                        ui.add_space(4.0);
                        for (idx, (rel_path, lines)) in candidates.iter().enumerate() {
                            let selected = idx == self.at_selected_idx;
                            if ui
                                .selectable_label(
                                    selected,
                                    format!("@{}  ({} lines)", rel_path, lines),
                                )
                                .clicked()
                            {
                                picked_file = Some(rel_path.clone());
                            }
                        }
                    });
                if let Some(chosen) = picked_file {
                    if let Some(at_idx) = self.composer_input.rfind('@') {
                        self.composer_input.truncate(at_idx);
                    }
                    self.composer_input.push_str(&format!("@{} ", chosen));
                }
                ui.add_space(6.0);
            }
        }

        let key_ready = self.active_route_has_key();
        let active_route = self.effective_active_route();
        let route_label = if self.custom_model_slug.trim().is_empty() {
            compact_model_label(&active_route.display_name, &active_route.model_slug)
        } else {
            compact_model_label(&active_route.model_slug, &active_route.model_slug)
        };
        let ctx_window = estimated_context_window(&active_route.model_slug);
        let ctx_used = if self.context_tokens_used > 0 {
            self.context_tokens_used
        } else {
            self.session_usage.input_tokens
        };
        let ctx_pct = ((ctx_used as f64 / ctx_window.max(1) as f64) * 100.0).min(100.0);

        let has_attachments = !self.composer_image_attachments.is_empty()
            || !self.composer_file_attachments.is_empty();

        if editor_has_focus
            && (!self.composer_input.trim().is_empty() || has_attachments)
            && ui.input_mut(|i| {
                (!i.modifiers.shift && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                    || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
            })
        {
            submit_now = true;
        }

        // Render Queued Follow-Up Messages Banner (with explicit status & edit/remove/send controls)
        let mut remove_queued_id: Option<String> = None;
        let mut edit_queued_id: Option<String> = None;
        let mut send_queued_id: Option<String> = None;
        if !self.message_queue.is_empty() {
            egui::Frame::new()
                .fill(p.surface_subtle)
                .stroke(egui::Stroke::new(1.0_f32, p.border))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for q_item in self.message_queue.items() {
                        ui.horizontal_wrapped(|ui| {
                            let badge_col = match q_item.status {
                                QueuedMessageStatus::WaitingForCurrentTask => p.accent,
                                QueuedMessageStatus::PausedOnCancelOrError => p.amber_fg,
                            };
                            ui.label(
                                egui::RichText::new(format!("[{}]", q_item.status.badge_label()))
                                    .small()
                                    .strong()
                                    .color(badge_col),
                            );
                            let preview: String = q_item.prompt.chars().take(90).collect();
                            ui.label(
                                egui::RichText::new(preview)
                                    .small()
                                    .color(p.ink),
                            );
                            if !self.is_running_mission && ui.small_button("Send Now").clicked() {
                                send_queued_id = Some(q_item.id.clone());
                            }
                            if ui.small_button("Edit").clicked() {
                                edit_queued_id = Some(q_item.id.clone());
                            }
                            if ui.small_button("×").clicked() {
                                remove_queued_id = Some(q_item.id.clone());
                            }
                        });
                    }
                });
            ui.add_space(6.0);
        }
        if let Some(qid) = remove_queued_id {
            self.message_queue.remove_by_id(&qid);
        }
        if let Some(qid) = edit_queued_id {
            if let Some(removed) = self.message_queue.remove_by_id(&qid) {
                self.composer_input = removed.prompt;
            }
        }
        if let Some(qid) = send_queued_id {
            if let Some(removed) = self.message_queue.remove_by_id(&qid) {
                immediate_slash = Some(removed.prompt);
            }
        }

        let composer_stroke = if hovering_drop_files {
            egui::Stroke::new(2.0_f32, p.accent)
        } else {
            egui::Stroke::new(1.0_f32, p.border)
        };

        egui::Frame::new()
            .fill(p.surface)
            .stroke(composer_stroke)
            .corner_radius(egui::CornerRadius::same(22))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                if hovering_drop_files {
                    egui::Frame::new()
                        .fill(p.blue_bg)
                        .stroke(egui::Stroke::new(1.0_f32, p.accent))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(
                                    "Drop files or screenshots here to attach directly to AI message context",
                                )
                                .small()
                                .strong()
                                .color(p.accent),
                            );
                        });
                    ui.add_space(6.0);
                }

                if has_attachments {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        for (img_idx, img) in self.composer_image_attachments.iter().enumerate() {
                            let approx_kb = (img.base64_data.len() * 3 / 4) / 1024;
                            egui::Frame::new()
                                .fill(p.blue_bg)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "IMG {} ({} KB)",
                                                img.label,
                                                approx_kb.max(1)
                                            ))
                                            .small()
                                            .color(p.ink),
                                        );
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .small()
                                                        .color(p.ink_muted),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            remove_img_idx = Some(img_idx);
                                        }
                                    });
                                });
                        }
                        for (file_idx, file_att) in
                            self.composer_file_attachments.iter().enumerate()
                        {
                            egui::Frame::new()
                                .fill(p.surface_subtle)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "FILE {} ({}L)",
                                                file_att.label, file_att.line_count
                                            ))
                                            .small()
                                            .color(p.ink),
                                        )
                                        .on_hover_text(&file_att.display_path);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .small()
                                                        .color(p.ink_muted),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            remove_file_idx = Some(file_idx);
                                        }
                                    });
                                });
                        }
                    });
                    ui.add_space(6.0);
                }

                let mut open_search_now = false;
                let fixed_controls_w = if self.is_running_mission { 295.0 } else { 255.0 };
                let row_mode =
                    ResponsiveLayout::resolve_flex_row(ui.available_width(), fixed_controls_w, 150.0, 16.0);

                match row_mode {
                    FlexRowMode::Inline { flex_width } => {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;

                            // Circular '+' attach menu (exact web-preview-linux.png parity)
                            ui.menu_button(
                                egui::RichText::new("+").size(15.0).strong().color(p.ink_muted),
                                |ui| {
                                    ui.set_min_width(195.0);
                                    if ui.button("Attach Image / Screenshot...").clicked() {
                                        attach_image_now = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("Attach Code / Text File...").clicked() {
                                        attach_file_now = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("Paste from Clipboard (Ctrl+V)").clicked() {
                                        paste_clipboard_now = true;
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui.button("Search @file (Ctrl+K)").clicked() {
                                        open_search_now = true;
                                        ui.close_menu();
                                    }
                                },
                            )
                            .response
                            .on_hover_text("Attach screenshot, file, or @file reference");

                            ui.add_sized(
                                egui::vec2(flex_width.max(120.0), 28.0),
                                egui::TextEdit::multiline(&mut self.composer_input)
                                    .id(composer_editor_id)
                                    .desired_rows(1)
                                    .desired_width(flex_width.max(120.0))
                                    .frame(false)
                                    .hint_text(if placeholder.is_empty() {
                                        "Send follow-up"
                                    } else {
                                        placeholder
                                    }),
                            );

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;

                                if self.is_running_mission {
                                    let stop_btn = egui::Button::new(
                                        egui::RichText::new("Stop (Esc)")
                                            .small()
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(p.red_fg)
                                    .corner_radius(egui::CornerRadius::same(15))
                                    .min_size(egui::vec2(76.0, 30.0));
                                    if ui.add(stop_btn).clicked() {
                                        cancel_now = true;
                                    }
                                    if !self.composer_input.trim().is_empty() {
                                        let q_btn = egui::Button::new(
                                            egui::RichText::new("Queue")
                                                .small()
                                                .color(p.ink)
                                                .strong(),
                                        )
                                        .fill(p.surface_subtle)
                                        .corner_radius(egui::CornerRadius::same(15))
                                        .min_size(egui::vec2(58.0, 30.0));
                                        if ui
                                            .add(q_btn)
                                            .on_hover_text("Queue follow-up for after current turn")
                                            .clicked()
                                        {
                                            submit_now = true;
                                        }
                                    }
                                } else {
                                    let can_send = (!self.composer_input.trim().is_empty()
                                        || has_attachments)
                                        && (self.workspace_root.is_some()
                                            || self.composer_input.trim().starts_with('/'));
                                    let (send_rect, send_resp) = ui.allocate_exact_size(
                                        egui::vec2(30.0, 30.0),
                                        egui::Sense::click(),
                                    );
                                    let send_bg = p.accent;
                                    let arrow_col = egui::Color32::WHITE;
                                    ui.painter().circle_filled(send_rect.center(), 15.0, send_bg);
                                    paint_icon(
                                        ui.painter(),
                                        send_rect.center(),
                                        14.0,
                                        StudioIcon::ArrowUp,
                                        arrow_col,
                                        p.is_dark,
                                    );
                                    if send_resp
                                        .on_hover_text("Send (Enter) · Drop files or images anywhere")
                                        .clicked()
                                        && can_send
                                    {
                                        submit_now = true;
                                    }
                                }

                                // Borderless web-preview model selector pill (no stock ComboBox box or ▲ arrow)
                                ui.scope(|ui| {
                                    ui.visuals_mut().widgets.inactive.bg_fill =
                                        egui::Color32::TRANSPARENT;
                                    ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                        egui::Color32::TRANSPARENT;
                                    ui.visuals_mut().widgets.inactive.bg_stroke =
                                        egui::Stroke::NONE;
                                    ui.menu_button(
                                        egui::RichText::new(format!("{} ▾", route_label))
                                            .size(12.2)
                                            .color(p.ink),
                                        |ui| {
                                            ui.set_min_width(240.0);
                                            let ready_indices: Vec<usize> = self
                                                .routes
                                                .iter()
                                                .enumerate()
                                                .filter(|(_, r)| route_has_credentials(r))
                                                .map(|(i, _)| i)
                                                .collect();
                                            let missing_indices: Vec<usize> = self
                                                .routes
                                                .iter()
                                                .enumerate()
                                                .filter(|(_, r)| !route_has_credentials(r))
                                                .map(|(i, _)| i)
                                                .collect();

                                            if !ready_indices.is_empty() {
                                                ui.label(
                                                    egui::RichText::new("Ready (Local & Configured)")
                                                        .small()
                                                        .strong()
                                                        .color(p.green_fg),
                                                );
                                                for idx in ready_indices {
                                                    let r = &self.routes[idx];
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.selected_route_idx,
                                                            idx,
                                                            format!("● {}", r.display_name),
                                                        )
                                                        .changed()
                                                    {
                                                        route_changed = true;
                                                        ui.close_menu();
                                                    }
                                                }
                                                ui.separator();
                                            }
                                            if !missing_indices.is_empty() {
                                                ui.label(
                                                    egui::RichText::new("Cloud Routes (Add Key in Vault)")
                                                        .small()
                                                        .strong()
                                                        .color(p.ink_muted),
                                                );
                                                for idx in missing_indices {
                                                    let r = &self.routes[idx];
                                                    if ui
                                                        .selectable_value(
                                                            &mut self.selected_route_idx,
                                                            idx,
                                                            format!("○ {}", r.display_name),
                                                        )
                                                        .changed()
                                                    {
                                                        route_changed = true;
                                                        ui.close_menu();
                                                    }
                                                }
                                            }
                                        },
                                    );
                                });
                            });
                        });
                    }
                    FlexRowMode::Stacked => {
                        // Compact stacked flex layout: full-width input row + bottom action bar
                        ui.add(
                            egui::TextEdit::multiline(&mut self.composer_input)
                                .id(composer_editor_id)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .frame(false)
                                .hint_text(if placeholder.is_empty() {
                                    "Send follow-up"
                                } else {
                                    placeholder
                                }),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;

                            ui.menu_button(
                                egui::RichText::new("+").size(15.0).strong().color(p.ink_muted),
                                |ui| {
                                    ui.set_min_width(195.0);
                                    if ui.button("Attach Image / Screenshot...").clicked() {
                                        attach_image_now = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("Attach Code / Text File...").clicked() {
                                        attach_file_now = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("Paste from Clipboard (Ctrl+V)").clicked() {
                                        paste_clipboard_now = true;
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui.button("Search @file (Ctrl+K)").clicked() {
                                        open_search_now = true;
                                        ui.close_menu();
                                    }
                                },
                            );

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;

                                if self.is_running_mission {
                                    let stop_btn = egui::Button::new(
                                        egui::RichText::new("Stop (Esc)")
                                            .small()
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(p.red_fg)
                                    .corner_radius(egui::CornerRadius::same(15))
                                    .min_size(egui::vec2(76.0, 30.0));
                                    if ui.add(stop_btn).clicked() {
                                        cancel_now = true;
                                    }
                                } else {
                                    let can_send = (!self.composer_input.trim().is_empty()
                                        || has_attachments)
                                        && (self.workspace_root.is_some()
                                            || self.composer_input.trim().starts_with('/'));
                                    let (send_rect, send_resp) = ui.allocate_exact_size(
                                        egui::vec2(30.0, 30.0),
                                        egui::Sense::click(),
                                    );
                                    let send_bg = p.accent;
                                    let arrow_col = egui::Color32::WHITE;
                                    ui.painter().circle_filled(send_rect.center(), 15.0, send_bg);
                                    paint_icon(
                                        ui.painter(),
                                        send_rect.center(),
                                        14.0,
                                        StudioIcon::ArrowUp,
                                        arrow_col,
                                        p.is_dark,
                                    );
                                    if send_resp
                                        .on_hover_text("Send (Enter) · Drop files or images anywhere")
                                        .clicked()
                                        && can_send
                                    {
                                        submit_now = true;
                                    }
                                }

                                ui.scope(|ui| {
                                    ui.visuals_mut().widgets.inactive.bg_fill =
                                        egui::Color32::TRANSPARENT;
                                    ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                        egui::Color32::TRANSPARENT;
                                    ui.visuals_mut().widgets.inactive.bg_stroke =
                                        egui::Stroke::NONE;
                                    ui.menu_button(
                                        egui::RichText::new(format!("{} ▾", route_label))
                                            .size(12.2)
                                            .color(p.ink),
                                        |ui| {
                                            ui.set_min_width(240.0);
                                            for (idx, r) in self.routes.iter().enumerate() {
                                                let prefix = if route_has_credentials(r) {
                                                    "●"
                                                } else {
                                                    "○"
                                                };
                                                if ui
                                                    .selectable_value(
                                                        &mut self.selected_route_idx,
                                                        idx,
                                                        format!("{} {}", prefix, r.display_name),
                                                    )
                                                    .changed()
                                                {
                                                    route_changed = true;
                                                    ui.close_menu();
                                                }
                                            }
                                        },
                                    );
                                });
                            });
                        });
                    }
                }

                if open_search_now {
                    self.search_modal_open = true;
                    self.search_focus_requested = true;
                    self.search_selected_idx = 0;
                    self.search_modal_query.clear();
                }

                if !key_ready
                    && active_route.id != "castforge-local"
                    && !active_route.id.starts_with("local-")
                {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "Missing API key for {} — configure it in Customize or switch to Castforge Local Engine.",
                                active_route.provider.display_name()
                            ))
                            .small()
                            .color(p.amber_fg),
                        );
                        if ui.small_button("Use Local Engine").clicked() {
                            if let Some(pos) =
                                self.routes.iter().position(|r| r.id == "castforge-local")
                            {
                                self.selected_route_idx = pos;
                                route_changed = true;
                            }
                        }
                        if ui.small_button("Add Key Now ->").clicked() {
                            self.navigate_to(PrimaryView::Customize);
                            self.customize_tab = CustomizeTab::ModelsVault;
                        }
                    });
                }
            });

        // Exact web-preview Sub-Composer Meta Strip:
        // Left: branch ▾ | Local | Medium
        // Right: $0.00 / $2.50 cap · 0%
        ui.add_space(6.0);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(10, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let pct_color = if ctx_pct > 80.0 {
                        p.amber_fg
                    } else {
                        p.ink_muted
                    };
                    let tooltip = format!(
                        "Context window: {:.1}k / {:.0}k tokens · Enter sends · Shift+Enter newline",
                        ctx_used as f64 / 1000.0,
                        ctx_window as f64 / 1000.0
                    );
                    ui.label(
                        egui::RichText::new(format!("{:.0}%", ctx_pct))
                            .size(12.0)
                            .color(pct_color),
                    )
                    .on_hover_text(&tooltip);

                    let (ring_rect, ring_resp) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    paint_context_ring(
                        ui.painter(),
                        ring_rect.center(),
                        5.4,
                        ctx_pct as f32,
                        p.border,
                        pct_color,
                    );
                    ring_resp.on_hover_text(&tooltip);

                    let active_cost_usd: f64 = self
                        .active_thread_id()
                        .and_then(|id| self.sessions.iter().find(|s| s.id == id))
                        .map(|s| {
                            s.messages
                                .iter()
                                .filter_map(|m| m.usage.as_ref())
                                .map(|u| u.estimated_cost_usd)
                                .sum()
                        })
                        .unwrap_or(0.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "${:.2} / ${:.2} cap ·",
                            active_cost_usd, self.mission_budget_usd
                        ))
                        .size(11.8)
                        .color(p.ink_muted),
                    )
                    .on_hover_text("Live session token cost vs mission safety budget cap");

                    let left_flex_w = (ui.available_width() - 8.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(left_flex_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(left_flex_w);
                            ui.scope(|ui| {
                                ui.visuals_mut().widgets.inactive.bg_fill =
                                    egui::Color32::TRANSPARENT;
                                ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                    egui::Color32::TRANSPARENT;
                                ui.visuals_mut().widgets.inactive.bg_stroke =
                                    egui::Stroke::NONE;

                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);

                                    let (br_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(14.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        br_rect.center(),
                                        13.0,
                                        StudioIcon::Branch,
                                        p.ink_muted,
                                        p.is_dark,
                                    );
                                    let current_branch = self.branch.clone();
                                    let wt_branches: Vec<String> = self
                                        .worktrees
                                        .iter()
                                        .map(|w| w.branch.clone())
                                        .collect();
                                    ui.menu_button(
                                        egui::RichText::new(format!("{} ▾", current_branch))
                                            .size(12.0)
                                            .color(p.ink_muted),
                                        |ui| {
                                            ui.set_min_width(140.0);
                                            for b in ["main", "develop", "feat/agent-workspace"] {
                                                if ui
                                                    .selectable_label(current_branch == b, b)
                                                    .clicked()
                                                {
                                                    self.branch = b.to_string();
                                                    ui.close_menu();
                                                }
                                            }
                                            for wb in wt_branches {
                                                if ui
                                                    .selectable_label(
                                                        current_branch == wb,
                                                        &wb,
                                                    )
                                                    .clicked()
                                                {
                                                    self.branch = wb;
                                                    ui.close_menu();
                                                }
                                            }
                                        },
                                    )
                                    .response
                                    .on_hover_text("Active Git branch");

                                    let (lp_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(15.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        lp_rect.center(),
                                        13.5,
                                        StudioIcon::Laptop,
                                        p.ink_muted,
                                        p.is_dark,
                                    );
                                    let mode_text = match self.permission_mode {
                                        PermissionMode::Ask => "Local",
                                        PermissionMode::Plan => "Plan (Read-only)",
                                        PermissionMode::Auto => "Local · Auto",
                                    };
                                    ui.menu_button(
                                        egui::RichText::new(mode_text)
                                            .size(12.0)
                                            .color(p.ink_muted),
                                        |ui| {
                                            ui.set_min_width(165.0);
                                            if ui
                                                .selectable_value(
                                                    &mut self.permission_mode,
                                                    PermissionMode::Ask,
                                                    "Local (Ask before edits)",
                                                )
                                                .clicked()
                                            {
                                                ui.close_menu();
                                            }
                                            if ui
                                                .selectable_value(
                                                    &mut self.permission_mode,
                                                    PermissionMode::Plan,
                                                    "Plan (Read-only)",
                                                )
                                                .clicked()
                                            {
                                                ui.close_menu();
                                            }
                                            if ui
                                                .selectable_value(
                                                    &mut self.permission_mode,
                                                    PermissionMode::Auto,
                                                    "Local · Auto (Swarm)",
                                                )
                                                .clicked()
                                            {
                                                ui.close_menu();
                                            }
                                        },
                                    )
                                    .response
                                    .on_hover_text("Press Shift+Tab anywhere to cycle modes");

                                    ui.menu_button(
                                        egui::RichText::new(self.effort.label())
                                            .size(12.0)
                                            .color(p.ink_muted),
                                        |ui| {
                                            ui.set_min_width(120.0);
                                            for eff in [
                                                ReasoningEffort::Low,
                                                ReasoningEffort::Medium,
                                                ReasoningEffort::High,
                                                ReasoningEffort::ExtraHigh,
                                            ] {
                                                if ui
                                                    .selectable_value(
                                                        &mut self.effort,
                                                        eff,
                                                        eff.label(),
                                                    )
                                                    .clicked()
                                                {
                                                    ui.close_menu();
                                                }
                                            }
                                        },
                                    )
                                    .response
                                    .on_hover_text("Reasoning effort budget");
                                });
                            });
                        },
                    );
                });
            });

        if let Some(rm_idx) = remove_img_idx {
            if rm_idx < self.composer_image_attachments.len() {
                self.composer_image_attachments.remove(rm_idx);
            }
        }
        if let Some(rm_idx) = remove_file_idx {
            if rm_idx < self.composer_file_attachments.len() {
                self.composer_file_attachments.remove(rm_idx);
            }
        }
        if attach_image_now {
            self.pick_and_attach_image();
        }
        if attach_file_now {
            self.pick_and_attach_file();
        }
        if paste_clipboard_now {
            self.paste_from_os_clipboard(true);
        }
        if route_changed {
            self.custom_model_slug.clear();
            self.ping_status = None;
            if let Some(r) = self.routes.get(self.selected_route_idx) {
                self.prefs.selected_route_id = Some(r.id.clone());
                self.save_prefs();
            }
        }
        if cancel_now {
            self.cancel_active_mission();
        } else if let Some(cmd) = immediate_slash {
            self.handle_composer_submit(Some(cmd));
        } else if submit_now {
            self.handle_composer_submit(None);
        }
    }

    fn render_home_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut starter_prompt_clicked: Option<String> = None;

        // Dock bottom composer FIRST so the starter canvas above gets the remaining height (matching image_e24038bd.png)
        egui::TopBottomPanel::bottom("cf_home_composer_dock")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.canvas)
                    .inner_margin(egui::Margin {
                        left: 0,
                        right: 0,
                        top: 8,
                        bottom: 4,
                    }),
            )
            .show_inside(ui, |ui| {
                render_centered_column(ui, 820.0, |ui| {
                    self.render_floating_composer(ui, p, "Send follow-up");
                });
            });

        egui::ScrollArea::vertical()
            .id_salt("cf_home_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(32.0);
                render_centered_column(ui, 820.0, |ui| {
                    if let Some(root) = self.workspace_root.clone() {
                        if workspace_needs_pin_unlock(&root) {
                            egui::Frame::new()
                                .fill(p.accent_soft)
                                .stroke(egui::Stroke::new(1.0_f32, p.accent))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(
                                                "Encrypted Git vault (.castforge-vault.enc.json) detected — unlock your API keys with your 4-digit PIN.",
                                            )
                                            .small()
                                            .strong()
                                            .color(p.ink),
                                        );
                                        if ui.button("Unlock with 4-Digit PIN").clicked() {
                                            self.pin_unlock_input.clear();
                                            self.pin_unlock_passphrase.clear();
                                            self.pin_unlock_error = None;
                                            self.pin_unlock_modal_open = true;
                                        }
                                    });
                                });
                            ui.add_space(14.0);
                        }
                    }

                    ui.label(
                        egui::RichText::new("What are we building next?")
                            .size(23.0)
                            .strong()
                            .color(p.ink),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(
                            "Drop screenshots or files anywhere, type / for slash commands or @ for repository files, or start with a workflow below.",
                        )
                        .size(13.5)
                        .color(p.ink_muted),
                    );
                    ui.add_space(14.0);

                    // Exact web-preview 2-row Workspace Status & Action Card right above the 3 starter cards
                    let mut gen_castforge_md = false;
                    let mut run_verify_gate_now = false;
                    egui::Frame::new()
                        .fill(p.surface)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mem_label = if self.agents_doc.exists_on_disk {
                                "Memory: CASTFORGE.md"
                            } else {
                                "Memory: No CASTFORGE.md yet"
                            };
                            let has_pkg = self.files.iter().any(|f| f.relative_path == "package.json");
                            let has_cargo = self.files.iter().any(|f| f.relative_path == "Cargo.toml");
                            let stack_label = match (has_pkg, has_cargo) {
                                (true, true) => "JavaScript / Node.js · Rust · egui".to_string(),
                                (false, true) => "Rust · egui".to_string(),
                                (true, false) => "JavaScript / Node.js".to_string(),
                                (false, false) => format!("{} workspace files", self.files.len()),
                            };
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}   ·   {}   ·   $0.0001/1k in",
                                    stack_label, mem_label
                                ))
                                .size(12.2)
                                .color(p.ink_muted),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Generate CASTFORGE.md")
                                                .size(12.2)
                                                .color(p.ink),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(
                                        "Auto-scan repository manifests and write CASTFORGE.md memory file",
                                    )
                                    .clicked()
                                {
                                    gen_castforge_md = true;
                                }
                                ui.label(
                                    egui::RichText::new("·").size(12.0).color(p.ink_muted),
                                );
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Run Verify Gate")
                                                .size(12.2)
                                                .color(p.ink),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(
                                        "Execute compiler diagnostics and workspace verification checks",
                                    )
                                    .clicked()
                                {
                                    run_verify_gate_now = true;
                                }
                            });
                        });
                    if gen_castforge_md {
                        if let Some(root) = &self.workspace_root {
                            let content = default_agents_md_template();
                            match save_agents_md(root, "AGENTS.md", &content) {
                                Ok(_) => {
                                    self.agents_doc = load_agents_md(root);
                                    if let Ok(reloaded) = load_workspace_from_disk(root) {
                                        self.files = reloaded;
                                    }
                                    self.set_notice(
                                        "Generated and saved CASTFORGE.md project memory.".to_string(),
                                        false,
                                    );
                                }
                                Err(e) => self.set_notice(e.to_string(), true),
                            }
                        }
                    }
                    if run_verify_gate_now {
                        self.drawer_open = true;
                        self.drawer_tab = DrawerTab::FilesChecks;
                        self.trigger_diagnostics();
                    }

                    ui.add_space(12.0);

                    let cards: [(StudioIcon, egui::Color32, &str, &str, &str); 3] = [
                        (
                            StudioIcon::Sparkle,
                            egui::Color32::from_rgb(84, 104, 212),
                            "Explore codebase architecture",
                            "Inspect @package.json and @web-preview/server.mjs to map API endpoints and test scripts.",
                            "Inspect @package.json and @web-preview/server.mjs and summarize the API endpoints and test scripts.",
                        ),
                        (
                            StudioIcon::ShieldAlert,
                            egui::Color32::from_rgb(22, 148, 134),
                            "Audit diffs & security",
                            "Inspect backend handlers for path confinement, command guards, and secret redaction.",
                            "Audit @web-preview/backend/security.mjs for path traversal, command injection, and secret redaction.",
                        ),
                        (
                            StudioIcon::Laptop,
                            egui::Color32::from_rgb(124, 92, 224),
                            "Run tests & self-heal",
                            "Execute the workspace test suite and diagnose any failing assertions automatically.",
                            "Run npm test, report the test results, and propose minimal surgical fixes for any failures.",
                        ),
                    ];

                    if ui.available_width() >= 540.0 {
                        ui.columns(3, |cols| {
                            for (idx, (icon, ic_col, title, desc, prompt)) in cards.iter().enumerate() {
                                let col_ui = &mut cols[idx];
                                let card_id = col_ui.id().with(("cf_starter_card", *title));
                                let mut prep = egui::Frame::new()
                                    .fill(p.surface)
                                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                                    .corner_radius(egui::CornerRadius::same(12))
                                    .inner_margin(egui::Margin::same(14))
                                    .begin(col_ui);
                                {
                                    let cui = &mut prep.content_ui;
                                    let card_inner_w = cui.available_width();
                                    cui.set_width(card_inner_w);
                                    cui.set_min_height(134.0);
                                    cui.with_layout(
                                        egui::Layout::top_down(egui::Align::Min),
                                        |cui| {
                                            cui.set_width(card_inner_w);
                                            let (ic_rect, _) = cui.allocate_exact_size(
                                                egui::vec2(18.0, 18.0),
                                                egui::Sense::hover(),
                                            );
                                            paint_icon(
                                                cui.painter(),
                                                ic_rect.center(),
                                                15.0,
                                                *icon,
                                                *ic_col,
                                                p.is_dark,
                                            );
                                            cui.add_space(6.0);
                                            cui.label(
                                                egui::RichText::new(*title)
                                                    .size(13.2)
                                                    .strong()
                                                    .color(p.ink),
                                            );
                                            cui.add_space(4.0);
                                            cui.label(
                                                egui::RichText::new(*desc)
                                                    .size(12.0)
                                                    .color(p.ink_muted),
                                            );
                                        },
                                    );
                                }
                                let sp = prep.allocate_space(col_ui);
                                let resp = col_ui.interact(sp.rect, card_id, egui::Sense::click());
                                if resp.hovered() {
                                    prep.frame.stroke = egui::Stroke::new(1.2_f32, p.accent);
                                }
                                prep.paint(col_ui);
                                if resp.clicked() {
                                    starter_prompt_clicked = Some((*prompt).to_string());
                                }
                            }
                        });
                    } else {
                        for (icon, ic_col, title, desc, prompt) in cards {
                            let card_id = ui.id().with(("cf_starter_card_v", title));
                            let mut prep = egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::same(14))
                                .begin(ui);
                            {
                                let cui = &mut prep.content_ui;
                                cui.set_width(cui.available_width());
                                let (ic_rect, _) = cui.allocate_exact_size(
                                    egui::vec2(18.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                paint_icon(cui.painter(), ic_rect.center(), 15.0, icon, ic_col, p.is_dark);
                                cui.add_space(4.0);
                                cui.label(egui::RichText::new(title).size(13.2).strong().color(p.ink));
                                cui.label(egui::RichText::new(desc).size(12.0).color(p.ink_muted));
                            }
                            let sp = prep.allocate_space(ui);
                            let resp = ui.interact(sp.rect, card_id, egui::Sense::click());
                            prep.paint(ui);
                            if resp.clicked() {
                                starter_prompt_clicked = Some(prompt.to_string());
                            }
                            ui.add_space(8.0);
                        }
                    }
                });
            });

        if let Some(prompt) = starter_prompt_clicked {
            self.handle_composer_submit(Some(prompt));
        }
    }

    fn render_thread_view(&mut self, ui: &mut egui::Ui, p: ThemePalette, thread_id: String) {
        let mut open_diff_path: Option<String> = None;
        let mut preview_html_path: Option<String> = None;
        let mut approve_idx: Option<usize> = None;
        let mut deny_idx: Option<usize> = None;
        let mut agent_decision: Option<(usize, ApprovalDecision)> = None;
        let mut execute_plan_prompt: Option<String> = None;
        let mut stop_clicked = false;
        let mut retry_thread_prompt = false;
        let mut switch_nvidia_fallback = false;
        let mut fork_at_idx: Option<usize> = None;
        let mut open_vault_settings = false;

        let Some(thread_snapshot) = self.sessions.iter().find(|s| s.id == thread_id).cloned()
        else {
            self.primary_view = PrimaryView::Home;
            return;
        };

        // Dock bottom composer FIRST so ScrollArea automatically gets the exact remaining height!
        egui::TopBottomPanel::bottom("cf_thread_composer_dock")
            .frame(
                egui::Frame::new()
                    .fill(p.canvas)
                    .inner_margin(egui::Margin {
                        left: 0,
                        right: 0,
                        top: 8,
                        bottom: 4,
                    }),
            )
            .show_inside(ui, |ui| {
                render_centered_column(ui, 820.0, |ui| {
                    // Interactive PermissionMode::Ask Agent Tool Approval Cards
                    for (idx, req) in self.pending_agent_approvals.iter().enumerate() {
                        egui::Frame::new()
                            .fill(p.amber_bg)
                            .stroke(egui::Stroke::new(1.2_f32, p.amber_fg))
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} requests [{}]: {}",
                                            req.agent_name, req.tool_name, req.target
                                        ))
                                        .small()
                                        .strong()
                                        .color(p.amber_fg),
                                    );
                                });
                                if !req.detail.trim().is_empty() {
                                    ui.add_space(4.0);
                                    render_inline_diff_preview(ui, &req.detail, p);
                                }
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Allow Once")
                                                    .color(egui::Color32::WHITE)
                                                    .strong(),
                                            )
                                            .fill(p.green_fg),
                                        )
                                        .clicked()
                                    {
                                        agent_decision = Some((idx, ApprovalDecision::AllowOnce));
                                    }
                                    if ui.button("Allow Tool for Session").clicked() {
                                        agent_decision =
                                            Some((idx, ApprovalDecision::AllowAlways));
                                    }
                                    if ui.button("Deny").clicked() {
                                        agent_decision = Some((idx, ApprovalDecision::Deny));
                                    }
                                });
                            });
                        ui.add_space(6.0);
                    }

                    // Terminal PTY policy approval cards
                    for (idx, item) in self.pending_approvals.iter().enumerate() {
                        egui::Frame::new()
                            .fill(p.amber_bg)
                            .stroke(egui::Stroke::new(1.0_f32, p.amber_fg))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Shell approval needed ({}): {}",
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

                    if self.thread_distance_from_bottom > 110.0 {
                        ui.vertical_centered(|ui| {
                            let jump_btn = egui::Button::new(
                                egui::RichText::new("↓ Jump to latest")
                                    .small()
                                    .color(p.ink),
                            )
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(14));
                            if ui.add(jump_btn).clicked() {
                                self.thread_force_scroll_bottom = true;
                            }
                        });
                        ui.add_space(6.0);
                    }

                    self.render_floating_composer(
                        ui,
                        p,
                        "Describe a task or ask a question (drop files or screenshots anywhere)",
                    );
                });
            });

        let mut scroll_area = egui::ScrollArea::vertical()
            .id_salt("cf_thread_stream")
            .auto_shrink([false, false])
            .stick_to_bottom(true);
        if self.thread_force_scroll_bottom {
            scroll_area = scroll_area.vertical_scroll_offset(f32::MAX);
            self.thread_force_scroll_bottom = false;
        }
        let scroll_out = scroll_area.show(ui, |ui| {
                render_centered_column(ui, 800.0, |ui| {
                    ui.add_space(8.0);

                    for (msg_idx, msg) in thread_snapshot.messages.iter().enumerate() {
                        if msg.role == "user" {
                            // Full-width crisp white bordered user prompt card (matches reference UI)
                            egui::Frame::new()
                                .fill(p.user_bubble_bg)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(16, 13))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&msg.content).size(14.0).color(p.ink),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                });
                        } else if msg.role == "system" {
                            let low = msg.content.to_lowercase();
                            let is_error_notice = low.contains("error")
                                || low.contains("410")
                                || low.contains("404")
                                || low.contains("401")
                                || low.contains("403")
                                || low.contains("429")
                                || low.contains("failed")
                                || low.contains("vault");
                            egui::Frame::new()
                                .fill(if is_error_notice {
                                    p.red_bg
                                } else {
                                    p.surface_subtle
                                })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if is_error_notice { p.red_fg } else { p.border },
                                ))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    render_markdown_message(ui, &msg.content, p, &msg.id);
                                    if is_error_notice && !self.is_running_mission {
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.small_button("Retry Prompt").clicked() {
                                                retry_thread_prompt = true;
                                            }
                                            let is_auth_err = low.contains("401")
                                                || low.contains("403")
                                                || low.contains("unauthorized")
                                                || low.contains("missing api key")
                                                || low.contains("key invalid");
                                            let is_slug_err = (low.contains("410")
                                                || low.contains("404")
                                                || low.contains("not found")
                                                || low.contains("gone")
                                                || low.contains("retired"))
                                                && !is_auth_err;

                                            if is_slug_err {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new(
                                                                "Switch to Llama 3.3 70B & Retry",
                                                            )
                                                            .small()
                                                            .color(egui::Color32::WHITE),
                                                        )
                                                        .fill(p.accent),
                                                    )
                                                    .clicked()
                                                {
                                                    switch_nvidia_fallback = true;
                                                }
                                            }
                                            if is_auth_err || low.contains("vault") {
                                                if ui.small_button("Open Keys & Vault").clicked() {
                                                    open_vault_settings = true;
                                                }
                                                if ui.small_button("Use Local Engine").on_hover_text("Switch immediately to built-in offline Rust BM25 engine").clicked() {
                                                    if let Some(pos) = self.routes.iter().position(|r| r.id == "castforge-local") {
                                                        self.selected_route_idx = pos;
                                                        retry_thread_prompt = true;
                                                    }
                                                }
                                            }
                                        });
                                    }
                                });
                        } else {
                            // Claude Code borderless editorial assistant prose directly on canvas
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());

                                if let Some(reason) = &msg.reasoning {
                                    if !reason.trim().is_empty() {
                                        egui::CollapsingHeader::new(
                                            egui::RichText::new(format!(
                                                "Thinking ({} chars)",
                                                reason.len()
                                            ))
                                            .small()
                                            .color(p.ink_muted),
                                        )
                                        .id_salt(format!("reason_{}", msg.id))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(reason)
                                                        .small()
                                                        .color(p.ink_muted),
                                                )
                                                .wrap()
                                                .selectable(true),
                                            );
                                        });
                                        ui.add_space(4.0);
                                    }
                                }

                                if !msg.trace_steps.is_empty() {
                                    let trace_summary = summarize_trace_steps(&msg.trace_steps);
                                    egui::CollapsingHeader::new(
                                        egui::RichText::new(trace_summary)
                                            .small()
                                            .color(p.ink_muted),
                                    )
                                    .id_salt(format!("trace_{}", msg.id))
                                    .show(ui, |ui| {
                                        for step in &msg.trace_steps {
                                            let (tag, badge_col) =
                                                tool_category_badge(&step.tool, &step.status, p);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!("[{}]", tag))
                                                        .small()
                                                        .strong()
                                                        .monospace()
                                                        .color(badge_col),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "T{} {} — {}",
                                                        step.turn, step.tool, step.summary
                                                    ))
                                                    .small()
                                                    .monospace()
                                                    .color(p.ink),
                                                );
                                            });
                                            if let Some(detail) = &step.detail {
                                                if matches!(
                                                    step.tool.as_str(),
                                                    "edit_file" | "edit_lines"
                                                ) && !detail.trim().is_empty()
                                                {
                                                    render_inline_diff_preview(ui, detail, p);
                                                }
                                            }
                                        }
                                    });
                                    ui.add_space(6.0);
                                }

                                if self.raw_select_msg_id.as_deref() == Some(msg.id.as_str()) {
                                    let mut readonly_copy = msg.content.clone();
                                    ui.add(
                                        egui::TextEdit::multiline(&mut readonly_copy)
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(10)
                                            .font(egui::TextStyle::Body),
                                    );
                                } else {
                                    render_markdown_message(ui, &msg.content, p, &msg.id);
                                }

                                if msg.is_plan && !self.is_running_mission {
                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        let exec_btn = egui::Button::new(
                                            egui::RichText::new("Approve & Execute Plan ->")
                                                .color(egui::Color32::WHITE)
                                                .strong(),
                                        )
                                        .fill(p.accent)
                                        .corner_radius(egui::CornerRadius::same(8));
                                        if ui.add(exec_btn).clicked() {
                                            execute_plan_prompt = Some(format!(
                                                "Execute this approved engineering plan step-by-step using surgical edits and verification:\n\n{}",
                                                msg.content
                                            ));
                                        }
                                    });
                                }

                                if !msg.edited_paths.is_empty() {
                                    ui.add_space(10.0);
                                    egui::Frame::new()
                                        .fill(p.surface)
                                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                                        .corner_radius(egui::CornerRadius::same(12))
                                        .inner_margin(egui::Margin::symmetric(16, 12))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} {} Changed",
                                                        msg.edited_paths.len(),
                                                        if msg.edited_paths.len() == 1 { "File" } else { "Files" }
                                                    ))
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.ink_muted),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new("Review")
                                                                        .size(12.5)
                                                                        .color(p.ink_muted),
                                                                )
                                                                .frame(false),
                                                            )
                                                            .clicked()
                                                        {
                                                            open_diff_path = msg.edited_paths.first().cloned();
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(6.0);
                                            for (fi, path) in msg.edited_paths.iter().enumerate() {
                                                if fi > 0 {
                                                    ui.add_space(2.0);
                                                }
                                                let (added, removed) = msg
                                                    .edited_stats
                                                    .iter()
                                                    .find(|st| &st.path == path)
                                                    .map(|st| (st.added, st.removed))
                                                    .unwrap_or_else(|| {
                                                        diff_counts_for_path(&self.files, path)
                                                    });
                                                let is_html = path.to_lowercase().ends_with(".html")
                                                    || path.to_lowercase().ends_with(".htm");
                                                ui.horizontal(|ui| {
                                                    let (fi_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(16.0, 16.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    paint_icon(
                                                        ui.painter(),
                                                        fi_rect.center(),
                                                        15.0,
                                                        StudioIcon::FileTeal,
                                                        p.teal_fg,
                                                        p.is_dark,
                                                    );
                                                    let short_name = path
                                                        .rsplit(['/', '\\'])
                                                        .next()
                                                        .unwrap_or(path);
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                egui::RichText::new(short_name)
                                                                    .size(13.0)
                                                                    .color(p.ink),
                                                            )
                                                            .sense(egui::Sense::click()),
                                                        )
                                                        .on_hover_text(path)
                                                        .clicked()
                                                    {
                                                        open_diff_path = Some(path.clone());
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(egui::Align::Center),
                                                        |ui| {
                                                            if removed > 0 {
                                                                ui.label(
                                                                    egui::RichText::new(format!("-{}", removed))
                                                                        .size(12.5)
                                                                        .monospace()
                                                                        .color(p.red_fg),
                                                                );
                                                            }
                                                            if added > 0 {
                                                                ui.label(
                                                                    egui::RichText::new(format!("+{}", added))
                                                                        .size(12.5)
                                                                        .monospace()
                                                                        .color(p.green_fg),
                                                                );
                                                            }
                                                            if is_html
                                                                && ui
                                                                    .add(
                                                                        egui::Button::new(
                                                                            egui::RichText::new("Preview")
                                                                                .small()
                                                                                .color(egui::Color32::WHITE),
                                                                        )
                                                                        .fill(p.accent)
                                                                        .corner_radius(egui::CornerRadius::same(6)),
                                                                    )
                                                                    .clicked()
                                                            {
                                                                preview_html_path = Some(path.clone());
                                                            }
                                                        },
                                                    );
                                                });
                                            }
                                        });
                                }

                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Copy")
                                                    .size(11.5)
                                                    .color(p.ink_muted),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(msg.content.clone());
                                        self.set_notice(
                                            "Copied response to clipboard.".to_string(),
                                            false,
                                        );
                                    }
                                    let is_raw = self.raw_select_msg_id.as_deref()
                                        == Some(msg.id.as_str());
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(if is_raw {
                                                    "Rich View"
                                                } else {
                                                    "Select Raw"
                                                })
                                                .size(11.5)
                                                .color(if is_raw { p.accent } else { p.ink_muted }),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("Toggle full single-block text selection across code, tables, and prose")
                                        .clicked()
                                    {
                                        self.raw_select_msg_id = if is_raw {
                                            None
                                        } else {
                                            Some(msg.id.clone())
                                        };
                                    }
                                    if !self.is_running_mission
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Retry")
                                                        .size(11.5)
                                                        .color(p.ink_muted),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                    {
                                        retry_thread_prompt = true;
                                    }
                                    if !self.is_running_mission
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Fork")
                                                        .size(11.5)
                                                        .color(p.ink_muted),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                    {
                                        fork_at_idx = Some(msg_idx);
                                    }
                                    let model_str = msg
                                        .model_used
                                        .as_deref()
                                        .map(|m| compact_model_label(m, m))
                                        .unwrap_or_else(|| "Castforge".to_string());
                                    let caption = if let Some(u) = &msg.usage {
                                        format!(
                                            "{} · {} / {} tok · ${:.4} · {}",
                                            model_str,
                                            u.input_tokens,
                                            u.output_tokens,
                                            u.estimated_cost_usd,
                                            msg.timestamp
                                        )
                                    } else {
                                        format!("{} · {}", model_str, msg.timestamp)
                                    };
                                    ui.label(
                                        egui::RichText::new(caption)
                                            .size(11.5)
                                            .color(p.ink_muted),
                                    );
                                });
                            });
                        }
                        ui.add_space(14.0);
                    }

                    if self.is_running_mission
                        && self.running_thread_id.as_deref() == Some(thread_id.as_str())
                    {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            let elapsed_secs = self
                                .mission_started_at
                                .map(|t| t.elapsed().as_secs())
                                .unwrap_or(0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Working... {}s",
                                        elapsed_secs
                                    ))
                                    .strong()
                                    .color(p.ink),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Stop (Esc)")
                                                        .small()
                                                        .color(egui::Color32::WHITE),
                                                )
                                                .fill(p.red_fg),
                                            )
                                            .clicked()
                                        {
                                            stop_clicked = true;
                                        }
                                    },
                                );
                            });

                            if !self.live_todos.is_empty() {
                                ui.add_space(6.0);
                                egui::Frame::new()
                                    .fill(p.surface_subtle)
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            egui::RichText::new("Live Agent Checklist")
                                                .small()
                                                .strong()
                                                .color(p.ink),
                                        );
                                        for td in &self.live_todos {
                                            let (badge, color) = match td.status.as_str() {
                                                "completed" | "done" => ("[x]", p.green_fg),
                                                "in_progress" => ("[>]", p.amber_fg),
                                                _ => ("[ ]", p.ink_muted),
                                            };
                                            ui.label(
                                                egui::RichText::new(format!("{} {}", badge, td.task))
                                                    .small()
                                                    .monospace()
                                                    .color(color),
                                            );
                                        }
                                    });
                            }

                            if !self.live_streaming_reasoning.trim().is_empty() {
                                ui.add_space(6.0);
                                egui::CollapsingHeader::new(
                                    egui::RichText::new("Thinking...")
                                        .small()
                                        .color(p.ink_muted),
                                )
                                .id_salt("cf_live_reasoning_hdr")
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&self.live_streaming_reasoning)
                                                .small()
                                                .color(p.ink_muted),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                });
                            }

                            if !self.live_streaming_text.trim().is_empty() {
                                ui.add_space(6.0);
                                render_markdown_message(
                                    ui,
                                    &self.live_streaming_text,
                                    p,
                                    "cf_live_stream_md",
                                );
                            } else if let Some(latest_thought) = self.live_partial_texts.last() {
                                ui.add_space(6.0);
                                render_markdown_message(
                                    ui,
                                    latest_thought,
                                    p,
                                    "cf_live_thought",
                                );
                            }

                            if !self.live_trace.is_empty() {
                                ui.add_space(4.0);
                                for step in self.live_trace.iter().rev().take(6).rev() {
                                    let (tag, badge_col) =
                                        tool_category_badge(&step.tool, &step.status, p);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!("[{}]", tag))
                                                .small()
                                                .strong()
                                                .monospace()
                                                .color(badge_col),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "T{} {} -> {}",
                                                step.turn, step.tool, step.summary
                                            ))
                                            .small()
                                            .monospace()
                                            .color(p.ink_muted),
                                        );
                                    });
                                }
                            }
                        });
                        ui.add_space(10.0);
                    }
                });
            });

        let max_offset = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        self.thread_distance_from_bottom = (max_offset - scroll_out.state.offset.y).max(0.0);

        if stop_clicked {
            self.cancel_active_mission();
        }
        if retry_thread_prompt {
            self.retry_last_user_prompt(&thread_id);
        } else if switch_nvidia_fallback {
            self.switch_to_nvidia_fallback_and_retry(&thread_id);
        } else if let Some(idx) = fork_at_idx {
            self.fork_thread_up_to(&thread_id, idx);
        }
        if open_vault_settings {
            self.navigate_to(PrimaryView::Customize);
            self.customize_tab = CustomizeTab::ModelsVault;
        }
        if let Some((idx, decision)) = agent_decision {
            if idx < self.pending_agent_approvals.len() {
                let mut req = self.pending_agent_approvals.remove(idx);
                if let Some(tx) = req.responder.take() {
                    let _ = tx.send(decision);
                }
            }
        }
        if let Some(prompt) = execute_plan_prompt {
            if self.permission_mode == PermissionMode::Plan {
                self.permission_mode = PermissionMode::Ask;
            }
            self.handle_composer_submit(Some(prompt));
        }
        if let Some(path) = open_diff_path {
            self.active_diff_file_idx = self.files.iter().position(|f| f.relative_path == path);
            self.drawer_open = true;
            self.drawer_tab = DrawerTab::Diff;
        }
        if let Some(html_path) = preview_html_path {
            self.open_file_in_os_browser(&html_path);
        }
        if let Some(i) = approve_idx {
            let item = self.pending_approvals.remove(i);
            self.send_pty_command(item.command, true);
        }
        if let Some(i) = deny_idx {
            self.pending_approvals.remove(i);
        }
    }

    fn render_projects_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut merge_branch: Option<String> = None;
        let mut switch_recent: Option<PathBuf> = None;

        egui::ScrollArea::vertical()
            .id_salt("cf_projects_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(14.0);
                render_centered_column(ui, 880.0, |ui| {

                        ui.label(
                            egui::RichText::new("Projects & Parallel Git Worktrees")
                                .size(22.0)
                                .strong()
                                .color(p.ink),
                        );
                        ui.label(
                            egui::RichText::new(match &self.workspace_root {
                                Some(root) => {
                                    format!(
                                        "Active: {} (branch {})",
                                        crate::ui::webview_host::clean_display_path(root),
                                        self.branch
                                    )
                                }
                                None => "No workspace currently open.".to_string(),
                            })
                            .small()
                            .color(p.ink_muted),
                        );
                        ui.add_space(12.0);

                        ui.horizontal_wrapped(|ui| {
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
                                .add_enabled(
                                    self.workspace_root.is_some() && !self.is_indexing,
                                    egui::Button::new("Rebuild BM25 Index"),
                                )
                                .clicked()
                            {
                                self.trigger_repo_index();
                            }
                        });

                        // Image 2 Visual Topology: Teammates -> Coordinators -> Agents -> Shared Context
                        ui.add_space(16.0);
                        render_coordinator_topology_panel(ui, &self.sessions, p);

                        if !self.prefs.recent_workspaces.is_empty() {
                            ui.add_space(14.0);
                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        egui::RichText::new("Recent Workspaces")
                                            .strong()
                                            .color(p.ink),
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for recent in &self.prefs.recent_workspaces {
                                            let is_cur =
                                                self.workspace_root.as_ref() == Some(recent);
                                            let name = recent
                                                .file_name()
                                                .map(|n| n.to_string_lossy().to_string())
                                                .unwrap_or_else(|| crate::ui::webview_host::clean_display_path(recent));
                                            if ui
                                                .selectable_label(is_cur, name)
                                                .on_hover_text(recent.to_string_lossy())
                                                .clicked()
                                                && !is_cur
                                            {
                                                switch_recent = Some(recent.clone());
                                            }
                                        }
                                    });
                                });
                        }

                        ui.add_space(16.0);
                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    egui::RichText::new("Isolated Git Worktrees (Swarm)")
                                        .strong()
                                        .color(p.ink),
                                );
                                ui.add_space(6.0);
                                if let Some(root) = &self.workspace_root {
                                    let field_w = (ui.available_width() - 230.0).clamp(140.0, 260.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.new_worktree_branch)
                                                .desired_width(field_w)
                                                .hint_text("wt/agent-branch"),
                                        );
                                        if ui.button("+ Create Worktree").clicked() {
                                            let b = self.new_worktree_branch.trim().to_string();
                                            match create_agent_worktree(root, &b, "User", Vec::new()) {
                                                Ok(wt) => {
                                                    self.worktree_notice = Some(format!(
                                                        "Created worktree {} at {}",
                                                        wt.branch, wt.path
                                                    ));
                                                    self.worktrees =
                                                        list_worktrees(root).unwrap_or_default();
                                                }
                                                Err(e) => self.worktree_notice = Some(e.to_string()),
                                            }
                                        }
                                        if ui.button("Refresh").clicked() {
                                            self.worktrees =
                                                list_worktrees(root).unwrap_or_default();
                                        }
                                    });
                                } else {
                                    ui.label(
                                        egui::RichText::new("Open a Git repository to manage worktrees.")
                                            .small()
                                            .color(p.ink_muted),
                                    );
                                }

                                if let Some(n) = &self.worktree_notice {
                                    ui.add_space(4.0);
                                    ui.label(egui::RichText::new(n).small().color(p.accent));
                                }

                                ui.add_space(8.0);
                                if self.worktrees.is_empty() {
                                    ui.label(
                                        egui::RichText::new(
                                            "No extra Git worktrees detected.",
                                        )
                                        .small()
                                        .color(p.ink_muted),
                                    );
                                } else {
                                    for wt in &self.worktrees {
                                        ui.horizontal_wrapped(|ui| {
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
                            .corner_radius(egui::CornerRadius::same(10))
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
                                        .hint_text("Search symbols, functions, or concepts..."),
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

        if let Some(dir) = switch_recent {
            self.reload_workspace(dir);
        }

        if let (Some(root), Some(branch_to_merge)) = (&self.workspace_root, merge_branch) {
            let _ = create_checkpoint(
                root,
                &format!("Before merge {}", branch_to_merge),
                CheckpointTrigger::PreMerge,
                &self.files,
            );
            match merge_agent_worktree(root, &branch_to_merge) {
                Ok(out) => {
                    self.worktree_notice = Some(format!("Merged {}: {}", branch_to_merge, out));
                    self.files = load_workspace_from_disk(root).unwrap_or_default();
                    self.checkpoints = load_checkpoints(root);
                }
                Err(e) => self.worktree_notice = Some(e.to_string()),
            }
        }
    }

    fn render_benchmarks_view(&mut self, ui: &mut egui::Ui, p: ThemePalette) {
        let mut rerun_bench = false;

        egui::ScrollArea::vertical()
            .id_salt("cf_benchmarks_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(14.0);
                render_centered_column(ui, 880.0, |ui| {

                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new("Deterministic Evaluation Suite (/bench)")
                                    .size(22.0)
                                    .strong()
                                    .color(p.ink),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add_enabled(
                                        !self.is_running_benchmarks,
                                        egui::Button::new(if self.is_running_benchmarks {
                                            "Running Audit..."
                                        } else {
                                            "Run Benchmark Suite (/bench)"
                                        }),
                                    )
                                    .clicked()
                                {
                                    rerun_bench = true;
                                }
                            });
                        });

                        if self.is_running_benchmarks && self.benchmark_scorecard.is_none() {
                            ui.add_space(20.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Executing deterministic BM25, Surgical Patch, Zero-Trust Security, and DAG benchmarks...");
                            });
                            return;
                        }

                        if let Some(ref sc) = self.benchmark_scorecard {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Zero-mock in-process verification · Last run: {} ({} ms total)",
                                    sc.timestamp, sc.total_duration_ms
                                ))
                                .small()
                                .color(p.ink_muted),
                            );
                            ui.add_space(12.0);

                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::same(16))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{:.1}%",
                                                sc.overall_score_pct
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
                                                    sc.total_passed, sc.total_checks
                                                ))
                                                .strong()
                                                .color(p.ink),
                                            );
                                            ui.label(
                                                egui::RichText::new(
                                                    "16 native Claude Code + Codex tools · Pooled MCP stdio JSON-RPC 2.0 · Stop-hook self-heal · Make/Integromat DAG engine",
                                                )
                                                .small()
                                                .color(p.ink_muted),
                                            );
                                        });
                                    });
                                });

                            ui.add_space(12.0);
                            for dim in &sc.dimensions {
                                egui::Frame::new()
                                    .fill(p.surface)
                                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                                    .corner_radius(egui::CornerRadius::same(10))
                                    .inner_margin(egui::Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "[{:.0}% · {}/{}]",
                                                    dim.score_pct,
                                                    dim.passed_checks,
                                                    dim.total_checks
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
                                                            "{} us",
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
                        } else {
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new("Click 'Run Benchmark Suite (/bench)' above to verify all 4 platform pillars on this machine.")
                                    .color(p.ink_muted),
                            );
                        }
                });
            });

        if rerun_bench {
            self.trigger_benchmarks();
        }
    }

    fn render_search_modal(
        &mut self,
        ctx: &egui::Context,
        p: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        if !self.search_modal_open {
            return;
        }
        let mut jump_thread: Option<String> = None;
        let mut insert_at_file: Option<String> = None;
        let mut open_preview: Option<(String, Option<usize>)> = None;
        let mut launch_web_search = false;
        let mut total_nav_items = 0usize;
        let mut keyboard_actions: Vec<Box<dyn FnOnce(&mut Option<String>, &mut Option<(String, Option<usize>)>)>> = Vec::new();

        let modal = egui::Modal::new(egui::Id::new("cf_search_modal")).show(ctx, |ui| {
            ui.set_width(layout.modal_width(660.0));
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Search Code, Symbols, Threads & Web (Ctrl+K · ↑/↓/Enter)")
                        .strong()
                        .color(p.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        self.search_modal_open = false;
                    }
                });
            });
            ui.add_space(6.0);

            let input_resp = ui.add(
                egui::TextEdit::singleline(&mut self.search_modal_query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Type symbol, code snippet, filename, or thread keyword..."),
            );
            if self.search_focus_requested {
                input_resp.request_focus();
                self.search_focus_requested = false;
            }
            if input_resp.changed() {
                self.search_selected_idx = 0;
            }

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.search_modal_tab, 0, "All");
                ui.selectable_value(&mut self.search_modal_tab, 1, "Content Grep");
                ui.selectable_value(&mut self.search_modal_tab, 2, "Files & Symbols");
                ui.selectable_value(&mut self.search_modal_tab, 3, "Threads & Messages");

                if self.search_modal_query.trim().len() >= 2 && self.workspace_root.is_some() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Ask Agent with Web Search")
                                        .small()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(p.accent),
                            )
                            .clicked()
                        {
                            launch_web_search = true;
                        }
                    });
                }
            });

            ui.separator();
            ui.add_space(6.0);
            let q_raw = self.search_modal_query.trim().to_string();
            let q = q_raw.to_lowercase();

            egui::ScrollArea::vertical()
                .max_height(layout.modal_max_height(0.54))
                .show(ui, |ui| {
                    // 1. Threads & Message Bodies
                    if self.search_modal_tab == 0 || self.search_modal_tab == 3 {
                        ui.label(
                            egui::RichText::new("Threads & Messages")
                                .small()
                                .strong()
                                .color(p.ink_muted),
                        );
                        let mut shown_threads = 0usize;
                        for s in &self.sessions {
                            let title_hit = q.is_empty() || s.title.to_lowercase().contains(&q);
                            let body_hit = if q.is_empty() {
                                None
                            } else {
                                s.messages.iter().find_map(|m| {
                                    if m.content.to_lowercase().contains(&q) {
                                        Some(
                                            m.content
                                                .lines()
                                                .find(|l| l.to_lowercase().contains(&q))
                                                .unwrap_or(&m.content)
                                                .trim()
                                                .chars()
                                                .take(96)
                                                .collect::<String>(),
                                        )
                                    } else {
                                        None
                                    }
                                })
                            };
                            if title_hit || body_hit.is_some() {
                                shown_threads += 1;
                                let row_idx = total_nav_items;
                                total_nav_items += 1;
                                let selected = self.search_selected_idx == row_idx;
                                let tid_clone = s.id.clone();
                                keyboard_actions.push(Box::new(move |jt, _op| {
                                    *jt = Some(tid_clone);
                                }));
                                let label = if let Some(snippet) = body_hit {
                                    format!("{} — {}", s.title, snippet)
                                } else {
                                    s.title.clone()
                                };
                                if ui.selectable_label(selected, label).clicked() {
                                    jump_thread = Some(s.id.clone());
                                }
                                if shown_threads >= 8 {
                                    break;
                                }
                            }
                        }
                        if shown_threads == 0 {
                            ui.label(
                                egui::RichText::new("No matching threads.")
                                    .small()
                                    .color(p.ink_muted),
                            );
                        }
                    }

                    // 2. Content Grep across workspace disk / memory index
                    if (self.search_modal_tab == 0 || self.search_modal_tab == 1) && !q.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Content Grep")
                                .small()
                                .strong()
                                .color(p.ink_muted),
                        );
                        if let Some(root) = &self.workspace_root {
                            let grep_hits = self.repo_index.grep_on_disk(root, &q_raw, 15);
                            if grep_hits.is_empty() {
                                ui.label(
                                    egui::RichText::new("No content matches found.")
                                        .small()
                                        .color(p.ink_muted),
                                );
                            } else {
                                for line_hit in grep_hits {
                                    let (path_part, line_opt) = parse_search_path_and_line(&line_hit);
                                    let row_idx = total_nav_items;
                                    total_nav_items += 1;
                                    let selected = self.search_selected_idx == row_idx;
                                    let pc_kb = path_part.clone();
                                    keyboard_actions.push(Box::new(move |_jt, op| {
                                        if !pc_kb.is_empty() {
                                            *op = Some((pc_kb, line_opt));
                                        }
                                    }));
                                    ui.horizontal(|ui| {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if !path_part.is_empty() {
                                                    if ui.small_button("@Attach").clicked() {
                                                        insert_at_file = Some(path_part.clone());
                                                    }
                                                    if ui.small_button("Preview").clicked() {
                                                        open_preview = Some((path_part.clone(), line_opt));
                                                    }
                                                }
                                                ui.with_layout(
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .selectable_label(
                                                                selected,
                                                                egui::RichText::new(&line_hit)
                                                                    .small()
                                                                    .monospace()
                                                                    .color(p.ink),
                                                            )
                                                            .clicked()
                                                            && !path_part.is_empty()
                                                        {
                                                            open_preview = Some((path_part.clone(), line_opt));
                                                        }
                                                    },
                                                );
                                            },
                                        );
                                    });
                                }
                            }
                        } else {
                            ui.label(
                                egui::RichText::new("Open a workspace folder to grep repository contents.")
                                    .small()
                                    .color(p.ink_muted),
                            );
                        }
                    }

                    // 3. Files & Extracted Code Symbols (BM25 + Symbol Index)
                    if (self.search_modal_tab == 0 || self.search_modal_tab == 2) && !q.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Files & Symbols (BM25)")
                                .small()
                                .strong()
                                .color(p.ink_muted),
                        );
                        let bm25_hits = self.repo_index.query_bm25(&q_raw, 8);
                        for hit in &bm25_hits {
                            let row_idx = total_nav_items;
                            total_nav_items += 1;
                            let selected = self.search_selected_idx == row_idx;
                            let path_kb = hit.relative_path.clone();
                            keyboard_actions.push(Box::new(move |_jt, op| {
                                *op = Some((path_kb, None));
                            }));
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("@Attach").clicked() {
                                            insert_at_file = Some(hit.relative_path.clone());
                                        }
                                        if ui.small_button("Preview").clicked() {
                                            open_preview = Some((hit.relative_path.clone(), None));
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        egui::RichText::new(format!(
                                                            "{} ({}L)",
                                                            hit.relative_path, hit.line_count
                                                        ))
                                                        .small()
                                                        .monospace()
                                                        .color(p.ink),
                                                    )
                                                    .clicked()
                                                {
                                                    open_preview = Some((hit.relative_path.clone(), None));
                                                }
                                            },
                                        );
                                    },
                                );
                            });
                        }

                        let sym_hits = self.repo_index.search_symbols(&q_raw, 8);
                        for (path, sym) in sym_hits {
                            let row_idx = total_nav_items;
                            total_nav_items += 1;
                            let selected = self.search_selected_idx == row_idx;
                            let path_kb = path.clone();
                            let sym_ln = sym.line;
                            keyboard_actions.push(Box::new(move |_jt, op| {
                                *op = Some((path_kb, Some(sym_ln)));
                            }));
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("@Attach").clicked() {
                                            insert_at_file = Some(path.clone());
                                        }
                                        if ui.small_button("Preview").clicked() {
                                            open_preview = Some((path.clone(), Some(sym.line)));
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        egui::RichText::new(format!(
                                                            "{} {}  —  {}:{}",
                                                            sym.kind, sym.name, path, sym.line
                                                        ))
                                                        .small()
                                                        .monospace()
                                                        .color(p.blue_fg),
                                                    )
                                                    .clicked()
                                                {
                                                    open_preview = Some((path.clone(), Some(sym.line)));
                                                }
                                            },
                                        );
                                    },
                                );
                            });
                        }

                        if bm25_hits.is_empty() {
                            let mem_hits: Vec<String> = self
                                .files
                                .iter()
                                .filter(|f| f.relative_path.to_lowercase().contains(&q))
                                .take(8)
                                .map(|f| f.relative_path.clone())
                                .collect();
                            for path in mem_hits {
                                let row_idx = total_nav_items;
                                total_nav_items += 1;
                                let selected = self.search_selected_idx == row_idx;
                                let path_kb = path.clone();
                                keyboard_actions.push(Box::new(move |_jt, op| {
                                    *op = Some((path_kb, None));
                                }));
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("@Attach").clicked() {
                                                insert_at_file = Some(path.clone());
                                            }
                                            if ui.small_button("Preview").clicked() {
                                                open_preview = Some((path.clone(), None));
                                            }
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .selectable_label(
                                                            selected,
                                                            egui::RichText::new(&path)
                                                                .small()
                                                                .monospace()
                                                                .color(p.ink),
                                                        )
                                                        .clicked()
                                                    {
                                                        open_preview = Some((path.clone(), None));
                                                    }
                                                },
                                            );
                                        },
                                    );
                                });
                            }
                        }
                    }
                });
        });

        if total_nav_items > 0 {
            if self.search_selected_idx >= total_nav_items {
                self.search_selected_idx = 0;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                self.search_selected_idx = (self.search_selected_idx + 1) % total_nav_items;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                self.search_selected_idx = if self.search_selected_idx == 0 {
                    total_nav_items - 1
                } else {
                    self.search_selected_idx - 1
                };
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                if let Some(act) = keyboard_actions.into_iter().nth(self.search_selected_idx) {
                    act(&mut jump_thread, &mut open_preview);
                }
            }
        }

        if modal.should_close() {
            self.search_modal_open = false;
        }
        if launch_web_search {
            self.enable_web_grounding = true;
            self.composer_input = self.search_modal_query.trim().to_string();
            self.search_modal_open = false;
        }
        if let Some(tid) = jump_thread {
            self.navigate_to(PrimaryView::Thread(tid));
            self.search_modal_open = false;
        }
        if let Some((preview_path, line_opt)) = open_preview {
            let pos = if let Some(idx) = self
                .files
                .iter()
                .position(|f| f.relative_path == preview_path)
            {
                Some(idx)
            } else if let Some(root) = &self.workspace_root {
                let full = root.join(&preview_path);
                if let Ok(text) = std::fs::read_to_string(&full) {
                    self.files.push(WorkspaceFile {
                        relative_path: preview_path.clone(),
                        language: crate::engine::workspace::infer_language(&preview_path),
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
                self.preview_highlight_line = line_opt;
                self.scroll_preview_to_highlight = line_opt.is_some();
                self.editing_preview_file = false;
            }
            self.drawer_open = true;
            self.drawer_tab = DrawerTab::FilesChecks;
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

    fn render_clone_modal(
        &mut self,
        ctx: &egui::Context,
        p: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        if !self.clone_modal_open {
            return;
        }
        let modal = egui::Modal::new(egui::Id::new("cf_clone_modal")).show(ctx, |ui| {
            ui.set_width(layout.modal_width(480.0));
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Clone Public HTTPS Git Repository")
                        .strong()
                        .size(16.0)
                        .color(p.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Cancel").clicked() {
                        self.clone_modal_open = false;
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Shallow clones a public https:// repository (SSRF-validated) into your Projects directory.")
                    .small()
                    .color(p.ink_muted),
            );
            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.clone_url_input)
                    .desired_width(f32::INFINITY)
                    .hint_text("https://github.com/owner/repo.git"),
            );
            if let Some(err) = &self.clone_error {
                ui.add_space(6.0);
                ui.colored_label(p.red_fg, err);
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.is_cloning_repo, egui::Button::new("Clone & Open"))
                    .clicked()
                {
                    let url = self.clone_url_input.trim().to_string();
                    if !url.is_empty() {
                        self.is_cloning_repo = true;
                        self.clone_error = None;
                        let dest = default_projects_parent_dir();
                        let tx = self.bg_tx.clone();
                        self.tokio_handle.spawn_blocking(move || {
                            let res = clone_public_repo(&url, &dest).map_err(|e| e.to_string());
                            let _ = tx.send(BgEvent::CloneDone(res));
                        });
                    }
                }
                if self.is_cloning_repo {
                    ui.spinner();
                    ui.label("Cloning...");
                }
            });
        });
        if modal.should_close() && !self.is_cloning_repo {
            self.clone_modal_open = false;
        }
    }

    fn render_pin_unlock_modal(
        &mut self,
        ctx: &egui::Context,
        p: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        if !self.pin_unlock_modal_open {
            return;
        }
        let Some(root) = self.workspace_root.clone() else {
            self.pin_unlock_modal_open = false;
            return;
        };
        let Some(summary) = inspect_encrypted_vault_summary(&root) else {
            self.pin_unlock_modal_open = false;
            return;
        };

        let mut try_unlock = false;
        let mut close_now = false;

        let modal = egui::Modal::new(egui::Id::new("cf_pin_unlock_modal")).show(ctx, |ui| {
            ui.set_width(layout.modal_width(450.0));
            ui.label(
                egui::RichText::new("Unlock Encrypted API Keys (4-Digit PIN)")
                    .strong()
                    .size(16.0)
                    .color(p.ink),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "Encrypted keys found in repository ({}):",
                    summary.provider_labels.join(", ")
                ))
                .small()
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
                        .hint_text("4 digits"),
                );
                self.pin_unlock_input.retain(|c| c.is_ascii_digit());
                if self.pin_unlock_input.len() > 4 {
                    self.pin_unlock_input.truncate(4);
                }
                if (resp.has_focus() || resp.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    try_unlock = true;
                }
            });

            if summary.has_passphrase {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Repo Passphrase:")
                            .small()
                            .color(p.ink),
                    );
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.pin_unlock_passphrase)
                            .password(true)
                            .desired_width(220.0)
                            .hint_text("Enter sync passphrase"),
                    );
                    if (resp.has_focus() || resp.lost_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        try_unlock = true;
                    }
                });
            }

            if let Some(err) = &self.pin_unlock_error {
                ui.add_space(6.0);
                ui.colored_label(p.red_fg, err);
            }

            if let Some(until) = self.pin_lockout_until {
                if Instant::now() >= until {
                    self.pin_lockout_until = None;
                    self.pin_failed_attempts = 0;
                    self.pin_unlock_error = None;
                }
            }
            let lockout_remaining = self
                .pin_lockout_until
                .and_then(|u| u.checked_duration_since(Instant::now()))
                .map(|d| d.as_secs().max(1));

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let locked_out = lockout_remaining.is_some();
                let unlock_btn = egui::Button::new(
                    egui::RichText::new(if let Some(secs) = lockout_remaining {
                        format!("Wait {}s...", secs)
                    } else {
                        "Unlock Keys".to_string()
                    })
                    .color(egui::Color32::WHITE)
                    .strong(),
                )
                .fill(p.accent);
                if ui
                    .add_enabled(
                        !locked_out && self.pin_unlock_input.len() == 4,
                        unlock_btn,
                    )
                    .clicked()
                {
                    try_unlock = true;
                }
                if ui.button("Skip for Now").clicked() {
                    close_now = true;
                }
            });
        });

        if modal.should_close() {
            close_now = true;
        }

        let still_locked_out = self
            .pin_lockout_until
            .map(|u| Instant::now() < u)
            .unwrap_or(false);
        if try_unlock && !still_locked_out {
            match unlock_encrypted_git_vault_with_pin(
                &root,
                &self.pin_unlock_input,
                &self.pin_unlock_passphrase,
            ) {
                Ok(unlocked) => {
                    self.pin_failed_attempts = 0;
                    self.pin_lockout_until = None;
                    self.pin_unlock_input.clear();
                    self.pin_unlock_passphrase.clear();
                    self.pin_unlock_error = None;
                    self.vault_statuses = inspect_vault_status();
                    self.trigger_cloud_model_discovery();
                    let msg = format!(
                        "Unlocked {} encrypted provider key(s) from .castforge-vault.enc.json.",
                        unlocked.len()
                    );
                    self.vault_notice = Some(msg.clone());
                    self.app_notice = Some((msg, false));
                    close_now = true;
                }
                Err(err) => {
                    self.pin_failed_attempts += 1;
                    if self.pin_failed_attempts >= 8 {
                        self.pin_lockout_until = Some(Instant::now() + Duration::from_secs(30));
                        self.pin_unlock_error = Some(
                            "Too many failed PIN attempts. Cooldown active for 30 seconds."
                                .to_string(),
                        );
                    } else {
                        self.pin_unlock_error = Some(format!(
                            "{} (attempt {}/8)",
                            err, self.pin_failed_attempts
                        ));
                    }
                }
            }
        }

        if close_now {
            self.pin_unlock_modal_open = false;
        }
    }
}

impl CastforgeNativeApp {
    fn classify_mission_error(raw: &str) -> (&'static str, &'static str) {
        let low = raw.to_lowercase();
        if low.contains("401") || low.contains("403") || low.contains("unauthorized") || low.contains("api key") || low.contains("vault") {
            (
                "AUTH 401/403",
                "Provider credentials were rejected or missing. Unlock your 4-digit PIN vault or verify your API key in Customize -> Models & Vault.",
            )
        } else if low.contains("404") || low.contains("410") || low.contains("gone") || low.contains("not found") {
            (
                "ENDPOINT 404/410",
                "The selected model slug or endpoint is retired or unavailable. Switch to Llama 3.3 70B Instruct or another active model route.",
            )
        } else if low.contains("429") || low.contains("rate limit") || low.contains("quota") {
            (
                "RATE LIMIT 429",
                "Provider rate limit or token quota reached. Wait a moment and retry, or switch to a local Ollama / LM Studio route.",
            )
        } else if low.contains("connection refused") || low.contains("11434") || low.contains("1234") || low.contains("timed out") {
            (
                "CONNECTION / TIMEOUT",
                "Could not reach the model server within the timeout window. Check your network or ensure local Ollama / LM Studio is running.",
            )
        } else {
            (
                "EXECUTION FAULT",
                "The agent turn encountered an execution error. Review the diagnostic message below or retry the prompt.",
            )
        }
    }

    fn render_workspace_status_and_error_boxes(
        &mut self,
        ui: &mut egui::Ui,
        palette: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        let box_max_w = layout.relative_column_width(ui.available_width(), 0.96, 860.0);

        // 1. Aesthetic App Notice / Toast Box
        if let Some((msg, is_err)) = self.app_notice.clone() {
            flex_centered_container(ui, box_max_w, |ui| {
                egui::Frame::new()
                    .fill(if is_err { palette.red_bg } else { palette.surface })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if is_err { palette.red_fg } else { palette.border },
                    ))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        ui.allocate_ui(egui::vec2(avail_w, 0.0), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (ic_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(18.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                paint_icon(
                                    ui.painter(),
                                    ic_rect.center(),
                                    15.0,
                                    if is_err {
                                        StudioIcon::ErrorOctagon
                                    } else {
                                        StudioIcon::CheckCircle
                                    },
                                    if is_err {
                                        palette.red_fg
                                    } else {
                                        palette.green_fg
                                    },
                                    palette.is_dark,
                                );

                                let text_w = (ui.available_width() - 32.0).max(80.0);
                                ui.allocate_ui(egui::vec2(text_w, 0.0), |ui| {
                                    ui.vertical(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&msg).size(12.5).color(
                                                    if is_err {
                                                        palette.red_fg
                                                    } else {
                                                        palette.ink
                                                    },
                                                ),
                                            )
                                            .wrap(),
                                        );
                                    });
                                });

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .size(13.0)
                                                        .color(palette.ink_muted),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text("Dismiss notice")
                                            .clicked()
                                        {
                                            self.app_notice = None;
                                            self.app_notice_at = None;
                                        }
                                    },
                                );
                            });
                        });
                    });
            });
            ui.add_space(6.0);
        }

        // 2. Structured Mission Error & Provider Recovery Box
        if let Some(err_text) = self.mission_error.clone() {
            let (badge_tag, guidance) = Self::classify_mission_error(&err_text);
            let low = err_text.to_lowercase();
            let active_tid = self.active_thread_id();
            let mut do_retry = false;
            let mut do_fallback_llama = false;
            let mut do_switch_local = false;
            let mut do_open_vault = false;
            let mut do_dismiss = false;

            flex_centered_container(ui, box_max_w, |ui| {
                egui::Frame::new()
                    .fill(palette.red_bg)
                    .stroke(egui::Stroke::new(1.2_f32, palette.red_fg))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        ui.allocate_ui(egui::vec2(avail_w, 0.0), |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (ic_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(18.0, 18.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        ic_rect.center(),
                                        15.5,
                                        StudioIcon::ErrorOctagon,
                                        palette.red_fg,
                                        palette.is_dark,
                                    );
                                    egui::Frame::new()
                                        .fill(palette.surface)
                                        .stroke(egui::Stroke::new(0.75_f32, palette.red_fg))
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .inner_margin(egui::Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(badge_tag)
                                                    .size(11.0)
                                                    .strong()
                                                    .monospace()
                                                    .color(palette.red_fg),
                                            );
                                        });
                                    ui.label(
                                        egui::RichText::new("Agent Turn Recovery")
                                            .size(13.0)
                                            .strong()
                                            .color(palette.ink),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Dismiss")
                                                            .small()
                                                            .color(palette.ink_muted),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                do_dismiss = true;
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Copy Error")
                                                            .small()
                                                            .color(palette.ink_muted),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                ui.ctx().copy_text(err_text.clone());
                                                self.set_notice(
                                                    "Copied error diagnostic to clipboard.".to_string(),
                                                    false,
                                                );
                                            }
                                        },
                                    );
                                });

                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(guidance)
                                        .size(12.2)
                                        .color(palette.ink),
                                );
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&err_text)
                                            .size(11.5)
                                            .monospace()
                                            .color(palette.red_fg),
                                    )
                                    .wrap(),
                                );

                                if !self.is_running_mission {
                                    ui.add_space(8.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if active_tid.is_some()
                                            && ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Retry Last Prompt")
                                                            .small()
                                                            .strong()
                                                            .color(egui::Color32::WHITE),
                                                    )
                                                    .fill(palette.accent)
                                                    .corner_radius(egui::CornerRadius::same(7)),
                                                )
                                                .clicked()
                                        {
                                            do_retry = true;
                                        }
                                        let is_auth_err = low.contains("401")
                                            || low.contains("403")
                                            || low.contains("unauthorized")
                                            || low.contains("missing api key")
                                            || low.contains("key invalid");
                                        let is_slug_err = (low.contains("404")
                                            || low.contains("410")
                                            || low.contains("not found")
                                            || low.contains("gone")
                                            || low.contains("retired"))
                                            && !is_auth_err;

                                        if active_tid.is_some()
                                            && is_slug_err
                                            && ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new(
                                                            "Switch to Llama 3.3 70B & Retry",
                                                        )
                                                        .small()
                                                        .strong()
                                                        .color(palette.ink),
                                                    )
                                                    .fill(palette.surface)
                                                    .stroke(egui::Stroke::new(1.0_f32, palette.border))
                                                    .corner_radius(egui::CornerRadius::same(7)),
                                                )
                                                .clicked()
                                        {
                                            do_fallback_llama = true;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Use Local Engine")
                                                        .small()
                                                        .color(palette.teal_fg),
                                                )
                                                .fill(palette.surface)
                                                .stroke(egui::Stroke::new(1.0_f32, palette.border))
                                                .corner_radius(egui::CornerRadius::same(7)),
                                            )
                                            .on_hover_text("Switch immediately to built-in offline Rust BM25 engine")
                                            .clicked()
                                        {
                                            do_switch_local = true;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Open Keys & PIN Vault")
                                                        .small()
                                                        .color(palette.ink),
                                                )
                                                .fill(palette.surface)
                                                .stroke(egui::Stroke::new(1.0_f32, palette.border))
                                                .corner_radius(egui::CornerRadius::same(7)),
                                            )
                                            .clicked()
                                        {
                                            do_open_vault = true;
                                        }
                                    });
                                }
                            });
                        });
                    });
            });
            ui.add_space(6.0);

            if do_dismiss {
                self.mission_error = None;
            } else if do_retry {
                self.mission_error = None;
                if let Some(tid) = active_tid {
                    self.retry_last_user_prompt(&tid);
                }
            } else if do_fallback_llama {
                self.mission_error = None;
                if let Some(tid) = active_tid {
                    self.switch_to_nvidia_fallback_and_retry(&tid);
                }
            } else if do_switch_local {
                if let Some(pos) = self
                    .routes
                    .iter()
                    .position(|r| r.id == "castforge-local")
                    .or_else(|| self.routes.iter().position(|r| r.provider == ProviderId::OllamaUrl))
                {
                    self.selected_route_idx = pos;
                    self.custom_model_slug.clear();
                    self.mission_error = None;
                    self.set_notice(
                        format!("Switched to local route: {}", self.routes[pos].display_name),
                        false,
                    );
                    if let Some(tid) = active_tid {
                        self.retry_last_user_prompt(&tid);
                    }
                }
            } else if do_open_vault {
                self.mission_error = None;
                self.customize_tab = CustomizeTab::ModelsVault;
                self.navigate_to(PrimaryView::Customize);
            }
        }

        // 3. Aesthetic Safe-Mode Untrusted Workspace Box (only shown when repo automation/MCP/hook risks exist)
        if self.workspace_root.is_some()
            && !self.workspace_trusted
            && !self.trust_banner_dismissed
            && !self.workspace_trust_report.findings.is_empty()
        {
            let risk_count = self.workspace_trust_report.findings.len();
            let summary = if risk_count > 0 {
                format!(
                    "Untrusted folder ({} repo automation/config risk{} paused until trusted)",
                    risk_count,
                    if risk_count == 1 { "" } else { "s" }
                )
            } else {
                "Untrusted folder (MCP servers, repo shell hooks, and background workflows paused)"
                    .to_string()
            };
            flex_centered_container(ui, box_max_w, |ui| {
                egui::Frame::new()
                    .fill(palette.surface)
                    .stroke(egui::Stroke::new(1.0_f32, palette.amber_fg))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui
                                .small_button("Stay Safe")
                                .on_hover_text("Dismiss this banner and keep background automation, hooks, and MCP servers paused.")
                                .clicked()
                            {
                                self.trust_banner_dismissed = true;
                            }
                            if ui
                                .small_button("Inspect Risks")
                                .on_hover_text("Review detected scripts, config files, and trust findings in Safety Guard.")
                                .clicked()
                            {
                                self.customize_tab = CustomizeTab::SafetyGuard;
                                self.navigate_to(PrimaryView::Customize);
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Trust Folder")
                                            .small()
                                            .strong()
                                            .color(palette.canvas),
                                    )
                                    .fill(palette.accent)
                                    .corner_radius(egui::CornerRadius::same(6)),
                                )
                                .on_hover_text("Trust this repository to allow MCP connectors, webhook triggers, and automated tasks.")
                                .clicked()
                            {
                                self.trust_active_workspace();
                            }

                            let left_w = (ui.available_width() - 8.0).max(100.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(left_w, 22.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (ic_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(18.0, 18.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        ic_rect.center(),
                                        15.5,
                                        StudioIcon::ShieldAlert,
                                        palette.amber_fg,
                                        palette.is_dark,
                                    );
                                    egui::Frame::new()
                                        .fill(palette.amber_bg)
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .inner_margin(egui::Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new("SAFE MODE")
                                                    .size(10.5)
                                                    .strong()
                                                    .monospace()
                                                    .color(palette.amber_fg),
                                            );
                                        });
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(summary)
                                                .size(12.2)
                                                .color(palette.ink),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text("Safe Mode active: Repo automations, MCP connectors, and unconfirmed shell commands are paused until explicitly trusted.");
                                },
                            );
                        });
                    });
            });
            ui.add_space(6.0);
        }
    }

    fn render_responsive_drop_overlay(
        &self,
        ctx: &egui::Context,
        palette: ThemePalette,
        layout: ResponsiveLayout,
    ) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let screen = ctx.screen_rect();
        let backdrop = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("cf_drop_backdrop"),
        ));
        backdrop.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(125));

        let card_w = layout.modal_width(420.0);
        egui::Area::new(egui::Id::new("cf_drop_overlay_area"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.allocate_ui(egui::vec2(card_w, 0.0), |ui| {
                    egui::Frame::new()
                        .fill(palette.surface)
                        .stroke(egui::Stroke::new(2.0_f32, palette.accent))
                        .corner_radius(egui::CornerRadius::same(16))
                        .inner_margin(egui::Margin::symmetric(20, 18))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (ic1, _) = ui.allocate_exact_size(
                                        egui::vec2(22.0, 22.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        ic1.center(),
                                        18.0,
                                        StudioIcon::FileTeal,
                                        palette.teal_fg,
                                        palette.is_dark,
                                    );
                                    let (ic2, _) = ui.allocate_exact_size(
                                        egui::vec2(22.0, 22.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        ic2.center(),
                                        18.0,
                                        StudioIcon::Sparkle,
                                        palette.accent,
                                        palette.is_dark,
                                    );
                                    ui.label(
                                        egui::RichText::new("Drop Files or Screenshots to Attach")
                                            .size(15.0)
                                            .strong()
                                            .color(palette.ink),
                                    );
                                });
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(
                                        "Images & code files will be added directly to the AI message context",
                                    )
                                    .size(12.2)
                                    .color(palette.ink_muted),
                                );
                            });
                        });
                });
            });
    }
}

impl eframe::App for CastforgeNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events(ctx);

        let pty_surface_focused =
            ctx.memory(|m| m.has_focus(egui::Id::new("cf_pty_surface")));

        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::K)) {
            self.search_modal_open = !self.search_modal_open;
            if self.search_modal_open {
                self.search_focus_requested = true;
                self.search_selected_idx = 0;
            }
        }
        if !pty_surface_focused
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab))
        {
            self.permission_mode = match self.permission_mode {
                PermissionMode::Plan => PermissionMode::Ask,
                PermissionMode::Ask => PermissionMode::Auto,
                PermissionMode::Auto => PermissionMode::Plan,
            };
        }
        if !pty_surface_focused
            && self.is_running_mission
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.cancel_active_mission();
        }

        self.handle_dropped_files(ctx);

        // Auto-dismiss non-error notices after 5 seconds so they never clutter the canvas
        if let Some((_, is_err)) = &self.app_notice {
            if !*is_err {
                if let Some(t) = self.app_notice_at {
                    if t.elapsed().as_secs() >= 5 {
                        self.app_notice = None;
                        self.app_notice_at = None;
                    }
                } else {
                    self.app_notice_at = Some(Instant::now());
                }
            }
        }

        let palette = ThemePalette::for_mode(self.theme_mode);
        let screen = ctx.screen_rect();
        let dpi_scale = ctx.pixels_per_point();

        // On compact viewports (<860px), prevent Sidebar + Right Workbench from crushing the workspace
        if screen.width() < 860.0 && self.rail_open && self.drawer_open {
            self.rail_open = false;
        }

        // Compute DPI-aware relative ratios for Sidebar, Workbench, and Central Workspace
        let layout = ResponsiveLayout::compute_with_dpi(
            screen.width(),
            screen.height(),
            dpi_scale,
            self.rail_open,
            self.drawer_open,
        );

        // Coordinated responsive flex shell: relative-sized left rail, top chrome, right workbench, central workspace
        self.render_left_rail(ctx, palette, layout);
        self.render_top_chrome(ctx, palette, layout);
        self.render_right_workbench_drawer(ctx, palette, layout);

        let view = self.primary_view.clone();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette.canvas)
                    .inner_margin(egui::Margin::symmetric(
                        layout.outer_margin_x,
                        layout.outer_margin_y,
                    )),
            )
            .show(ctx, |ui| {
                allocate_relative_pane(ui, 1.0, 1.0, |ui| {
                    self.render_workspace_status_and_error_boxes(ui, palette, layout);

                    let body_avail = ui.available_size();
                    ui.allocate_ui(body_avail, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(body_avail.x);
                            match view {
                                PrimaryView::Home => self.render_home_view(ui, palette),
                                PrimaryView::Thread(tid) => {
                                    self.render_thread_view(ui, palette, tid)
                                }
                                PrimaryView::Projects => self.render_projects_view(ui, palette),
                                PrimaryView::Scheduled => self.render_scheduled_view(ui, palette),
                                PrimaryView::Benchmarks => {
                                    self.render_benchmarks_view(ui, palette)
                                }
                                PrimaryView::Customize => self.render_customize_view(ui, palette),
                            }
                        });
                    });
                });
            });

        self.render_responsive_drop_overlay(ctx, palette, layout);
        self.render_search_modal(ctx, palette, layout);
        self.render_clone_modal(ctx, palette, layout);
        self.render_pin_unlock_modal(ctx, palette, layout);

        let cur_pty_seq = self
            .pty_session
            .as_ref()
            .map(|p| p.output_sequence())
            .unwrap_or(0);
        let pty_active_output = self.drawer_open
            && self.drawer_tab == DrawerTab::Terminal
            && cur_pty_seq != self.last_pty_seq;
        self.last_pty_seq = cur_pty_seq;

        if pty_active_output
            || self.is_running_mission
            || self.is_running_workflow
            || self.is_indexing
            || self.is_running_diagnostics
            || self.is_probing_mcp
            || self.is_running_benchmarks
            || self.is_loading_workspace
            || self.is_cloning_repo
            || self.is_pinging_model
            || self.is_scanning_local
            || self.is_scanning_cloud
        {
            ctx.request_repaint_after(Duration::from_millis(160));
        } else if self.drawer_open && self.drawer_tab == DrawerTab::Terminal {
            ctx.request_repaint_after(Duration::from_millis(350));
        } else if self.pin_lockout_until.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        } else if self.live_daemon_enabled
            && self.workspace_root.is_some()
            && self
                .workflows
                .iter()
                .any(|w| w.enabled && !matches!(w.trigger, WorkflowTriggerKind::ManualOnly))
        {
            ctx.request_repaint_after(Duration::from_secs(15));
        }
    }
}

pub(super) fn render_centered_column(
    ui: &mut egui::Ui,
    max_w: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    flex_centered_container(ui, max_w, add_contents);
}

fn summarize_trace_steps(steps: &[AgentTraceStep]) -> String {
    let mut reads = 0usize;
    let mut searches = 0usize;
    let mut edits = 0usize;
    let mut shells = 0usize;
    for s in steps {
        match s.tool.as_str() {
            "read_file_lines" | "list_workspace_files" | "outline_file" => reads += 1,
            "grep_files" | "search_repo" | "find_symbol" | "glob_files" | "web_fetch" => {
                searches += 1
            }
            "edit_file" | "edit_lines" | "create_file" | "delete_file" => edits += 1,
            "run_command" | "run_diagnostics" => shells += 1,
            _ => {}
        }
    }
    let mut parts = Vec::new();
    if reads > 0 {
        parts.push(format!(
            "Read {} file{}",
            reads,
            if reads == 1 { "" } else { "s" }
        ));
    }
    if searches > 0 {
        parts.push(format!(
            "searched repo ({}x)",
            searches
        ));
    }
    if edits > 0 {
        parts.push(format!(
            "edited {} file{}",
            edits,
            if edits == 1 { "" } else { "s" }
        ));
    }
    if shells > 0 {
        parts.push(format!(
            "ran {} check{}",
            shells,
            if shells == 1 { "" } else { "s" }
        ));
    }
    if parts.is_empty() {
        format!("Executed {} tool step(s)  ›", steps.len())
    } else {
        format!("{}  ›", parts.join(", "))
    }
}

fn diff_counts_for_path(files: &[WorkspaceFile], path: &str) -> (usize, usize) {
    let Some(f) = files.iter().find(|f| f.relative_path == path) else {
        return (0, 0);
    };
    let mut added = 0usize;
    let mut removed = 0usize;
    for hunk in compute_diff_hunks(&f.original_content, &f.content) {
        for line in hunk.lines {
            match line.kind {
                HunkLineKind::Added => added += 1,
                HunkLineKind::Removed => removed += 1,
                HunkLineKind::Context => {}
            }
        }
    }
    (added, removed)
}

fn tool_category_badge(tool: &str, status: &str, p: ThemePalette) -> (&'static str, egui::Color32) {
    if status == "error" || status == "blocked" {
        return ("ERR", p.red_fg);
    }
    if tool.starts_with("hook_") {
        return ("HOOK", p.amber_fg);
    }
    match tool {
        "read_file_lines" | "list_workspace_files" | "outline_file" => ("READ", p.blue_fg),
        "grep_files" | "search_repo" | "find_symbol" | "glob_files" | "web_fetch" => {
            ("SEARCH", p.blue_fg)
        }
        "edit_file" | "edit_lines" | "create_file" | "delete_file" => ("EDIT", p.green_fg),
        "run_command" => ("SHELL", p.amber_fg),
        "todo_write" => ("TODO", p.accent),
        "run_diagnostics" => ("DIAG", p.green_fg),
        _ => ("TOOL", p.ink_muted),
    }
}

const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/plan ", "Read-only architecture inspection plan before editing"),
    ("/swarm ", "Parallel multi-worktree specialist coding swarm"),
    ("/search ", "Search repository content grep, symbols & threads (Ctrl+K)"),
    ("/init", "Scan repo & generate tailored AGENTS.md contract"),
    ("/compact", "Compact active session conversation context"),
    ("/clear", "Start a fresh agent session"),
    ("/test", "Run workspace test suite in integrated terminal"),
    ("/check", "Run real multi-language compiler diagnostics"),
    ("/diff", "Open live file diff & hunk review drawer"),
    ("/undo", "Rollback workspace to latest checkpoint"),
    ("/model ", "Set custom model slug override (e.g. /model meta/llama-3.3-70b-instruct)"),
    ("/keys", "Open NVIDIA NIM & 4-Digit PIN Credential Vault"),
    ("/workflows", "Open Make/Integromat DAG Workflow Automations"),
    ("/bench", "Run deterministic Investor Evaluation Suite"),
];

fn extract_active_at_query(input: &str) -> Option<&str> {
    if input.ends_with(char::is_whitespace) {
        return None;
    }
    let last_token = input.split_whitespace().last()?;
    last_token.strip_prefix('@')
}

fn parse_search_path_and_line(raw: &str) -> (String, Option<usize>) {
    let mut parts = raw.splitn(3, ':');
    let p = parts.next().unwrap_or("").trim().to_string();
    let ln = parts.next().and_then(|s| s.trim().parse::<usize>().ok());
    (p, ln)
}

fn compact_model_label(display_name: &str, model_slug: &str) -> String {
    let cleaned_display = display_name
        .split(" (")
        .next()
        .unwrap_or(display_name)
        .trim();
    let raw = if !cleaned_display.is_empty() {
        cleaned_display
    } else if !model_slug.trim().is_empty() {
        model_slug.rsplit('/').next().unwrap_or(model_slug)
    } else {
        "Castforge Local Engine"
    };
    if raw.len() > 26 {
        format!("{}…", &raw[..25])
    } else {
        raw.to_string()
    }
}

fn rail_nav_item_icon(
    ui: &mut egui::Ui,
    icon: StudioIcon,
    label: &str,
    active: bool,
    p: ThemePalette,
) -> bool {
    let row_id = ui.id().with(("cf_rail_nav", label));
    let mut prepared = egui::Frame::new()
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .begin(ui);
    {
        let content_ui = &mut prepared.content_ui;
        content_ui.set_width(content_ui.available_width());
        content_ui.set_min_height(20.0);
        content_ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (ic_rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 18.0), egui::Sense::hover());
            paint_icon(
                ui.painter(),
                ic_rect.center(),
                15.0,
                icon,
                p.ink_muted,
                p.is_dark,
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(label)
                        .size(13.0)
                        .color(if active { p.ink } else { p.ink_muted }),
                )
                .truncate()
                .selectable(false),
            );
        });
    }
    let space = prepared.allocate_space(ui);
    let resp = ui.interact(space.rect, row_id, egui::Sense::click());
    prepared.frame.fill = if active {
        p.active_row
    } else if resp.hovered() {
        p.surface_subtle
    } else {
        egui::Color32::TRANSPARENT
    };
    prepared.paint(ui);
    resp.clicked()
}

fn rail_project_row(
    ui: &mut egui::Ui,
    icon: StudioIcon,
    label: &str,
    age: &str,
    active: bool,
    p: ThemePalette,
) -> bool {
    let row_id = ui.id().with(("cf_rail_proj", label, age));
    let mut prepared = egui::Frame::new()
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .begin(ui);
    {
        let content_ui = &mut prepared.content_ui;
        let row_w = content_ui.available_width().max(40.0);
        content_ui.set_width(row_w);
        content_ui.allocate_ui_with_layout(
            egui::vec2(row_w, 20.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(age)
                        .size(11.5)
                        .color(p.ink_muted),
                );
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (ic_rect, _) =
                        ui.allocate_exact_size(egui::vec2(16.0, 18.0), egui::Sense::hover());
                    paint_icon(ui.painter(), ic_rect.center(), 14.0, icon, p.ink, p.is_dark);
                    ui.add(
                        egui::Label::new(egui::RichText::new(label).size(12.8).color(p.ink))
                            .truncate()
                            .selectable(false),
                    );
                });
            },
        );
    }
    let space = prepared.allocate_space(ui);
    let resp = ui.interact(space.rect, row_id, egui::Sense::click());
    prepared.frame.fill = if active {
        p.active_row
    } else if resp.hovered() {
        p.surface_subtle
    } else {
        egui::Color32::TRANSPARENT
    };
    prepared.paint(ui);
    resp.clicked()
}

fn rail_thread_row(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    selected: bool,
    pinned: bool,
    dot_color: egui::Color32,
    p: ThemePalette,
) -> (bool, bool, bool) {
    let mut clicked = false;
    let mut pin_clicked = false;
    let mut del_clicked = false;

    let hover_mem_id = ui.id().with(("cf_t_hov", id));
    let was_hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(hover_mem_id).unwrap_or(false));

    let mut prepared = egui::Frame::new()
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .begin(ui);
    {
        let content_ui = &mut prepared.content_ui;
        let row_w = content_ui.available_width().max(40.0);
        content_ui.set_width(row_w);
        content_ui.allocate_ui_with_layout(
            egui::vec2(row_w, 22.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;

            if was_hovered {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("×").size(12.5).color(p.ink_muted))
                            .frame(false)
                            .min_size(egui::vec2(22.0, 22.0)),
                    )
                    .on_hover_text("Delete thread")
                    .clicked()
                {
                    del_clicked = true;
                }
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(if pinned { "★" } else { "☆" })
                                .size(11.5)
                                .color(if pinned { p.blue_fg } else { p.ink_muted }),
                        )
                        .frame(false)
                        .min_size(egui::vec2(22.0, 22.0)),
                    )
                    .on_hover_text(if pinned { "Unpin thread" } else { "Pin thread" })
                    .clicked()
                {
                    pin_clicked = true;
                }
            } else if pinned {
                let (cl_rect, _) =
                    ui.allocate_exact_size(egui::vec2(16.0, 18.0), egui::Sense::hover());
                paint_icon(
                    ui.painter(),
                    cl_rect.center(),
                    13.0,
                    StudioIcon::Cloud,
                    p.ink_muted,
                    p.is_dark,
                );
            }

            // Remaining flex space acts as the primary clickable thread target
            let flex_w = ui.available_width().max(40.0);
            let main_resp = ui
                .allocate_ui_with_layout(
                    egui::vec2(flex_w, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(12.0, 18.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 2.6, dot_color);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title).size(12.6).color(
                                    if selected || was_hovered {
                                        p.ink
                                    } else {
                                        p.ink_muted
                                    },
                                ),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    },
                )
                .response
                .interact(egui::Sense::click());
            if main_resp.clicked() && !pin_clicked && !del_clicked {
                clicked = true;
            }
        });
    }

    let space = prepared.allocate_space(ui);
    let is_hovered = ui.rect_contains_pointer(space.rect);
    ui.ctx()
        .data_mut(|d| d.insert_temp(hover_mem_id, is_hovered));
    prepared.frame.fill = if selected {
        p.active_row
    } else if is_hovered {
        p.surface_subtle
    } else {
        egui::Color32::TRANSPARENT
    };
    prepared.paint(ui);
    (clicked, pin_clicked, del_clicked)
}

fn render_topology_band(
    ui: &mut egui::Ui,
    spec: TopologyLayoutSpec,
    label: &str,
    p: ThemePalette,
    body: impl FnOnce(&mut egui::Ui),
) {
    if spec.inline_labels {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.allocate_ui_with_layout(
                egui::vec2(spec.label_width, 28.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(egui::RichText::new(label).size(12.5).color(p.ink_muted));
                },
            );
            let band_w = ui.available_width().max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(band_w, 0.0),
                egui::Layout::top_down_justified(egui::Align::Min),
                |ui| {
                    ui.set_width(band_w);
                    body(ui);
                },
            );
        });
    } else {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(label).size(12.0).color(p.ink_muted));
            ui.add_space(4.0);
            body(ui);
        });
    }
}

/// Responsive Flex Coordinator Topology: Teammates -> Coordinators -> Agents -> Shared context
fn render_coordinator_topology_panel(
    ui: &mut egui::Ui,
    sessions: &[SessionThread],
    p: ThemePalette,
) {
    let dot_col = if p.is_dark {
        egui::Color32::from_rgb(82, 82, 91)
    } else {
        egui::Color32::from_rgb(196, 196, 192)
    };

    egui::Frame::new()
        .fill(p.surface)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let spec = ResponsiveLayout::topology_layout_spec(ui.available_width());

            let mut groups: [Vec<(String, String)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            for (i, s) in sessions.iter().take(9).enumerate() {
                groups[i % 3].push((s.title.clone(), s.status.clone()));
            }
            for g in 0..3 {
                while groups[g].len() < 1 {
                    groups[g].push(("Idle — ready for task".to_string(), "idle".to_string()));
                }
            }

            let teammates: [(&str, egui::Color32); 3] = [
                ("Engineer", egui::Color32::from_rgb(51, 65, 85)),
                ("Designer", egui::Color32::from_rgb(110, 86, 207)),
                ("PM", egui::Color32::from_rgb(43, 138, 87)),
            ];

            let render_connectors = |ui: &mut egui::Ui, signals: [Option<f32>; 3]| {
                if spec.columns == 3 {
                    let render_band = |ui: &mut egui::Ui| {
                        ui.columns(3, |cols| {
                            for (idx, sig) in signals.iter().enumerate() {
                                let col_w = cols[idx].available_width().max(24.0);
                                cols[idx].allocate_ui(egui::vec2(col_w, 20.0), |col_ui| {
                                    let (rect, _) = col_ui.allocate_exact_size(
                                        egui::vec2(col_w, 20.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_dotted_vertical(
                                        col_ui.painter(),
                                        rect.center().x,
                                        rect.min.y + 2.0,
                                        rect.max.y - 2.0,
                                        dot_col,
                                        *sig,
                                    );
                                });
                            }
                        });
                    };
                    if spec.inline_labels {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.add_space(spec.label_width);
                            let band_w = ui.available_width().max(120.0);
                            ui.allocate_ui(egui::vec2(band_w, 20.0), |ui| {
                                render_band(ui);
                            });
                        });
                    } else {
                        render_band(ui);
                    }
                } else {
                    ui.add_space(8.0);
                }
            };

            // Row 1: Teammates
            render_topology_band(ui, spec, "Teammates", p, |ui| {
                let draw_card = |ui: &mut egui::Ui, role: &str, badge_col: egui::Color32| {
                    egui::Frame::new()
                        .fill(p.surface)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (av_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(22.0, 22.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter()
                                    .circle_filled(av_rect.center(), 10.5, badge_col);
                                ui.painter().text(
                                    av_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    &role[..1],
                                    egui::FontId::proportional(11.0),
                                    egui::Color32::WHITE,
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(role)
                                            .size(13.0)
                                            .strong()
                                            .color(p.ink),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                };
                if spec.columns == 3 {
                    ui.columns(3, |cols| {
                        for (idx, (role, badge_col)) in teammates.iter().enumerate() {
                            draw_card(&mut cols[idx], role, *badge_col);
                        }
                    });
                } else {
                    ui.vertical(|ui| {
                        for (idx, (role, badge_col)) in teammates.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(6.0);
                            }
                            draw_card(ui, role, *badge_col);
                        }
                    });
                }
            });

            render_connectors(ui, [None, None, None]);

            // Row 2: Coordinators
            render_topology_band(ui, spec, "Coordinators", p, |ui| {
                let draw_coord = |ui: &mut egui::Ui| {
                    egui::Frame::new()
                        .fill(p.surface_subtle)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new("Coordinator")
                                        .size(13.0)
                                        .color(p.ink),
                                );
                            });
                        });
                };
                if spec.columns == 3 {
                    ui.columns(3, |cols| {
                        for col in cols.iter_mut() {
                            draw_coord(col);
                        }
                    });
                } else {
                    draw_coord(ui);
                }
            });

            render_connectors(ui, [None, Some(0.82), Some(0.86)]);

            // Row 3: Agents
            render_topology_band(ui, spec, "Agents", p, |ui| {
                let draw_group = |ui: &mut egui::Ui, items: &[(String, String)]| {
                    egui::Frame::new()
                        .fill(p.surface_subtle)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .corner_radius(egui::CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                for (title, status) in items {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let (cl_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(14.0, 16.0),
                                                egui::Sense::hover(),
                                            );
                                            paint_icon(
                                                ui.painter(),
                                                cl_rect.center(),
                                                12.0,
                                                StudioIcon::Cloud,
                                                p.ink_muted,
                                                p.is_dark,
                                            );
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    let (dot_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(10.0, 16.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    if status == "running" {
                                                        ui.painter().circle_stroke(
                                                            dot_rect.center(),
                                                            3.8,
                                                            egui::Stroke::new(1.5_f32, p.ink_muted),
                                                        );
                                                    } else {
                                                        let dc = if status == "review_ready" {
                                                            p.blue_fg
                                                        } else {
                                                            dot_col
                                                        };
                                                        ui.painter().circle_filled(
                                                            dot_rect.center(),
                                                            2.5,
                                                            dc,
                                                        );
                                                    }
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(title)
                                                                .size(11.8)
                                                                .color(p.ink),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                }
                            });
                        });
                };

                if spec.columns == 3 {
                    ui.columns(3, |cols| {
                        for g in 0..3 {
                            draw_group(&mut cols[g], &groups[g]);
                        }
                    });
                } else {
                    ui.vertical(|ui| {
                        for g in 0..3 {
                            if g > 0 {
                                ui.add_space(6.0);
                            }
                            draw_group(ui, &groups[g]);
                        }
                    });
                }
            });

            render_connectors(ui, [Some(0.84), Some(0.55), None]);

            // Row 4: Shared context flex grid (6 cols wide, 3 cols medium, 2 cols compact)
            render_topology_band(ui, spec, "Shared context", p, |ui| {
                let items = ["Plans", "Docs", "Designs", "Tasks", "Skills", "Memories"];
                egui::Frame::new()
                    .fill(p.surface_subtle)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let per_row = spec.shared_ctx_cols.max(2);
                        for (row_idx, chunk) in items.chunks(per_row).enumerate() {
                            if row_idx > 0 {
                                ui.add_space(6.0);
                            }
                            ui.columns(chunk.len(), |cols| {
                                for (idx, label) in chunk.iter().enumerate() {
                                    egui::Frame::new()
                                        .fill(p.surface)
                                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                                        .corner_radius(egui::CornerRadius::same(8))
                                        .inner_margin(egui::Margin::symmetric(4, 7))
                                        .show(&mut cols[idx], |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.vertical_centered(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(*label)
                                                            .size(12.0)
                                                            .color(p.ink),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                        });
                                }
                            });
                        }
                    });
            });
        });
}

