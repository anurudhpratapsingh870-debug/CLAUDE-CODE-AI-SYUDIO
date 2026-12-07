use crate::engine::diagnostics::{run_workspace_diagnostics, CompilerDiagnostic, DiagnosticsReport};
use crate::engine::llm_router::{
    call_provider_json, AutonomousFileEdit, ModelRoute, PlannedAgentTask,
};
use crate::engine::sandbox::{execute_workspace_command, ShellBackend};
use crate::engine::search::search_workspace;
use crate::engine::web_search::search_live_web;
use crate::engine::workspace::{load_workspace_from_disk, write_confined_file, WorkspaceFile};
use anyhow::{bail, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::sync::mpsc;

const MAX_TOOL_TURNS: usize = 6;
const MAX_SELF_HEAL_RETRIES: usize = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentTraceStep {
    pub id: String,
    pub turn: usize,
    pub tool: String,
    pub status: String, // "running" | "done" | "error"
    pub summary: String,
    pub file_path: Option<String>,
    pub detail: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutonomousMissionOutcome {
    pub model_used: String,
    pub architecture_summary: String,
    pub tasks: Vec<PlannedAgentTask>,
    pub edited_files: Vec<AutonomousFileEdit>,
    pub verification_notes: Vec<String>,
    pub diagnostics: DiagnosticsReport,
    pub self_heal_attempts: usize,
    pub web_citations_count: usize,
    pub plan_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineEditOutcome {
    pub file_path: String,
    pub updated_content: String,
    pub summary: String,
    pub model_used: String,
    pub diagnostics: Vec<CompilerDiagnostic>,
}

fn emit_trace(
    tx: &mpsc::UnboundedSender<AgentTraceStep>,
    turn: usize,
    tool: &str,
    status: &str,
    summary: String,
    file_path: Option<String>,
    detail: Option<String>,
) {
    let _ = tx.send(AgentTraceStep {
        id: format!("trace-{}", uuid::Uuid::new_v4().simple()),
        turn,
        tool: tool.to_string(),
        status: status.to_string(),
        summary,
        file_path,
        detail,
        timestamp: Utc::now().format("%H:%M:%S").to_string(),
    });
}

/// Runs a true Multi-Turn Tool-Calling ReAct Autonomous Agent with automatic Self-Healing Compiler Verification:
/// - Supports tools: `list_files`, `read_file`, `grep_search`, `write_file`, `run_diagnostics`, `run_tests`, `finish`
/// - Streams live `AgentTraceStep` events directly into the native `egui` Composer timeline
/// - Automatically feeds real compiler errors (`cargo check` / `tsc --noEmit` / `go vet`) back into the model to self-heal!
pub async fn run_self_healing_mission(
    workspace_root: &Path,
    brief: &str,
    route: &ModelRoute,
    enable_web_search: bool,
    plan_only: bool,
    trace_tx: mpsc::UnboundedSender<AgentTraceStep>,
) -> Result<AutonomousMissionOutcome> {
    let mut web_context = String::new();
    let mut web_citations_count = 0usize;

    if enable_web_search {
        emit_trace(
            &trace_tx,
            0,
            "web_search",
            "running",
            format!("Grounding engineering brief via native Rust web search: {}", brief),
            None,
            None,
        );
        if let Ok(res) = search_live_web(brief, None).await {
            web_citations_count = res.citations.len();
            web_context = format!(
                "\nLive Web Grounding Summary:\n{}\nReferences:\n{}",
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
                0,
                "web_search",
                "done",
                format!("Collected {} technical web citations", web_citations_count),
                None,
                Some(res.summary),
            );
        }
    }

    let workspace_files = load_workspace_from_disk(workspace_root).unwrap_or_default();
    let file_index: String = workspace_files
        .iter()
        .take(60)
        .map(|f| format!("- {} ({}, {} lines)", f.relative_path, f.language, f.content.lines().count()))
        .collect::<Vec<_>>()
        .join("\n");

    // Plan-First mode returns structured non-overlapping multi-agent DAG without modifying disk
    if plan_only {
        emit_trace(
            &trace_tx,
            1,
            "plan_architect",
            "running",
            format!("Synthesizing non-overlapping multi-agent worktree DAG via {}", route.display_name),
            None,
            None,
        );
        let plan_prompt = format!(
            "Engineering Mission: {brief}{web_context}\n\nIndexed Workspace Files:\n{file_index}\n\n\
Return STRICT JSON:\n\
{{ \"architecture_summary\": string, \"tasks\": [{{ \"title\", \"role\", \"worktree_branch\", \"owned_files\": string[], \"summary\" }}], \"verification_notes\": string[] }}\n\
Ensure no two coding tasks share any file in owned_files."
        );
        let parsed = call_provider_json(
            route,
            "You are Castforge Principal Architect. Produce a precise multi-agent execution DAG.",
            &plan_prompt,
        )
        .await?;

        let architecture_summary = parsed["architecture_summary"]
            .as_str()
            .unwrap_or("Execution plan ready.")
            .to_string();
        let tasks: Vec<PlannedAgentTask> =
            serde_json::from_value(parsed["tasks"].clone()).unwrap_or_default();
        let verification_notes: Vec<String> =
            serde_json::from_value(parsed["verification_notes"].clone()).unwrap_or_default();

        emit_trace(
            &trace_tx,
            1,
            "plan_architect",
            "done",
            format!("Planned {} specialist worktree tasks (disk untouched).", tasks.len()),
            None,
            Some(architecture_summary.clone()),
        );

        let diagnostics = run_workspace_diagnostics(workspace_root);
        return Ok(AutonomousMissionOutcome {
            model_used: route.model_slug.clone(),
            architecture_summary,
            tasks,
            edited_files: Vec::new(),
            verification_notes,
            diagnostics,
            self_heal_attempts: 0,
            web_citations_count,
            plan_only: true,
        });
    }

    // Multi-Turn ReAct Tool Loop
    let system_prompt = "You are Castforge Autonomous Staff Engineer running inside a 100% pure native Rust IDE.\n\
You inspect real files on disk, write complete compiling code, and self-heal any compiler errors.\n\
At EVERY turn return STRICT valid JSON matching ONE of these two shapes:\n\
1) Tool call turn:\n\
{\n\
  \"action\": \"tool\",\n\
  \"thought\": \"short reasoning\",\n\
  \"tool\": \"read_file\" | \"grep_search\" | \"write_file\" | \"run_diagnostics\" | \"run_tests\",\n\
  \"args\": { \"path\"?: string, \"query\"?: string, \"content\"?: string, \"change_note\"?: string, \"command\"?: string }\n\
}\n\
2) Final completion turn:\n\
{\n\
  \"action\": \"finish\",\n\
  \"architecture_summary\": string,\n\
  \"tasks\": [{ \"title\", \"role\", \"worktree_branch\", \"owned_files\": string[], \"summary\" }],\n\
  \"verification_notes\": string[]\n\
}";

    let mut transcript: Vec<String> = vec![format!(
        "MISSION BRIEF: {brief}{web_context}\n\nWORKSPACE FILE INDEX:\n{file_index}"
    )];
    let mut edited_files: Vec<AutonomousFileEdit> = Vec::new();
    let mut final_summary = String::from("Autonomous engineering mission completed.");
    let mut final_tasks: Vec<PlannedAgentTask> = Vec::new();
    let mut final_notes: Vec<String> = Vec::new();
    let mut self_heal_attempts = 0usize;

    for turn in 1..=MAX_TOOL_TURNS {
        let prompt = format!(
            "{}\n\nRespond with the next JSON action (turn {} of {}). Prefer reading key files first, then writing clean complete files, then finishing.",
            transcript.join("\n\n---\n\n"),
            turn,
            MAX_TOOL_TURNS
        );

        let reply = call_provider_json(route, system_prompt, &prompt).await?;
        let action = reply["action"].as_str().unwrap_or("finish");

        if action == "finish" || turn == MAX_TOOL_TURNS {
            if let Some(s) = reply["architecture_summary"].as_str() {
                final_summary = s.to_string();
            }
            if let Ok(t) = serde_json::from_value::<Vec<PlannedAgentTask>>(reply["tasks"].clone()) {
                if !t.is_empty() {
                    final_tasks = t;
                }
            }
            if let Ok(n) = serde_json::from_value::<Vec<String>>(reply["verification_notes"].clone()) {
                final_notes.extend(n);
            }
            // If model also returned batch edited_files on finish, apply them safely
            if let Ok(batch) = serde_json::from_value::<Vec<AutonomousFileEdit>>(reply["edited_files"].clone()) {
                for edit in batch {
                    write_confined_file(workspace_root, &edit.path, &edit.content)?;
                    emit_trace(
                        &trace_tx,
                        turn,
                        "write_file",
                        "done",
                        format!("Wrote {} ({})", edit.path, edit.change_note),
                        Some(edit.path.clone()),
                        None,
                    );
                    edited_files.push(edit);
                }
            }
            break;
        }

        let tool_name = reply["tool"].as_str().unwrap_or("");
        let args = &reply["args"];
        let thought = reply["thought"].as_str().unwrap_or("Executing workspace tool");

        let tool_observation = execute_agent_tool(
            workspace_root,
            turn,
            tool_name,
            args,
            thought,
            &route.display_name,
            &mut edited_files,
            &trace_tx,
        );
        transcript.push(format!(
            "TURN {} TOOL {} ({}):\n{}",
            turn, tool_name, thought, tool_observation
        ));
    }

    // Automatic Self-Healing Verification Loop against real native compiler diagnostics
    let mut diagnostics = run_workspace_diagnostics(workspace_root);
    emit_trace(
        &trace_tx,
        MAX_TOOL_TURNS + 1,
        "run_diagnostics",
        if diagnostics.error_count == 0 { "done" } else { "error" },
        diagnostics.raw_summary.clone(),
        diagnostics.diagnostics.first().map(|d| d.file.clone()),
        Some(format_diagnostics_for_prompt(&diagnostics)),
    );

    while diagnostics.error_count > 0 && self_heal_attempts < MAX_SELF_HEAL_RETRIES {
        self_heal_attempts += 1;
        emit_trace(
            &trace_tx,
            MAX_TOOL_TURNS + 1 + self_heal_attempts,
            "self_heal",
            "running",
            format!(
                "Self-healing retry {}/{}: repairing {} compiler error(s)",
                self_heal_attempts, MAX_SELF_HEAL_RETRIES, diagnostics.error_count
            ),
            diagnostics.diagnostics.first().map(|d| d.file.clone()),
            None,
        );

        let err_report = format_diagnostics_for_prompt(&diagnostics);
        let current_files = load_workspace_from_disk(workspace_root).unwrap_or_default();
        let relevant_ctx = current_files
            .iter()
            .filter(|f| {
                diagnostics
                    .diagnostics
                    .iter()
                    .any(|d| d.file.ends_with(&f.relative_path) || f.relative_path.ends_with(&d.file))
            })
            .take(4)
            .map(|f| format!("=== {} ===\n{}", f.relative_path, f.content))
            .collect::<Vec<_>>()
            .join("\n\n");

        let repair_prompt = format!(
            "The native compiler ({}) reported real errors after your edits:\n{}\n\nCurrent failing files:\n{}\n\n\
Return STRICT JSON: {{ \"edited_files\": [{{ \"path\", \"content\", \"change_note\", \"agent_name\" }}], \"note\": string }} with complete fixed code.",
            diagnostics.tool_used, err_report, relevant_ctx
        );

        match call_provider_json(
            route,
            "You are Castforge Self-Healing Compiler Repair Agent. Fix every reported compiler error completely.",
            &repair_prompt,
        )
        .await
        {
            Ok(repair_json) => {
                if let Ok(fixes) = serde_json::from_value::<Vec<AutonomousFileEdit>>(
                    repair_json["edited_files"].clone(),
                ) {
                    for fix in fixes {
                        if write_confined_file(workspace_root, &fix.path, &fix.content).is_ok() {
                            emit_trace(
                                &trace_tx,
                                MAX_TOOL_TURNS + 1 + self_heal_attempts,
                                "self_heal",
                                "done",
                                format!("Repaired {} — {}", fix.path, fix.change_note),
                                Some(fix.path.clone()),
                                None,
                            );
                            edited_files.push(fix);
                        }
                    }
                }
                diagnostics = run_workspace_diagnostics(workspace_root);
                if let Some(note) = repair_json["note"].as_str() {
                    final_notes.push(format!("Self-heal #{}: {}", self_heal_attempts, note));
                }
            }
            Err(err) => {
                final_notes.push(format!("Self-heal #{} failed: {}", self_heal_attempts, err));
                break;
            }
        }
    }

    final_notes.push(format!("Compiler verification: {}", diagnostics.raw_summary));

    Ok(AutonomousMissionOutcome {
        model_used: route.model_slug.clone(),
        architecture_summary: final_summary,
        tasks: final_tasks,
        edited_files,
        verification_notes: final_notes,
        diagnostics,
        self_heal_attempts,
        web_citations_count,
        plan_only: false,
    })
}

#[allow(clippy::too_many_arguments)]
fn execute_agent_tool(
    workspace_root: &Path,
    turn: usize,
    tool_name: &str,
    args: &serde_json::Value,
    thought: &str,
    agent_label: &str,
    edited_files: &mut Vec<AutonomousFileEdit>,
    trace_tx: &mpsc::UnboundedSender<AgentTraceStep>,
) -> String {
    match tool_name {
        "read_file" => {
            let path = args["path"].as_str().unwrap_or("");
            let files = load_workspace_from_disk(workspace_root).unwrap_or_default();
            if let Some(f) = files.iter().find(|f| f.relative_path == path) {
                emit_trace(
                    trace_tx,
                    turn,
                    "read_file",
                    "done",
                    format!("Read {} ({} lines)", path, f.content.lines().count()),
                    Some(path.to_string()),
                    Some(thought.to_string()),
                );
                format!("FILE {}:\n{}", path, f.content.chars().take(6000).collect::<String>())
            } else {
                emit_trace(
                    trace_tx,
                    turn,
                    "read_file",
                    "error",
                    format!("File not found: {}", path),
                    Some(path.to_string()),
                    None,
                );
                format!("ERROR: File '{}' does not exist in workspace.", path)
            }
        }
        "grep_search" => {
            let query = args["query"].as_str().unwrap_or("");
            let files = load_workspace_from_disk(workspace_root).unwrap_or_default();
            let hits = search_workspace(&files, query, 25);
            emit_trace(
                trace_tx,
                turn,
                "grep_search",
                "done",
                format!("Grep '{}' matched {} line(s)", query, hits.len()),
                hits.first().map(|h| h.file.clone()),
                None,
            );
            hits.iter()
                .map(|h| format!("{}:{}: {}", h.file, h.line, h.preview))
                .collect::<Vec<_>>()
                .join("\n")
        }
        "write_file" => {
            let path = args["path"].as_str().unwrap_or("");
            let content = args["content"].as_str().unwrap_or("");
            let note = args["change_note"].as_str().unwrap_or("Autonomous patch");
            match write_confined_file(workspace_root, path, content) {
                Ok(_) => {
                    emit_trace(
                        trace_tx,
                        turn,
                        "write_file",
                        "done",
                        format!("Wrote {} — {}", path, note),
                        Some(path.to_string()),
                        Some(thought.to_string()),
                    );
                    edited_files.push(AutonomousFileEdit {
                        path: path.to_string(),
                        content: content.to_string(),
                        change_note: note.to_string(),
                        agent_name: agent_label.to_string(),
                    });
                    format!("SUCCESS: Wrote {} bytes to {}.", content.len(), path)
                }
                Err(err) => {
                    emit_trace(
                        trace_tx,
                        turn,
                        "write_file",
                        "error",
                        format!("Blocked writing {}: {}", path, err),
                        Some(path.to_string()),
                        None,
                    );
                    format!("ERROR writing {}: {}", path, err)
                }
            }
        }
        "run_diagnostics" => {
            let report = run_workspace_diagnostics(workspace_root);
            emit_trace(
                trace_tx,
                turn,
                "run_diagnostics",
                if report.error_count == 0 { "done" } else { "error" },
                report.raw_summary.clone(),
                report.diagnostics.first().map(|d| d.file.clone()),
                None,
            );
            format_diagnostics_for_prompt(&report)
        }
        "run_tests" => {
            let cmd = args["command"].as_str().unwrap_or(if workspace_root.join("Cargo.toml").exists() {
                "cargo test"
            } else {
                "npm test"
            });
            let res = execute_workspace_command(workspace_root, cmd, ShellBackend::DirectTool, false);
            emit_trace(
                trace_tx,
                turn,
                "run_tests",
                if res.ok { "done" } else { "error" },
                format!("Ran '{}' (exit {})", cmd, res.exit_code),
                None,
                Some(res.stdout.iter().chain(res.stderr.iter()).take(12).cloned().collect::<Vec<_>>().join("\n")),
            );
            format!(
                "EXIT {}\nSTDOUT:\n{}\nSTDERR:\n{}",
                res.exit_code,
                res.stdout.join("\n"),
                res.stderr.join("\n")
            )
        }
        other => format!("Unknown tool '{}'.", other),
    }
}

/// Cursor-style Floating `Ctrl+K` Inline Code Edit directly in Native Rust.
pub async fn run_inline_code_edit(
    workspace_root: &Path,
    file_path: &str,
    file_content: &str,
    instruction: &str,
    line_range: Option<(usize, usize)>,
    route: &ModelRoute,
) -> Result<InlineEditOutcome> {
    if instruction.trim().is_empty() {
        bail!("Enter an inline editing instruction.");
    }

    let range_hint = match line_range {
        Some((s, e)) => format!("Focus specifically on lines {} through {} while keeping the rest intact.", s, e),
        None => "Apply the edit cleanly across the file while preserving existing style and types.".to_string(),
    };

    let prompt = format!(
        "File: {file_path}\nInstruction: {instruction}\n{range_hint}\n\nCurrent File Content:\n{file_content}\n\n\
Return STRICT JSON: {{ \"summary\": string, \"updated_content\": string }} containing the complete updated file (no markdown fences)."
    );

    let parsed = call_provider_json(
        route,
        "You are Castforge Ctrl+K Inline Code Editor. Return complete, clean, ready-to-compile code.",
        &prompt,
    )
    .await?;

    let updated_content = parsed["updated_content"]
        .as_str()
        .unwrap_or(file_content)
        .to_string();
    let summary = parsed["summary"]
        .as_str()
        .unwrap_or("Applied inline AI edit.")
        .to_string();

    write_confined_file(workspace_root, file_path, &updated_content)?;
    let report = run_workspace_diagnostics(workspace_root);

    Ok(InlineEditOutcome {
        file_path: file_path.to_string(),
        updated_content,
        summary,
        model_used: route.model_slug.clone(),
        diagnostics: report.diagnostics,
    })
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

/// Helper used by tests and UI to merge freshly written edits into in-memory workspace buffers
/// while preserving `original_content` so per-hunk diffs stay immediately reviewable.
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

    #[test]
    fn preserves_original_baseline_for_hunk_diff_review() {
        let mut files = vec![WorkspaceFile {
            relative_path: "src/main.rs".to_string(),
            language: "rust".to_string(),
            content: "fn main() {}\n".to_string(),
            original_content: "fn main() {}\n".to_string(),
            owner_agent: None,
            worktree_branch: None,
        }];
        let edits = vec![AutonomousFileEdit {
            path: "src/main.rs".to_string(),
            content: "fn main() { println!(\"hello\"); }\n".to_string(),
            change_note: "Add greeting".to_string(),
            agent_name: "Gemini 4".to_string(),
        }];

        apply_edits_preserving_baseline(&mut files, &edits);
        assert!(files[0].is_modified());
        assert_eq!(files[0].original_content, "fn main() {}\n");
        assert!(files[0].content.contains("hello"));
    }
}
