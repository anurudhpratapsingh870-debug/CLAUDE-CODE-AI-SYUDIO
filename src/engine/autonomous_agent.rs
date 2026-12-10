use crate::engine::audit::{record_event, RiskTier, TokenUsage};
use crate::engine::checkpoints::{create_checkpoint, CheckpointTrigger};
use crate::engine::diagnostics::{run_workspace_diagnostics_async, DiagnosticsReport};
use crate::engine::git_worktree::{
    commit_worktree_changes, create_agent_worktree, detect_file_lock_conflicts,
    merge_agent_worktree, remove_agent_worktree, GitWorktreeInfo,
};
use crate::engine::hooks_memory::{
    evaluate_pre_tool_hooks, load_agents_md, run_post_tool_hooks, run_stop_hooks,
};
use crate::engine::llm_router::{
    call_provider_with_tools_stream, AutonomousFileEdit, ConversationTurn, ImageAttachment,
    ModelRoute, NativeToolCall, PlannedAgentTask, StreamDelta, ToolResultEntry, ToolSpec,
};
use crate::engine::mcp_client::{invoke_workspace_mcp_tool, probe_all_mcp_servers, McpToolInfo};
use crate::engine::patch_engine::{
    apply_line_range_edit, apply_surgical_edit, read_file_line_slice, SurgicalPatchRequest,
};
use crate::engine::reliability_guard::{
    inspect_model_output_health, is_workspace_trusted, scan_untrusted_text,
    wrap_untrusted_tool_output, ToolLoopGuard, DEFAULT_MISSION_BUDGET_USD, MAX_SUBAGENT_DEPTH,
};
use crate::engine::repo_index::{glob_match, LargeRepoIndex};
use crate::engine::sandbox::{
    evaluate_command_policy, execute_workspace_command_async, PolicyVerdict, ShellBackend,
};
use crate::engine::sessions::{expand_at_file_mentions, PermissionMode, ReasoningEffort};
use crate::engine::web_search::{fetch_public_webpage_clean, search_live_web};
use crate::engine::workspace::{
    is_protected_workspace_path, resolve_confined_path, write_confined_file, WorkspaceFile,
};
use anyhow::{bail, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

const MAX_SELF_HEAL_RETRIES: usize = 2;
const COMPACT_TRIGGER_TURNS: usize = 9;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTodoItem {
    pub task: String,
    pub status: String, // "pending" | "in_progress" | "completed"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecision {
    AllowOnce,
    AllowAlways,
    Deny,
}

pub struct PendingAgentApproval {
    pub id: String,
    pub agent_name: String,
    pub tool_name: String,
    pub target: String,
    pub detail: String,
    pub responder: Option<oneshot::Sender<ApprovalDecision>>,
}

#[derive(Clone)]
pub struct AgentExecutionControl {
    pub cancel: Arc<AtomicBool>,
    pub permission_mode: PermissionMode,
    pub session_allowlist: Arc<Mutex<HashSet<String>>>,
    pub approval_tx: Option<mpsc::UnboundedSender<PendingAgentApproval>>,
    pub todo_tx: Option<mpsc::UnboundedSender<Vec<AgentTodoItem>>>,
    pub live_edit_tx: Option<mpsc::UnboundedSender<AutonomousFileEdit>>,
    pub assistant_text_tx: Option<mpsc::UnboundedSender<String>>,
    pub stream_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
    pub context_tokens_tx: Option<mpsc::UnboundedSender<u64>>,
    pub image_attachments: Vec<ImageAttachment>,
    pub prior_history: Vec<(String, String)>,
    pub mission_budget_usd: f64,
    pub subagent_depth: u8,
    pub pre_shell_snapshot_taken: Arc<AtomicBool>,
}

impl Default for AgentExecutionControl {
    fn default() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            permission_mode: PermissionMode::Auto,
            session_allowlist: Arc::new(Mutex::new(HashSet::new())),
            approval_tx: None,
            todo_tx: None,
            live_edit_tx: None,
            assistant_text_tx: None,
            stream_tx: None,
            context_tokens_tx: None,
            image_attachments: Vec::new(),
            prior_history: Vec::new(),
            mission_budget_usd: DEFAULT_MISSION_BUDGET_USD,
            subagent_depth: 0,
            pre_shell_snapshot_taken: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl AgentExecutionControl {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentTraceStep {
    pub id: String,
    pub agent_name: String,
    pub worktree_branch: Option<String>,
    pub turn: usize,
    pub tool: String,
    pub status: String, // "running" | "done" | "error"
    pub summary: String,
    pub file_path: Option<String>,
    pub detail: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmAgentResult {
    pub agent_name: String,
    pub worktree_branch: String,
    pub worktree_path: String,
    pub summary: String,
    pub edited_files: Vec<AutonomousFileEdit>,
    pub diagnostics: DiagnosticsReport,
    pub usage: TokenUsage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutonomousMissionOutcome {
    pub model_used: String,
    pub architecture_summary: String,
    pub tasks: Vec<PlannedAgentTask>,
    pub edited_files: Vec<AutonomousFileEdit>,
    pub swarm_results: Vec<SwarmAgentResult>,
    pub verification_notes: Vec<String>,
    pub diagnostics: DiagnosticsReport,
    pub total_usage: TokenUsage,
    pub self_heal_attempts: usize,
    pub web_citations_count: usize,
    pub mcp_tools_available: usize,
    pub plan_only: bool,
    #[serde(default)]
    pub reasoning_trace: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn emit_trace(
    tx: &mpsc::UnboundedSender<AgentTraceStep>,
    agent_name: &str,
    worktree_branch: Option<String>,
    turn: usize,
    tool: &str,
    status: &str,
    summary: String,
    file_path: Option<String>,
    detail: Option<String>,
) {
    let _ = tx.send(AgentTraceStep {
        id: format!("trace-{}", uuid::Uuid::new_v4().simple()),
        agent_name: agent_name.to_string(),
        worktree_branch,
        turn,
        tool: tool.to_string(),
        status: status.to_string(),
        summary,
        file_path,
        detail,
        timestamp: Utc::now().format("%H:%M:%S").to_string(),
    });
}

async fn run_cancellable<F, T>(cancel: &AtomicBool, fut: F) -> Result<T>
where
    F: Future<Output = Result<T>>,
{
    tokio::pin!(fut);
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("Mission cancelled by user.");
        }
        tokio::select! {
            res = &mut fut => return res,
            _ = tokio::time::sleep(Duration::from_millis(120)) => {
                if cancel.load(Ordering::Relaxed) {
                    bail!("Mission cancelled by user.");
                }
            }
        }
    }
}

/// Builds the full 16-tool Claude Code + Codex + MCP native tool schema list exposed to Gemini / Claude / GPT / DeepSeek / NVIDIA / Ollama.
pub fn build_native_tool_specs(mcp_tools: &[McpToolInfo]) -> Vec<ToolSpec> {
    let mut specs = vec![
        ToolSpec {
            name: "search_repo".to_string(),
            description: "BM25 + symbol search across up to 50,000 indexed repository files."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Keywords, function names, or concept to locate." }
                },
                "required": ["query"]
            }),
        },
        ToolSpec {
            name: "grep_files".to_string(),
            description: "Exact gitignore-aware substring grep across workspace files.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" }
                },
                "required": ["pattern"]
            }),
        },
        ToolSpec {
            name: "glob_files".to_string(),
            description: "Match indexed workspace file paths by glob or substring pattern (e.g., '*.rs', 'src/engine/*').".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Glob or path substring pattern" }
                },
                "required": ["pattern"]
            }),
        },
        ToolSpec {
            name: "list_dir".to_string(),
            description: "List files and subdirectories inside a confined workspace directory.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Relative directory path (use '.' for root)" }
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "read_file_lines".to_string(),
            description: "Read a numbered slice of lines from a workspace file (never dumps huge files)."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "start_line": { "type": "integer", "description": "1-indexed start line" },
                    "max_lines": { "type": "integer", "description": "Maximum lines to read (up to 400)" }
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "edit_file".to_string(),
            description: "Surgical search-and-replace patch on an existing file (preferred over full rewrites)."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_str": { "type": "string", "description": "Exact unique text block to replace" },
                    "new_str": { "type": "string", "description": "Replacement text block" },
                    "replace_all": { "type": "boolean" },
                    "change_note": { "type": "string" }
                },
                "required": ["path", "old_str", "new_str"]
            }),
        },
        ToolSpec {
            name: "edit_lines".to_string(),
            description: "Replace an exact 1-indexed inclusive line range in a file.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "start_line": { "type": "integer" },
                    "end_line": { "type": "integer" },
                    "replacement": { "type": "string" },
                    "change_note": { "type": "string" }
                },
                "required": ["path", "start_line", "end_line", "replacement"]
            }),
        },
        ToolSpec {
            name: "create_file".to_string(),
            description: "Create a brand new source or test file safely inside the workspace."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" },
                    "change_note": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        },
        ToolSpec {
            name: "delete_file".to_string(),
            description: "Delete an obsolete file safely inside the workspace root.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "run_diagnostics".to_string(),
            description: "Run real local compiler checks (cargo check / tsc --noEmit / go vet / ruff check)."
                .to_string(),
            parameters: serde_json::json!({ "type": "object", "properties": {} }),
        },
        ToolSpec {
            name: "run_command".to_string(),
            description: "Run a policy-checked engineering command (e.g., cargo test, pytest, npm test, git diff)."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" }
                },
                "required": ["command"]
            }),
        },
        ToolSpec {
            name: "git_ops".to_string(),
            description: "Execute structured read-only Git operations (status, diff, log, blame, branches).".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "op": { "type": "string", "description": "One of: status, diff, log, blame, branches" },
                    "target": { "type": "string", "description": "Optional file path or ref for diff/blame" }
                },
                "required": ["op"]
            }),
        },
        ToolSpec {
            name: "web_search".to_string(),
            description: "Mid-loop technical web search across crates.io, npm, and Wikipedia.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" }
                },
                "required": ["query"]
            }),
        },
        ToolSpec {
            name: "web_fetch".to_string(),
            description: "Mid-loop SSRF-safe HTTPS fetch of public documentation or API schema.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string" }
                },
                "required": ["url"]
            }),
        },
        ToolSpec {
            name: "todo_write".to_string(),
            description: "Update the live Claude Code task checklist during multi-step execution.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "task": { "type": "string" },
                                "status": { "type": "string", "description": "pending | in_progress | completed" }
                            },
                            "required": ["task", "status"]
                        }
                    }
                },
                "required": ["todos"]
            }),
        },
        ToolSpec {
            name: "spawn_subagent".to_string(),
            description: "Delegate a focused read-only codebase question to a fast subagent search pass.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "role": { "type": "string" },
                    "question": { "type": "string" }
                },
                "required": ["question"]
            }),
        },
    ];

    if !mcp_tools.is_empty() {
        let catalog: Vec<String> = mcp_tools
            .iter()
            .take(30)
            .map(|t| format!("{}::{} — {}", t.server_name, t.name, t.description))
            .collect();
        specs.push(ToolSpec {
            name: "mcp_call".to_string(),
            description: format!(
                "Invoke an external MCP server tool. Available MCP tools: {}",
                catalog.join("; ")
            ),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "tool": { "type": "string" },
                    "arguments": { "type": "object" }
                },
                "required": ["server", "tool"]
            }),
        });
    }

    specs
}

/// Strictly read-only tool subset used by Claude Code Plan Mode (prevents any file writes or shell execution).
pub fn build_read_only_tool_specs(mcp_tools: &[McpToolInfo]) -> Vec<ToolSpec> {
    build_native_tool_specs(mcp_tools)
        .into_iter()
        .filter(|t| {
            !matches!(
                t.name.as_str(),
                "edit_file"
                    | "edit_lines"
                    | "create_file"
                    | "delete_file"
                    | "run_command"
                    | "mcp_call"
            )
        })
        .collect()
}

/// Runs the v3 Castforge Native Autonomous Agent Engine with default Medium effort.
#[allow(clippy::too_many_arguments)]
pub async fn run_autonomous_v3_mission(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    brief: &str,
    route: &ModelRoute,
    enable_web_search: bool,
    plan_only: bool,
    parallel_swarm: bool,
    trace_tx: mpsc::UnboundedSender<AgentTraceStep>,
) -> Result<AutonomousMissionOutcome> {
    run_autonomous_v3_mission_with_effort(
        workspace_root,
        repo_index,
        brief,
        route,
        ReasoningEffort::Medium,
        enable_web_search,
        plan_only,
        parallel_swarm,
        trace_tx,
    )
    .await
}

/// Runs the v3 Castforge Native Autonomous Agent Engine with explicit ReasoningEffort,
/// preserving compatibility with headless CLI & DAG workflow callers.
#[allow(clippy::too_many_arguments)]
pub async fn run_autonomous_v3_mission_with_effort(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    brief: &str,
    route: &ModelRoute,
    effort: ReasoningEffort,
    enable_web_search: bool,
    plan_only: bool,
    parallel_swarm: bool,
    trace_tx: mpsc::UnboundedSender<AgentTraceStep>,
) -> Result<AutonomousMissionOutcome> {
    let mut control = AgentExecutionControl::default();
    if plan_only {
        control.permission_mode = PermissionMode::Plan;
    }
    run_autonomous_v3_mission_with_control(
        workspace_root,
        repo_index,
        brief,
        route,
        effort,
        enable_web_search,
        plan_only,
        parallel_swarm,
        trace_tx,
        control,
    )
    .await
}

/// Full interactive Castforge agent runner supporting `PermissionMode::Ask` approval prompts,
/// instant `AtomicBool` cancellation, live todo updates, live file edit broadcasts, and real read-only Plan Mode.
#[allow(clippy::too_many_arguments)]
pub async fn run_autonomous_v3_mission_with_control(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    brief: &str,
    route: &ModelRoute,
    effort: ReasoningEffort,
    enable_web_search: bool,
    plan_only: bool,
    parallel_swarm: bool,
    trace_tx: mpsc::UnboundedSender<AgentTraceStep>,
    control: AgentExecutionControl,
) -> Result<AutonomousMissionOutcome> {
    if control.is_cancelled() {
        bail!("Mission cancelled by user.");
    }

    let mut total_usage = TokenUsage::default();
    let mut web_context = String::new();
    let mut web_citations_count = 0usize;

    let (expanded_brief, mentioned_files) = expand_at_file_mentions(workspace_root, brief);
    if !mentioned_files.is_empty() {
        emit_trace(
            &trace_tx,
            "Orchestrator",
            None,
            0,
            "at_context",
            "done",
            format!("Attached @file context: {}", mentioned_files.join(", ")),
            mentioned_files.first().cloned(),
            None,
        );
    }

    // Discover connected MCP server tools dynamically only when workspace is trusted
    let mcp_tools: Vec<McpToolInfo> = if is_workspace_trusted(workspace_root) {
        let mcp_statuses = probe_all_mcp_servers(workspace_root).await;
        mcp_statuses
            .into_iter()
            .filter(|s| s.connected)
            .flat_map(|s| s.tools)
            .collect()
    } else {
        Vec::new()
    };
    let mcp_tools_available = mcp_tools.len();

    if mcp_tools_available > 0 {
        emit_trace(
            &trace_tx,
            "Orchestrator",
            None,
            0,
            "mcp_discovery",
            "done",
            format!("Discovered {} live MCP server tool(s)", mcp_tools_available),
            None,
            None,
        );
    }

    if enable_web_search {
        if control.is_cancelled() {
            bail!("Mission cancelled by user.");
        }
        emit_trace(
            &trace_tx,
            "Orchestrator",
            None,
            0,
            "web_search",
            "running",
            format!("Live technical grounding: {}", brief),
            None,
            None,
        );
        let res = run_cancellable(&control.cancel, search_live_web(brief, None)).await?;
        if !res.summary.is_empty() || !res.citations.is_empty() {
            web_citations_count = res.citations.len();
            web_context = format!(
                "\nLive Web Grounding:\n{}\nReferences:\n{}",
                res.summary,
                res.citations
                    .iter()
                    .take(4)
                    .map(|c| format!("- {} ({})", c.title, c.uri))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            emit_trace(
                &trace_tx,
                "Orchestrator",
                None,
                0,
                "web_search",
                "done",
                format!("Retrieved {} technical web references", web_citations_count),
                None,
                Some(res.summary),
            );
        }
    }

    // 0. Built-in Castforge Local Engine (100% offline zero-key Rust BM25 + File Inspection + Compiler Diagnostics)
    if route.id == "castforge-local"
        || route.custom_endpoint.as_deref() == Some("builtin::local")
        || route.model_slug.eq_ignore_ascii_case("Castforge Local Engine")
    {
        emit_trace(
            &trace_tx,
            "Castforge Local Engine",
            None,
            1,
            "search_repo",
            "done",
            format!(
                "BM25 scanned {} indexed workspace files ({}ms)",
                repo_index.files.len(),
                repo_index.index_duration_ms
            ),
            repo_index.files.first().map(|f| f.relative_path.clone()),
            None,
        );

        let top_hits = repo_index.query_bm25(brief, 6);
        let mut hit_lines = Vec::new();
        for h in &top_hits {
            emit_trace(
                &trace_tx,
                "Castforge Local Engine",
                None,
                1,
                "read_file_lines",
                "done",
                format!("Inspected {} ({} lines, BM25 {:.2})", h.relative_path, h.line_count, h.score),
                Some(h.relative_path.clone()),
                None,
            );
            let syms = if h.matched_symbols.is_empty() {
                "core module".to_string()
            } else {
                h.matched_symbols.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            };
            hit_lines.push(format!(
                "- **`{}`** ({} lines · score `{:.2}`) — `{}`",
                h.relative_path, h.line_count, h.score, syms
            ));
        }

        if hit_lines.is_empty() {
            for f in repo_index.files.iter().take(5) {
                hit_lines.push(format!(
                    "- **`{}`** ({} lines · `{}`)",
                    f.relative_path, f.line_count, f.language
                ));
            }
        }

        let diagnostics =
            run_workspace_diagnostics_async(workspace_root, Some(&control.cancel)).await;
        emit_trace(
            &trace_tx,
            "Castforge Local Engine",
            None,
            2,
            "run_diagnostics",
            if diagnostics.error_count == 0 { "done" } else { "error" },
            format!(
                "{}: {} error(s), {} warning(s)",
                diagnostics.tool_used, diagnostics.error_count, diagnostics.warning_count
            ),
            None,
            Some(diagnostics.raw_summary.clone()),
        );

        let summary = format!(
            "### Castforge Local Engine — Workspace Analysis\n\n\
            **Prompt:** `{}`\n\n\
            #### Top Ranked Modules (BM25 Index · {} files in {}ms)\n{}\n\n\
            #### Compiler & Verification Gate (`{}`)\n\
            - **Status:** {} (`{} error(s)`, `{} warning(s)`)\n\
            - **Summary:** {}\n\n\
            > *Running on **Castforge Local Engine** (100% offline Rust BM25 + compiler diagnostics). To enable live cloud LLM token streaming and autonomous multi-file synthesis, unlock your API keys in **Customize → Models & Vault** or start a local **Ollama / LM Studio** server.*",
            brief.lines().next().unwrap_or(brief),
            repo_index.files.len(),
            repo_index.index_duration_ms,
            if hit_lines.is_empty() {
                "- Workspace root indexed cleanly.".to_string()
            } else {
                hit_lines.join("\n")
            },
            diagnostics.tool_used,
            if diagnostics.error_count == 0 { "PASSED" } else { "NEEDS ATTENTION" },
            diagnostics.error_count,
            diagnostics.warning_count,
            diagnostics.raw_summary
        );

        if let Some(stx) = &control.stream_tx {
            let _ = stx.send(StreamDelta::Text(summary.clone()));
        }

        return Ok(AutonomousMissionOutcome {
            model_used: "Castforge Local Engine".to_string(),
            architecture_summary: summary,
            tasks: Vec::new(),
            edited_files: Vec::new(),
            swarm_results: Vec::new(),
            verification_notes: vec![format!(
                "Local Rust BM25 index ({} files, {}ms) + {} check completed.",
                repo_index.files.len(),
                repo_index.index_duration_ms,
                diagnostics.tool_used
            )],
            diagnostics,
            total_usage,
            self_heal_attempts: 0,
            web_citations_count,
            mcp_tools_available,
            plan_only,
            reasoning_trace: None,
        });
    }

    // 1. REAL Read-Only Plan Mode: uses read-only tools (search/grep/read/diagnostics) to inspect actual files first!
    if plan_only {
        emit_trace(
            &trace_tx,
            "Planner",
            None,
            0,
            "plan_mode",
            "done",
            "Entering Read-Only Plan Mode (inspecting files without writing)".to_string(),
            None,
            None,
        );
        let (summary, _edits, mut notes, diagnostics, agent_usage, _heals, model_used, reasoning_trace) =
            run_native_tool_agent_loop(
                workspace_root,
                repo_index,
                "Planner",
                None,
                &format!("{}{}", expanded_brief, web_context),
                None,
                route,
                effort,
                &mcp_tools,
                &trace_tx,
                true,
                true,
                &control,
            )
            .await?;
        total_usage.accumulate(&agent_usage);
        notes.push(format!(
            "Read-Only Plan Tokens: {} in ({} cached), {} out · Est. ${:.4}",
            total_usage.input_tokens,
            total_usage.cached_input_tokens,
            total_usage.output_tokens,
            total_usage.estimated_cost_usd
        ));
        return Ok(AutonomousMissionOutcome {
            model_used,
            architecture_summary: summary,
            tasks: Vec::new(),
            edited_files: Vec::new(),
            swarm_results: Vec::new(),
            verification_notes: notes,
            diagnostics,
            total_usage,
            self_heal_attempts: 0,
            web_citations_count,
            mcp_tools_available,
            plan_only: true,
            reasoning_trace,
        });
    }

    let repo_map = repo_index.build_repo_map_for_prompt(workspace_root, brief, 11_000);

    // 2. Parallel Worktree Swarm Decomposition (when explicitly requested via Auto/Swarm mode)
    if parallel_swarm {
        emit_trace(
            &trace_tx,
            "Orchestrator",
            None,
            1,
            "plan_dag",
            "running",
            "Decomposing mission into non-overlapping parallel worktree tasks".to_string(),
            None,
            None,
        );
        let plan_prompt = format!(
            "Mission: {brief}{web_context}\n\n{repo_map}\n\n\
Return STRICT JSON: {{ \"architecture_summary\": string, \"tasks\": [{{ \"title\": string, \"role\": string, \"worktree_branch\": string, \"owned_files\": string[], \"summary\": string }}], \"verification_notes\": string[] }}\n\
CRITICAL: Assign strictly non-overlapping owned_files so parallel agents never conflict."
        );
        let (parsed, usage, model_used) = run_cancellable(
            &control.cancel,
            crate::engine::llm_router::call_provider_json(
                route,
                "You are Castforge Principal Orchestrator. Produce a concrete, non-overlapping parallel worktree DAG.",
                &plan_prompt,
            ),
        )
        .await?;
        total_usage.accumulate(&usage);

        let architecture_summary = parsed["architecture_summary"]
            .as_str()
            .unwrap_or("Parallel execution plan ready.")
            .to_string();
        let tasks: Vec<PlannedAgentTask> =
            serde_json::from_value(parsed["tasks"].clone()).unwrap_or_default();
        let mut verification_notes: Vec<String> =
            serde_json::from_value(parsed["verification_notes"].clone()).unwrap_or_default();

        let lock_assignments: Vec<(String, Vec<String>)> = tasks
            .iter()
            .map(|t| (t.title.clone(), t.owned_files.clone()))
            .collect();
        let conflicts = detect_file_lock_conflicts(&lock_assignments);
        if !conflicts.is_empty() {
            verification_notes.push(format!(
                "Warning: {} file-lock overlap(s) detected and serialized safely.",
                conflicts.len()
            ));
        }

        emit_trace(
            &trace_tx,
            "Orchestrator",
            None,
            1,
            "plan_dag",
            "done",
            format!(
                "Decomposed into {} task(s) ({} file-lock conflicts)",
                tasks.len(),
                conflicts.len()
            ),
            None,
            Some(architecture_summary.clone()),
        );

        if !tasks.is_empty() && conflicts.is_empty() {
            let swarm_results = run_parallel_worktree_swarm(
                workspace_root,
                &expanded_brief,
                &tasks,
                route,
                effort,
                &mcp_tools,
                &trace_tx,
                &control,
            )
            .await;

            let mut all_edits = Vec::new();
            for sr in &swarm_results {
                total_usage.accumulate(&sr.usage);
                all_edits.extend(sr.edited_files.clone());
                verification_notes.push(format!(
                    "[{}] branch {}: {} edit(s), {}",
                    sr.agent_name,
                    sr.worktree_branch,
                    sr.edited_files.len(),
                    sr.diagnostics.raw_summary
                ));
                if !sr.worktree_branch.starts_with("local/") && !sr.edited_files.is_empty() {
                    match merge_agent_worktree(workspace_root, &sr.worktree_branch) {
                        Ok(merge_msg) => {
                            verification_notes.push(format!(
                                "Merged worktree '{}' into workspace ({}).",
                                sr.worktree_branch,
                                if merge_msg.is_empty() { "clean merge" } else { &merge_msg }
                            ));
                            emit_trace(
                                &trace_tx,
                                &sr.agent_name,
                                Some(sr.worktree_branch.clone()),
                                0,
                                "merge_worktree",
                                "done",
                                format!("Merged worktree '{}' back into main repo", sr.worktree_branch),
                                None,
                                None,
                            );
                            let _ = remove_agent_worktree(workspace_root, Path::new(&sr.worktree_path));
                        }
                        Err(merge_err) => {
                            verification_notes.push(format!(
                                "Merge conflict/warning on '{}' (aborted safely; worktree preserved): {}",
                                sr.worktree_branch, merge_err
                            ));
                            emit_trace(
                                &trace_tx,
                                &sr.agent_name,
                                Some(sr.worktree_branch.clone()),
                                0,
                                "merge_worktree",
                                "error",
                                format!("Merge aborted cleanly on '{}': {}", sr.worktree_branch, merge_err),
                                None,
                                None,
                            );
                        }
                    }
                }
            }
            let diagnostics =
                run_workspace_diagnostics_async(workspace_root, Some(&control.cancel)).await;
            return Ok(AutonomousMissionOutcome {
                model_used,
                architecture_summary,
                tasks,
                edited_files: all_edits,
                swarm_results,
                verification_notes,
                diagnostics,
                total_usage,
                self_heal_attempts: 0,
                web_citations_count,
                mcp_tools_available,
                plan_only: false,
                reasoning_trace: None,
            });
        }
    }

    // 3. Single-Agent Deep Native Tool-Calling Loop (Surgical Patching + Interactive Ask + Context Compaction + Self-Healing)
    let (summary, edited_files, mut notes, diagnostics, agent_usage, heal_count, model_used, reasoning_trace) =
        run_native_tool_agent_loop(
            workspace_root,
            repo_index,
            "Castforge Agent",
            None,
            &format!("{}{}", expanded_brief, web_context),
            None,
            route,
            effort,
            &mcp_tools,
            &trace_tx,
            false,
            true,
            &control,
        )
        .await?;
    total_usage.accumulate(&agent_usage);
    notes.push(format!(
        "Tokens: {} in ({} cached), {} out · Est. ${:.4}",
        total_usage.input_tokens,
        total_usage.cached_input_tokens,
        total_usage.output_tokens,
        total_usage.estimated_cost_usd
    ));

    Ok(AutonomousMissionOutcome {
        model_used,
        architecture_summary: summary,
        tasks: Vec::new(),
        edited_files,
        swarm_results: Vec::new(),
        verification_notes: notes,
        diagnostics,
        total_usage,
        self_heal_attempts: heal_count,
        web_citations_count,
        mcp_tools_available,
        plan_only: false,
        reasoning_trace,
    })
}

/// Spawns real isolated Git worktrees and runs up to 4 specialist coding agents CONCURRENTLY via `tokio::task::JoinSet`.
#[allow(clippy::too_many_arguments)]
async fn run_parallel_worktree_swarm(
    workspace_root: &Path,
    mission_brief: &str,
    tasks: &[PlannedAgentTask],
    route: &ModelRoute,
    effort: ReasoningEffort,
    mcp_tools: &[McpToolInfo],
    trace_tx: &mpsc::UnboundedSender<AgentTraceStep>,
    control: &AgentExecutionControl,
) -> Vec<SwarmAgentResult> {
    let mut join_set: JoinSet<SwarmAgentResult> = JoinSet::new();

    for (idx, task) in tasks.iter().take(4).enumerate() {
        if control.is_cancelled() {
            break;
        }
        let agent_name = format!("Swarm Agent {} ({})", idx + 1, task.role);
        let branch = if task.worktree_branch.trim().is_empty() {
            format!("wt/swarm-{}", idx + 1)
        } else {
            task.worktree_branch.clone()
        };

        let wt_info: Option<GitWorktreeInfo> = create_agent_worktree(
            workspace_root,
            &branch,
            &agent_name,
            task.owned_files.clone(),
        )
        .ok();

        let target_dir: PathBuf = wt_info
            .as_ref()
            .map(|w| PathBuf::from(&w.path))
            .unwrap_or_else(|| workspace_root.to_path_buf());
        let wt_branch_label = wt_info
            .as_ref()
            .map(|w| w.branch.clone())
            .unwrap_or_else(|| format!("local/{}", branch));

        emit_trace(
            trace_tx,
            &agent_name,
            Some(wt_branch_label.clone()),
            0,
            "spawn_worktree",
            "done",
            format!("Isolated worktree ready: {}", target_dir.display()),
            None,
            Some(format!("Owned files: {:?}", task.owned_files)),
        );

        let task_prompt = format!(
            "OVERALL MISSION: {}\nYOUR ASSIGNED TASK: {} — {}\nOWNED FILES (edit ONLY these): {:?}\nUse read_file_lines + surgical edit_file, then run_diagnostics to verify.",
            mission_brief, task.title, task.summary, task.owned_files
        );
        let owned_scope = if task.owned_files.is_empty() {
            None
        } else {
            Some(task.owned_files.clone())
        };
        let route_cloned = route.clone();
        let mcp_cloned = mcp_tools.to_vec();
        let tx_cloned = trace_tx.clone();
        let ctrl_cloned = control.clone();
        let used_isolated_wt = wt_info.is_some();
        let task_title = task.title.clone();

        join_set.spawn(async move {
            let local_index = LargeRepoIndex::build(&target_dir, None);
            match run_native_tool_agent_loop(
                &target_dir,
                &local_index,
                &agent_name,
                Some(wt_branch_label.clone()),
                &task_prompt,
                owned_scope.as_deref(),
                &route_cloned,
                effort,
                &mcp_cloned,
                &tx_cloned,
                false,
                false,
                &ctrl_cloned,
            )
            .await
            {
                Ok((summary, edits, _notes, diags, usage, _heals, _model, _reasoning)) => {
                    if used_isolated_wt && !edits.is_empty() {
                        let _ = commit_worktree_changes(
                            &target_dir,
                            &format!("Swarm [{}]: {}", agent_name, task_title),
                        );
                    }
                    SwarmAgentResult {
                        agent_name,
                        worktree_branch: wt_branch_label,
                        worktree_path: target_dir.to_string_lossy().to_string(),
                        summary,
                        edited_files: edits,
                        diagnostics: diags,
                        usage,
                    }
                }
                Err(err) => SwarmAgentResult {
                    agent_name,
                    worktree_branch: wt_branch_label,
                    worktree_path: target_dir.to_string_lossy().to_string(),
                    summary: format!("Agent stopped: {}", err),
                    edited_files: Vec::new(),
                    diagnostics: run_workspace_diagnostics_async(
                        &target_dir,
                        Some(&ctrl_cloned.cancel),
                    )
                    .await,
                    usage: TokenUsage::default(),
                },
            }
        });
    }

    let mut results = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        if let Ok(res) = joined {
            results.push(res);
        }
    }
    results
}

pub fn normalize_tool_name(name: &str) -> &str {
    match name.trim() {
        "write_file" | "file_write" | "new_file" | "save_file" => "create_file",
        "str_replace" | "search_replace" | "patch_file" | "replace_in_file" => "edit_file",
        "view_file" | "read_file" | "open_file" => "read_file_lines",
        "list_directory" | "ls" | "readdir" => "list_dir",
        "bash" | "shell" | "exec" | "execute_command" | "run_shell" => "run_command",
        "grep" | "ripgrep" | "rg" => "grep_files",
        "glob" | "find_files" => "glob_files",
        "search" | "search_code" => "search_repo",
        other => other,
    }
}

fn arg_str_any<'a>(args: &'a serde_json::Value, keys: &[&str]) -> &'a str {
    for k in keys {
        if let Some(s) = args.get(*k).and_then(|v| v.as_str()) {
            return s;
        }
    }
    ""
}

fn is_pure_readonly_tool(name: &str) -> bool {
    matches!(
        normalize_tool_name(name),
        "read_file_lines" | "list_dir" | "web_search" | "web_fetch"
    )
}

#[allow(clippy::too_many_arguments)]
async fn run_native_tool_agent_loop(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    agent_name: &str,
    worktree_branch: Option<String>,
    brief: &str,
    owned_files_scope: Option<&[String]>,
    route: &ModelRoute,
    effort: ReasoningEffort,
    mcp_tools: &[McpToolInfo],
    trace_tx: &mpsc::UnboundedSender<AgentTraceStep>,
    read_only_plan: bool,
    allow_subagent: bool,
    control: &AgentExecutionControl,
) -> Result<(
    String,
    Vec<AutonomousFileEdit>,
    Vec<String>,
    DiagnosticsReport,
    TokenUsage,
    usize,
    String,
    Option<String>,
)> {
    let mut tools = if read_only_plan {
        build_read_only_tool_specs(mcp_tools)
    } else {
        build_native_tool_specs(mcp_tools)
    };
    if !allow_subagent || control.subagent_depth >= MAX_SUBAGENT_DEPTH {
        tools.retain(|t| t.name != "spawn_subagent");
    }
    let repo_map = repo_index.build_repo_map_for_prompt(workspace_root, brief, 9_000);
    let scope_rule = match owned_files_scope {
        Some(list) => format!(
            "\nSTRICT OWNERSHIP: You may ONLY modify these files: {:?}",
            list
        ),
        None => String::new(),
    };

    let agents_doc = load_agents_md(workspace_root);
    let agents_contract = if agents_doc.exists_on_disk && !agents_doc.content.trim().is_empty() {
        let doc_warnings = scan_untrusted_text(&agents_doc.content);
        let ws_trusted = is_workspace_trusted(workspace_root);
        if !doc_warnings.is_empty() && !ws_trusted {
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                0,
                "agents_md",
                "error",
                format!(
                    "Skipped untrusted {} due to suspicious instruction patterns ({})",
                    agents_doc.filename,
                    doc_warnings.join("; ")
                ),
                Some(agents_doc.filename.clone()),
                None,
            );
            String::new()
        } else {
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                0,
                "agents_md",
                "done",
                format!(
                    "Loaded live {} workspace contract ({} bytes)",
                    agents_doc.filename,
                    agents_doc.content.len()
                ),
                Some(agents_doc.filename.clone()),
                None,
            );
            format!(
                "\n\nWORKSPACE CONTRACT ({}):\n{}",
                agents_doc.filename,
                agents_doc.content.chars().take(4_500).collect::<String>()
            )
        }
    } else {
        String::new()
    };

    let max_turns = effort.max_turns();
    let system_prompt = if read_only_plan {
        format!(
            "You are {}, a Principal Software Architect inside Castforge v3.5 operating in STRICT READ-ONLY PLAN MODE.\n\
{}\n\
WORKFLOW:\n\
1. Do NOT attempt to edit files or run mutating commands.\n\
2. Use search_repo, grep_files, glob_files, list_dir, read_file_lines, git_ops, and run_diagnostics to inspect exact existing files and line numbers.\n\
3. Use todo_write to outline the proposed milestones.\n\
4. Respond with a crystal-clear Markdown architectural implementation plan citing exact file paths, symbol names, edits to make, edge cases, and test commands.{}{}",
            agent_name,
            effort.prompt_directive(),
            scope_rule,
            agents_contract
        )
    } else {
        format!(
            "You are {}, a Principal Systems Engineer inside Castforge v3.5 (100% Pure Rust Claude Code + Codex workbench).\n\
{}\n\
WORKFLOW:\n\
1. If the user asks a simple greeting or general question unrelated to editing files, answer concisely and directly with NO unnecessary tool calls.\n\
2. For engineering, debugging, or repo questions, use search_repo / grep_files / read_file_lines to inspect exact code lines before replying or editing.\n\
3. Use todo_write on multi-step coding tasks to track progress live.\n\
4. Always prefer surgical edit_file (exact old_str -> new_str) or edit_lines instead of rewriting whole files.\n\
5. After editing files, call run_diagnostics and/or non-blocking verification commands (e.g. cargo test, npx tsc --noEmit, npm run build). NEVER start blocking foreground or background dev servers (such as npm run dev, next dev, vite, yarn dev, or commands ending with &); to preview a UI or landing page, write clean HTML/CSS/TSX files directly.\n\
6. When finished, respond with a clear Markdown engineering summary citing exact files, symbols, and verification results, with NO tool calls.{}{}",
            agent_name,
            effort.prompt_directive(),
            scope_rule,
            agents_contract
        )
    };

    let initial_prompt = format!("TASK:\n{}\n\n{}", brief, repo_map);
    let mut conversation: Vec<ConversationTurn> = Vec::new();
    if allow_subagent && !control.prior_history.is_empty() {
        for (role, text) in control.prior_history.iter().rev().take(8).collect::<Vec<_>>().into_iter().rev() {
            let clean = text.trim();
            if clean.is_empty() {
                continue;
            }
            if role.eq_ignore_ascii_case("assistant") || role.eq_ignore_ascii_case("model") {
                conversation.push(ConversationTurn::AssistantTurn {
                    text: clean.chars().take(2_500).collect(),
                    tool_calls: Vec::new(),
                });
            } else {
                conversation.push(ConversationTurn::UserText(clean.chars().take(2_500).collect()));
            }
        }
    }
    if allow_subagent && !control.image_attachments.is_empty() {
        conversation.push(ConversationTurn::UserWithImages {
            text: initial_prompt,
            images: control.image_attachments.clone(),
        });
    } else {
        conversation.push(ConversationTurn::UserText(initial_prompt));
    }

    let mut total_usage = TokenUsage::default();
    let mut edited_files: Vec<AutonomousFileEdit> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut final_summary = if read_only_plan {
        String::from("Read-only inspection complete.")
    } else {
        String::from("Autonomous patching complete.")
    };
    let mut last_model_used = route.model_slug.clone();
    let mut reasoning_acc = String::new();
    let live_branch = worktree_branch
        .clone()
        .unwrap_or_else(|| crate::engine::git_worktree::current_branch(workspace_root));

    let mut loop_guard = ToolLoopGuard::new(control.mission_budget_usd);
    let mut empty_retry_used = false;
    for turn in 1..=max_turns {
        if control.is_cancelled() {
            bail!("Mission cancelled by user.");
        }

        if let Some(budget_stop) = loop_guard.check_budget(&total_usage) {
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                turn,
                "budget_guard",
                "error",
                budget_stop.clone(),
                None,
                None,
            );
            notes.push(budget_stop.clone());
            final_summary = budget_stop;
            break;
        }

        if conversation.len() >= COMPACT_TRIGGER_TURNS {
            let modified_paths: Vec<String> = edited_files.iter().map(|e| e.path.clone()).collect();
            compact_conversation_turns_with_context(&mut conversation, Some(&live_branch), &modified_paths);
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                turn,
                "context_compact",
                "done",
                format!("Compacted earlier tool observations (branch '{}' + {} edited file(s) anchored)", live_branch, modified_paths.len()),
                None,
                None,
            );
        }

        let response = run_cancellable(
            &control.cancel,
            call_provider_with_tools_stream(
                route,
                &system_prompt,
                &conversation,
                &tools,
                control.stream_tx.clone(),
            ),
        )
        .await?;
        total_usage.accumulate(&response.usage);
        last_model_used = response.model_used.clone();
        if let Some(tx) = &control.context_tokens_tx {
            let ctx_tok = response.usage.input_tokens + response.usage.output_tokens;
            let _ = tx.send(ctx_tok);
        }
        if !response.reasoning.trim().is_empty() && reasoning_acc.len() < 16_000 {
            if !reasoning_acc.is_empty() {
                reasoning_acc.push_str("\n---\n");
            }
            let remaining = 16_000usize.saturating_sub(reasoning_acc.len());
            reasoning_acc.extend(response.reasoning.trim().chars().take(remaining));
        }

        if !response.text.trim().is_empty() {
            if let Some(health_warn) = inspect_model_output_health(&response.text) {
                emit_trace(
                    trace_tx,
                    agent_name,
                    worktree_branch.clone(),
                    turn,
                    "output_health",
                    "error",
                    health_warn.clone(),
                    None,
                    None,
                );
                notes.push(health_warn);
            }
            if let Some(tx) = &control.assistant_text_tx {
                let _ = tx.send(response.text.trim().to_string());
            }
        }

        if response.tool_calls.is_empty() {
            if response.text.trim().is_empty() && !empty_retry_used {
                empty_retry_used = true;
                conversation.push(ConversationTurn::UserText(
                    "Your previous response returned empty content and no tool calls. Please inspect/verify or provide your complete answer now.".to_string(),
                ));
                continue;
            }
            if !response.text.trim().is_empty() {
                final_summary = response.text.trim().to_string();
            }
            break;
        }

        let tool_results = dispatch_tool_calls_turn(
            workspace_root,
            repo_index,
            agent_name,
            worktree_branch.clone(),
            turn,
            &response.tool_calls,
            owned_files_scope,
            route,
            mcp_tools,
            read_only_plan,
            control,
            &mut edited_files,
            &mut total_usage,
            trace_tx,
        )
        .await?;

        let mut tripped_reason: Option<String> = None;
        for (tc, res) in response.tool_calls.iter().zip(tool_results.iter()) {
            let args_sig = tc.arguments.to_string();
            if let Some(reason) = loop_guard.record_tool_outcome(&res.tool_name, &args_sig, &res.output) {
                tripped_reason = Some(reason);
                break;
            }
        }

        conversation.push(ConversationTurn::AssistantTurn {
            text: response.text.clone(),
            tool_calls: response.tool_calls.clone(),
        });
        conversation.push(ConversationTurn::ToolResults(tool_results));

        if let Some(reason) = tripped_reason {
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                turn,
                "circuit_breaker",
                "error",
                reason.clone(),
                None,
                None,
            );
            notes.push(reason.clone());
            final_summary = reason;
            break;
        }
    }

    if read_only_plan {
        let diagnostics =
            run_workspace_diagnostics_async(workspace_root, Some(&control.cancel)).await;
        let reasoning_opt = if reasoning_acc.trim().is_empty() {
            None
        } else {
            Some(reasoning_acc)
        };
        return Ok((
            final_summary,
            edited_files,
            notes,
            diagnostics,
            total_usage,
            0,
            last_model_used,
            reasoning_opt,
        ));
    }

    // Automatic Self-Healing Compiler Verification Loop
    let mut diagnostics =
        run_workspace_diagnostics_async(workspace_root, Some(&control.cancel)).await;
    let mut heal_attempts = 0usize;

    emit_trace(
        trace_tx,
        agent_name,
        worktree_branch.clone(),
        max_turns + 1,
        "run_diagnostics",
        if diagnostics.error_count == 0 {
            "done"
        } else {
            "error"
        },
        diagnostics.raw_summary.clone(),
        diagnostics.diagnostics.first().map(|d| d.file.clone()),
        Some(format_diagnostics_for_prompt(&diagnostics)),
    );

    while diagnostics.error_count > 0 && heal_attempts < MAX_SELF_HEAL_RETRIES {
        if control.is_cancelled() {
            bail!("Mission cancelled by user.");
        }
        heal_attempts += 1;
        emit_trace(
            trace_tx,
            agent_name,
            worktree_branch.clone(),
            max_turns + 1 + heal_attempts,
            "self_heal",
            "running",
            format!(
                "Self-healing retry {}/{} for {} compiler error(s)",
                heal_attempts, MAX_SELF_HEAL_RETRIES, diagnostics.error_count
            ),
            diagnostics.diagnostics.first().map(|d| d.file.clone()),
            None,
        );

        let err_text = format_diagnostics_for_prompt(&diagnostics);
        conversation.push(ConversationTurn::UserText(format!(
            "Real compiler check ({}) failed with {} error(s):\n{}\nUse read_file_lines + surgical edit_file to fix every error now.",
            diagnostics.tool_used, diagnostics.error_count, err_text
        )));

        match run_cancellable(
            &control.cancel,
            call_provider_with_tools_stream(
                route,
                &system_prompt,
                &conversation,
                &tools,
                control.stream_tx.clone(),
            ),
        )
        .await
        {
            Ok(resp) => {
                total_usage.accumulate(&resp.usage);
                if !resp.reasoning.trim().is_empty() && reasoning_acc.len() < 16_000 {
                    if !reasoning_acc.is_empty() {
                        reasoning_acc.push_str("\n---\n");
                    }
                    let remaining = 16_000usize.saturating_sub(reasoning_acc.len());
                    reasoning_acc.extend(resp.reasoning.trim().chars().take(remaining));
                }
                if resp.tool_calls.is_empty() {
                    if !resp.text.trim().is_empty() {
                        final_summary = resp.text.trim().to_string();
                    }
                    break;
                }
                let tool_results = dispatch_tool_calls_turn(
                    workspace_root,
                    repo_index,
                    agent_name,
                    worktree_branch.clone(),
                    max_turns + 1 + heal_attempts,
                    &resp.tool_calls,
                    owned_files_scope,
                    route,
                    mcp_tools,
                    false,
                    control,
                    &mut edited_files,
                    &mut total_usage,
                    trace_tx,
                )
                .await?;
                conversation.push(ConversationTurn::AssistantTurn {
                    text: resp.text,
                    tool_calls: resp.tool_calls,
                });
                conversation.push(ConversationTurn::ToolResults(tool_results));
                diagnostics =
                    run_workspace_diagnostics_async(workspace_root, Some(&control.cancel)).await;
                notes.push(format!(
                    "Self-heal #{}: {}",
                    heal_attempts, diagnostics.raw_summary
                ));
            }
            Err(e) => {
                if control.is_cancelled() {
                    return Err(e);
                }
                notes.push(format!("Self-heal #{} error: {}", heal_attempts, e));
                break;
            }
        }
    }

    // Run deterministic Stop lifecycle hooks with closed-loop self-healing recovery
    loop {
        if control.is_cancelled() {
            bail!("Mission cancelled by user.");
        }
        let stop_results = run_stop_hooks(workspace_root);
        let mut failing_hooks = Vec::new();
        for stop_res in &stop_results {
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                max_turns + 4,
                "hook_stop",
                if stop_res.exit_code == 0 {
                    "done"
                } else {
                    "error"
                },
                format!(
                    "Stop hook '{}' (exit {})",
                    stop_res.rule_name, stop_res.exit_code
                ),
                None,
                if stop_res.output.is_empty() {
                    None
                } else {
                    Some(stop_res.output.clone())
                },
            );
            notes.push(format!(
                "Stop hook [{}] exit {}: {}",
                stop_res.rule_name, stop_res.exit_code, stop_res.output
            ));
            if stop_res.exit_code != 0 {
                failing_hooks.push(format!(
                    "[{}] (exit {}): {}",
                    stop_res.rule_name, stop_res.exit_code, stop_res.output
                ));
            }
        }

        if failing_hooks.is_empty() || heal_attempts >= MAX_SELF_HEAL_RETRIES {
            break;
        }

        heal_attempts += 1;
        emit_trace(
            trace_tx,
            agent_name,
            worktree_branch.clone(),
            max_turns + 4 + heal_attempts,
            "self_heal_stop_hook",
            "running",
            format!(
                "Stop-hook failure recovery {}/{}: repairing failing verification gate",
                heal_attempts, MAX_SELF_HEAL_RETRIES
            ),
            None,
            Some(failing_hooks.join("\n")),
        );

        conversation.push(ConversationTurn::UserText(format!(
            "STOP LIFECYCLE VERIFICATION GATE FAILED:\n{}\nFix the underlying code or test issue using edit_file / edit_lines so the Stop hook passes with exit code 0.",
            failing_hooks.join("\n")
        )));

        match run_cancellable(
            &control.cancel,
            call_provider_with_tools_stream(
                route,
                &system_prompt,
                &conversation,
                &tools,
                control.stream_tx.clone(),
            ),
        )
        .await
        {
            Ok(resp) => {
                total_usage.accumulate(&resp.usage);
                if !resp.reasoning.trim().is_empty() && reasoning_acc.len() < 16_000 {
                    if !reasoning_acc.is_empty() {
                        reasoning_acc.push_str("\n---\n");
                    }
                    let remaining = 16_000usize.saturating_sub(reasoning_acc.len());
                    reasoning_acc.extend(resp.reasoning.trim().chars().take(remaining));
                }
                if resp.tool_calls.is_empty() {
                    if !resp.text.trim().is_empty() {
                        final_summary = resp.text.trim().to_string();
                    }
                    break;
                }
                let tool_results = dispatch_tool_calls_turn(
                    workspace_root,
                    repo_index,
                    agent_name,
                    worktree_branch.clone(),
                    max_turns + 4 + heal_attempts,
                    &resp.tool_calls,
                    owned_files_scope,
                    route,
                    mcp_tools,
                    false,
                    control,
                    &mut edited_files,
                    &mut total_usage,
                    trace_tx,
                )
                .await?;
                conversation.push(ConversationTurn::AssistantTurn {
                    text: resp.text,
                    tool_calls: resp.tool_calls,
                });
                conversation.push(ConversationTurn::ToolResults(tool_results));
                diagnostics =
                    run_workspace_diagnostics_async(workspace_root, Some(&control.cancel)).await;
            }
            Err(e) => {
                if control.is_cancelled() {
                    return Err(e);
                }
                notes.push(format!("Stop-hook self-heal error: {}", e));
                break;
            }
        }
    }

    // Honest Verification & Anti-False-Completion Gate (Checklist #16):
    // Never claim a clean completion if compiler diagnostics still report unresolved errors.
    if diagnostics.error_count > 0 {
        let honest_banner = format!(
            "> **Verification Incomplete**: Compiler check (`{}`) reported {} unresolved error(s) after {} self-heal attempt(s). Review diagnostics before accepting changes.\n\n",
            diagnostics.tool_used, diagnostics.error_count, heal_attempts
        );
        if !final_summary.contains("Verification Incomplete") {
            final_summary = format!("{}{}", honest_banner, final_summary);
        }
        notes.push(format!(
            "Verification gate failed: {} error(s) remain in {}",
            diagnostics.error_count, diagnostics.tool_used
        ));
    }

    let reasoning_opt = if reasoning_acc.trim().is_empty() {
        None
    } else {
        Some(reasoning_acc)
    };

    Ok((
        final_summary,
        edited_files,
        notes,
        diagnostics,
        total_usage,
        heal_attempts,
        last_model_used,
        reasoning_opt,
    ))
}

async fn request_operator_approval(
    control: &AgentExecutionControl,
    trace_tx: &mpsc::UnboundedSender<AgentTraceStep>,
    agent_name: &str,
    worktree_branch: Option<String>,
    turn: usize,
    tool_name: &str,
    allow_key: &str,
    target: &str,
    detail: &str,
) -> std::result::Result<(), String> {
    if let Ok(guard) = control.session_allowlist.lock() {
        if guard.contains(allow_key) {
            return Ok(());
        }
    }

    let Some(tx) = &control.approval_tx else {
        if control.permission_mode == PermissionMode::Ask {
            return Err(format!(
                "Approval required for {} ({}) in Ask mode, but no interactive approval channel is attached. Switch to Auto mode or attach an interactive approval handler.",
                tool_name, target
            ));
        }
        return Ok(());
    };

    emit_trace(
        trace_tx,
        agent_name,
        worktree_branch.clone(),
        turn,
        tool_name,
        "running",
        format!("Awaiting operator approval for {} ({})", tool_name, target),
        if target.is_empty() {
            None
        } else {
            Some(target.to_string())
        },
        Some(detail.to_string()),
    );

    let (resp_tx, resp_rx) = oneshot::channel();
    let req = PendingAgentApproval {
        id: format!("apr-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
        agent_name: agent_name.to_string(),
        tool_name: tool_name.to_string(),
        target: target.to_string(),
        detail: detail.to_string(),
        responder: Some(resp_tx),
    };

    if tx.send(req).is_err() {
        return Err("Approval channel closed before operator responded.".to_string());
    }

    tokio::select! {
        res = resp_rx => {
            match res {
                Ok(ApprovalDecision::AllowOnce) => Ok(()),
                Ok(ApprovalDecision::AllowAlways) => {
                    if let Ok(mut guard) = control.session_allowlist.lock() {
                        guard.insert(allow_key.to_string());
                    }
                    Ok(())
                }
                Ok(ApprovalDecision::Deny) | Err(_) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        tool_name,
                        "error",
                        format!("Operator denied {} on '{}'", tool_name, target),
                        None,
                        None,
                    );
                    Err(format!("Operator denied {} on '{}'. Adjust your approach or ask for guidance.", tool_name, target))
                }
            }
        }
        _ = async {
            while !control.is_cancelled() {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        } => Err("Mission cancelled while awaiting operator approval.".to_string()),
    }
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_tool_calls_turn(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    agent_name: &str,
    worktree_branch: Option<String>,
    turn: usize,
    tool_calls: &[NativeToolCall],
    owned_files_scope: Option<&[String]>,
    route: &ModelRoute,
    mcp_tools: &[McpToolInfo],
    read_only_plan: bool,
    control: &AgentExecutionControl,
    edited_files: &mut Vec<AutonomousFileEdit>,
    total_usage: &mut TokenUsage,
    trace_tx: &mpsc::UnboundedSender<AgentTraceStep>,
) -> Result<Vec<ToolResultEntry>> {
    if tool_calls.len() > 1 && tool_calls.iter().all(|tc| is_pure_readonly_tool(&tc.name)) {
        // Execute multi-file / web read-only batch concurrently via JoinSet while preserving exact call order
        let mut set: JoinSet<(usize, ToolResultEntry)> = JoinSet::new();
        for (idx, tc) in tool_calls.iter().enumerate() {
            let root = workspace_root.to_path_buf();
            let agent = agent_name.to_string();
            let branch = worktree_branch.clone();
            let call = tc.clone();
            let tx = trace_tx.clone();
            set.spawn(async move {
                let canonical_name = normalize_tool_name(&call.name).to_string();
                let target = call.arguments["path"]
                    .as_str()
                    .or_else(|| call.arguments["file_path"].as_str())
                    .or_else(|| call.arguments["target_file"].as_str())
                    .or_else(|| call.arguments["query"].as_str())
                    .or_else(|| call.arguments["url"].as_str())
                    .unwrap_or("");
                for hook_res in evaluate_pre_tool_hooks(&root, &canonical_name, target) {
                    if hook_res.blocked {
                        let out = format!(
                            "BLOCKED BY PRE_TOOL_USE HOOK ({}): {}",
                            hook_res.rule_name, hook_res.output
                        );
                        return (
                            idx,
                            ToolResultEntry {
                                tool_call_id: call.id,
                                tool_name: call.name,
                                output: out,
                            },
                        );
                    }
                }
                let output = match canonical_name.as_str() {
                    "read_file_lines" => {
                        let path = arg_str_any(&call.arguments, &["path", "file_path", "target_file", "filename"]);
                        let start = call.arguments["start_line"].as_u64().unwrap_or(1) as usize;
                        let max_lines = call.arguments["max_lines"].as_u64().unwrap_or(160) as usize;
                        match read_file_line_slice(&root, path, start, max_lines) {
                            Ok(slice) => {
                                emit_trace(
                                    &tx,
                                    &agent,
                                    branch,
                                    turn,
                                    "read_file_lines",
                                    "done",
                                    format!("Read {} (from line {})", path, start),
                                    Some(path.to_string()),
                                    None,
                                );
                                slice
                            }
                            Err(e) => format!("ERROR: {}", e),
                        }
                    }
                    "list_dir" => {
                        let rel_dir = {
                            let s = arg_str_any(&call.arguments, &["path", "dir", "directory"]).trim();
                            if s.is_empty() { "." } else { s }
                        };
                        let target_dir = if rel_dir.is_empty() || rel_dir == "." {
                            Ok(root.clone())
                        } else {
                            resolve_confined_path(&root, rel_dir)
                        };
                        match target_dir.and_then(|d| Ok(fs::read_dir(d)?)) {
                            Ok(rd) => {
                                let mut rows = Vec::new();
                                for entry in rd.flatten().take(100) {
                                    let name = entry.file_name().to_string_lossy().to_string();
                                    if name == ".env" || name.starts_with(".env.") {
                                        continue;
                                    }
                                    if let Ok(meta) = entry.metadata() {
                                        if meta.is_dir() {
                                            rows.push(format!("[DIR]  {}/", name));
                                        } else {
                                            rows.push(format!("[FILE] {} ({} bytes)", name, meta.len()));
                                        }
                                    }
                                }
                                rows.sort();
                                emit_trace(
                                    &tx,
                                    &agent,
                                    branch,
                                    turn,
                                    "list_dir",
                                    "done",
                                    format!("Listed '{}' ({} entries)", rel_dir, rows.len()),
                                    Some(rel_dir.to_string()),
                                    None,
                                );
                                rows.join("\n")
                            }
                            Err(e) => format!("ERROR listing '{}': {}", rel_dir, e),
                        }
                    }
                    "web_search" => {
                        let query = call.arguments["query"].as_str().unwrap_or("").trim();
                        match search_live_web(query, None).await {
                            Ok(res) => {
                                emit_trace(
                                    &tx,
                                    &agent,
                                    branch,
                                    turn,
                                    "web_search",
                                    "done",
                                    format!(
                                        "Web search '{}' -> {} reference(s)",
                                        query,
                                        res.citations.len()
                                    ),
                                    None,
                                    Some(res.summary.clone()),
                                );
                                let refs = res
                                    .citations
                                    .iter()
                                    .take(5)
                                    .map(|c| format!("- {} ({}): {}", c.title, c.uri, c.snippet))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                wrap_untrusted_tool_output(
                                    "web_search",
                                    &format!("SUMMARY:\n{}\nREFERENCES:\n{}", res.summary, refs),
                                    6_500,
                                )
                            }
                            Err(e) => format!("WEB SEARCH ERROR: {}", e),
                        }
                    }
                    "web_fetch" => {
                        let raw_url = call.arguments["url"].as_str().unwrap_or("").trim();
                        match fetch_public_webpage_clean(raw_url, 6_000).await {
                            Ok((status, clean)) => {
                                emit_trace(
                                    &tx,
                                    &agent,
                                    branch,
                                    turn,
                                    "web_fetch",
                                    "done",
                                    format!("Fetched {} (HTTP {})", raw_url, status),
                                    None,
                                    None,
                                );
                                wrap_untrusted_tool_output(
                                    "web_fetch",
                                    &format!("HTTP {}\n{}", status, clean),
                                    6_500,
                                )
                            }
                            Err(e) => format!("WEB FETCH ERROR: {}", e),
                        }
                    }
                    other => format!("Unknown readonly tool '{}'", other),
                };
                (
                    idx,
                    ToolResultEntry {
                        tool_call_id: call.id,
                        tool_name: call.name,
                        output,
                    },
                )
            });
        }
        let mut ordered: Vec<Option<ToolResultEntry>> = vec![None; tool_calls.len()];
        while let Some(res) = set.join_next().await {
            if control.is_cancelled() {
                bail!("Mission cancelled by user.");
            }
            if let Ok((idx, entry)) = res {
                if idx < ordered.len() {
                    ordered[idx] = Some(entry);
                }
            }
        }
        return Ok(ordered
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                opt.unwrap_or_else(|| ToolResultEntry {
                    tool_call_id: tool_calls[i].id.clone(),
                    tool_name: tool_calls[i].name.clone(),
                    output: "ERROR: Read-only task cancelled or panicked.".to_string(),
                })
            })
            .collect());
    }

    let mut tool_results = Vec::with_capacity(tool_calls.len());
    for tc in tool_calls {
        if control.is_cancelled() {
            bail!("Mission cancelled by user.");
        }
        let obs = dispatch_native_tool(
            workspace_root,
            repo_index,
            agent_name,
            worktree_branch.clone(),
            turn,
            &tc.name,
            &tc.arguments,
            owned_files_scope,
            route,
            mcp_tools,
            read_only_plan,
            control,
            edited_files,
            total_usage,
            trace_tx,
        )
        .await;
        tool_results.push(ToolResultEntry {
            tool_call_id: tc.id.clone(),
            tool_name: tc.name.clone(),
            output: obs,
        });
    }
    Ok(tool_results)
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_native_tool(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    agent_name: &str,
    worktree_branch: Option<String>,
    turn: usize,
    tool_name: &str,
    args: &serde_json::Value,
    owned_files_scope: Option<&[String]>,
    route: &ModelRoute,
    mcp_tools: &[McpToolInfo],
    read_only_plan: bool,
    control: &AgentExecutionControl,
    edited_files: &mut Vec<AutonomousFileEdit>,
    total_usage: &mut TokenUsage,
    trace_tx: &mpsc::UnboundedSender<AgentTraceStep>,
) -> String {
    let canonical_tool = normalize_tool_name(tool_name);
    if read_only_plan
        && matches!(
            canonical_tool,
            "edit_file" | "edit_lines" | "create_file" | "delete_file" | "run_command" | "mcp_call"
        )
    {
        return format!(
            "PLAN MODE ERROR: '{}' is disabled during Read-Only Plan Mode. Inspect files and produce your plan first.",
            tool_name
        );
    }

    let check_scope = |path: &str| -> std::result::Result<(), String> {
        if let Some(allowed) = owned_files_scope {
            let norm = path.replace('\\', "/");
            if !allowed.iter().any(|a| a.replace('\\', "/") == norm) {
                return Err(format!(
                    "File lock denied: '{}' is outside your assigned ownership {:?}",
                    path, allowed
                ));
            }
        }
        Ok(())
    };

    // Deterministic PreToolUse lifecycle hook gate
    let hook_target = args["path"]
        .as_str()
        .or_else(|| args["file_path"].as_str())
        .or_else(|| args["target_file"].as_str())
        .or_else(|| args["command"].as_str())
        .or_else(|| args["cmd"].as_str())
        .or_else(|| args["query"].as_str())
        .or_else(|| args["pattern"].as_str())
        .or_else(|| args["url"].as_str())
        .unwrap_or("");
    for hook_res in evaluate_pre_tool_hooks(workspace_root, canonical_tool, hook_target) {
        if hook_res.blocked {
            record_event(
                workspace_root,
                agent_name,
                "PRE_TOOL_HOOK_BLOCK",
                hook_target,
                RiskTier::Blocked,
                "blocked",
                &format!("{}: {}", hook_res.rule_name, hook_res.output),
            );
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                turn,
                "hook_pre_tool",
                "error",
                format!(
                    "Blocked {} on '{}' by hook '{}'",
                    canonical_tool, hook_target, hook_res.rule_name
                ),
                if hook_target.is_empty() {
                    None
                } else {
                    Some(hook_target.to_string())
                },
                Some(hook_res.output.clone()),
            );
            return format!(
                "BLOCKED BY PRE_TOOL_USE HOOK ({}): {}",
                hook_res.rule_name, hook_res.output
            );
        }
    }

    let tool_output = match canonical_tool {
        "search_repo" => {
            let q = args["query"].as_str().unwrap_or("");
            let hits = repo_index.query_bm25(q, 12);
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch,
                turn,
                "search_repo",
                "done",
                format!("BM25 '{}' -> {} ranked file(s)", q, hits.len()),
                hits.first().map(|h| h.relative_path.clone()),
                None,
            );
            if hits.is_empty() {
                format!(
                    "No indexed matches found for '{}'. Try `glob_files` (e.g. '**/*') or `grep_files`.",
                    q
                )
            } else {
                hits.iter()
                    .map(|h| {
                        format!(
                            "{} (score {:.2}, {} lines) {:?}",
                            h.relative_path, h.score, h.line_count, h.matched_symbols
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        "grep_files" => {
            let pat = args["pattern"].as_str().unwrap_or("");
            let glob_filter = args["glob"].as_str().unwrap_or("").trim();
            let raw_matches = repo_index.grep_on_disk(workspace_root, pat, 60);
            let matches: Vec<String> = if glob_filter.is_empty() {
                raw_matches.into_iter().take(40).collect()
            } else {
                raw_matches
                    .into_iter()
                    .filter(|line| {
                        let path_part = line.split(':').next().unwrap_or("");
                        glob_match(glob_filter, path_part)
                    })
                    .take(40)
                    .collect()
            };
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch,
                turn,
                "grep_files",
                "done",
                format!("Grep '{}' -> {} match(es)", pat, matches.len()),
                matches
                    .first()
                    .and_then(|l| l.split(':').next())
                    .map(|s| s.to_string()),
                None,
            );
            if matches.is_empty() {
                format!("No content matches found for '{}'.", pat)
            } else {
                format!(
                    "Found {} match(es) for '{}':\n{}",
                    matches.len(),
                    pat,
                    matches.join("\n")
                )
            }
        }
        "glob_files" => {
            let pat = args["pattern"].as_str().unwrap_or("").trim();
            let matched: Vec<String> = repo_index
                .files
                .iter()
                .filter(|f| glob_match(pat, &f.relative_path))
                .take(80)
                .map(|f| format!("{} ({} lines)", f.relative_path, f.line_count))
                .collect();
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch,
                turn,
                "glob_files",
                "done",
                format!("Glob '{}' -> {} file(s)", pat, matched.len()),
                None,
                None,
            );
            if matched.is_empty() {
                format!("No files matched glob pattern '{}'.", pat)
            } else {
                matched.join("\n")
            }
        }
        "list_dir" => {
            let rel_dir = {
                let s = arg_str_any(args, &["path", "dir", "directory"]).trim();
                if s.is_empty() { "." } else { s }
            };
            let target_dir = if rel_dir.is_empty() || rel_dir == "." {
                Ok(workspace_root.to_path_buf())
            } else {
                resolve_confined_path(workspace_root, rel_dir)
            };
            match target_dir.and_then(|d| Ok(fs::read_dir(d)?)) {
                Ok(rd) => {
                    let mut rows = Vec::new();
                    for entry in rd.flatten().take(100) {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name == ".env" || name.starts_with(".env.") {
                            continue;
                        }
                        if let Ok(meta) = entry.metadata() {
                            if meta.is_dir() {
                                rows.push(format!("[DIR]  {}/", name));
                            } else {
                                rows.push(format!("[FILE] {} ({} bytes)", name, meta.len()));
                            }
                        }
                    }
                    rows.sort();
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "list_dir",
                        "done",
                        format!("Listed '{}' ({} entries)", rel_dir, rows.len()),
                        Some(rel_dir.to_string()),
                        None,
                    );
                    rows.join("\n")
                }
                Err(e) => format!("ERROR listing '{}': {}", rel_dir, e),
            }
        }
        "read_file_lines" => {
            let path = arg_str_any(args, &["path", "file_path", "target_file", "filename"]);
            let start = args["start_line"].as_u64().unwrap_or(1) as usize;
            let max_lines = args["max_lines"].as_u64().unwrap_or(160) as usize;
            match read_file_line_slice(workspace_root, path, start, max_lines) {
                Ok(slice) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "read_file_lines",
                        "done",
                        format!("Read {} (from line {})", path, start),
                        Some(path.to_string()),
                        None,
                    );
                    slice
                }
                Err(err) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "read_file_lines",
                        "error",
                        err.to_string(),
                        Some(path.to_string()),
                        None,
                    );
                    format!("ERROR: {}", err)
                }
            }
        }
        "edit_file" => {
            let path = arg_str_any(args, &["path", "file_path", "target_file", "filename"]);
            if let Err(lock_err) = check_scope(path) {
                return format!("ERROR: {}", lock_err);
            }
            let old_str = arg_str_any(args, &["old_str", "old_string", "search"]).to_string();
            let new_str = arg_str_any(args, &["new_str", "new_string", "replace"]).to_string();
            if control.permission_mode == PermissionMode::Ask {
                let preview = format!(
                    "- {}\n+ {}",
                    old_str.lines().take(5).collect::<Vec<_>>().join("\n- "),
                    new_str.lines().take(5).collect::<Vec<_>>().join("\n+ ")
                );
                if let Err(deny_msg) = request_operator_approval(
                    control,
                    trace_tx,
                    agent_name,
                    worktree_branch.clone(),
                    turn,
                    "edit_file",
                    "edit_file",
                    path,
                    &preview,
                )
                .await
                {
                    return format!("DENIED: {}", deny_msg);
                }
            }
            let req = SurgicalPatchRequest {
                path: path.to_string(),
                old_str,
                new_str,
                replace_all: args["replace_all"].as_bool().unwrap_or(false),
            };
            let note = args["change_note"].as_str().unwrap_or("Surgical patch");
            match apply_surgical_edit(workspace_root, &req) {
                Ok(outcome) => {
                    record_event(
                        workspace_root,
                        agent_name,
                        "SURGICAL_EDIT",
                        path,
                        RiskTier::WorkspaceWrite,
                        "applied",
                        &format!("+{} -{} ({})", outcome.added_lines, outcome.removed_lines, note),
                    );
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "edit_file",
                        "done",
                        format!(
                            "Patched {} (+{} -{}) — {}",
                            path, outcome.added_lines, outcome.removed_lines, note
                        ),
                        Some(path.to_string()),
                        Some(outcome.diff_preview.clone()),
                    );
                    let edit = AutonomousFileEdit {
                        path: path.to_string(),
                        content: outcome.updated_content,
                        change_note: note.to_string(),
                        agent_name: agent_name.to_string(),
                    };
                    if let Some(tx) = &control.live_edit_tx {
                        let _ = tx.send(edit.clone());
                    }
                    edited_files.push(edit);
                    format!(
                        "PATCH APPLIED (+{} -{}, {} hunk(s)):\n{}",
                        outcome.added_lines,
                        outcome.removed_lines,
                        outcome.hunks_count,
                        outcome.diff_preview
                    )
                }
                Err(err) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "edit_file",
                        "error",
                        format!("Patch failed on {}: {}", path, err),
                        Some(path.to_string()),
                        None,
                    );
                    format!("ERROR: {}", err)
                }
            }
        }
        "edit_lines" => {
            let path = arg_str_any(args, &["path", "file_path", "target_file", "filename"]);
            if let Err(lock_err) = check_scope(path) {
                return format!("ERROR: {}", lock_err);
            }
            let start = args["start_line"].as_u64().unwrap_or(1) as usize;
            let end = args["end_line"].as_u64().unwrap_or(start as u64) as usize;
            let replacement = args["replacement"].as_str().unwrap_or("");
            if control.permission_mode == PermissionMode::Ask {
                let preview = format!(
                    "Replace lines {}-{}\n+ {}",
                    start,
                    end,
                    replacement
                        .lines()
                        .take(6)
                        .collect::<Vec<_>>()
                        .join("\n+ ")
                );
                if let Err(deny_msg) = request_operator_approval(
                    control,
                    trace_tx,
                    agent_name,
                    worktree_branch.clone(),
                    turn,
                    "edit_lines",
                    "edit_lines",
                    path,
                    &preview,
                )
                .await
                {
                    return format!("DENIED: {}", deny_msg);
                }
            }
            let note = args["change_note"].as_str().unwrap_or("Line range patch");
            match apply_line_range_edit(workspace_root, path, start, end, replacement) {
                Ok(outcome) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "edit_lines",
                        "done",
                        format!(
                            "Patched {} L{}-{} (+{} -{})",
                            path, start, end, outcome.added_lines, outcome.removed_lines
                        ),
                        Some(path.to_string()),
                        Some(outcome.diff_preview.clone()),
                    );
                    let edit = AutonomousFileEdit {
                        path: path.to_string(),
                        content: outcome.updated_content,
                        change_note: note.to_string(),
                        agent_name: agent_name.to_string(),
                    };
                    if let Some(tx) = &control.live_edit_tx {
                        let _ = tx.send(edit.clone());
                    }
                    edited_files.push(edit);
                    format!("PATCH APPLIED:\n{}", outcome.diff_preview)
                }
                Err(err) => format!("ERROR: {}", err),
            }
        }
        "create_file" => {
            let path = arg_str_any(args, &["path", "file_path", "target_file", "filename"]);
            if let Err(lock_err) = check_scope(path) {
                return format!("ERROR: {}", lock_err);
            }
            let content = arg_str_any(args, &["content", "code", "text"]);
            let note = args["change_note"].as_str().unwrap_or("Created file");
            if control.permission_mode == PermissionMode::Ask {
                let preview = format!(
                    "Create {} ({} bytes)\n{}",
                    path,
                    content.len(),
                    content.lines().take(6).collect::<Vec<_>>().join("\n")
                );
                if let Err(deny_msg) = request_operator_approval(
                    control,
                    trace_tx,
                    agent_name,
                    worktree_branch.clone(),
                    turn,
                    "create_file",
                    "create_file",
                    path,
                    &preview,
                )
                .await
                {
                    return format!("DENIED: {}", deny_msg);
                }
            }
            match write_confined_file(workspace_root, path, content) {
                Ok(_) => {
                    record_event(
                        workspace_root,
                        agent_name,
                        "CREATE_FILE",
                        path,
                        RiskTier::WorkspaceWrite,
                        "created",
                        note,
                    );
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "create_file",
                        "done",
                        format!("Created {} ({} bytes)", path, content.len()),
                        Some(path.to_string()),
                        None,
                    );
                    let edit = AutonomousFileEdit {
                        path: path.to_string(),
                        content: content.to_string(),
                        change_note: note.to_string(),
                        agent_name: agent_name.to_string(),
                    };
                    if let Some(tx) = &control.live_edit_tx {
                        let _ = tx.send(edit.clone());
                    }
                    edited_files.push(edit);
                    format!("CREATED {} ({} bytes)", path, content.len())
                }
                Err(err) => format!("ERROR: {}", err),
            }
        }
        "delete_file" => {
            let path = arg_str_any(args, &["path", "file_path", "target_file", "filename"]);
            if let Err(lock_err) = check_scope(path) {
                return format!("ERROR: {}", lock_err);
            }
            if is_protected_workspace_path(path) {
                return format!(
                    "ERROR: Security policy forbids deleting protected secret, Git hook, vault, or agent config file '{}'.",
                    path
                );
            }
            let reason = args["reason"].as_str().unwrap_or("Removed obsolete file");
            if control.permission_mode == PermissionMode::Ask {
                if let Err(deny_msg) = request_operator_approval(
                    control,
                    trace_tx,
                    agent_name,
                    worktree_branch.clone(),
                    turn,
                    "delete_file",
                    "delete_file",
                    path,
                    &format!("Delete '{}' — reason: {}", path, reason),
                )
                .await
                {
                    return format!("DENIED: {}", deny_msg);
                }
            }
            match resolve_confined_path(workspace_root, path).and_then(|p| Ok(fs::remove_file(p)?)) {
                Ok(_) => {
                    record_event(
                        workspace_root,
                        agent_name,
                        "DELETE_FILE",
                        path,
                        RiskTier::WorkspaceWrite,
                        "deleted",
                        reason,
                    );
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "delete_file",
                        "done",
                        format!("Deleted {} ({})", path, reason),
                        Some(path.to_string()),
                        None,
                    );
                    format!("DELETED {}", path)
                }
                Err(err) => format!("ERROR deleting '{}': {}", path, err),
            }
        }
        "run_diagnostics" => {
            let report =
                run_workspace_diagnostics_async(workspace_root, Some(&control.cancel)).await;
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch,
                turn,
                "run_diagnostics",
                if report.error_count == 0 {
                    "done"
                } else {
                    "error"
                },
                report.raw_summary.clone(),
                report.diagnostics.first().map(|d| d.file.clone()),
                None,
            );
            format_diagnostics_for_prompt(&report)
        }
        "run_command" => {
            let cmd = arg_str_any(args, &["command", "cmd"]);
            let verdict = evaluate_command_policy(cmd);
            let mut approved_override = false;
            match &verdict {
                PolicyVerdict::Deny { .. } => {}
                PolicyVerdict::RequireApproval { operation, reason } => {
                    if control.approval_tx.is_some() {
                        match request_operator_approval(
                            control,
                            trace_tx,
                            agent_name,
                            worktree_branch.clone(),
                            turn,
                            "run_command",
                            &format!("run_command:op:{}", operation),
                            cmd,
                            reason,
                        )
                        .await
                        {
                            Ok(()) => approved_override = true,
                            Err(deny_msg) => return format!("DENIED: {}", deny_msg),
                        }
                    }
                }
                PolicyVerdict::Allow => {
                    if control.permission_mode == PermissionMode::Ask
                        && control.approval_tx.is_some()
                    {
                        let bin = cmd.split_whitespace().next().unwrap_or("cmd").to_lowercase();
                        match request_operator_approval(
                            control,
                            trace_tx,
                            agent_name,
                            worktree_branch.clone(),
                            turn,
                            "run_command",
                            &format!("run_command:bin:{}", bin),
                            cmd,
                            "Permission mode is set to 'Ask before edits & commands'.",
                        )
                        .await
                        {
                            Ok(()) => approved_override = true,
                            Err(deny_msg) => return format!("DENIED: {}", deny_msg),
                        }
                    }
                }
            }

            // Automatic pre-command safety snapshot (once per mission) so shell side effects stay rewindable
            if !matches!(verdict, PolicyVerdict::Deny { .. })
                && !control.pre_shell_snapshot_taken.swap(true, Ordering::Relaxed)
            {
                let _ = create_checkpoint(
                    workspace_root,
                    &format!("Pre-shell: {}", cmd.chars().take(48).collect::<String>()),
                    CheckpointTrigger::PreMission,
                    &[],
                );
            }

            let res = execute_workspace_command_async(
                workspace_root,
                cmd,
                ShellBackend::PowerShell,
                approved_override,
                45,
                Some(&control.cancel),
            )
            .await;
            record_event(
                workspace_root,
                agent_name,
                "RUN_COMMAND",
                cmd,
                if res.ok {
                    RiskTier::ReadOnly
                } else {
                    RiskTier::Blocked
                },
                if res.ok { "ok" } else { "denied_or_failed" },
                &format!("exit {} | verdict {:?}", res.exit_code, res.verdict),
            );
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch,
                turn,
                "run_command",
                if res.ok { "done" } else { "error" },
                format!("$ {} (exit {})", cmd, res.exit_code),
                None,
                Some(
                    res.stdout
                        .iter()
                        .chain(res.stderr.iter())
                        .take(16)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            );
            let raw_cmd_out = format!(
                "EXIT {}\nSTDOUT:\n{}\nSTDERR:\n{}",
                res.exit_code,
                res.stdout
                    .iter()
                    .take(80)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n"),
                res.stderr
                    .iter()
                    .take(40)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            wrap_untrusted_tool_output("run_command", &raw_cmd_out, 8_000)
        }
        "git_ops" => {
            let op = args["op"].as_str().unwrap_or("status").trim();
            let target = args["target"].as_str().unwrap_or("").trim();
            let git_cmd = match op {
                "diff" => {
                    if target.is_empty() {
                        "git diff --stat".to_string()
                    } else {
                        format!("git diff -- {}", target)
                    }
                }
                "log" => "git log -n 10 --oneline".to_string(),
                "blame" if !target.is_empty() => format!("git blame -L 1,40 -- {}", target),
                "branches" => "git branch -a".to_string(),
                _ => "git status --short".to_string(),
            };
            let res = execute_workspace_command_async(
                workspace_root,
                &git_cmd,
                ShellBackend::DirectTool,
                false,
                45,
                Some(&control.cancel),
            )
            .await;
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch,
                turn,
                "git_ops",
                if res.ok { "done" } else { "error" },
                format!("git {} (exit {})", op, res.exit_code),
                None,
                None,
            );
            res.stdout
                .iter()
                .chain(res.stderr.iter())
                .take(80)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        }
        "web_search" => {
            let query = args["query"].as_str().unwrap_or("").trim();
            match search_live_web(query, None).await {
                Ok(res) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "web_search",
                        "done",
                        format!("Web search '{}' -> {} reference(s)", query, res.citations.len()),
                        None,
                        Some(res.summary.clone()),
                    );
                    let refs = res
                        .citations
                        .iter()
                        .take(5)
                        .map(|c| format!("- {} ({}): {}", c.title, c.uri, c.snippet))
                        .collect::<Vec<_>>()
                        .join("\n");
                    wrap_untrusted_tool_output(
                        "web_search",
                        &format!("SUMMARY:\n{}\nREFERENCES:\n{}", res.summary, refs),
                        6_500,
                    )
                }
                Err(e) => format!("WEB SEARCH ERROR: {}", e),
            }
        }
        "web_fetch" => {
            let raw_url = args["url"].as_str().unwrap_or("").trim();
            match fetch_public_webpage_clean(raw_url, 6_000).await {
                Ok((status, clean)) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "web_fetch",
                        "done",
                        format!("Fetched {} (HTTP {})", raw_url, status),
                        None,
                        None,
                    );
                    wrap_untrusted_tool_output(
                        "web_fetch",
                        &format!("HTTP {}\n{}", status, clean),
                        6_500,
                    )
                }
                Err(e) => format!("WEB FETCH ERROR: {}", e),
            }
        }
        "todo_write" => {
            let mut structured_todos = Vec::new();
            let items: Vec<String> = args["todos"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|item| {
                            let status = item["status"].as_str().unwrap_or("pending").to_string();
                            let task = item["task"].as_str().unwrap_or("").to_string();
                            structured_todos.push(AgentTodoItem {
                                task: task.clone(),
                                status: status.clone(),
                            });
                            let badge = match status.as_str() {
                                "completed" | "done" => "[x]",
                                "in_progress" => "[/]",
                                _ => "[ ]",
                            };
                            format!("{} {}", badge, task)
                        })
                        .collect()
                })
                .unwrap_or_default();

            if let Some(tx) = &control.todo_tx {
                let _ = tx.send(structured_todos);
            }
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch,
                turn,
                "todo_write",
                "done",
                format!("Updated task checklist ({} items)", items.len()),
                None,
                Some(items.join("\n")),
            );
            format!("TODO CHECKLIST UPDATED:\n{}", items.join("\n"))
        }
        "spawn_subagent" => {
            if control.subagent_depth >= MAX_SUBAGENT_DEPTH {
                return format!(
                    "BLOCKED BY SUBAGENT DEPTH GUARD: Maximum subagent recursion depth ({}) reached.",
                    MAX_SUBAGENT_DEPTH
                );
            }
            let role = args["role"].as_str().unwrap_or("Subagent Explorer");
            let question = args["question"].as_str().unwrap_or("");
            emit_trace(
                trace_tx,
                agent_name,
                worktree_branch.clone(),
                turn,
                "spawn_subagent",
                "running",
                format!("Delegating read-only subagent [{}]: {}", role, question),
                None,
                None,
            );
            let sub_control = AgentExecutionControl {
                cancel: control.cancel.clone(),
                permission_mode: PermissionMode::Plan,
                session_allowlist: control.session_allowlist.clone(),
                mission_budget_usd: (control.mission_budget_usd * 0.25).max(0.25),
                subagent_depth: control.subagent_depth.saturating_add(1),
                ..Default::default()
            };
            let sub_agent_label = format!("Subagent ({})", role);
            match Box::pin(run_native_tool_agent_loop(
                workspace_root,
                repo_index,
                &sub_agent_label,
                worktree_branch.clone(),
                question,
                None,
                route,
                ReasoningEffort::Low,
                mcp_tools,
                trace_tx,
                true,
                false,
                &sub_control,
            ))
            .await
            {
                Ok((summary, _edits, _notes, _diags, sub_usage, _heals, _model, _reasoning)) => {
                    total_usage.accumulate(&sub_usage);
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "spawn_subagent",
                        "done",
                        format!("Subagent [{}] completed deep inspection", role),
                        None,
                        None,
                    );
                    format!("Subagent [{}] answer:\n{}", role, summary)
                }
                Err(sub_err) => {
                    let hits = repo_index.query_bm25(question, 6);
                    let mut report_lines = vec![format!(
                        "Subagent [{}] fallback (reason: {}):",
                        role, sub_err
                    )];
                    for h in &hits {
                        report_lines.push(format!(
                            "- {} (BM25 {:.2}, {} lines, symbols: {:?})",
                            h.relative_path, h.score, h.line_count, h.matched_symbols
                        ));
                    }
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "spawn_subagent",
                        "error",
                        format!("Subagent [{}] fell back to BM25 ({})", role, sub_err),
                        None,
                        None,
                    );
                    report_lines.join("\n")
                }
            }
        }
        "mcp_call" => {
            let server = args["server"].as_str().unwrap_or("");
            let tool = args["tool"].as_str().unwrap_or("");
            let tool_args = args["arguments"].clone();
            if control.permission_mode == PermissionMode::Ask {
                let detail = serde_json::to_string_pretty(&tool_args).unwrap_or_default();
                if let Err(deny_msg) = request_operator_approval(
                    control,
                    trace_tx,
                    agent_name,
                    worktree_branch.clone(),
                    turn,
                    "mcp_call",
                    &format!("mcp:{}", server),
                    &format!("{}::{}", server, tool),
                    &detail,
                )
                .await
                {
                    return format!("DENIED: {}", deny_msg);
                }
            }
            match invoke_workspace_mcp_tool(workspace_root, server, tool, tool_args).await {
                Ok(out) => {
                    record_event(
                        workspace_root,
                        agent_name,
                        "MCP_TOOL_CALL",
                        &format!("{}::{}", server, tool),
                        RiskTier::ExternalSideEffect,
                        "ok",
                        "Executed via pooled stdio JSON-RPC 2.0",
                    );
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "mcp_call",
                        "done",
                        format!("MCP {}::{} succeeded", server, tool),
                        None,
                        Some(out.chars().take(400).collect()),
                    );
                    wrap_untrusted_tool_output("mcp_call", &out, 8_000)
                }
                Err(err) => {
                    emit_trace(
                        trace_tx,
                        agent_name,
                        worktree_branch,
                        turn,
                        "mcp_call",
                        "error",
                        format!("MCP {}::{} failed: {}", server, tool, err),
                        None,
                        None,
                    );
                    format!("MCP ERROR: {}", err)
                }
            }
        }
        other => format!("Unknown tool '{}'.", other),
    };

    // Run deterministic PostToolUse hooks on mutations and command execution
    if matches!(
        canonical_tool,
        "edit_file" | "edit_lines" | "create_file" | "delete_file" | "run_command"
    ) {
        let mut post_notes = Vec::new();
        for post_res in run_post_tool_hooks(workspace_root, canonical_tool, hook_target) {
            emit_trace(
                trace_tx,
                agent_name,
                None,
                turn,
                "hook_post_tool",
                if post_res.exit_code == 0 {
                    "done"
                } else {
                    "error"
                },
                format!(
                    "PostToolUse '{}' (exit {})",
                    post_res.rule_name, post_res.exit_code
                ),
                None,
                if post_res.output.is_empty() {
                    None
                } else {
                    Some(post_res.output.clone())
                },
            );
            if !post_res.output.is_empty() {
                post_notes.push(format!("[HOOK {}] {}", post_res.rule_name, post_res.output));
            }
        }
        if !post_notes.is_empty() {
            return format!("{}\n{}", tool_output, post_notes.join("\n"));
        }
    }

    tool_output
}

/// Turn-boundary-safe context compaction: preserves `conversation[0]` and guarantees no
/// `ConversationTurn::ToolResults` is ever orphaned from its preceding `AssistantTurn`.
pub fn compact_conversation_turns(conversation: &mut Vec<ConversationTurn>) {
    compact_conversation_turns_with_context(conversation, None, &[]);
}

/// Turn-boundary-safe context compaction: preserves `conversation[0]`, anchors active git branch
/// and modified files (Claude Code changelog improvement), and never orphans `ToolResults`.
pub fn compact_conversation_turns_with_context(
    conversation: &mut Vec<ConversationTurn>,
    branch_hint: Option<&str>,
    edited_files: &[String],
) {
    if conversation.len() <= 5 {
        return;
    }
    let mut split_idx = conversation.len().saturating_sub(4);
    while split_idx > 1 && matches!(conversation[split_idx], ConversationTurn::ToolResults(_)) {
        split_idx -= 1;
    }
    if split_idx <= 1 {
        return;
    }

    let first = conversation[0].clone();
    let keep_tail = conversation.split_off(split_idx);
    let dropped_summary: String = conversation[1..]
        .iter()
        .map(|turn| match turn {
            ConversationTurn::UserText(txt) => {
                let s: String = txt.chars().take(180).collect();
                format!("[user] {}", s.replace('\n', " "))
            }
            ConversationTurn::UserWithImages { text, images } => {
                let s: String = text.chars().take(180).collect();
                format!("[user +{} image(s)] {}", images.len(), s.replace('\n', " "))
            }
            ConversationTurn::AssistantTurn { text, tool_calls } => {
                let names: Vec<&str> = tool_calls.iter().map(|c| c.name.as_str()).collect();
                let snippet: String = text.chars().take(120).collect();
                format!("[assistant tools={:?}] {}", names, snippet.replace('\n', " "))
            }
            ConversationTurn::ToolResults(entries) => {
                let summary = entries
                    .iter()
                    .map(|e| {
                        let s: String = e.output.chars().take(90).collect();
                        format!("{}: {}", e.tool_name, s.replace('\n', " "))
                    })
                    .collect::<Vec<_>>()
                    .join(" | ");
                format!("[tool_results] {}", summary)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut anchor = String::new();
    if let Some(br) = branch_hint.filter(|b| !b.trim().is_empty()) {
        anchor.push_str(&format!("Active Git Branch: {}\n", br));
    }
    if !edited_files.is_empty() {
        let unique: Vec<String> = edited_files.iter().take(20).cloned().collect();
        anchor.push_str(&format!("Files Edited So Far: {}\n", unique.join(", ")));
    }

    conversation.clear();
    conversation.push(first);
    conversation.push(ConversationTurn::UserText(format!(
        "COMPACTED EARLIER TOOL MEMORY:\n{}{}",
        anchor, dropped_summary
    )));
    conversation.extend(keep_tail);
}

pub fn format_diagnostics_for_prompt(report: &DiagnosticsReport) -> String {
    if report.diagnostics.is_empty() {
        return report.raw_summary.clone();
    }
    report
        .diagnostics
        .iter()
        .take(20)
        .map(|d| format!("{}:{}:{} [{}] {}", d.file, d.line, d.column, d.code, d.message))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn apply_edits_preserving_baseline(
    files: &mut Vec<WorkspaceFile>,
    edits: &[AutonomousFileEdit],
) {
    for edit in edits {
        if let Some(existing) = files.iter_mut().find(|f| f.relative_path == edit.path) {
            existing.content = edit.content.clone();
            existing.owner_agent = Some(edit.agent_name.clone());
        } else {
            files.push(WorkspaceFile {
                relative_path: edit.path.clone(),
                language: crate::engine::workspace::infer_language(&edit.path),
                content: edit.content.clone(),
                original_content: String::new(),
                owner_agent: Some(edit.agent_name.clone()),
                worktree_branch: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::llm_router::NativeToolCall;

    #[test]
    fn compacts_long_tool_conversations_preserving_turn_boundaries() {
        let mut conv: Vec<ConversationTurn> = vec![ConversationTurn::UserText("Initial".into())];
        for i in 1..=5 {
            let tid = format!("tc_{}", i);
            conv.push(ConversationTurn::AssistantTurn {
                text: format!("Step {}", i),
                tool_calls: vec![NativeToolCall {
                    id: tid.clone(),
                    name: "read_file_lines".into(),
                    arguments: serde_json::json!({"path": "a.rs"}),
                    thought_signature: None,
                }],
            });
            conv.push(ConversationTurn::ToolResults(vec![ToolResultEntry {
                tool_call_id: tid,
                tool_name: "read_file_lines".into(),
                output: format!("line {}", i),
            }]));
        }

        compact_conversation_turns(&mut conv);
        assert!(matches!(&conv[0], ConversationTurn::UserText(t) if t == "Initial"));
        assert!(matches!(&conv[1], ConversationTurn::UserText(t) if t.contains("COMPACTED")));
        // First kept turn in tail must NEVER be an orphaned ToolResults!
        assert!(!matches!(&conv[2], ConversationTurn::ToolResults(_)));
    }

    #[test]
    fn exposes_all_sixteen_claude_code_and_codex_native_tools_and_read_only_subset() {
        let specs = build_native_tool_specs(&[]);
        assert_eq!(specs.len(), 16);
        let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"glob_files"));
        assert!(names.contains(&"list_dir"));
        assert!(names.contains(&"delete_file"));
        assert!(names.contains(&"git_ops"));
        assert!(names.contains(&"web_search"));
        assert!(names.contains(&"web_fetch"));
        assert!(names.contains(&"todo_write"));
        assert!(names.contains(&"spawn_subagent"));

        let ro_specs = build_read_only_tool_specs(&[]);
        let ro_names: Vec<&str> = ro_specs.iter().map(|s| s.name.as_str()).collect();
        assert!(!ro_names.contains(&"edit_file"));
        assert!(!ro_names.contains(&"edit_lines"));
        assert!(!ro_names.contains(&"create_file"));
        assert!(!ro_names.contains(&"delete_file"));
        assert!(!ro_names.contains(&"run_command"));
        assert!(ro_names.contains(&"read_file_lines"));
        assert!(ro_names.contains(&"search_repo"));
    }

    #[test]
    fn normalizes_llm_tool_aliases_and_preserves_git_branch_on_compaction() {
        assert_eq!(normalize_tool_name("write_file"), "create_file");
        assert_eq!(normalize_tool_name("str_replace"), "edit_file");
        assert_eq!(normalize_tool_name("view_file"), "read_file_lines");
        assert_eq!(normalize_tool_name("bash"), "run_command");

        let mut conv: Vec<ConversationTurn> = vec![ConversationTurn::UserText("Start".into())];
        for i in 1..=5 {
            conv.push(ConversationTurn::AssistantTurn {
                text: format!("Step {}", i),
                tool_calls: vec![],
            });
            conv.push(ConversationTurn::UserText(format!("Next {}", i)));
        }
        compact_conversation_turns_with_context(
            &mut conv,
            Some("feat/website-preview"),
            &["index.html".into(), "styles.css".into()],
        );
        assert!(matches!(
            &conv[1],
            ConversationTurn::UserText(t)
                if t.contains("feat/website-preview") && t.contains("index.html")
        ));
    }
}
