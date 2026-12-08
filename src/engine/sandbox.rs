use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command as AsyncCommand;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellBackend {
    PowerShell,
    Wsl,
    DirectTool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyVerdict {
    Allow,
    RequireApproval { operation: String, reason: String },
    Deny { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalItem {
    pub id: String,
    pub command: String,
    pub backend: ShellBackend,
    pub operation: String,
    pub reason: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandExecResult {
    pub ok: bool,
    pub exit_code: i32,
    pub stdout: Vec<String>,
    pub stderr: Vec<String>,
    pub verdict: PolicyVerdict,
}

#[derive(Debug, Clone)]
pub enum TerminalStreamEvent {
    Line { is_stderr: bool, text: String },
    Exit { exit_code: i32, killed: bool },
}

/// Handle allowing the native IDE to immediately terminate a running child process (Stop Process button).
pub struct RunningProcessHandle {
    kill_tx: Option<oneshot::Sender<()>>,
}

impl RunningProcessHandle {
    pub fn stop(&mut self) {
        if let Some(tx) = self.kill_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Evaluates deterministic security policy before executing any command on the host OS.
/// Credential inspection is permanently hard-locked to Deny.
pub fn evaluate_command_policy(raw_command: &str) -> PolicyVerdict {
    let trimmed = raw_command.trim();
    if trimmed.is_empty() {
        return PolicyVerdict::Deny {
            reason: "Command cannot be empty.".to_string(),
        };
    }

    let lower = trimmed.to_lowercase();

    // Hard-locked invariant: never expose secrets, .env files, SSH keys, or host environment dumps
    let forbidden_patterns = [
        ".env",
        "id_rsa",
        "id_ed25519",
        "credentials",
        "get-childitem env:",
        "ls env:",
        "printenv",
        "cmdkey",
        "secrets",
        "api_key",
    ];
    for pat in forbidden_patterns {
        if lower.contains(pat) {
            return PolicyVerdict::Deny {
                reason: format!(
                    "Blocked by credential isolation policy: '{}' cannot be accessed from agent or sandbox shell.",
                    pat
                ),
            };
        }
    }

    // Block raw command chaining injection tokens
    if trimmed.contains("&&")
        || trimmed.contains("||")
        || trimmed.contains(';')
        || trimmed.contains('`')
    {
        return PolicyVerdict::RequireApproval {
            operation: "chained_shell_execution".to_string(),
            reason: "Chained or compound shell expressions require explicit operator approval."
                .to_string(),
        };
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let bin = tokens.first().copied().unwrap_or("").to_lowercase();
    let sub = tokens.get(1).copied().unwrap_or("").to_lowercase();

    // Destructive filesystem commands -> RequireApproval
    if matches!(
        bin.as_str(),
        "rm" | "rmdir" | "del" | "erase" | "remove-item" | "format"
    ) {
        return PolicyVerdict::RequireApproval {
            operation: "delete_directories".to_string(),
            reason: "Destructive file or directory removal requires human confirmation.".to_string(),
        };
    }

    // Package installation -> RequireApproval
    if (bin == "npm" && matches!(sub.as_str(), "install" | "i" | "add"))
        || (bin == "cargo" && sub == "add")
        || matches!(bin.as_str(), "winget" | "choco" | "pip" | "scoop")
    {
        return PolicyVerdict::RequireApproval {
            operation: "install_packages".to_string(),
            reason: "Installing external dependencies requires explicit operator approval."
                .to_string(),
        };
    }

    // Production deployment -> RequireApproval
    if lower.contains("deploy") || (bin == "git" && sub == "push") {
        return PolicyVerdict::RequireApproval {
            operation: "deploy_production".to_string(),
            reason: "Pushing remote branches or deploying requires explicit approval.".to_string(),
        };
    }

    // Safe read/build/test engineering binaries allowed directly inside confined workspace
    let allowed_safe_bins = [
        "git",
        "cargo",
        "rustc",
        "npm",
        "npx",
        "node",
        "tsx",
        "go",
        "python",
        "pytest",
        "dir",
        "ls",
        "pwd",
        "echo",
        "whoami",
        "where",
        "which",
        "get-location",
        "get-childitem",
    ];
    if allowed_safe_bins.contains(&bin.as_str()) {
        PolicyVerdict::Allow
    } else {
        PolicyVerdict::RequireApproval {
            operation: "unlisted_command".to_string(),
            reason: format!(
                "Command '{}' is outside the default safe allowlist and requires confirmation.",
                bin
            ),
        }
    }
}

fn configure_hidden_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

fn configure_async_hidden_window(cmd: &mut AsyncCommand) {
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

/// Executes an approved or policy-allowed command synchronously inside `workspace_root` using discrete argument arrays.
/// Credential environment variables are scrubbed from child processes.
pub fn execute_workspace_command(
    workspace_root: &Path,
    raw_command: &str,
    backend: ShellBackend,
    approved_override: bool,
) -> CommandExecResult {
    let verdict = evaluate_command_policy(raw_command);
    match &verdict {
        PolicyVerdict::Deny { reason } => {
            return CommandExecResult {
                ok: false,
                exit_code: 126,
                stdout: Vec::new(),
                stderr: vec![reason.clone()],
                verdict,
            };
        }
        PolicyVerdict::RequireApproval { reason, .. } if !approved_override => {
            return CommandExecResult {
                ok: false,
                exit_code: 125,
                stdout: Vec::new(),
                stderr: vec![reason.clone()],
                verdict,
            };
        }
        _ => {}
    }

    let tokens: Vec<&str> = raw_command.split_whitespace().collect();
    if tokens.is_empty() {
        return CommandExecResult {
            ok: false,
            exit_code: 1,
            stdout: Vec::new(),
            stderr: vec!["Empty command.".to_string()],
            verdict,
        };
    }

    let mut cmd = match backend {
        ShellBackend::DirectTool => {
            let mut c = Command::new(tokens[0]);
            if tokens.len() > 1 {
                c.args(&tokens[1..]);
            }
            c
        }
        ShellBackend::PowerShell => {
            let shell = if cfg!(target_os = "windows") {
                "powershell.exe"
            } else {
                "pwsh"
            };
            let mut c = Command::new(shell);
            c.args(["-NoProfile", "-NonInteractive", "-Command", raw_command]);
            c
        }
        ShellBackend::Wsl => {
            let mut c = Command::new("wsl.exe");
            c.arg("--exec");
            c.args(&tokens);
            c
        }
    };

    cmd.current_dir(workspace_root)
        .env_remove("GEMINI_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("QWEN_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    configure_hidden_window(&mut cmd);

    match cmd.output() {
        Ok(out) => {
            let stdout: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|s| s.to_string())
                .collect();
            let stderr: Vec<String> = String::from_utf8_lossy(&out.stderr)
                .lines()
                .map(|s| s.to_string())
                .collect();
            CommandExecResult {
                ok: out.status.success(),
                exit_code: out.status.code().unwrap_or(-1),
                stdout,
                stderr,
                verdict,
            }
        }
        Err(err) => CommandExecResult {
            ok: false,
            exit_code: -1,
            stdout: Vec::new(),
            stderr: vec![format!("Failed launching process: {}", err)],
            verdict,
        },
    }
}

/// Spawns an async streaming workspace command with live stdout/stderr line emission and real kill support.
pub fn spawn_streaming_workspace_command(
    tokio_handle: &tokio::runtime::Handle,
    workspace_root: PathBuf,
    raw_command: String,
    backend: ShellBackend,
    event_tx: mpsc::UnboundedSender<TerminalStreamEvent>,
) -> RunningProcessHandle {
    let (kill_tx, mut kill_rx) = oneshot::channel::<()>();

    tokio_handle.spawn(async move {
        let tokens: Vec<String> = raw_command
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        if tokens.is_empty() {
            let _ = event_tx.send(TerminalStreamEvent::Exit {
                exit_code: 1,
                killed: false,
            });
            return;
        }

        let mut cmd = match backend {
            ShellBackend::DirectTool => {
                let mut c = AsyncCommand::new(&tokens[0]);
                if tokens.len() > 1 {
                    c.args(&tokens[1..]);
                }
                c
            }
            ShellBackend::PowerShell => {
                let shell = if cfg!(target_os = "windows") {
                    "powershell.exe"
                } else {
                    "pwsh"
                };
                let mut c = AsyncCommand::new(shell);
                c.args(["-NoProfile", "-NonInteractive", "-Command", &raw_command]);
                c
            }
            ShellBackend::Wsl => {
                let mut c = AsyncCommand::new("wsl.exe");
                c.arg("--exec");
                c.args(&tokens);
                c
            }
        };

        cmd.current_dir(&workspace_root)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove("GEMINI_API_KEY")
            .env_remove("OPENAI_API_KEY")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("DEEPSEEK_API_KEY")
            .env_remove("QWEN_API_KEY")
            .env_remove("NVIDIA_API_KEY");
        configure_async_hidden_window(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = event_tx.send(TerminalStreamEvent::Line {
                    is_stderr: true,
                    text: format!("Failed launching process: {}", err),
                });
                let _ = event_tx.send(TerminalStreamEvent::Exit {
                    exit_code: -1,
                    killed: false,
                });
                return;
            }
        };

        if let Some(stdout) = child.stdout.take() {
            let tx_out = event_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let _ = tx_out.send(TerminalStreamEvent::Line {
                        is_stderr: false,
                        text: line,
                    });
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let tx_err = event_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let _ = tx_err.send(TerminalStreamEvent::Line {
                        is_stderr: true,
                        text: line,
                    });
                }
            });
        }

        tokio::select! {
            status = child.wait() => {
                let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                let _ = event_tx.send(TerminalStreamEvent::Exit { exit_code: code, killed: false });
            }
            _ = &mut kill_rx => {
                let _ = child.kill().await;
                let _ = event_tx.send(TerminalStreamEvent::Line {
                    is_stderr: true,
                    text: "[PROCESS TERMINATED BY OPERATOR]".to_string(),
                });
                let _ = event_tx.send(TerminalStreamEvent::Exit { exit_code: 130, killed: true });
            }
        }
    });

    RunningProcessHandle {
        kill_tx: Some(kill_tx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_blocks_credential_access() {
        assert!(matches!(
            evaluate_command_policy("cat .env"),
            PolicyVerdict::Deny { .. }
        ));
        assert!(matches!(
            evaluate_command_policy("Get-ChildItem Env:"),
            PolicyVerdict::Deny { .. }
        ));
    }

    #[test]
    fn gates_package_installs_and_deletes() {
        assert!(matches!(
            evaluate_command_policy("npm install zod"),
            PolicyVerdict::RequireApproval { .. }
        ));
        assert!(matches!(
            evaluate_command_policy("Remove-Item -Recurse dist"),
            PolicyVerdict::RequireApproval { .. }
        ));
    }

    #[test]
    fn allows_safe_workspace_tools() {
        assert_eq!(evaluate_command_policy("git status"), PolicyVerdict::Allow);
        assert_eq!(evaluate_command_policy("cargo test"), PolicyVerdict::Allow);
    }
}
