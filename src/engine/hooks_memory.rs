use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const HOOKS_CONFIG_REL: &str = ".castforge/hooks.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentsMdDocument {
    pub filename: String,
    pub exists_on_disk: bool,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HookEvent {
    PreToolUse,
    PostToolUse,
    Stop,
}

impl HookEvent {
    pub fn label(self) -> &'static str {
        match self {
            HookEvent::PreToolUse => "PreToolUse",
            HookEvent::PostToolUse => "PostToolUse",
            HookEvent::Stop => "Stop",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HookAction {
    BlockPattern,
    RunCommand,
}

impl HookAction {
    pub fn label(self) -> &'static str {
        match self {
            HookAction::BlockPattern => "Block Pattern",
            HookAction::RunCommand => "Run Shell Command",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LifecycleHookRule {
    pub id: String,
    pub name: String,
    pub event: HookEvent,
    pub matcher: String,
    pub action: HookAction,
    pub command_or_pattern: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookExecutionResult {
    pub rule_id: String,
    pub rule_name: String,
    pub event: HookEvent,
    pub blocked: bool,
    pub exit_code: i32,
    pub output: String,
}

pub fn default_agents_md_template() -> String {
    "# Workspace Engineering Contract (AGENTS.md)\n\n\
## Coding Standards\n\
- Prefer surgical diffs (`edit_file` / `edit_lines`) over full-file rewrites.\n\
- Run compiler checks and unit tests after every code change.\n\
- Never read or commit `.env`, private keys, or API tokens.\n\n\
## Verification Commands\n\
- Rust: `cargo test --all-targets`\n\
- Clippy: `cargo clippy --all-targets`\n"
        .to_string()
}

/// Loads `AGENTS.md` (or `CLAUDE.md` fallback) from the workspace root.
/// Does not write to disk until explicitly saved by the user.
pub fn load_agents_md(workspace_root: &Path) -> AgentsMdDocument {
    for candidate in ["AGENTS.md", "CLAUDE.md"] {
        let path = workspace_root.join(candidate);
        if let Ok(content) = fs::read_to_string(&path) {
            return AgentsMdDocument {
                filename: candidate.to_string(),
                exists_on_disk: true,
                content,
            };
        }
    }
    AgentsMdDocument {
        filename: "AGENTS.md".to_string(),
        exists_on_disk: false,
        content: default_agents_md_template(),
    }
}

/// Persists `AGENTS.md` or `CLAUDE.md` atomically inside the workspace root.
pub fn save_agents_md(workspace_root: &Path, filename: &str, content: &str) -> Result<PathBuf> {
    let safe_name = match filename.trim() {
        "CLAUDE.md" => "CLAUDE.md",
        _ => "AGENTS.md",
    };
    let target = workspace_root.join(safe_name);
    let tmp = workspace_root.join(format!(".{}.tmp", safe_name));
    fs::write(&tmp, content)
        .with_context(|| format!("Failed writing temporary {}", safe_name))?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target)
            .with_context(|| format!("Failed committing {}", safe_name))?;
    }
    Ok(target)
}

/// Returns Castforge's default deterministic security & verification lifecycle hooks.
pub fn default_hooks() -> Vec<LifecycleHookRule> {
    vec![
        LifecycleHookRule {
            id: "hook-block-secrets".to_string(),
            name: "Block secret & credential file access".to_string(),
            event: HookEvent::PreToolUse,
            matcher: "read_file_lines|edit_file|edit_lines|create_file".to_string(),
            action: HookAction::BlockPattern,
            command_or_pattern: ".env|.pem|id_rsa|id_ed25519|secrets.json|credentials.json"
                .to_string(),
            enabled: true,
        },
        LifecycleHookRule {
            id: "hook-block-destructive-shell".to_string(),
            name: "Block destructive shell & force-push commands".to_string(),
            event: HookEvent::PreToolUse,
            matcher: "run_command".to_string(),
            action: HookAction::BlockPattern,
            command_or_pattern:
                "rm -rf /|del /f /s|format |git push --force|git push -f|git reset --hard"
                    .to_string(),
            enabled: true,
        },
        LifecycleHookRule {
            id: "hook-post-edit-status".to_string(),
            name: "Inspect git status after file edits".to_string(),
            event: HookEvent::PostToolUse,
            matcher: "edit_file|edit_lines|create_file".to_string(),
            action: HookAction::RunCommand,
            command_or_pattern: "git status --short".to_string(),
            enabled: false,
        },
        LifecycleHookRule {
            id: "hook-stop-diff-stat".to_string(),
            name: "Capture diff summary before mission completion".to_string(),
            event: HookEvent::Stop,
            matcher: "*".to_string(),
            action: HookAction::RunCommand,
            command_or_pattern: "git diff --stat".to_string(),
            enabled: false,
        },
    ]
}

fn hooks_config_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(HOOKS_CONFIG_REL)
}

pub fn load_hooks_config(workspace_root: &Path) -> Vec<LifecycleHookRule> {
    let path = hooks_config_path(workspace_root);
    let Ok(raw) = fs::read_to_string(&path) else {
        return default_hooks();
    };
    serde_json::from_str::<Vec<LifecycleHookRule>>(&raw).unwrap_or_else(|_| default_hooks())
}

pub fn save_hooks_config(workspace_root: &Path, rules: &[LifecycleHookRule]) -> Result<()> {
    let path = hooks_config_path(workspace_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(rules)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path)?;
    }
    Ok(())
}

pub fn matcher_matches(matcher: &str, tool_name: &str) -> bool {
    let trimmed = matcher.trim();
    if trimmed.is_empty() || trimmed == "*" {
        return true;
    }
    let target = tool_name.trim().to_lowercase();
    trimmed
        .split('|')
        .any(|part| {
            let p = part.trim().to_lowercase();
            p == "*" || p == target
        })
}

fn pattern_matches_target(pattern_spec: &str, target: &str) -> Option<String> {
    let target_lower = target.to_lowercase();
    for token in pattern_spec.split('|') {
        let needle = token.trim().to_lowercase();
        if !needle.is_empty() && target_lower.contains(&needle) {
            return Some(token.trim().to_string());
        }
    }
    None
}

fn execute_hook_shell_command(
    workspace_root: &Path,
    command_line: &str,
    tool_name: &str,
    target_text: &str,
) -> Result<(i32, String)> {
    let trimmed = command_line.trim();
    if trimmed.is_empty() {
        bail!("Empty hook command");
    }

    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("cmd");
        c.args(["/C", trimmed]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", trimmed]);
        c
    };

    cmd.current_dir(workspace_root)
        .env("CASTFORGE_HOOK_TOOL", tool_name)
        .env("CASTFORGE_HOOK_TARGET", target_text)
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("QWEN_API_KEY")
        .env_remove("NVIDIA_API_KEY")
        .env_remove("OPENROUTER_API_KEY")
        .env_remove("AWS_ACCESS_KEY_ID")
        .env_remove("AWS_SECRET_ACCESS_KEY")
        .env_remove("AWS_SESSION_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .env_remove("CASTFORGE_WEBHOOK_SECRET");

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .output()
        .with_context(|| format!("Failed spawning hook command '{}'", trimmed))?;
    let exit_code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{}{}", stdout, stderr).trim().to_string();
    Ok((exit_code, combined.chars().take(600).collect()))
}

/// Evaluates all enabled `PreToolUse` hooks deterministically before a tool executes.
pub fn evaluate_pre_tool_hooks(
    workspace_root: &Path,
    tool_name: &str,
    target_text: &str,
) -> Vec<HookExecutionResult> {
    let rules = load_hooks_config(workspace_root);
    let mut results = Vec::new();
    for rule in rules {
        if !rule.enabled || rule.event != HookEvent::PreToolUse {
            continue;
        }
        if !matcher_matches(&rule.matcher, tool_name) {
            continue;
        }
        match rule.action {
            HookAction::BlockPattern => {
                if let Some(matched) = pattern_matches_target(&rule.command_or_pattern, target_text) {
                    results.push(HookExecutionResult {
                        rule_id: rule.id,
                        rule_name: rule.name,
                        event: HookEvent::PreToolUse,
                        blocked: true,
                        exit_code: 2,
                        output: format!(
                            "Blocked by PreToolUse hook (matched forbidden pattern '{}')",
                            matched
                        ),
                    });
                }
            }
            HookAction::RunCommand => {
                if !crate::engine::reliability_guard::is_workspace_trusted(workspace_root) {
                    results.push(HookExecutionResult {
                        rule_id: rule.id,
                        rule_name: rule.name,
                        event: HookEvent::PreToolUse,
                        blocked: false,
                        exit_code: 0,
                        output: "Skipped RunCommand hook because workspace is not yet trusted."
                            .to_string(),
                    });
                    continue;
                }
                match execute_hook_shell_command(
                    workspace_root,
                    &rule.command_or_pattern,
                    tool_name,
                    target_text,
                ) {
                    Ok((code, out)) => results.push(HookExecutionResult {
                        rule_id: rule.id,
                        rule_name: rule.name,
                        event: HookEvent::PreToolUse,
                        blocked: code != 0,
                        exit_code: code,
                        output: if out.is_empty() {
                            format!("Hook exited with status {}", code)
                        } else {
                            out
                        },
                    }),
                    Err(e) => results.push(HookExecutionResult {
                        rule_id: rule.id,
                        rule_name: rule.name,
                        event: HookEvent::PreToolUse,
                        blocked: true,
                        exit_code: 1,
                        output: format!("PreToolUse hook execution error: {}", e),
                    }),
                }
            }
        }
    }
    results
}

/// Executes all enabled `PostToolUse` hooks after an edit or tool invocation succeeds.
pub fn run_post_tool_hooks(
    workspace_root: &Path,
    tool_name: &str,
    target_text: &str,
) -> Vec<HookExecutionResult> {
    let rules = load_hooks_config(workspace_root);
    let mut results = Vec::new();
    for rule in rules {
        if !rule.enabled || rule.event != HookEvent::PostToolUse {
            continue;
        }
        if !matcher_matches(&rule.matcher, tool_name) {
            continue;
        }
        if rule.action == HookAction::RunCommand {
            if !crate::engine::reliability_guard::is_workspace_trusted(workspace_root) {
                continue;
            }
            match execute_hook_shell_command(
                workspace_root,
                &rule.command_or_pattern,
                tool_name,
                target_text,
            ) {
                Ok((code, out)) => results.push(HookExecutionResult {
                    rule_id: rule.id,
                    rule_name: rule.name,
                    event: HookEvent::PostToolUse,
                    blocked: false,
                    exit_code: code,
                    output: out,
                }),
                Err(e) => results.push(HookExecutionResult {
                    rule_id: rule.id,
                    rule_name: rule.name,
                    event: HookEvent::PostToolUse,
                    blocked: false,
                    exit_code: 1,
                    output: e.to_string(),
                }),
            }
        }
    }
    results
}

/// Executes all enabled `Stop` hooks before an autonomous mission finishes.
pub fn run_stop_hooks(workspace_root: &Path) -> Vec<HookExecutionResult> {
    if !crate::engine::reliability_guard::is_workspace_trusted(workspace_root) {
        return Vec::new();
    }
    let rules = load_hooks_config(workspace_root);
    let mut results = Vec::new();
    for rule in rules {
        if !rule.enabled || rule.event != HookEvent::Stop {
            continue;
        }
        if rule.action == HookAction::RunCommand {
            match execute_hook_shell_command(workspace_root, &rule.command_or_pattern, "stop", "") {
                Ok((code, out)) => results.push(HookExecutionResult {
                    rule_id: rule.id,
                    rule_name: rule.name,
                    event: HookEvent::Stop,
                    blocked: code != 0,
                    exit_code: code,
                    output: out,
                }),
                Err(e) => results.push(HookExecutionResult {
                    rule_id: rule.id,
                    rule_name: rule.name,
                    event: HookEvent::Stop,
                    blocked: false,
                    exit_code: 1,
                    output: e.to_string(),
                }),
            }
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_persists_agents_md() {
        let dir = std::env::temp_dir().join(format!("cf-agents-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let initial = load_agents_md(&dir);
        assert!(!initial.exists_on_disk);
        assert_eq!(initial.filename, "AGENTS.md");

        save_agents_md(&dir, "AGENTS.md", "# Custom Contract\nAlways run tests.").unwrap();
        let reloaded = load_agents_md(&dir);
        assert!(reloaded.exists_on_disk);
        assert!(reloaded.content.contains("Custom Contract"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blocks_secrets_and_destructive_commands_deterministically() {
        let dir = std::env::temp_dir().join(format!("cf-hooks-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let env_hits = evaluate_pre_tool_hooks(&dir, "read_file_lines", ".env.production");
        assert!(env_hits.iter().any(|r| r.blocked));

        let safe_hits = evaluate_pre_tool_hooks(&dir, "read_file_lines", "src/main.rs");
        assert!(safe_hits.is_empty());

        let force_push = evaluate_pre_tool_hooks(&dir, "run_command", "git push --force origin main");
        assert!(force_push.iter().any(|r| r.blocked));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_custom_hooks_config_roundtrip() {
        let dir = std::env::temp_dir().join(format!("cf-hooks-rt-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let mut rules = default_hooks();
        rules.push(LifecycleHookRule {
            id: "hook-custom-1".to_string(),
            name: "Custom rule".to_string(),
            event: HookEvent::PreToolUse,
            matcher: "edit_file".to_string(),
            action: HookAction::BlockPattern,
            command_or_pattern: "Cargo.lock".to_string(),
            enabled: true,
        });
        save_hooks_config(&dir, &rules).unwrap();

        let loaded = load_hooks_config(&dir);
        assert_eq!(loaded.len(), rules.len());
        let lock_hits = evaluate_pre_tool_hooks(&dir, "edit_file", "Cargo.lock");
        assert!(lock_hits.iter().any(|r| r.blocked));

        let _ = fs::remove_dir_all(&dir);
    }
}
