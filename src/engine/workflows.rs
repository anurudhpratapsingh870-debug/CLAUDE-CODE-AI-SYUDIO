use crate::engine::audit::{record_event, RiskTier};
use crate::engine::autonomous_agent::{
    run_autonomous_v3_mission_with_effort, AgentTraceStep,
};
use crate::engine::diagnostics::run_workspace_diagnostics;
use crate::engine::llm_router::ModelRoute;
use crate::engine::mcp_client::invoke_workspace_mcp_tool;
use crate::engine::repo_index::LargeRepoIndex;
use crate::engine::sandbox::{execute_workspace_command, ShellBackend};
use crate::engine::sessions::{PermissionMode, ReasoningEffort};
use crate::engine::web_search::validate_public_url;
use anyhow::{bail, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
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
                },
                WorkflowNode {
                    id: "node-2".to_string(),
                    title: "Run Git Status Verification".to_string(),
                    kind: WorkflowNodeKind::ShellVerification {
                        command_template: "git status --short".to_string(),
                    },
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
                },
                WorkflowNode {
                    id: "node-audit-2".to_string(),
                    title: "Autonomous Security & Diff Review Agent".to_string(),
                    kind: WorkflowNodeKind::AgentMission {
                        prompt_template: "Audit recent changes and webhook payload ({{trigger.payload}}) for security regressions and missing tests.".to_string(),
                        permission_mode: PermissionMode::Plan,
                        effort: ReasoningEffort::High,
                    },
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

/// Executes a complete Make/Integromat-style multi-node DAG workflow pipeline deterministically.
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

    for node in &pipeline.nodes {
        let node_t0 = Instant::now();
        let badge = node.kind.badge().to_string();

        let (status, exit_code, output) = match &node.kind {
            WorkflowNodeKind::FilterCondition {
                operator,
                target_value,
            } => {
                let expected = interpolate_workflow_template(
                    target_value,
                    trigger_payload,
                    &prev_output,
                    prev_exit_code,
                    workspace_root,
                    &node_outputs,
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
                        let diag = run_workspace_diagnostics(workspace_root);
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
                            "Filter [{}] not satisfied (target: '{}'); halting downstream nodes.",
                            operator.label(),
                            expected
                        ),
                    )
                }
            }
            WorkflowNodeKind::ShellVerification { command_template } => {
                let cmd = interpolate_workflow_template(
                    command_template,
                    trigger_payload,
                    &prev_output,
                    prev_exit_code,
                    workspace_root,
                    &node_outputs,
                );
                let res =
                    execute_workspace_command(workspace_root, &cmd, ShellBackend::DirectTool, false);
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
                    &prev_output,
                    prev_exit_code,
                    workspace_root,
                    &node_outputs,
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
                    &prev_output,
                    prev_exit_code,
                    workspace_root,
                    &node_outputs,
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
                    &prev_output,
                    prev_exit_code,
                    workspace_root,
                    &node_outputs,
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
                let msg = interpolate_workflow_template(
                    commit_message_template,
                    trigger_payload,
                    &prev_output,
                    prev_exit_code,
                    workspace_root,
                    &node_outputs,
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

                let run_git = |args: &[&str]| -> std::result::Result<(i32, String), String> {
                    let mut cmd = std::process::Command::new("git");
                    cmd.args(args)
                        .current_dir(workspace_root)
                        .env_remove("GEMINI_API_KEY")
                        .env_remove("OPENAI_API_KEY")
                        .env_remove("ANTHROPIC_API_KEY")
                        .env_remove("DEEPSEEK_API_KEY")
                        .env_remove("QWEN_API_KEY")
                        .env_remove("NVIDIA_API_KEY");
                    #[cfg(target_os = "windows")]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x0800_0000);
                    }
                    match cmd.output() {
                        Ok(out) => {
                            let combined = format!(
                                "{}{}",
                                String::from_utf8_lossy(&out.stdout),
                                String::from_utf8_lossy(&out.stderr)
                            )
                            .trim()
                            .to_string();
                            Ok((out.status.code().unwrap_or(-1), combined))
                        }
                        Err(e) => Err(format!("Failed launching git: {}", e)),
                    }
                };

                match run_git(&["status", "--porcelain"]) {
                    Err(e) => ("failed".to_string(), 1, e),
                    Ok((code, _)) if code != 0 => (
                        "failed".to_string(),
                        code,
                        "Directory is not a Git repository or git status failed.".to_string(),
                    ),
                    Ok((_, dirty_out)) => {
                        if !branch_clean.is_empty() {
                            if let Ok((b_code, b_err)) = run_git(&["checkout", "-B", &branch_clean]) {
                                if b_code != 0 {
                                    return WorkflowRunOutcome {
                                        workflow_id: pipeline.id.clone(),
                                        workflow_name: pipeline.name.clone(),
                                        finished_at: Utc::now().format("%H:%M:%S UTC").to_string(),
                                        total_duration_ms: t_start.elapsed().as_millis(),
                                        overall_status: "Failed".to_string(),
                                        node_traces: vec![NodeExecutionResult {
                                            node_id: node.id.clone(),
                                            node_title: node.title.clone(),
                                            kind_badge: badge,
                                            status: "failed".to_string(),
                                            exit_code: b_code,
                                            duration_ms: node_t0.elapsed().as_millis(),
                                            output: format!("git checkout -B {} failed: {}", branch_clean, b_err),
                                        }],
                                    };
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
                            let _ = run_git(&["add", "-A"]);
                            match run_git(&["commit", "-m", &final_msg]) {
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
        };

        let duration_ms = node_t0.elapsed().as_millis();
        node_outputs.insert(node.id.clone(), output.clone());
        prev_output = output.clone();
        prev_exit_code = exit_code;

        let halt = status != "passed";
        if status == "filtered_out" {
            overall_status = "Filtered (Halted Cleanly)".to_string();
        } else if status == "failed" {
            overall_status = "Failed".to_string();
        }

        node_traces.push(NodeExecutionResult {
            node_id: node.id.clone(),
            node_title: node.title.clone(),
            kind_badge: badge,
            status,
            exit_code,
            duration_ms,
            output,
        });

        if halt {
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

/// Spawns a lightweight localhost-only (`127.0.0.1:<port>`) HTTP webhook receiver in Tokio.
/// Accepts `POST /webhook/<route_slug>` and forwards `(route_slug, json_body)` over `webhook_tx`.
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
                let mut buf = vec![0u8; 16_384];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let raw_req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = raw_req.lines().next().unwrap_or("");
                let parts: Vec<&str> = first_line.split_whitespace().collect();
                let path = parts.get(1).copied().unwrap_or("/");
                let route_slug = path
                    .strip_prefix("/webhook/")
                    .unwrap_or(path.trim_start_matches('/'))
                    .to_string();
                let body = raw_req
                    .split("\r\n\r\n")
                    .nth(1)
                    .or_else(|| raw_req.split("\n\n").nth(1))
                    .unwrap_or("{}")
                    .trim()
                    .to_string();
                let _ = tx.send((route_slug.clone(), body));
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
    async fn executes_multi_node_dag_with_filter_router_and_shell_nodes() {
        let dir = std::env::temp_dir().join(format!("cf-wf-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let idx = LargeRepoIndex::default();
        let route = default_model_routes().into_iter().next().unwrap();

        let wf = WorkflowPipeline {
            id: "wf-test-dag".to_string(),
            name: "Filter + Halt Test".to_string(),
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
                },
                WorkflowNode {
                    id: "n2".to_string(),
                    title: "Echo second filter".to_string(),
                    kind: WorkflowNodeKind::FilterCondition {
                        operator: FilterOperator::ExitCodeZero,
                        target_value: String::new(),
                    },
                },
            ],
            last_run_at: None,
            last_status: String::new(),
            last_run_trace: Vec::new(),
            interval_elapsed_secs: 0,
            last_observed_merkle: 0,
            last_observed_commit: String::new(),
        };

        // 1. When payload lacks RELEASE_READY, Node 1 halts cleanly and Node 2 is skipped
        let (tx1, _rx1) = mpsc::unbounded_channel();
        let halted = execute_workflow_pipeline(
            &dir,
            &idx,
            &route,
            &wf,
            "DRAFT_BUILD",
            tx1,
        )
        .await;
        assert_eq!(halted.node_traces.len(), 1);
        assert_eq!(halted.node_traces[0].status, "filtered_out");

        // 2. When payload contains RELEASE_READY, both nodes pass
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
        assert_eq!(passed.node_traces.len(), 2);
        assert_eq!(passed.overall_status, "Succeeded");

        let _ = fs::remove_dir_all(&dir);
    }
}
