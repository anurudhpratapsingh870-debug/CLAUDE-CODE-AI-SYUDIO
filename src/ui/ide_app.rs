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
use crate::engine::mcp_client::{load_mcp_config, probe_all_mcp_servers, McpServerStatus};
use crate::engine::pty_terminal::PersistentPtySession;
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
use crate::ui::markdown_view::{render_inline_diff_preview, render_markdown_message};
use crate::ui::theme::{apply_workbench_theme, install_system_fonts, ThemePalette};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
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
    AgentsMd,
    Hooks,
    Mcp,
    ModelsVault,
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
    MissionTrace(AgentTraceStep),
    AgentTodosUpdated(Vec<AgentTodoItem>),
    LiveFileEdited(AutonomousFileEdit),
    AgentApprovalRequested(PendingAgentApproval),
    AgentPartialText(String),
    AgentStreamDelta(StreamDelta),
    AgentContextTokens(u64),
    LocalModelsDiscovered(Vec<ModelRoute>),
    CloudModelsDiscovered(Vec<ModelRoute>),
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
    ModelPingDone(Result<String, String>),
    BenchmarksDone(InvestorBenchmarkScorecard),
    CloneDone(Result<PathBuf, String>),
}

/// Castforge — 100% Pure Rust Agentic Coding & Workflow Automation Platform
/// (Claude Code + OpenAI Codex + OpenCode + Make/Integromat Desktop Experience).
pub struct CastforgeNativeApp {
    pub(super) tokio_handle: Handle,
    pub(super) tray: WindowsTrayHandle,
    pub(super) renderer_label: &'static str,

    // Persisted User Preferences
    pub(super) prefs: AppPreferences,

    // Appearance & Navigation
    pub(super) theme_mode: ThemeMode,
    pub(super) rail_open: bool,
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

    // Active Workspace (None when launched from Windows install/System32 with no saved project)
    pub(super) workspace_root: Option<PathBuf>,
    pub(super) is_loading_workspace: bool,
    pub(super) branch: String,
    pub(super) files: Vec<WorkspaceFile>,
    pub(super) file_filter_query: String,
    pub(super) worktrees: Vec<GitWorktreeInfo>,
    pub(super) active_diff_file_idx: Option<usize>,
    pub(super) active_preview_file_idx: Option<usize>,
    pub(super) preview_highlight_line: Option<usize>,
    pub(super) scroll_preview_to_highlight: bool,
    pub(super) editing_preview_file: bool,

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
    pub(super) slash_selected_idx: usize,
    pub(super) at_selected_idx: usize,
    pub(super) permission_mode: PermissionMode,
    pub(super) effort: ReasoningEffort,
    pub(super) enable_web_grounding: bool,
    pub(super) is_running_mission: bool,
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
            drawer_open: false,
            drawer_tab: DrawerTab::Diff,
            customize_tab: CustomizeTab::ModelsVault,
            search_modal_open: false,
            search_focus_requested: false,
            search_modal_query: String::new(),
            search_modal_tab: 0,
            search_selected_idx: 0,
            app_notice: None,
            workspace_root: initial_workspace.clone(),
            is_loading_workspace: initial_workspace.is_some(),
            branch: "-".to_string(),
            files: Vec::new(),
            file_filter_query: String::new(),
            worktrees: Vec::new(),
            active_diff_file_idx: None,
            active_preview_file_idx: None,
            preview_highlight_line: None,
            scroll_preview_to_highlight: false,
            editing_preview_file: false,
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
            slash_selected_idx: 0,
            at_selected_idx: 0,
            permission_mode: PermissionMode::Ask,
            effort: ReasoningEffort::Medium,
            enable_web_grounding: false,
            is_running_mission: false,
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
        if route.provider == ProviderId::OllamaUrl {
            return true;
        }
        self.vault_statuses
            .iter()
            .any(|v| v.provider == route.provider && v.configured)
            || route_has_credentials(route)
    }

    pub(super) fn pick_and_attach_image(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images (PNG, JPEG, WebP)", &["png", "jpg", "jpeg", "webp"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                if bytes.len() > 8 * 1024 * 1024 {
                    self.app_notice = Some((
                        "Image exceeds 8 MB limit; choose a smaller screenshot or crop it.".to_string(),
                        true,
                    ));
                    return;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let mime_type = match ext.as_str() {
                    "jpg" | "jpeg" => "image/jpeg",
                    "webp" => "image/webp",
                    _ => "image/png",
                }
                .to_string();
                let label = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "screenshot.png".to_string());
                self.composer_image_attachments.push(ImageAttachment {
                    label,
                    mime_type,
                    base64_data: BASE64_STANDARD.encode(&bytes),
                });
            }
            Err(e) => {
                self.app_notice = Some((format!("Could not read image: {}", e), true));
            }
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
        for mut req in self.pending_agent_approvals.drain(..) {
            if let Some(tx) = req.responder.take() {
                let _ = tx.send(ApprovalDecision::Deny);
            }
        }
        self.app_notice = Some(("Stopping active agent run cleanly...".to_string(), false));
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
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace(step));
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

    pub(super) fn reload_workspace(&mut self, new_root: PathBuf) {
        self.workspace_root = Some(new_root.clone());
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
        self.trigger_mcp_probe();
    }

    pub(super) fn restart_pty(&mut self) {
        if let Some(mut old) = self.pty_session.take() {
            old.terminate();
        }
        let Some(root) = self.workspace_root.clone() else {
            self.pty_status_notice = Some("Open a project folder to start a shell.".to_string());
            return;
        };
        let (rows, cols) = self.pty_last_size;
        let use_wsl = self.pty_use_wsl;
        let tx = self.bg_tx.clone();
        self.pty_status_notice = Some("Starting persistent ConPTY shell...".to_string());
        self.tokio_handle.spawn_blocking(move || {
            match PersistentPtySession::spawn(&root, rows, cols, use_wsl) {
                Ok(session) => {
                    let _ = tx.send(BgEvent::PtySpawned {
                        root,
                        session: Some(session),
                        notice: "Persistent shell active.".to_string(),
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
        if raw.is_empty() || self.is_running_mission {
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
                        self.app_notice = Some((format!("Generated {}", p.display()), false));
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
                content: raw.clone(),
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

        let context_prompt = self
            .sessions
            .iter()
            .find(|s| s.id == thread_id)
            .map(|t| {
                if t.messages.len() <= 1 {
                    effective_prompt.clone()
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
                        effective_prompt
                    )
                }
            })
            .unwrap_or_else(|| effective_prompt.clone());

        self.composer_input.clear();
        let attached_images = std::mem::take(&mut self.composer_image_attachments);
        self.mission_error = None;
        self.live_trace.clear();
        self.live_todos.clear();
        self.live_partial_texts.clear();
        self.live_streaming_text.clear();
        self.live_streaming_reasoning.clear();
        self.context_tokens_used = 0;
        self.pending_agent_approvals.clear();
        self.is_running_mission = true;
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
        self.tokio_handle.spawn(async move {
            while let Some(step) = trace_rx.recv().await {
                let _ = bg_tx_trace.send(BgEvent::MissionTrace(step));
            }
        });

        let (approval_tx, mut approval_rx) = mpsc::unbounded_channel();
        let bg_tx_apr = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(req) = approval_rx.recv().await {
                let _ = bg_tx_apr.send(BgEvent::AgentApprovalRequested(req));
            }
        });

        let (todo_tx, mut todo_rx) = mpsc::unbounded_channel();
        let bg_tx_todo = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(todos) = todo_rx.recv().await {
                let _ = bg_tx_todo.send(BgEvent::AgentTodosUpdated(todos));
            }
        });

        let (edit_tx, mut edit_rx) = mpsc::unbounded_channel();
        let bg_tx_edit = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(edit) = edit_rx.recv().await {
                let _ = bg_tx_edit.send(BgEvent::LiveFileEdited(edit));
            }
        });

        let (partial_tx, mut partial_rx) = mpsc::unbounded_channel();
        let bg_tx_partial = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(txt) = partial_rx.recv().await {
                let _ = bg_tx_partial.send(BgEvent::AgentPartialText(txt));
            }
        });

        let (stream_tx, mut stream_rx) = mpsc::unbounded_channel();
        let bg_tx_stream = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(delta) = stream_rx.recv().await {
                let _ = bg_tx_stream.send(BgEvent::AgentStreamDelta(delta));
            }
        });

        let (ctx_tx, mut ctx_rx) = mpsc::unbounded_channel();
        let bg_tx_ctx = bg_tx.clone();
        self.tokio_handle.spawn(async move {
            while let Some(tokens) = ctx_rx.recv().await {
                let _ = bg_tx_ctx.send(BgEvent::AgentContextTokens(tokens));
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
            let _ = bg_tx.send(BgEvent::MissionDone { thread_id, result });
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
            self.pty_status_notice =
                Some("Shell not active — click Restart Shell.".to_string());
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
                        if self.workflows.iter().any(|w| {
                            w.enabled
                                && matches!(w.trigger, WorkflowTriggerKind::LocalWebhook { .. })
                        }) {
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
                    if self.workspace_root.as_ref() == Some(&root) {
                        self.pty_session = session;
                        self.pty_status_notice = Some(notice);
                    }
                }
                BgEvent::VaultStatusesLoaded(statuses) => {
                    self.vault_statuses = statuses;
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
                BgEvent::MissionTrace(step) => {
                    if step.turn > 0 {
                        // Separate turn streaming buffer cleanly when tool execution starts
                        if !self.live_streaming_text.is_empty()
                            && !self.live_streaming_text.ends_with("\n\n")
                        {
                            self.live_streaming_text.push_str("\n\n");
                        }
                    }
                    self.live_trace.push(step);
                }
                BgEvent::AgentTodosUpdated(todos) => {
                    self.live_todos = todos;
                }
                BgEvent::LiveFileEdited(edit) => {
                    apply_edits_preserving_baseline(&mut self.files, std::slice::from_ref(&edit));
                    if self.active_diff_file_idx.is_none() {
                        self.active_diff_file_idx =
                            self.files.iter().position(|f| f.relative_path == edit.path);
                    }
                }
                BgEvent::AgentApprovalRequested(req) => {
                    self.pending_agent_approvals.push(req);
                }
                BgEvent::AgentPartialText(txt) => {
                    self.live_partial_texts.push(txt);
                    if self.live_partial_texts.len() > 6 {
                        self.live_partial_texts.remove(0);
                    }
                }
                BgEvent::AgentStreamDelta(delta) => match delta {
                    StreamDelta::Text(chunk) => {
                        self.live_streaming_text.push_str(&chunk);
                    }
                    StreamDelta::Reasoning(chunk) => {
                        self.live_streaming_reasoning.push_str(&chunk);
                    }
                },
                BgEvent::AgentContextTokens(tokens) => {
                    self.context_tokens_used = tokens;
                }
                BgEvent::MissionDone { thread_id, result } => {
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
                            if !outcome.verification_notes.is_empty() {
                                body.push_str("\n\n### Verification\n");
                                body.push_str(&outcome.verification_notes.join("\n"));
                            }

                            let reasoning = outcome.reasoning_trace.clone().or_else(|| {
                                let t = streamed_reasoning.trim();
                                if t.is_empty() {
                                    None
                                } else {
                                    Some(t.to_string())
                                }
                            });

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
                        merge_disk_refresh_preserving_dirty(&mut self.files, root);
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
                        let now_epoch = Utc::now().timestamp();
                        let mut fired_auto: Option<(String, PermissionMode)> = None;
                        for item in &mut self.automations {
                            if is_automation_due(item, now_epoch) {
                                item.last_run_epoch_secs = Some(now_epoch);
                                item.last_run_at =
                                    Some(Utc::now().format("%H:%M UTC").to_string());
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

    fn render_top_chrome(&mut self, ctx: &egui::Context, p: ThemePalette) {
        let mod_count = self.modified_file_count();
        let (tot_add, tot_rem) = self.total_workspace_diff_counts();
        let active_title = match &self.primary_view {
            PrimaryView::Home => {
                if self.workspace_root.is_some() {
                    "New Session"
                } else {
                    "Welcome"
                }
            }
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

        egui::TopBottomPanel::top("cf_workbench_top")
            .frame(
                egui::Frame::new()
                    .fill(p.canvas)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if !self.rail_open {
                        if ui
                            .button("◫")
                            .on_hover_text("Show Sidebar")
                            .clicked()
                        {
                            self.rail_open = true;
                        }
                        if ui
                            .add_enabled(!self.nav_history.is_empty(), egui::Button::new("<"))
                            .clicked()
                        {
                            self.navigate_back();
                        }
                        if ui
                            .add_enabled(!self.nav_future.is_empty(), egui::Button::new(">"))
                            .clicked()
                        {
                            self.navigate_forward();
                        }
                    }

                    // Claude Code breadcrumb: `repo-name  /  Thread Title`
                    if self.workspace_root.is_some() {
                        ui.label(
                            egui::RichText::new(self.workspace_name())
                                .strong()
                                .color(p.ink),
                        );
                        ui.label(egui::RichText::new("/").color(p.ink_muted));
                        ui.label(egui::RichText::new(&active_title).color(p.ink));
                        ui.label(
                            egui::RichText::new(format!("({})", self.branch))
                                .small()
                                .color(p.ink_muted),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(&active_title)
                                .strong()
                                .color(p.ink),
                        );
                    }
                    if self.is_loading_workspace {
                        ui.spinner();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let theme_btn = match self.theme_mode {
                            ThemeMode::Light => "Dark",
                            ThemeMode::Dark => "Light",
                        };
                        if ui
                            .add(egui::Button::new(egui::RichText::new(theme_btn).small()).corner_radius(egui::CornerRadius::same(6)))
                            .on_hover_text("Toggle Editorial Light / Obsidian Dark")
                            .clicked()
                        {
                            toggle_theme = true;
                        }

                        if tot_add > 0 || tot_rem > 0 || mod_count > 0 {
                            let diff_btn = egui::Button::new(
                                egui::RichText::new(format!("+{} -{}", tot_add, tot_rem))
                                    .small()
                                    .strong()
                                    .monospace()
                                    .color(p.green_fg),
                            )
                            .fill(p.green_bg)
                            .corner_radius(egui::CornerRadius::same(6));
                            if ui.add(diff_btn).clicked() {
                                self.drawer_open = true;
                                self.drawer_tab = DrawerTab::Diff;
                            }
                        }

                        if ui
                            .selectable_label(self.drawer_open, if self.drawer_open { "</> Hide Code" } else { "</> Code" })
                            .on_hover_text("Toggle Diff Review, ConPTY Shell & Files Drawer")
                            .clicked()
                        {
                            self.drawer_open = !self.drawer_open;
                        }

                        if pin_locked {
                            let btn = egui::Button::new(
                                egui::RichText::new("Unlock PIN")
                                    .color(egui::Color32::WHITE)
                                    .small()
                                    .strong(),
                            )
                            .fill(p.accent)
                            .corner_radius(egui::CornerRadius::same(6));
                            if ui.add(btn).clicked() {
                                self.pin_unlock_input.clear();
                                self.pin_unlock_passphrase.clear();
                                self.pin_unlock_error = None;
                                self.pin_unlock_modal_open = true;
                            }
                        } else if !self.has_any_configured_key() && self.local_routes_count == 0 {
                            if ui
                                .button(
                                    egui::RichText::new("Add API Key")
                                        .small()
                                        .color(p.accent),
                                )
                                .clicked()
                            {
                                self.navigate_to(PrimaryView::Customize);
                                self.customize_tab = CustomizeTab::ModelsVault;
                            }
                        }

                        if ui.button("Open Folder").clicked() {
                            if let Some(dir) = pick_local_folder() {
                                self.reload_workspace(dir);
                            }
                        }
                    });
                });
            });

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

    fn render_left_rail(&mut self, ctx: &egui::Context, p: ThemePalette) {
        if !self.rail_open {
            return;
        }

        let mut select_thread: Option<String> = None;
        let mut toggle_pin_thread: Option<String> = None;
        let mut delete_thread: Option<String> = None;
        let mut nav_target: Option<PrimaryView> = None;

        egui::SidePanel::left("cf_workbench_rail")
            .exact_width(248.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.rail)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(10, 10)),
            )
            .show(ctx, |ui| {
                // Claude Code Desktop Rail Header: [◫]  [<] [>]   [Chat | </>]
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("◫").color(p.ink_muted))
                                .frame(false),
                        )
                        .on_hover_text("Collapse sidebar")
                        .clicked()
                    {
                        self.rail_open = false;
                    }
                    if ui
                        .add_enabled(
                            !self.nav_history.is_empty(),
                            egui::Button::new(egui::RichText::new("<").color(p.ink_muted))
                                .frame(false),
                        )
                        .on_hover_text("Back")
                        .clicked()
                    {
                        self.navigate_back();
                    }
                    if ui
                        .add_enabled(
                            !self.nav_future.is_empty(),
                            egui::Button::new(egui::RichText::new(">").color(p.ink_muted))
                                .frame(false),
                        )
                        .on_hover_text("Forward")
                        .clicked()
                    {
                        self.navigate_forward();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::Frame::new()
                            .fill(p.surface_subtle)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(2, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    let chat_active = !self.drawer_open;
                                    let chat_btn = egui::Button::new(
                                        egui::RichText::new("Chat")
                                            .small()
                                            .color(if chat_active { p.ink } else { p.ink_muted }),
                                    )
                                    .fill(if chat_active {
                                        p.surface
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .frame(chat_active)
                                    .corner_radius(egui::CornerRadius::same(5));
                                    if ui.add(chat_btn).clicked() {
                                        self.drawer_open = false;
                                    }

                                    let code_active = self.drawer_open;
                                    let code_btn = egui::Button::new(
                                        egui::RichText::new("</>")
                                            .small()
                                            .strong()
                                            .color(if code_active { p.ink } else { p.ink_muted }),
                                    )
                                    .fill(if code_active {
                                        p.surface
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .frame(code_active)
                                    .corner_radius(egui::CornerRadius::same(5));
                                    if ui
                                        .add(code_btn)
                                        .on_hover_text("Toggle Code / Diff / ConPTY Drawer")
                                        .clicked()
                                    {
                                        self.drawer_open = !self.drawer_open;
                                    }
                                });
                            });
                    });
                });

                ui.add_space(10.0);

                // Primary Claude Code rail actions
                if rail_nav_item(ui, "+  New", self.primary_view == PrimaryView::Home, p) {
                    nav_target = Some(PrimaryView::Home);
                    self.mission_error = None;
                }
                if rail_nav_item(ui, "🔍  Search  (Ctrl+K)", self.search_modal_open, p) {
                    self.search_modal_open = true;
                    self.search_focus_requested = true;
                    self.search_selected_idx = 0;
                }
                ui.horizontal(|ui| {
                    let row_w = ui.available_width() - 36.0;
                    let proj_btn = egui::Button::new(
                        egui::RichText::new("📁  Projects").color(
                            if self.primary_view == PrimaryView::Projects {
                                p.ink
                            } else {
                                p.ink_muted
                            },
                        ),
                    )
                    .fill(if self.primary_view == PrimaryView::Projects {
                        p.surface
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .frame(self.primary_view == PrimaryView::Projects)
                    .corner_radius(egui::CornerRadius::same(7))
                    .min_size(egui::vec2(row_w.max(90.0), 26.0));
                    if ui.add(proj_btn).clicked() {
                        nav_target = Some(PrimaryView::Projects);
                    }
                    egui::Frame::new()
                        .fill(p.user_bubble_bg)
                        .corner_radius(egui::CornerRadius::same(5))
                        .inner_margin(egui::Margin::symmetric(5, 1))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("New")
                                    .small()
                                    .strong()
                                    .color(p.blue_fg),
                            );
                        });
                });
                if rail_nav_item(
                    ui,
                    "◈  Artifacts",
                    self.drawer_open && self.drawer_tab == DrawerTab::Artifacts,
                    p,
                ) {
                    self.drawer_open = true;
                    self.drawer_tab = DrawerTab::Artifacts;
                }
                if rail_nav_item(
                    ui,
                    "☷  Customize",
                    self.primary_view == PrimaryView::Customize,
                    p,
                ) {
                    nav_target = Some(PrimaryView::Customize);
                }

                let more_arrow = if self.rail_more_open { "⌄" } else { "›" };
                if rail_nav_item(ui, &format!("{}  More", more_arrow), false, p) {
                    self.rail_more_open = !self.rail_more_open;
                }
                if self.rail_more_open {
                    ui.indent("cf_rail_more_indent", |ui| {
                        if rail_nav_item(
                            ui,
                            "DAG Workflows",
                            self.primary_view == PrimaryView::Scheduled,
                            p,
                        ) {
                            nav_target = Some(PrimaryView::Scheduled);
                        }
                        if rail_nav_item(
                            ui,
                            "Benchmarks (/bench)",
                            self.primary_view == PrimaryView::Benchmarks,
                            p,
                        ) {
                            nav_target = Some(PrimaryView::Benchmarks);
                            if self.benchmark_scorecard.is_none() && !self.is_running_benchmarks {
                                self.trigger_benchmarks();
                            }
                        }
                    });
                }

                ui.add_space(6.0);

                // Pinned bottom user / vault footer BEFORE ScrollArea
                egui::TopBottomPanel::bottom("cf_rail_footer")
                    .frame(
                        egui::Frame::new()
                            .fill(p.rail)
                            .inner_margin(egui::Margin {
                                left: 0,
                                right: 0,
                                top: 6,
                                bottom: 0,
                            }),
                    )
                    .show_inside(ui, |ui| {
                        ui.separator();
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let (badge_dot, status_text) = if self.workspace_root.as_deref().map(workspace_needs_pin_unlock).unwrap_or(false) {
                                (p.amber_fg, "Vault Locked (PIN)".to_string())
                            } else if self.has_any_configured_key() {
                                (p.green_fg, format!("Live · {} files", self.repo_index.files.len()))
                            } else if self.local_routes_count > 0 {
                                (p.green_fg, format!("Offline · {} local", self.local_routes_count))
                            } else {
                                (p.ink_muted, format!("Ready · {} files", self.repo_index.files.len()))
                            };
                            ui.label(egui::RichText::new("●").color(badge_dot));
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&status_text).small().strong().color(p.ink));
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} · ${:.4}",
                                        self.renderer_label, self.session_usage.estimated_cost_usd
                                    ))
                                    .small()
                                    .monospace()
                                    .color(p.ink_muted),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .button("⚙")
                                    .on_hover_text("Customize, Keys & Vault")
                                    .clicked()
                                {
                                    nav_target = Some(PrimaryView::Customize);
                                    self.customize_tab = CustomizeTab::ModelsVault;
                                }
                            });
                        });
                    });

                let active_id = self.active_thread_id();
                egui::ScrollArea::vertical()
                    .id_salt("cf_recent_threads")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Pinned section
                        let pinned_sessions: Vec<SessionThread> =
                            self.sessions.iter().filter(|s| s.pinned).cloned().collect();
                        if !pinned_sessions.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("Pinned")
                                    .small()
                                    .color(p.ink_muted),
                            );
                            ui.add_space(2.0);
                            for sess in &pinned_sessions {
                                let is_selected = active_id.as_deref() == Some(sess.id.as_str());
                                ui.horizontal(|ui| {
                                    let btn_w = (ui.available_width() - 46.0).max(80.0);
                                    let btn = egui::Button::new(
                                        egui::RichText::new(format!("⌥  {}", sess.title))
                                            .small()
                                            .color(if is_selected { p.ink } else { p.ink_muted }),
                                    )
                                    .fill(if is_selected { p.surface } else { egui::Color32::TRANSPARENT })
                                    .frame(is_selected)
                                    .corner_radius(egui::CornerRadius::same(6))
                                    .truncate();
                                    if ui.add_sized([btn_w, 24.0], btn).clicked() {
                                        select_thread = Some(sess.id.clone());
                                    }
                                    if ui
                                        .add_sized([20.0, 24.0], egui::Button::new("★").frame(false))
                                        .on_hover_text("Unpin thread")
                                        .clicked()
                                    {
                                        toggle_pin_thread = Some(sess.id.clone());
                                    }
                                    if ui
                                        .add_sized([20.0, 24.0], egui::Button::new("×").frame(false))
                                        .on_hover_text("Delete session")
                                        .clicked()
                                    {
                                        delete_thread = Some(sess.id.clone());
                                    }
                                });
                            }
                            ui.add_space(8.0);
                        }

                        // Scheduled section
                        ui.label(
                            egui::RichText::new("Scheduled")
                                .small()
                                .color(p.ink_muted),
                        );
                        ui.add_space(2.0);
                        let active_sched: Vec<WorkflowPipeline> = self
                            .workflows
                            .iter()
                            .filter(|w| w.enabled)
                            .take(3)
                            .cloned()
                            .collect();
                        if active_sched.is_empty() {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("⏱  DAG & Cron Workflows")
                                            .small()
                                            .color(p.ink_muted),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                nav_target = Some(PrimaryView::Scheduled);
                            }
                        } else {
                            for wf in active_sched {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(format!("⏱  {}", wf.name))
                                                .small()
                                                .color(p.ink_muted),
                                        )
                                        .frame(false)
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    nav_target = Some(PrimaryView::Scheduled);
                                }
                            }
                        }

                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Recents")
                                .small()
                                .color(p.ink_muted),
                        );
                        ui.add_space(2.0);

                        let recents: Vec<SessionThread> =
                            self.sessions.iter().filter(|s| !s.pinned).cloned().collect();
                        if recents.is_empty() {
                            ui.label(
                                egui::RichText::new(if self.workspace_root.is_some() {
                                    "No recent threads."
                                } else {
                                    "Open a project folder."
                                })
                                .small()
                                .color(p.ink_muted),
                            );
                        } else {
                            for sess in &recents {
                                let is_selected = active_id.as_deref() == Some(sess.id.as_str());
                                let dot_col = match sess.status.as_str() {
                                    "running" => p.blue_fg,
                                    "review_ready" => p.green_fg,
                                    "error" => p.red_fg,
                                    _ => p.ink_muted,
                                };
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("●").size(9.0).color(dot_col));
                                    let btn_w = (ui.available_width() - 56.0).max(76.0);
                                    let btn = egui::Button::new(
                                        egui::RichText::new(&sess.title)
                                            .small()
                                            .color(if is_selected { p.ink } else { p.ink_muted }),
                                    )
                                    .fill(if is_selected {
                                        p.surface
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .frame(is_selected)
                                    .corner_radius(egui::CornerRadius::same(6))
                                    .truncate();
                                    if ui.add_sized([btn_w, 24.0], btn).clicked() {
                                        select_thread = Some(sess.id.clone());
                                    }
                                    if ui
                                        .add_sized([18.0, 24.0], egui::Button::new("☆").frame(false))
                                        .on_hover_text("Pin thread")
                                        .clicked()
                                    {
                                        toggle_pin_thread = Some(sess.id.clone());
                                    }
                                    if ui
                                        .add_sized([18.0, 24.0], egui::Button::new("×").frame(false))
                                        .on_hover_text("Delete session")
                                        .clicked()
                                    {
                                        delete_thread = Some(sess.id.clone());
                                    }
                                });
                            }
                        }
                    });
            });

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
        let mut remove_img_idx: Option<usize> = None;

        let composer_editor_id = ui.make_persistent_id("cf_composer_editor");
        let editor_has_focus = ui.ctx().memory(|m| m.has_focus(composer_editor_id));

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
            active_route.display_name.clone()
        } else {
            format!("{} [custom]", active_route.model_slug)
        };
        let ctx_window = estimated_context_window(&active_route.model_slug);
        let ctx_used = if self.context_tokens_used > 0 {
            self.context_tokens_used
        } else {
            self.session_usage.input_tokens
        };
        let ctx_pct = ((ctx_used as f64 / ctx_window.max(1) as f64) * 100.0).min(100.0);

        if editor_has_focus
            && !self.is_running_mission
            && !self.composer_input.trim().is_empty()
            && ui.input_mut(|i| {
                (!i.modifiers.shift && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                    || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
            })
        {
            submit_now = true;
        }

        egui::Frame::new()
            .fill(p.surface)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .corner_radius(egui::CornerRadius::same(14))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                if !self.composer_image_attachments.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for (img_idx, img) in self.composer_image_attachments.iter().enumerate() {
                            egui::Frame::new()
                                .fill(p.surface_subtle)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!("🖼 {}", img.label))
                                                .small()
                                                .color(p.ink),
                                        );
                                        if ui.small_button("×").clicked() {
                                            remove_img_idx = Some(img_idx);
                                        }
                                    });
                                });
                        }
                    });
                    ui.add_space(4.0);
                }

                ui.add(
                    egui::TextEdit::multiline(&mut self.composer_input)
                        .id(composer_editor_id)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .frame(false)
                        .hint_text(placeholder),
                );

                if !key_ready && !active_route.id.starts_with("local-") {
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "Missing API key for {} — running this route will require a key in Customize.",
                                active_route.provider.display_name()
                            ))
                            .small()
                            .color(p.amber_fg),
                        );
                        if ui.small_button("Add Key Now ->").clicked() {
                            self.navigate_to(PrimaryView::Customize);
                            self.customize_tab = CustomizeTab::ModelsVault;
                        }
                    });
                }

                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let btn_reserve = if self.is_running_mission { 88.0 } else { 42.0 };
                    let left_w = (ui.available_width() - btn_reserve - 8.0).max(160.0);
                    ui.allocate_ui(egui::vec2(left_w, 0.0), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("+").strong().color(p.ink_muted))
                                    .fill(p.surface_subtle)
                                    .corner_radius(egui::CornerRadius::same(6)),
                            )
                            .on_hover_text("Search files, grep content & attach @file (Ctrl+K)")
                            .clicked()
                        {
                            self.search_modal_open = true;
                            self.search_focus_requested = true;
                            self.search_selected_idx = 0;
                            self.search_modal_query.clear();
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("🖼").small().color(p.ink_muted),
                                )
                                .fill(p.surface_subtle)
                                .corner_radius(egui::CornerRadius::same(6)),
                            )
                            .on_hover_text("Attach Screenshot / UI Mockup (PNG, JPEG, WebP)")
                            .clicked()
                        {
                            attach_image_now = true;
                        }

                        egui::ComboBox::from_id_salt("cf_mode_select")
                            .width(96.0)
                            .selected_text(match self.permission_mode {
                                PermissionMode::Plan => "Plan",
                                PermissionMode::Ask => "Ask edits",
                                PermissionMode::Auto => "Auto",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.permission_mode,
                                    PermissionMode::Plan,
                                    "Plan (Read-only)",
                                );
                                ui.selectable_value(
                                    &mut self.permission_mode,
                                    PermissionMode::Ask,
                                    "Ask edits",
                                );
                                ui.selectable_value(
                                    &mut self.permission_mode,
                                    PermissionMode::Auto,
                                    "Auto (Swarm)",
                                );
                            })
                            .response
                            .on_hover_text("Press Shift+Tab anywhere to cycle modes");

                        ui.checkbox(&mut self.enable_web_grounding, "Web")
                            .on_hover_text("Include live web search grounding (DDG, SO, Wiki, Crates, npm)");

                        egui::ComboBox::from_id_salt("cf_model_route")
                            .width(195.0)
                            .selected_text(route_label)
                            .show_ui(ui, |ui| {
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
                                        egui::RichText::new("Ready (Configured / Local)")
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
                                        }
                                    }
                                    ui.separator();
                                }
                                if !missing_indices.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Needs API Key in Vault")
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
                                                format!("○ {} [No Key]", r.display_name),
                                            )
                                            .changed()
                                        {
                                            route_changed = true;
                                        }
                                    }
                                }
                            });

                        let scanning = self.is_scanning_local || self.is_scanning_cloud;
                        if ui
                            .add_enabled(
                                !scanning,
                                egui::Button::new(
                                    egui::RichText::new(if scanning { "..." } else { "↻" })
                                        .small()
                                        .color(p.ink_muted),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Refresh live Cloud API models & Local Ollama/LM Studio routes")
                            .clicked()
                        {
                            self.trigger_cloud_model_discovery();
                            self.trigger_local_model_discovery();
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(if key_ready {
                                        if active_route.provider == ProviderId::OllamaUrl {
                                            "Local"
                                        } else {
                                            "Key OK"
                                        }
                                    } else {
                                        "No Key"
                                    })
                                    .small()
                                    .color(if key_ready { p.green_fg } else { p.amber_fg }),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Open Vault, Local AI & API Key Settings")
                            .clicked()
                        {
                            self.navigate_to(PrimaryView::Customize);
                            self.customize_tab = CustomizeTab::ModelsVault;
                        }

                        egui::ComboBox::from_id_salt("cf_effort_level")
                            .width(92.0)
                            .selected_text(self.effort.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.effort,
                                    ReasoningEffort::Low,
                                    "Low",
                                );
                                ui.selectable_value(
                                    &mut self.effort,
                                    ReasoningEffort::Medium,
                                    "Medium",
                                );
                                ui.selectable_value(
                                    &mut self.effort,
                                    ReasoningEffort::High,
                                    "High",
                                );
                                ui.selectable_value(
                                    &mut self.effort,
                                    ReasoningEffort::ExtraHigh,
                                    "Extra high",
                                );
                            });

                        ui.label(
                            egui::RichText::new(format!("{:.0}%", ctx_pct))
                                .small()
                                .monospace()
                                .color(if ctx_pct > 80.0 {
                                    p.amber_fg
                                } else {
                                    p.ink_muted
                                }),
                        )
                        .on_hover_text(format!(
                            "Context window: {:.1}k / {:.0}k tokens · Enter sends · Shift+Enter newline",
                            ctx_used as f64 / 1000.0,
                            ctx_window as f64 / 1000.0
                        ));
                        });
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.is_running_mission {
                            let stop_btn = egui::Button::new(
                                egui::RichText::new("Stop (Esc)")
                                    .small()
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(p.red_fg)
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(egui::vec2(78.0, 28.0));
                            if ui.add(stop_btn).clicked() {
                                cancel_now = true;
                            }
                        } else {
                            let can_send = !self.composer_input.trim().is_empty()
                                && (self.workspace_root.is_some()
                                    || self.composer_input.trim().starts_with('/'));
                            let send_btn = egui::Button::new(
                                egui::RichText::new("↵")
                                    .color(if can_send {
                                        egui::Color32::WHITE
                                    } else {
                                        p.ink_muted
                                    })
                                    .strong(),
                            )
                            .fill(if can_send { p.accent } else { p.surface_subtle })
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(egui::vec2(34.0, 28.0));
                            if ui
                                .add_enabled(can_send, send_btn)
                                .on_hover_text("Send (Enter)")
                                .clicked()
                            {
                                submit_now = true;
                            }
                        }
                    });
                });
            });

        if let Some(rm_idx) = remove_img_idx {
            if rm_idx < self.composer_image_attachments.len() {
                self.composer_image_attachments.remove(rm_idx);
            }
        }
        if attach_image_now {
            self.pick_and_attach_image();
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
        let mut open_recent: Option<PathBuf> = None;
        let mut remove_recent: Option<PathBuf> = None;
        let mut quick_slash: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("cf_home_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let top_pad = if self.workspace_root.is_none() {
                    24.0
                } else {
                    (ui.available_height() * 0.08).clamp(20.0, 64.0)
                };

                ui.add_space(top_pad);
                render_centered_column(ui, 820.0, |ui| {
                    if self.workspace_root.is_none() {
                        // -------------------------------------------------
                        // First-Run / Offline-Ready Onboarding Screen
                        // -------------------------------------------------
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("Castforge Autonomous Agent Platform")
                                    .size(26.0)
                                    .strong()
                                    .color(p.ink),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(
                                    "OpenCode + Claude Code + Codex desktop swarm · Real-time token streaming · Offline Ollama / LM Studio & Make/Integromat DAG.",
                                )
                                .color(p.ink_muted),
                            );
                        });
                        ui.add_space(20.0);

                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(18))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    egui::RichText::new("1. Open or Start a Workspace")
                                        .strong()
                                        .size(16.0)
                                        .color(p.ink),
                                );
                                ui.label(
                                    egui::RichText::new(
                                        "Pick any local folder, start an offline Scratch project immediately, or clone from GitHub (4-digit PIN vault supported).",
                                    )
                                    .small()
                                    .color(p.ink_muted),
                                );
                                ui.add_space(12.0);
                                ui.horizontal_wrapped(|ui| {
                                    let open_btn = egui::Button::new(
                                        egui::RichText::new("Open Local Folder...")
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(p.accent)
                                    .min_size(egui::vec2(165.0, 34.0));
                                    if ui.add(open_btn).clicked() {
                                        if let Some(dir) = pick_local_folder() {
                                            self.reload_workspace(dir);
                                        }
                                    }
                                    if ui
                                        .add_sized(
                                            [190.0, 34.0],
                                            egui::Button::new("Start Offline Scratch"),
                                        )
                                        .on_hover_text("Create/open Documents/CastforgeProjects/Scratch immediately")
                                        .clicked()
                                    {
                                        self.open_offline_scratch_workspace();
                                    }
                                    if ui
                                        .add_sized(
                                            [165.0, 34.0],
                                            egui::Button::new("Clone GitHub Repo..."),
                                        )
                                        .clicked()
                                    {
                                        self.clone_modal_open = true;
                                        self.clone_error = None;
                                    }
                                    if ui
                                        .add_sized(
                                            [175.0, 34.0],
                                            egui::Button::new("API Keys & PIN Vault"),
                                        )
                                        .clicked()
                                    {
                                        self.primary_view = PrimaryView::Customize;
                                        self.customize_tab = CustomizeTab::ModelsVault;
                                    }
                                });
                            });

                        ui.add_space(14.0);
                        egui::Frame::new()
                            .fill(p.surface)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(12))
                            .inner_margin(egui::Margin::same(16))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new("2. Local Offline & Cloud Model Status")
                                            .strong()
                                            .color(p.ink),
                                    );
                                    if ui
                                        .add_enabled(
                                            !self.is_scanning_local,
                                            egui::Button::new(if self.is_scanning_local {
                                                "Scanning local ports..."
                                            } else {
                                                "Rescan Ollama / LM Studio"
                                            })
                                            .small(),
                                        )
                                        .clicked()
                                    {
                                        self.trigger_local_model_discovery();
                                    }
                                });
                                ui.add_space(4.0);
                                if self.local_routes_count > 0 {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Detected {} local offline model(s) ready (Ollama / LM Studio / llama.cpp). Active: {}",
                                            self.local_routes_count,
                                            self.effective_active_route().display_name
                                        ))
                                        .small()
                                        .color(p.green_fg),
                                    );
                                } else {
                                    ui.label(
                                        egui::RichText::new(
                                            "No local Ollama (11434), LM Studio (1234), or llama.cpp (8080) server detected yet. Start Ollama/LM Studio for 100% offline coding, or add a cloud/NVIDIA NIM key.",
                                        )
                                        .small()
                                        .color(p.ink_muted),
                                    );
                                }
                            });

                        if !self.prefs.recent_workspaces.is_empty() {
                            ui.add_space(14.0);
                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::same(16))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        egui::RichText::new("Recent Workspaces")
                                            .strong()
                                            .color(p.ink),
                                    );
                                    ui.add_space(8.0);
                                    for path in &self.prefs.recent_workspaces {
                                        ui.horizontal(|ui| {
                                            let exists = path.is_dir();
                                            let label = path.to_string_lossy().to_string();
                                            let rm_w = 68.0;
                                            let spacing = ui.spacing().item_spacing.x;
                                            let btn_w = (ui.available_width() - rm_w - spacing)
                                                .max(120.0);
                                            if ui
                                                .add_enabled_ui(exists, |ui| {
                                                    ui.add_sized(
                                                        [btn_w, 26.0],
                                                        egui::Button::new(&label).truncate(),
                                                    )
                                                })
                                                .inner
                                                .clicked()
                                            {
                                                open_recent = Some(path.clone());
                                            }
                                            if ui
                                                .add_sized([rm_w, 26.0], egui::Button::new("Remove"))
                                                .clicked()
                                            {
                                                remove_recent = Some(path.clone());
                                            }
                                        });
                                    }
                                });
                        }
                        return;
                    }

                    // -----------------------------------------------------
                    // Active Workspace — OpenCode / Claude Code Agent Focus
                    // -----------------------------------------------------
                    if let Some(root) = self.workspace_root.clone() {
                        if is_generic_user_library_without_project(&root) {
                            egui::Frame::new()
                                .fill(p.amber_bg)
                                .stroke(egui::Stroke::new(1.0_f32, p.amber_fg))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Warning: '{}' looks like a generic OS library folder rather than a dedicated code project.",
                                                root.display()
                                            ))
                                            .small()
                                            .strong()
                                            .color(p.amber_fg),
                                        );
                                        if ui.small_button("Open Project Folder...").clicked() {
                                            if let Some(dir) = pick_local_folder() {
                                                self.reload_workspace(dir);
                                            }
                                        }
                                        if ui.small_button("Start Offline Scratch").clicked() {
                                            self.open_offline_scratch_workspace();
                                        }
                                    });
                                });
                            ui.add_space(10.0);
                        }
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
                                                "Encrypted Git vault (.castforge-vault.enc.json) detected — unlock your NVIDIA NIM / API keys with your 4-digit PIN.",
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
                            ui.add_space(12.0);
                        } else if !self.has_any_configured_key() && self.local_routes_count == 0 {
                            egui::Frame::new()
                                .fill(p.surface)
                                .stroke(egui::Stroke::new(1.0_f32, p.border))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(
                                                "No cloud API key or local Ollama/LM Studio server detected yet.",
                                            )
                                            .small()
                                            .color(p.ink_muted),
                                        );
                                        if ui.small_button("Scan Local Models").clicked() {
                                            self.trigger_local_model_discovery();
                                        }
                                        if ui.small_button("Add API Key / Setup PIN").clicked() {
                                            self.navigate_to(PrimaryView::Customize);
                                            self.customize_tab = CustomizeTab::ModelsVault;
                                        }
                                    });
                                });
                            ui.add_space(12.0);
                        }
                    }

                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "What should the agent build in {}?",
                                self.workspace_name()
                            ))
                            .size(24.0)
                            .strong()
                            .color(p.ink),
                        );
                        ui.add_space(4.0);
                        let enabled_hooks = self.hooks.iter().filter(|h| h.enabled).count();
                        let contract_status = if self.agents_doc.exists_on_disk {
                            format!("{} active", self.agents_doc.filename)
                        } else {
                            "AGENTS.md ready".to_string()
                        };
                        ui.label(
                            egui::RichText::new(format!(
                                "Branch {} · {} indexed files · {} · {} hook(s)",
                                self.branch,
                                self.repo_index.files.len(),
                                contract_status,
                                enabled_hooks
                            ))
                            .small()
                            .color(p.ink_muted),
                        );
                    });

                    ui.add_space(18.0);
                    self.render_floating_composer(
                        ui,
                        p,
                        "Ask Castforge to code, refactor, debug, or run /plan, /swarm, /bench, /workflows...",
                    );

                    ui.add_space(14.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("Quick launch:")
                                .small()
                                .color(p.ink_muted),
                        );
                        if ui.button("Diagnose & Self-Heal").clicked() {
                            self.composer_input =
                                "Run workspace diagnostics and tests, fix any failures surgically, and re-verify."
                                    .to_string();
                        }
                        if ui.button("/swarm Worktree Refactor").clicked() {
                            self.permission_mode = PermissionMode::Auto;
                            self.composer_input =
                                "/swarm Audit the highest-risk module in parallel worktrees, improve test coverage, and verify."
                                    .to_string();
                        }
                        if ui.button("Open DAG Workflows").clicked() {
                            quick_slash = Some("/workflows".to_string());
                        }
                        if ui.button("Run /bench Audit").clicked() {
                            quick_slash = Some("/bench".to_string());
                        }
                        if ui.button("Open Shell").clicked() {
                            self.drawer_open = true;
                            self.drawer_tab = DrawerTab::Terminal;
                        }
                    });
                });
            });

        if let Some(dir) = open_recent {
            self.reload_workspace(dir);
        }
        if let Some(rm) = remove_recent {
            self.prefs.recent_workspaces.retain(|x| x != &rm);
            self.save_prefs();
        }
        if let Some(cmd) = quick_slash {
            self.handle_composer_submit(Some(cmd));
        }
    }

    fn render_thread_view(&mut self, ui: &mut egui::Ui, p: ThemePalette, thread_id: String) {
        let mut open_diff_path: Option<String> = None;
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

                    self.render_floating_composer(
                        ui,
                        p,
                        "Describe a task or ask a question",
                    );
                });
            });

        egui::ScrollArea::vertical()
            .id_salt("cf_thread_stream")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                render_centered_column(ui, 820.0, |ui| {
                    ui.add_space(8.0);

                    for (msg_idx, msg) in thread_snapshot.messages.iter().enumerate() {
                        if msg.role == "user" {
                            // Claude Code right-aligned sky-blue prompt bubble
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                let max_bubble = (ui.available_width() * 0.78).max(240.0).min(600.0);
                                egui::Frame::new()
                                    .fill(p.user_bubble_bg)
                                    .corner_radius(egui::CornerRadius::same(14))
                                    .inner_margin(egui::Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.set_max_width(max_bubble);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&msg.content).color(p.ink),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                    });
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
                                            if low.contains("410")
                                                || low.contains("404")
                                                || low.contains("nvidia")
                                                || low.contains("gone")
                                            {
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
                                            if low.contains("key")
                                                || low.contains("401")
                                                || low.contains("403")
                                                || low.contains("vault")
                                            {
                                                if ui.small_button("Open Keys & Vault").clicked() {
                                                    open_vault_settings = true;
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

                                render_markdown_message(ui, &msg.content, p, &msg.id);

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
                                    ui.add_space(8.0);
                                    for path in &msg.edited_paths {
                                        let (added, removed) = msg
                                            .edited_stats
                                            .iter()
                                            .find(|st| &st.path == path)
                                            .map(|st| (st.added, st.removed))
                                            .unwrap_or_else(|| {
                                                diff_counts_for_path(&self.files, path)
                                            });
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let row_label = ui.add(
                                                egui::Button::new(
                                                    egui::RichText::new(format!("Edited  {}", path))
                                                        .small()
                                                        .strong()
                                                        .color(p.ink),
                                                )
                                                .frame(false),
                                            );
                                            if added > 0 || removed > 0 {
                                                ui.label(
                                                    egui::RichText::new(format!("+{}", added))
                                                        .small()
                                                        .monospace()
                                                        .color(p.green_fg),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!("-{}", removed))
                                                        .small()
                                                        .monospace()
                                                        .color(p.red_fg),
                                                );
                                            }
                                            let arrow = ui.add(
                                                egui::Button::new(
                                                    egui::RichText::new("›")
                                                        .small()
                                                        .color(p.ink_muted),
                                                )
                                                .frame(false),
                                            );
                                            if row_label.clicked() || arrow.clicked() {
                                                open_diff_path = Some(path.clone());
                                            }
                                        });
                                    }
                                }

                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Copy")
                                                    .small()
                                                    .color(p.ink_muted),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(msg.content.clone());
                                        self.app_notice =
                                            Some(("Copied response to clipboard.".to_string(), false));
                                    }
                                    if !self.is_running_mission
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Retry")
                                                        .small()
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
                                                    egui::RichText::new("Fork here")
                                                        .small()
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
                                        .unwrap_or("Castforge");
                                    let caption = if let Some(u) = &msg.usage {
                                        format!(
                                            "{} · {} in / {} out · ${:.4} · {}",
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
                                            .small()
                                            .monospace()
                                            .color(p.ink_muted),
                                    );
                                });
                            });
                        }
                        ui.add_space(12.0);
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
                                    format!("Active: {} (branch {})", root.display(), self.branch)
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
                                                .unwrap_or_else(|| recent.display().to_string());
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

    fn render_search_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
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
            ui.set_width(660.0_f32.min(ctx.screen_rect().width() - 48.0));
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
                .max_height(380.0)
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

    fn render_clone_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
        if !self.clone_modal_open {
            return;
        }
        let modal = egui::Modal::new(egui::Id::new("cf_clone_modal")).show(ctx, |ui| {
            ui.set_width(480.0_f32.min(ctx.screen_rect().width() - 48.0));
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

    fn render_pin_unlock_modal(&mut self, ctx: &egui::Context, p: ThemePalette) {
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
            ui.set_width(450.0_f32.min(ctx.screen_rect().width() - 48.0));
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

impl eframe::App for CastforgeNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events(ctx);

        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::K)) {
            self.search_modal_open = !self.search_modal_open;
            if self.search_modal_open {
                self.search_focus_requested = true;
                self.search_selected_idx = 0;
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)) {
            self.permission_mode = match self.permission_mode {
                PermissionMode::Plan => PermissionMode::Ask,
                PermissionMode::Ask => PermissionMode::Auto,
                PermissionMode::Auto => PermissionMode::Plan,
            };
        }
        if self.is_running_mission && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel_active_mission();
        }

        let palette = ThemePalette::for_mode(self.theme_mode);

        self.render_top_chrome(ctx, palette);
        self.render_left_rail(ctx, palette);
        self.render_right_workbench_drawer(ctx, palette);

        let view = self.primary_view.clone();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette.canvas)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                if let Some((msg, is_err)) = self.app_notice.clone() {
                    egui::Frame::new()
                        .fill(if is_err { palette.red_bg } else { palette.green_bg })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if is_err { palette.red_fg } else { palette.green_fg },
                        ))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(msg)
                                        .small()
                                        .color(if is_err { palette.red_fg } else { palette.green_fg }),
                                );
                                if ui.small_button("Dismiss").clicked() {
                                    self.app_notice = None;
                                }
                            });
                        });
                    ui.add_space(6.0);
                }
                match view {
                    PrimaryView::Home => self.render_home_view(ui, palette),
                    PrimaryView::Thread(tid) => self.render_thread_view(ui, palette, tid),
                    PrimaryView::Projects => self.render_projects_view(ui, palette),
                    PrimaryView::Scheduled => self.render_scheduled_view(ui, palette),
                    PrimaryView::Benchmarks => self.render_benchmarks_view(ui, palette),
                    PrimaryView::Customize => self.render_customize_view(ui, palette),
                }
            });

        self.render_search_modal(ctx, palette);
        self.render_clone_modal(ctx, palette);
        self.render_pin_unlock_modal(ctx, palette);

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
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if self.drawer_open && self.drawer_tab == DrawerTab::Terminal {
            ctx.request_repaint_after(Duration::from_millis(300));
        } else if self.pin_lockout_until.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        } else if self.live_daemon_enabled && self.workspace_root.is_some() {
            ctx.request_repaint_after(Duration::from_secs(5));
        }
    }
}

pub(super) fn render_centered_column(
    ui: &mut egui::Ui,
    max_w: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let avail_w = ui.available_width();
    let col_w = (avail_w - 28.0).clamp(260.0, max_w);
    let side_pad = ((avail_w - col_w) * 0.5).max(14.0);
    ui.horizontal(|ui| {
        ui.add_space(side_pad);
        ui.allocate_ui_with_layout(
            egui::vec2(col_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(col_w);
                ui.set_max_width(col_w);
                add_contents(ui);
            },
        );
    });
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
