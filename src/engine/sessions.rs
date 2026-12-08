use crate::engine::audit::TokenUsage;
use crate::engine::autonomous_agent::AgentTraceStep;
use crate::engine::workspace::resolve_confined_path;
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const SESSIONS_REL_PATH: &str = ".castforge/sessions.json";
const AUTOMATIONS_REL_PATH: &str = ".castforge/automations.json";
const MAX_STORED_SESSIONS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionMode {
    Plan,
    Ask,
    Auto,
}

impl PermissionMode {
    pub fn label(self) -> &'static str {
        match self {
            PermissionMode::Plan => "Plan only",
            PermissionMode::Ask => "Ask before edits",
            PermissionMode::Auto => "Auto in worktree",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            PermissionMode::Plan => "Plan",
            PermissionMode::Ask => "Ask",
            PermissionMode::Auto => "Auto",
        }
    }

    pub fn parse_loose(raw: &str) -> Option<Self> {
        match raw.trim().to_lowercase().as_str() {
            "plan" | "plan_only" | "readonly" => Some(PermissionMode::Plan),
            "ask" | "confirm" | "approve" => Some(PermissionMode::Ask),
            "auto" | "worktree" | "autonomous" | "swarm" => Some(PermissionMode::Auto),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
    ExtraHigh,
}

impl ReasoningEffort {
    pub fn label(self) -> &'static str {
        match self {
            ReasoningEffort::Low => "Low",
            ReasoningEffort::Medium => "Medium",
            ReasoningEffort::High => "High",
            ReasoningEffort::ExtraHigh => "Extra high",
        }
    }

    pub fn max_turns(self) -> usize {
        match self {
            ReasoningEffort::Low => 7,
            ReasoningEffort::Medium => 12,
            ReasoningEffort::High => 18,
            ReasoningEffort::ExtraHigh => 26,
        }
    }

    pub fn prompt_directive(self) -> &'static str {
        match self {
            ReasoningEffort::Low => {
                "EFFORT=LOW: Be fast and direct. Inspect only the minimum files needed and apply concise surgical edits."
            }
            ReasoningEffort::Medium => {
                "EFFORT=MEDIUM: Inspect relevant callers, apply clean surgical edits, and verify with diagnostics."
            }
            ReasoningEffort::High => {
                "EFFORT=HIGH: Perform deep architectural verification, inspect edge cases and tests thoroughly, and self-heal every compiler/test issue."
            }
            ReasoningEffort::ExtraHigh => {
                "EFFORT=EXTRA_HIGH: Exhaustively trace callers, invariants, concurrency, edge cases, and build full regression tests with complete end-to-end verification."
            }
        }
    }

    pub fn parse_loose(raw: &str) -> Option<Self> {
        match raw.trim().to_lowercase().as_str() {
            "low" | "fast" => Some(ReasoningEffort::Low),
            "medium" | "med" | "default" | "balanced" => Some(ReasoningEffort::Medium),
            "high" | "deep" => Some(ReasoningEffort::High),
            "extra_high" | "extra-high" | "extra high" | "max" | "ultra" => {
                Some(ReasoningEffort::ExtraHigh)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineDiffComment {
    pub id: String,
    pub file_path: String,
    pub line_number: usize,
    pub body: String,
    pub resolved: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDiffStat {
    pub path: String,
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadMessage {
    pub id: String,
    pub role: String, // "user" | "assistant" | "system"
    pub content: String,
    pub timestamp: String,
    pub model_used: Option<String>,
    pub edited_paths: Vec<String>,
    #[serde(default)]
    pub edited_stats: Vec<FileDiffStat>,
    pub trace_steps: Vec<AgentTraceStep>,
    pub usage: Option<TokenUsage>,
    #[serde(default)]
    pub is_plan: bool,
    #[serde(default)]
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionThread {
    pub id: String,
    pub title: String,
    pub workspace_path: String,
    pub worktree_branch: String,
    pub permission_mode: PermissionMode,
    pub effort: ReasoningEffort,
    pub model_route_id: String,
    pub status: String, // "idle" | "running" | "review_ready" | "error"
    pub updated_at: String,
    #[serde(default)]
    pub pinned: bool,
    pub messages: Vec<ThreadMessage>,
    pub inline_comments: Vec<InlineDiffComment>,
}

impl SessionThread {
    pub fn new(
        title: String,
        workspace_root: &Path,
        branch: &str,
        permission_mode: PermissionMode,
        effort: ReasoningEffort,
        model_route_id: &str,
    ) -> Self {
        Self {
            id: format!("sess-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
            title,
            workspace_path: workspace_root.to_string_lossy().to_string(),
            worktree_branch: branch.to_string(),
            permission_mode,
            effort,
            model_route_id: model_route_id.to_string(),
            status: "idle".to_string(),
            updated_at: Utc::now().format("%H:%M UTC").to_string(),
            pinned: false,
            messages: Vec::new(),
            inline_comments: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledAutomation {
    pub id: String,
    pub name: String,
    pub schedule: String,
    pub prompt: String,
    pub permission_mode: PermissionMode,
    pub enabled: bool,
    pub last_run_at: Option<String>,
    pub last_status: String,
}

fn sessions_store_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(SESSIONS_REL_PATH)
}

fn automations_store_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(AUTOMATIONS_REL_PATH)
}

/// Loads real persisted sessions from `.castforge/sessions.json`.
/// Never fabricates fake/hardcoded seed threads on an empty repository.
pub fn load_sessions(workspace_root: &Path) -> Vec<SessionThread> {
    let Ok(raw) = fs::read_to_string(sessions_store_path(workspace_root)) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<SessionThread>>(&raw).unwrap_or_default()
}

pub fn save_sessions(workspace_root: &Path, sessions: &[SessionThread]) -> Result<()> {
    let path = sessions_store_path(workspace_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let trimmed: Vec<SessionThread> = sessions.iter().take(MAX_STORED_SESSIONS).cloned().collect();
    let json = serde_json::to_string_pretty(&trimmed)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path)?;
    }
    Ok(())
}

/// Loads real persisted scheduled automations from `.castforge/automations.json`.
pub fn load_automations(workspace_root: &Path) -> Vec<ScheduledAutomation> {
    let Ok(raw) = fs::read_to_string(automations_store_path(workspace_root)) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<ScheduledAutomation>>(&raw).unwrap_or_default()
}

pub fn save_automations(workspace_root: &Path, items: &[ScheduledAutomation]) -> Result<()> {
    let path = automations_store_path(workspace_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(items)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path)?;
    }
    Ok(())
}

pub fn derive_thread_title(prompt: &str) -> String {
    let clean: String = prompt
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(52)
        .collect();
    if clean.is_empty() {
        "Untitled session".to_string()
    } else {
        clean
    }
}

/// Compiles unresolved inline diff review comments (`file:line`) into an actionable surgical follow-up prompt.
pub fn compile_inline_comments_prompt(comments: &[InlineDiffComment]) -> Option<String> {
    let active: Vec<&InlineDiffComment> = comments.iter().filter(|c| !c.resolved).collect();
    if active.is_empty() {
        return None;
    }
    let mut lines = vec![
        "Address these inline code review comments with surgical edits and re-verify diagnostics:"
            .to_string(),
    ];
    for c in active {
        lines.push(format!("- {}:{} — {}", c.file_path, c.line_number, c.body.trim()));
    }
    Some(lines.join("\n"))
}

/// Expands Claude Code-style `@path/to/file.rs` mentions in a prompt by reading confined workspace files safely.
pub fn expand_at_file_mentions(workspace_root: &Path, prompt: &str) -> (String, Vec<String>) {
    let mut attached_paths = Vec::new();
    let mut context_blocks = Vec::new();

    for raw_token in prompt.split_whitespace() {
        let Some(candidate) = raw_token.strip_prefix('@') else {
            continue;
        };
        let cleaned = candidate.trim_end_matches([',', '.', ';', ':', ')', ']', '"', '\'']);
        if cleaned.is_empty() || cleaned.contains("..") {
            continue;
        }
        let lower = cleaned.to_lowercase();
        if lower.contains(".env")
            || lower.ends_with(".pem")
            || lower.contains("id_rsa")
            || lower.contains("secrets")
        {
            continue;
        }
        if let Ok(abs) = resolve_confined_path(workspace_root, cleaned) {
            if abs.is_file() {
                if let Ok(text) = fs::read_to_string(&abs) {
                    if !attached_paths.iter().any(|p| p == cleaned) {
                        attached_paths.push(cleaned.to_string());
                        let excerpt: String = text
                            .lines()
                            .take(180)
                            .enumerate()
                            .map(|(i, l)| format!("{:4} | {}", i + 1, l))
                            .collect::<Vec<_>>()
                            .join("\n");
                        context_blocks.push(format!("--- @{} ---\n{}", cleaned, excerpt));
                    }
                }
            }
        }
    }

    if context_blocks.is_empty() {
        (prompt.to_string(), attached_paths)
    } else {
        (
            format!(
                "{}\n\nATTACHED @FILE CONTEXT:\n{}",
                prompt,
                context_blocks.join("\n\n")
            ),
            attached_paths,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_inline_diff_comments_into_surgical_prompt() {
        let comments = vec![
            InlineDiffComment {
                id: "c1".into(),
                file_path: "src/main.rs".into(),
                line_number: 42,
                body: "Handle error instead of unwrap".into(),
                resolved: false,
                created_at: "10:00".into(),
            },
            InlineDiffComment {
                id: "c2".into(),
                file_path: "src/lib.rs".into(),
                line_number: 10,
                body: "Already fixed".into(),
                resolved: true,
                created_at: "10:01".into(),
            },
        ];
        let prompt = compile_inline_comments_prompt(&comments).unwrap();
        assert!(prompt.contains("src/main.rs:42"));
        assert!(!prompt.contains("src/lib.rs:10"));
    }

    #[test]
    fn expands_safe_at_file_mentions_and_skips_env() {
        let dir = std::env::temp_dir().join(format!("cf-at-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("hello.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.join(".env"), "SECRET=123\n").unwrap();

        let (expanded, files) =
            expand_at_file_mentions(&dir, "Refactor @hello.rs and check @.env");
        assert_eq!(files, vec!["hello.rs".to_string()]);
        assert!(expanded.contains("fn main()"));
        assert!(!expanded.contains("SECRET=123"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_store_starts_empty_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!("cf-sess-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(load_sessions(&dir).is_empty());

        let s = SessionThread::new(
            "Fix auth retry".into(),
            &dir,
            "main",
            PermissionMode::Ask,
            ReasoningEffort::High,
            "claude-sonnet-4",
        );
        save_sessions(&dir, &[s]).unwrap();
        let loaded = load_sessions(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].title, "Fix auth retry");

        let _ = fs::remove_dir_all(&dir);
    }
}
