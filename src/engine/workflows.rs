use crate::engine::audit::{record_event, RiskTier};
use crate::engine::autonomous_agent::{
    run_autonomous_v3_mission_with_effort, AgentTraceStep,
};
use crate::engine::diagnostics::run_workspace_diagnostics_async;
use crate::engine::llm_router::ModelRoute;
use crate::engine::mcp_client::invoke_workspace_mcp_tool;
use crate::engine::repo_index::{glob_match, LargeRepoIndex};
use crate::engine::sandbox::{execute_workspace_command_async, ShellBackend};
use crate::engine::sessions::{PermissionMode, ReasoningEffort};
use crate::engine::web_search::validate_public_url;
use anyhow::{bail, Context, Result};
use chrono::Utc;
use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

const WORKFLOWS_REL_PATH: &str = ".castforge/workflows.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowTriggerKind {
    ManualOnly,
    IntervalMinutes(u32),
    OnFileChange { glob_filter: String },
    OnGitCommit,
    LocalWebhook { port: u16, route_slug: String },
}

impl WorkflowTriggerKind {
    pub fn label(&self) -> String {
        match self {
            Self::ManualOnly => "Manual Trigger".to_string(),
            Self::IntervalMinutes(m) => format!("Cron: Every {}m", m),
            Self::OnFileChange { glob_filter } => format!("File Watch ({})", glob_filter),
            Self::OnGitCommit => "On Git HEAD Commit".to_string(),
            Self::LocalWebhook { port, route_slug } => {
                format!("Webhook 127.0.0.1:{}/webhook/{}", port, route_slug)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterOperator {
    Contains,
    NotContains,
    Equals,
    ExitCodeZero,
    DiagnosticsZeroErrors,
}

impl FilterOperator {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Contains => "Output Contains",
            Self::NotContains => "Output Not Contains",
            Self::Equals => "Output Equals",
            Self::ExitCodeZero => "Prev Exit Code == 0",
            Self::DiagnosticsZeroErrors => "Compiler Errors == 0",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowNodeKind {
    /// Runs an autonomous Castforge coding/research agent mission with templated prompt `{{trigger.payload}}` / `{{prev.output}}`.
    AgentMission {
        prompt_template: String,
        permission_mode: PermissionMode,
        effort: ReasoningEffort,
    },
    /// Make/Integromat-style deterministic Router/Filter gate that continues or halts the pipeline based on previous output/exit code.
    FilterCondition {
        operator: FilterOperator,
        target_value: String,
    },
    /// Executes a policy-checked local verification or build command (e.g., `cargo test`, `git status --short`).
    ShellVerification {
        command_template: String,
    },
    /// Invokes a pooled MCP server tool (`server_name::tool_name`) with templated JSON payload.
    McpToolAction {
        server_name: String,
        tool_name: String,
        arguments_json_template: String,
    },
    /// Sends an SSRF-validated outbound HTTPS webhook/API request (Make/Integromat HTTP module).
    HttpWebhookAction {
        method: String,
        url: String,
        body_template: String,
    },
    /// Stages and commits verified workspace changes onto a target Git branch.
    GitCommitBranch {
        branch_name: String,
        commit_message_template: String,
    },
}

impl WorkflowNodeKind {
    pub fn badge(&self) -> &'static str {
        match self {
            Self::AgentMission { .. } => "AGENT",
            Self::FilterCondition { .. } => "FILTER",
            Self::ShellVerification { .. } => "SHELL",
            Self::McpToolAction { .. } => "MCP",
            Self::HttpWebhookAction { .. } => "HTTP",
            Self::GitCommitBranch { .. } => "GIT",
        }
    }

    pub fn kind_badge(&self) -> &'static str {
        self.badge()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: String,
    pub title: String,
    pub kind: WorkflowNodeKind,
    #[serde(default)]
    pub on_false_node_id: Option<String>,
    #[serde(default)]
    pub retry_count: u8,
}

pub type WorkflowDagNode = WorkflowNode;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeExecutionResult {
    pub node_id: String,
    pub node_title: String,
    pub kind_badge: String,
    pub status: String, // "passed", "filtered_out", "failed"
    pub exit_code: i32,
    pub duration_ms: u128,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowRunOutcome {
    pub workflow_id: String,
    pub workflow_name: String,
    pub finished_at: String,
    pub total_duration_ms: u128,
    pub overall_status: String,
    pub node_traces: Vec<NodeExecutionResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowPipeline {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub trigger: WorkflowTriggerKind,
    pub nodes: Vec<WorkflowNode>,
    pub last_run_at: Option<String>,
    pub last_status: String,
    pub last_run_trace: Vec<NodeExecutionResult>,
    #[serde(default)]
    pub interval_elapsed_secs: u64,
    #[serde(default)]
    pub last_observed_merkle: u64,
    #[serde(default)]
    pub last_observed_commit: String,
}

fn workflows_store_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(WORKFLOWS_REL_PATH)
}

/// Returns built-in Make/Integromat + Codex production workflow templates when none exist on disk yet.
pub fn default_workflow_pipelines() -> Vec<WorkflowPipeline> {
    vec![
        WorkflowPipeline {
            id: "wf-continuous-verify-heal".to_string(),
            name: "Continuous Rust CI Guard + Auto-Heal DAG".to_string(),
            description: "Watches repository Merkle hash changes -> runs compiler diagnostics -> filters on 0 errors -> runs git status check.".to_string(),
            enabled: false,
            trigger: WorkflowTriggerKind::OnFileChange {
                glob_filter: "src/**/*.rs".to_string(),
            },
            nodes: vec![
                WorkflowNode {
                    id: "node-1".to_string(),
                    title: "Run Compiler Diagnostics Gate".to_string(),
                    kind: WorkflowNodeKind::FilterCondition {
                        operator: FilterOperator::DiagnosticsZeroErrors,
                        target_value: "0".to_string(),
                    },
                    on_false_node_id: None,
                    retry_count: 0,
                },
                WorkflowNode {
                    id: "node-2".to_string(),
                    title: "Run Git Status Verification".to_string(),
                    kind: WorkflowNodeKind::ShellVerification {
                        command_template: "git status --short".to_string(),
                    },
                    on_false_node_id: None,
                    retry_count: 0,
                },
            ],
            last_run_at: None,
            last_status: "Ready".to_string(),
            last_run_trace: Vec::new(),
            interval_elapsed_secs: 0,
            last_observed_merkle: 0,
            last_observed_commit: String::new(),
        },
        WorkflowPipeline {
            id: "wf-webhook-pr-reviewer".to_string(),
            name: "Webhook -> Autonomous Code Audit -> Filter -> MCP/Git".to_string(),
            description: "Make/Integromat style multi-node DAG triggered by localhost webhook or cron interval.".to_string(),
            enabled: false,
            trigger: WorkflowTriggerKind::LocalWebhook {
                port: 7878,
                route_slug: "audit".to_string(),
            },
            nodes: vec![
                WorkflowNode {
                    id: "node-audit-1".to_string(),
                    title: "Verify Incoming Payload Filter".to_string(),
                    kind: WorkflowNodeKind::FilterCondition {
                        operator: FilterOperator::NotContains,
                        target_value: "SKIP_CI".to_string(),
                    },
                    on_false_node_id: None,
                    retry_count: 0,
                },
                WorkflowNode {
                    id: "node-audit-2".to_string(),
                    title: "Autonomous Security & Diff Review Agent".to_string(),
                    kind: WorkflowNodeKind::AgentMission {
                        prompt_template: "Audit recent changes and webhook payload ({{trigger.payload}}) for security regressions and missing tests.".to_string(),
                        permission_mode: PermissionMode::Plan,
                        effort: ReasoningEffort::High,
                    },
                    on_false_node_id: None,
                    retry_count: 0,
                },
            ],
            last_run_at: None,
            last_status: "Ready".to_string(),
            last_run_trace: Vec::new(),
            interval_elapsed_secs: 0,
            last_observed_merkle: 0,
            last_observed_commit: String::new(),
        },
    ]
}

pub fn load_workflows(workspace_root: &Path) -> Vec<WorkflowPipeline> {
    let path = workflows_store_path(workspace_root);
    let Ok(raw) = fs::read_to_string(&path) else {
        return default_workflow_pipelines();
    };
    serde_json::from_str::<Vec<WorkflowPipeline>>(&raw)
        .unwrap_or_else(|_| default_workflow_pipelines())
}

pub fn save_workflows(workspace_root: &Path, workflows: &[WorkflowPipeline]) -> Result<()> {
    let path = workflows_store_path(workspace_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(workflows)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path)?;
    }
    Ok(())
}

/// Interpolates Make/Integromat-style template variables (`{{trigger.payload}}`, `{{prev.output}}`, `{{prev.exit_code}}`, `{{workspace}}`, `{{node.<id>.output}}`).
pub fn interpolate_workflow_template(
    template: &str,
    trigger_payload: &str,
    prev_output: &str,
    prev_exit_code: i32,
    workspace_root: &Path,
    node_outputs: &HashMap<String, String>,
) -> String {
    let mut out = template
        .replace("{{trigger.payload}}", trigger_payload)
        .replace("{{prev.output}}", prev_output)
        .replace("{{prev.exit_code}}", &prev_exit_code.to_string())
        .replace("{{workspace}}", &workspace_root.to_string_lossy());

    for (node_id, val) in node_outputs {
        let token = format!("{{{{node.{}.output}}}}", node_id);
        out = out.replace(&token, val);
    }
    out
}

async fn run_git_async(workspace_root: &Path, args: &[&str]) -> std::result::Result<(i32, String), String> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.args(args)
        .current_dir(workspace_root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .env_remove("GEMINI_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("QWEN_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn().map_err(|e| format!("Failed launching git: {}", e))?;
    match tokio::time::timeout(Duration::from_secs(30), child.wait_with_output()).await {
        Ok(Ok(out)) => {
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
            .trim()
            .to_string();
            Ok((out.status.code().unwrap_or(-1), combined))
        }
        Ok(Err(e)) => Err(format!("Git process failed: {}", e)),
        Err(_) => Err("Git command timed out after 30s".to_string()),
    }
}

async fn execute_single_workflow_node(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    route: &ModelRoute,
    node: &WorkflowNode,
    trigger_payload: &str,
    prev_output: &str,
    prev_exit_code: i32,
    node_outputs: &HashMap<String, String>,
    trace_tx: &mpsc::UnboundedSender<AgentTraceStep>,
) -> (String, i32, String) {
    match &node.kind {
        WorkflowNodeKind::FilterCondition {
            operator,
            target_value,
        } => {
            let expected = interpolate_workflow_template(
                target_value,
                trigger_payload,
                prev_output,
                prev_exit_code,
                workspace_root,
                node_outputs,
            );
            let passed = match operator {
                FilterOperator::Contains => {
                    prev_output.to_lowercase().contains(&expected.to_lowercase())
                }
                FilterOperator::NotContains => {
                    !prev_output.to_lowercase().contains(&expected.to_lowercase())
                }
                FilterOperator::Equals => prev_output.trim() == expected.trim(),
                FilterOperator::ExitCodeZero => prev_exit_code == 0,
                FilterOperator::DiagnosticsZeroErrors => {
                    let diag = run_workspace_diagnostics_async(workspace_root, None).await;
                    diag.error_count == 0
                }
            };
            if passed {
                (
                    "passed".to_string(),
                    0,
                    format!("Filter [{}] satisfied.", operator.label()),
                )
            } else {
                (
                    "filtered_out".to_string(),
                    1,
                    format!(
                        "Filter [{}] not satisfied (target: '{}').",
                        operator.label(),
                        expected
                    ),
                )
            }
        }
        WorkflowNodeKind::ShellVerification { command_template } => {
            if !crate::engine::reliability_guard::is_workspace_trusted(workspace_root) {
                return (
                    "failed".to_string(),
                    126,
                    "Blocked ShellVerification node because workspace is untrusted. Trust this folder first."
                        .to_string(),
                );
            }
            let cmd = interpolate_workflow_template(
                command_template,
                trigger_payload,
                prev_output,
                prev_exit_code,
                workspace_root,
                node_outputs,
            );
            let res = execute_workspace_command_async(
                workspace_root,
                &cmd,
                ShellBackend::DirectTool,
                false,
                120,
                None,
            )
            .await;
            let combined = res
                .stdout
                .iter()
                .chain(res.stderr.iter())
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let st = if res.ok { "passed" } else { "failed" };
            (st.to_string(), res.exit_code, combined)
        }
        WorkflowNodeKind::AgentMission {
            prompt_template,
            permission_mode,
            effort,
        } => {
            let prompt = interpolate_workflow_template(
                prompt_template,
                trigger_payload,
                prev_output,
                prev_exit_code,
                workspace_root,
                node_outputs,
            );
            let (tx, mut rx) = mpsc::unbounded_channel();
            let forward_tx = trace_tx.clone();
            tokio::spawn(async move {
                while let Some(step) = rx.recv().await {
                    let _ = forward_tx.send(step);
                }
            });
            let plan_only = *permission_mode == PermissionMode::Plan;
            match run_autonomous_v3_mission_with_effort(
                workspace_root,
                repo_index,
                &prompt,
                route,
                *effort,
                false,
                plan_only,
                false,
                tx,
            )
            .await
            {
                Ok(outcome) => (
                    "passed".to_string(),
                    0,
                    format!(
                        "{} ({} file(s) edited, {} compiler error(s))",
                        outcome.architecture_summary,
                        outcome.edited_files.len(),
                        outcome.diagnostics.error_count
                    ),
                ),
                Err(err) => ("failed".to_string(), 1, format!("Agent mission error: {}", err)),
            }
        }
        WorkflowNodeKind::McpToolAction {
            server_name,
            tool_name,
            arguments_json_template,
        } => {
            let raw_json = interpolate_workflow_template(
                arguments_json_template,
                trigger_payload,
                prev_output,
                prev_exit_code,
                workspace_root,
                node_outputs,
            );
            let parsed_args =
                serde_json::from_str::<serde_json::Value>(&raw_json).unwrap_or_else(|_| {
                    serde_json::json!({ "input": raw_json })
                });
            match invoke_workspace_mcp_tool(workspace_root, server_name, tool_name, parsed_args)
                .await
            {
                Ok(out) => ("passed".to_string(), 0, out),
                Err(e) => ("failed".to_string(), 1, format!("MCP error: {}", e)),
            }
        }
        WorkflowNodeKind::HttpWebhookAction {
            method,
            url,
            body_template,
        } => {
            let interpolated_body = interpolate_workflow_template(
                body_template,
                trigger_payload,
                prev_output,
                prev_exit_code,
                workspace_root,
                node_outputs,
            );
            match execute_ssrf_safe_http_action(method, url, &interpolated_body).await {
                Ok(resp_body) => ("passed".to_string(), 0, resp_body),
                Err(e) => ("failed".to_string(), 1, format!("HTTP action error: {}", e)),
            }
        }
        WorkflowNodeKind::GitCommitBranch {
            branch_name,
            commit_message_template,
        } => {
            if !crate::engine::reliability_guard::is_workspace_trusted(workspace_root) {
                return (
                    "failed".to_string(),
                    126,
                    "Blocked GitCommitBranch node because workspace is untrusted. Trust this folder first."
                        .to_string(),
                );
            }
            let msg = interpolate_workflow_template(
                commit_message_template,
                trigger_payload,
                prev_output,
                prev_exit_code,
                workspace_root,
                node_outputs,
            );
            let safe_msg: String = msg
                .chars()
                .filter(|c| !matches!(c, '\0' | '\r' | '\n'))
                .take(120)
                .collect();
            let final_msg = if safe_msg.trim().is_empty() {
                "Castforge DAG automated verified commit".to_string()
            } else {
                safe_msg
            };
            let branch_clean: String = branch_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
                .collect();

            match run_git_async(workspace_root, &["status", "--porcelain"]).await {
                Err(e) => ("failed".to_string(), 1, e),
                Ok((code, _)) if code != 0 => (
                    "failed".to_string(),
                    code,
                    "Directory is not a Git repository or git status failed.".to_string(),
                ),
                Ok((_, dirty_out)) => {
                    if !branch_clean.is_empty() {
                        if let Ok((b_code, b_err)) =
                            run_git_async(workspace_root, &["checkout", "-B", &branch_clean]).await
                        {
                            if b_code != 0 {
                                return (
                                    "failed".to_string(),
                                    b_code,
                                    format!("git checkout -B {} failed: {}", branch_clean, b_err),
                                );
                            }
                        }
                    }

                    if dirty_out.trim().is_empty() {
                        (
                            "passed".to_string(),
                            0,
                            format!(
                                "Branch '{}' is clean (no uncommitted changes to commit).",
                                if branch_clean.is_empty() { "HEAD" } else { &branch_clean }
                            ),
                        )
                    } else {
                        let _ = run_git_async(workspace_root, &["add", "-A"]).await;
                        match run_git_async(
                            workspace_root,
                            &["commit", "--no-gpg-sign", "-m", &final_msg],
                        )
                        .await
                        {
                            Ok((0, commit_out)) => (
                                "passed".to_string(),
                                0,
                                format!(
                                    "Committed on branch '{}': {}",
                                    if branch_clean.is_empty() { "HEAD" } else { &branch_clean },
                                    commit_out
                                ),
                            ),
                            Ok((c, err_out)) => (
                                "failed".to_string(),
                                c,
                                format!("git commit failed (exit {}): {}", c, err_out),
                            ),
                            Err(e) => ("failed".to_string(), 1, e),
                        }
                    }
                }
            }
        }
    }
}

/// Executes a complete Make/Integromat-style multi-node DAG workflow pipeline with
/// deterministic conditional branching (`on_false_node_id`) and bounded retries (`retry_count`).
pub async fn execute_workflow_pipeline(
    workspace_root: &Path,
    repo_index: &LargeRepoIndex,
    route: &ModelRoute,
    pipeline: &WorkflowPipeline,
    trigger_payload: &str,
    trace_tx: mpsc::UnboundedSender<AgentTraceStep>,
) -> WorkflowRunOutcome {
    let t_start = Instant::now();
    let mut node_traces = Vec::new();
    let mut node_outputs: HashMap<String, String> = HashMap::new();
    let mut prev_output = trigger_payload.to_string();
    let mut prev_exit_code = 0i32;
    let mut overall_status = "Succeeded".to_string();

    record_event(
        workspace_root,
        "WorkflowEngine",
        "WORKFLOW_START",
        &pipeline.name,
        RiskTier::ReadOnly,
        "running",
        trigger_payload,
    );

    let max_hops = (pipeline.nodes.len() * 3).max(4);
    let mut idx = 0usize;
    let mut hops = 0usize;

    while idx < pipeline.nodes.len() && hops < max_hops {
        hops += 1;
        let node = &pipeline.nodes[idx];
        let node_t0 = Instant::now();
        let badge = node.kind.badge().to_string();
        let max_attempts = (node.retry_count.min(3) as usize) + 1;

        let mut status = String::new();
        let mut exit_code = 1i32;
        let mut output = String::new();
        for attempt in 0..max_attempts {
            let (st, code, out) = execute_single_workflow_node(
                workspace_root,
                repo_index,
                route,
                node,
                trigger_payload,
                &prev_output,
                prev_exit_code,
                &node_outputs,
                &trace_tx,
            )
            .await;
            status = st;
            exit_code = code;
            output = out;
            if status == "passed" || status == "filtered_out" {
                break;
            }
            if attempt + 1 < max_attempts {
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        }

        let duration_ms = node_t0.elapsed().as_millis();
        node_outputs.insert(node.id.clone(), output.clone());
        prev_output = output.clone();
        prev_exit_code = exit_code;

        node_traces.push(NodeExecutionResult {
            node_id: node.id.clone(),
            node_title: node.title.clone(),
            kind_badge: badge,
            status: status.clone(),
            exit_code,
            duration_ms,
            output,
        });

        if status == "passed" {
            idx += 1;
        } else {
            if let Some(target_id) = node.on_false_node_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(jump_idx) = pipeline.nodes.iter().position(|n| n.id == target_id) {
                    if jump_idx != idx {
                        overall_status = "Branched Recovery".to_string();
                        idx = jump_idx;
                        continue;
                    }
                }
            }
            overall_status = if status == "filtered_out" {
                "Filtered (Halted Cleanly)".to_string()
            } else {
                "Failed".to_string()
            };
            break;
        }
    }

    WorkflowRunOutcome {
        workflow_id: pipeline.id.clone(),
        workflow_name: pipeline.name.clone(),
        finished_at: Utc::now().format("%H:%M:%S UTC").to_string(),
        total_duration_ms: t_start.elapsed().as_millis(),
        overall_status,
        node_traces,
    }
}

async fn execute_ssrf_safe_http_action(method: &str, url: &str, body_json: &str) -> Result<String> {
    let validated = validate_public_url(url)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent("Castforge-Native-Workflow-DAG/3.5")
        .build()?;
    let m = method.trim().to_uppercase();
    let req = if m == "GET" {
        client.get(validated.as_str())
    } else {
        client
            .post(validated.as_str())
            .header("Content-Type", "application/json")
            .body(body_json.to_string())
    };
    let resp = req.send().await.context("HTTP workflow action failed")?;
    let code = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&code) {
        bail!("HTTP {} returned status {}: {}", m, code, text);
    }
    Ok(text.chars().take(1200).collect())
}

/// Fast metadata fingerprint for glob-scoped `OnFileChange` workflow triggers (mtime + size FNV-1a).
pub fn scan_glob_fingerprint(workspace_root: &Path, glob_filter: &str) -> u64 {
    let Ok(canonical_root) = fs::canonicalize(workspace_root) else {
        return 0;
    };
    let walker = WalkBuilder::new(&canonical_root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .max_depth(Some(12))
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            if entry.depth() > 0 && entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                return !crate::engine::workspace::IGNORED_DIRS
                    .iter()
                    .any(|ignored| *ignored == name.as_ref());
            }
            true
        })
        .build();

    let mut rows: Vec<(String, u64, u128)> = Vec::new();
    for dent in walker.flatten() {
        if !dent.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let Ok(rel) = dent.path().strip_prefix(&canonical_root) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if !glob_filter.trim().is_empty() && !glob_match(glob_filter, &rel_str) {
            continue;
        }
        let Ok(meta) = dent.metadata() else {
            continue;
        };
        let mtime_nanos = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        rows.push((rel_str, meta.len(), mtime_nanos));
        if rows.len() >= 10_000 {
            break;
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    let mut h: u64 = 0xcbf29ce484222325;
    for (p, len, mtime) in rows {
        for b in p.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        for b in len.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        for b in mtime.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Evaluates enabled workflows in workspace context (supporting glob-matched `OnFileChange` scans,
/// cron `IntervalMinutes`, and `OnGitCommit`).
pub fn evaluate_workspace_background_workflows(
    workspace_root: &Path,
    workflows: &mut [WorkflowPipeline],
    elapsed_tick_secs: u64,
    current_repo_merkle: u64,
    current_git_head: Option<&str>,
) -> Vec<String> {
    let mut due_ids: Vec<String> = Vec::new();
    for wf in workflows.iter_mut() {
        if !wf.enabled {
            continue;
        }
        match &wf.trigger {
            WorkflowTriggerKind::IntervalMinutes(mins) => {
                wf.interval_elapsed_secs += elapsed_tick_secs;
                let threshold = (*mins as u64).max(1) * 60;
                if wf.interval_elapsed_secs >= threshold {
                    wf.interval_elapsed_secs = 0;
                    due_ids.push(wf.id.clone());
                }
            }
            WorkflowTriggerKind::OnFileChange { glob_filter } => {
                let fp = if glob_filter.trim().is_empty() || glob_filter.trim() == "*" {
                    current_repo_merkle
                } else {
                    scan_glob_fingerprint(workspace_root, glob_filter)
                };
                if wf.last_observed_merkle == 0 {
                    wf.last_observed_merkle = fp;
                } else if fp != 0 && wf.last_observed_merkle != fp {
                    wf.last_observed_merkle = fp;
                    due_ids.push(wf.id.clone());
                }
            }
            WorkflowTriggerKind::OnGitCommit => {
                if let Some(head) = current_git_head.map(|h| h.trim()).filter(|h| !h.is_empty()) {
                    if wf.last_observed_commit.is_empty() {
                        wf.last_observed_commit = head.to_string();
                    } else if wf.last_observed_commit != head {
                        wf.last_observed_commit = head.to_string();
                        due_ids.push(wf.id.clone());
                    }
                }
            }
            WorkflowTriggerKind::ManualOnly | WorkflowTriggerKind::LocalWebhook { .. } => {}
        }
    }
    due_ids
}

/// Evaluates which enabled workflows are due to fire right now based on elapsed cron seconds,
/// FNV-1a Merkle root changes, or Git HEAD commit hash changes.
pub fn evaluate_due_background_workflows_with_git(
    workflows: &mut [WorkflowPipeline],
    elapsed_tick_secs: u64,
    current_repo_merkle: u64,
    current_git_head: Option<&str>,
) -> Vec<String> {
    let mut due_ids: Vec<String> = Vec::new();
    for wf in workflows.iter_mut() {
        if !wf.enabled {
            continue;
        }
        match &wf.trigger {
            WorkflowTriggerKind::IntervalMinutes(mins) => {
                wf.interval_elapsed_secs += elapsed_tick_secs;
                let threshold = (*mins as u64).max(1) * 60;
                if wf.interval_elapsed_secs >= threshold {
                    wf.interval_elapsed_secs = 0;
                    due_ids.push(wf.id.clone());
                }
            }
            WorkflowTriggerKind::OnFileChange { .. } => {
                if wf.last_observed_merkle == 0 {
                    wf.last_observed_merkle = current_repo_merkle;
                } else if current_repo_merkle != 0 && wf.last_observed_merkle != current_repo_merkle
                {
                    wf.last_observed_merkle = current_repo_merkle;
                    due_ids.push(wf.id.clone());
                }
            }
            WorkflowTriggerKind::OnGitCommit => {
                if let Some(head) = current_git_head.map(|h| h.trim()).filter(|h| !h.is_empty()) {
                    if wf.last_observed_commit.is_empty() {
                        wf.last_observed_commit = head.to_string();
                    } else if wf.last_observed_commit != head {
                        wf.last_observed_commit = head.to_string();
                        due_ids.push(wf.id.clone());
                    }
                }
            }
            WorkflowTriggerKind::ManualOnly | WorkflowTriggerKind::LocalWebhook { .. } => {}
        }
    }
    due_ids
}

pub fn evaluate_due_background_workflows(
    workflows: &mut [WorkflowPipeline],
    elapsed_tick_secs: u64,
    current_repo_merkle: u64,
) -> Vec<String> {
    evaluate_due_background_workflows_with_git(workflows, elapsed_tick_secs, current_repo_merkle, None)
}

/// Spawns a localhost-only (`127.0.0.1:<port>`) HTTP webhook receiver in Tokio.
/// Reads full headers + `Content-Length` payload (up to 512KB), enforces optional `CASTFORGE_WEBHOOK_SECRET`,
/// and forwards `(route_slug, json_body)` over `webhook_tx`.
pub fn spawn_localhost_webhook_listener(
    tokio_handle: &tokio::runtime::Handle,
    port: u16,
    webhook_tx: mpsc::UnboundedSender<(String, String)>,
) {
    tokio_handle.spawn(async move {
        let addr = format!("127.0.0.1:{}", port);
        let Ok(listener) = TcpListener::bind(&addr).await else {
            return;
        };
        while let Ok((mut stream, _peer)) = listener.accept().await {
            let tx = webhook_tx.clone();
            tokio::spawn(async move {
                let mut raw = Vec::with_capacity(4096);
                let mut chunk = [0u8; 4096];
                let mut header_end: Option<usize> = None;

                while raw.len() < 32 * 1024 {
                    let Ok(Ok(n)) = tokio::time::timeout(
                        Duration::from_secs(5),
                        stream.read(&mut chunk),
                    )
                    .await
                    else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        break;
                    }
                    if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
                        header_end = Some(pos + 2);
                        break;
                    }
                }

                let Some(h_end) = header_end else {
                    let _ = stream
                        .write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                };

                let headers_str = String::from_utf8_lossy(&raw[..h_end]).to_string();
                let first_line = headers_str.lines().next().unwrap_or("");
                let parts: Vec<&str> = first_line.split_whitespace().collect();
                let method = parts.first().copied().unwrap_or("GET").to_uppercase();
                let path = parts.get(1).copied().unwrap_or("/");
                let route_slug = path
                    .strip_prefix("/webhook/")
                    .unwrap_or(path.trim_start_matches('/'))
                    .split('?')
                    .next()
                    .unwrap_or("")
                    .to_string();

                let mut content_len = 0usize;
                let mut supplied_secret = String::new();
                for line in headers_str.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        let kl = k.trim().to_lowercase();
                        let vt = v.trim();
                        if kl == "content-length" {
                            content_len = vt.parse::<usize>().unwrap_or(0).min(512 * 1024);
                        } else if kl == "x-castforge-secret" {
                            supplied_secret = vt.to_string();
                        } else if kl == "authorization" {
                            if let Some(b) = vt.strip_prefix("Bearer ").or_else(|| vt.strip_prefix("bearer ")) {
                                supplied_secret = b.trim().to_string();
                            }
                        }
                    }
                }

                if let Ok(expected_secret) = std::env::var("CASTFORGE_WEBHOOK_SECRET") {
                    if !expected_secret.trim().is_empty()
                        && !crate::engine::reliability_guard::constant_time_eq(
                            &supplied_secret,
                            expected_secret.trim(),
                        )
                    {
                        let _ = stream
                            .write_all(b"HTTP/1.1 401 Unauthorized\r\nConnection: close\r\n\r\n{\"error\":\"Invalid webhook secret\"}")
                            .await;
                        return;
                    }
                }

                if method != "POST" {
                    let _ = stream
                        .write_all(b"HTTP/1.1 405 Method Not Allowed\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                }

                let mut body_bytes = raw[h_end..].to_vec();
                while body_bytes.len() < content_len {
                    let remaining = (content_len - body_bytes.len()).min(chunk.len());
                    let Ok(Ok(n)) = tokio::time::timeout(
                        Duration::from_secs(5),
                        stream.read(&mut chunk[..remaining]),
                    )
                    .await
                    else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    body_bytes.extend_from_slice(&chunk[..n]);
                }
                if content_len > 0 && body_bytes.len() > content_len {
                    body_bytes.truncate(content_len);
                }

                let body_str = String::from_utf8_lossy(&body_bytes).trim().to_string();
                let payload = if body_str.is_empty() { "{}".to_string() } else { body_str };
                let _ = tx.send((route_slug.clone(), payload));
                let resp = format!(
                    "HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{{\"accepted\":true,\"route\":\"{}\"}}",
                    route_slug
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::llm_router::default_model_routes;

    #[test]
    fn interpolates_make_integromat_workflow_variables_and_evaluates_triggers() {
        let mut node_map = HashMap::new();
        node_map.insert("node-1".to_string(), "3 files verified".to_string());
        let rendered = interpolate_workflow_template(
            "Payload={{trigger.payload}} | Prev={{prev.output}} (exit {{prev.exit_code}}) | N1={{node.node-1.output}}",
            r#"{"pr":42}"#,
            "cargo test ok",
            0,
            Path::new("/repo"),
            &node_map,
        );
        assert!(rendered.contains(r#"Payload={"pr":42}"#));
        assert!(rendered.contains("Prev=cargo test ok (exit 0)"));
        assert!(rendered.contains("N1=3 files verified"));

        let mut workflows = default_workflow_pipelines();
        workflows[0].enabled = true;
        // Initial merkle baseline
        let due0 = evaluate_due_background_workflows(&mut workflows, 10, 0x1111);
        assert!(due0.is_empty());
        // Changed merkle triggers OnFileChange workflow automatically
        let due1 = evaluate_due_background_workflows(&mut workflows, 10, 0x2222);
        assert_eq!(due1.len(), 1);
        assert_eq!(due1[0], "wf-continuous-verify-heal");
    }

    #[tokio::test]
    async fn executes_multi_node_dag_with_filter_router_branching_and_shell_nodes() {
        let dir = std::env::temp_dir().join(format!("cf-wf-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let idx = LargeRepoIndex::default();
        let route = default_model_routes().into_iter().next().unwrap();

        let wf = WorkflowPipeline {
            id: "wf-test-dag".to_string(),
            name: "Filter + Branch Test".to_string(),
            description: String::new(),
            enabled: true,
            trigger: WorkflowTriggerKind::ManualOnly,
            nodes: vec![
                WorkflowNode {
                    id: "n1".to_string(),
                    title: "Require RELEASE_READY token".to_string(),
                    kind: WorkflowNodeKind::FilterCondition {
                        operator: FilterOperator::Contains,
                        target_value: "RELEASE_READY".to_string(),
                    },
                    on_false_node_id: Some("n3".to_string()),
                    retry_count: 0,
                },
                WorkflowNode {
                    id: "n2".to_string(),
                    title: "Normal pass gate".to_string(),
                    kind: WorkflowNodeKind::FilterCondition {
                        operator: FilterOperator::ExitCodeZero,
                        target_value: String::new(),
                    },
                    on_false_node_id: None,
                    retry_count: 0,
                },
                WorkflowNode {
                    id: "n3".to_string(),
                    title: "Fallback recovery notice".to_string(),
                    kind: WorkflowNodeKind::FilterCondition {
                        operator: FilterOperator::Contains,
                        target_value: "Filter".to_string(),
                    },
                    on_false_node_id: None,
                    retry_count: 0,
                },
            ],
            last_run_at: None,
            last_status: String::new(),
            last_run_trace: Vec::new(),
            interval_elapsed_secs: 0,
            last_observed_merkle: 0,
            last_observed_commit: String::new(),
        };

        // 1. When payload lacks RELEASE_READY, n1 jumps to n3 via on_false_node_id!
        let (tx1, _rx1) = mpsc::unbounded_channel();
        let branched = execute_workflow_pipeline(
            &dir,
            &idx,
            &route,
            &wf,
            "DRAFT_BUILD",
            tx1,
        )
        .await;
        assert_eq!(branched.node_traces.len(), 2);
        assert_eq!(branched.node_traces[0].node_id, "n1");
        assert_eq!(branched.node_traces[0].status, "filtered_out");
        assert_eq!(branched.node_traces[1].node_id, "n3");
        assert_eq!(branched.node_traces[1].status, "passed");

        // 2. When payload contains RELEASE_READY, all nodes run linearly
        let (tx2, _rx2) = mpsc::unbounded_channel();
        let passed = execute_workflow_pipeline(
            &dir,
            &idx,
            &route,
            &wf,
            "RELEASE_READY_v3.5",
            tx2,
        )
        .await;
        assert_eq!(passed.node_traces.len(), 3);
        assert_eq!(passed.overall_status, "Succeeded");

        let _ = fs::remove_dir_all(&dir);
    }
}
