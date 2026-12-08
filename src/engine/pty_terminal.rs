use crate::engine::sandbox::{evaluate_command_policy, PolicyVerdict};
use anyhow::{bail, Context, Result};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PtyShellKind {
    PowerShell,
    Cmd,
    Wsl,
    UnixShell,
}

impl PtyShellKind {
    pub fn default_for_os() -> Self {
        if cfg!(target_os = "windows") {
            Self::PowerShell
        } else {
            Self::UnixShell
        }
    }
}

#[derive(Debug, Clone)]
pub struct StyledSpan {
    pub text: String,
    pub fg_rgb: (u8, u8, u8),
    pub bg_rgb: Option<(u8, u8, u8)>,
}

#[derive(Debug, Clone)]
pub struct TerminalRowSnapshot {
    pub spans: Vec<StyledSpan>,
}

/// Real persistent interactive Windows ConPTY / Unix PTY shell backed by `portable-pty` + `vt100`.
/// Preserves working directory (`cd`), environment variables, ANSI colors, interactive prompts, and Ctrl+C.
pub struct PersistentPtySession {
    master: Box<dyn MasterPty + Send>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Box<dyn Child + Send + Sync>,
    parser: Arc<Mutex<vt100::Parser>>,
    output_seq: Arc<AtomicU64>,
    shell_label: String,
    shell_kind: PtyShellKind,
}

impl PersistentPtySession {
    pub fn spawn(workspace_root: &Path, rows: u16, cols: u16, use_wsl: bool) -> Result<Self> {
        let kind = if use_wsl && cfg!(target_os = "windows") {
            PtyShellKind::Wsl
        } else {
            PtyShellKind::default_for_os()
        };
        Self::spawn_with_kind(workspace_root, rows, cols, kind)
    }

    pub fn spawn_with_kind(
        workspace_root: &Path,
        rows: u16,
        cols: u16,
        kind: PtyShellKind,
    ) -> Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(8),
                cols: cols.max(40),
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("Failed allocating OS ConPTY / PTY device")?;

        let candidates: Vec<(String, Vec<&'static str>, &'static str, PtyShellKind)> =
            if cfg!(target_os = "windows") {
                match kind {
                    PtyShellKind::Wsl => vec![
                        ("wsl.exe".to_string(), vec![], "WSL (ConPTY)", PtyShellKind::Wsl),
                        (
                            "powershell.exe".to_string(),
                            vec!["-NoLogo", "-NoProfile"],
                            "PowerShell (ConPTY)",
                            PtyShellKind::PowerShell,
                        ),
                        ("cmd.exe".to_string(), vec![], "CMD (ConPTY)", PtyShellKind::Cmd),
                    ],
                    PtyShellKind::Cmd => vec![
                        ("cmd.exe".to_string(), vec![], "CMD (ConPTY)", PtyShellKind::Cmd),
                        (
                            "powershell.exe".to_string(),
                            vec!["-NoLogo", "-NoProfile"],
                            "PowerShell (ConPTY)",
                            PtyShellKind::PowerShell,
                        ),
                    ],
                    _ => vec![
                        (
                            "powershell.exe".to_string(),
                            vec!["-NoLogo", "-NoProfile"],
                            "PowerShell (ConPTY)",
                            PtyShellKind::PowerShell,
                        ),
                        ("cmd.exe".to_string(), vec![], "CMD (ConPTY)", PtyShellKind::Cmd),
                    ],
                }
            } else {
                let mut list = Vec::new();
                if let Ok(user_sh) = std::env::var("SHELL") {
                    if !user_sh.trim().is_empty() && Path::new(&user_sh).exists() {
                        list.push((
                            user_sh,
                            vec!["-i"],
                            "Shell (Unix PTY)",
                            PtyShellKind::UnixShell,
                        ));
                    }
                }
                list.push((
                    "/bin/bash".to_string(),
                    vec!["-i"],
                    "Bash (Unix PTY)",
                    PtyShellKind::UnixShell,
                ));
                list.push((
                    "/bin/sh".to_string(),
                    vec![],
                    "sh (Unix PTY)",
                    PtyShellKind::UnixShell,
                ));
                list
            };

        let mut spawned: Option<(Box<dyn Child + Send + Sync>, &'static str, PtyShellKind)> = None;
        let mut last_err: Option<anyhow::Error> = None;

        for (bin, args, label, chosen_kind) in candidates {
            let mut cmd = CommandBuilder::new(&bin);
            if !args.is_empty() {
                cmd.args(args);
            }
            if workspace_root.is_dir() {
                cmd.cwd(workspace_root);
            }
            // Scrub provider API keys from interactive child shell environment
            cmd.env_remove("GEMINI_API_KEY");
            cmd.env_remove("ANTHROPIC_API_KEY");
            cmd.env_remove("OPENAI_API_KEY");
            cmd.env_remove("DEEPSEEK_API_KEY");
            cmd.env_remove("QWEN_API_KEY");
            cmd.env_remove("NVIDIA_API_KEY");
            cmd.env("TERM", "xterm-256color");

            match pair.slave.spawn_command(cmd) {
                Ok(child) => {
                    spawned = Some((child, label, chosen_kind));
                    break;
                }
                Err(err) => {
                    last_err = Some(anyhow::anyhow!("Failed spawning '{}': {}", bin, err));
                }
            }
        }

        let (child, shell_label, resolved_kind) = match spawned {
            Some(s) => s,
            None => {
                return Err(last_err.unwrap_or_else(|| {
                    anyhow::anyhow!("No usable OS shell binary found for PTY")
                }));
            }
        };

        let mut reader = pair
            .master
            .try_clone_reader()
            .context("Failed cloning PTY reader")?;
        let writer = pair
            .master
            .take_writer()
            .context("Failed acquiring PTY writer")?;

        let parser = Arc::new(Mutex::new(vt100::Parser::new(rows.max(8), cols.max(40), 2000)));
        let parser_clone = Arc::clone(&parser);
        let output_seq = Arc::new(AtomicU64::new(1));
        let seq_clone = Arc::clone(&output_seq);

        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Ok(mut p) = parser_clone.lock() {
                            p.process(&buf[..n]);
                        }
                        seq_clone.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            master: pair.master,
            writer: Arc::new(Mutex::new(writer)),
            child,
            parser,
            output_seq,
            shell_label: shell_label.to_string(),
            shell_kind: resolved_kind,
        })
    }

    pub fn shell_label(&self) -> &str {
        &self.shell_label
    }

    pub fn shell_kind(&self) -> PtyShellKind {
        self.shell_kind
    }

    fn line_ending(&self) -> &'static str {
        // Windows ConPTY expects CR (`\r`) to avoid double-submitting PSReadLine/cmd prompts.
        if cfg!(target_os = "windows") {
            "\r"
        } else {
            "\n"
        }
    }

    /// Sends any interactive command typed directly by the human user to the persistent PTY shell.
    pub fn send_user_command(&self, raw_command: &str) -> Result<()> {
        let trimmed = raw_command.trim();
        if trimmed.is_empty() {
            return self.write_raw(self.line_ending().as_bytes());
        }
        self.write_raw(format!("{}{}", trimmed, self.line_ending()).as_bytes())
    }

    /// Validates a command against Castforge's deterministic security policy before sending it to the persistent PTY.
    pub fn send_command_checked(
        &self,
        raw_command: &str,
        approved_override: bool,
    ) -> Result<PolicyVerdict> {
        let verdict = evaluate_command_policy(raw_command);
        match &verdict {
            PolicyVerdict::Deny { reason } => bail!("{}", reason),
            PolicyVerdict::RequireApproval { .. } if !approved_override => return Ok(verdict),
            _ => {}
        }
        self.send_user_command(raw_command)?;
        Ok(verdict)
    }

    /// Clears the terminal viewport cleanly for the active shell backend.
    pub fn clear_screen(&self) -> Result<()> {
        let clear_cmd = match self.shell_kind {
            PtyShellKind::PowerShell | PtyShellKind::Cmd => "cls",
            PtyShellKind::Wsl | PtyShellKind::UnixShell => "clear",
        };
        self.send_user_command(clear_cmd)
    }

    /// Sends raw bytes directly to interactive PTY stdin (e.g., interactive `y\n`, arrow keys, or `Ctrl+C` `\x03`).
    pub fn write_raw(&self, bytes: &[u8]) -> Result<()> {
        let mut w = self
            .writer
            .lock()
            .map_err(|_| anyhow::anyhow!("PTY writer lock poisoned"))?;
        w.write_all(bytes)?;
        w.flush()?;
        self.output_seq.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    pub fn output_sequence(&self) -> u64 {
        self.output_seq.load(Ordering::Relaxed)
    }

    pub fn cursor_position(&self) -> (u16, u16) {
        let Ok(p) = self.parser.lock() else {
            return (0, 0);
        };
        p.screen().cursor_position()
    }

    /// Sends `Ctrl+C` (SIGINT / ETX `\x03`) to interrupt the foreground job without killing the persistent shell.
    pub fn send_ctrl_c(&self) -> Result<()> {
        self.write_raw(&[0x03])
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let r = rows.max(8);
        let c = cols.max(40);
        let _ = self.master.resize(PtySize {
            rows: r,
            cols: c,
            pixel_width: 0,
            pixel_height: 0,
        });
        if let Ok(mut p) = self.parser.lock() {
            p.set_size(r, c);
        }
    }

    /// Extracts the current VT100 2D screen buffer as styled ANSI RGB spans for `egui` rendering.
    pub fn snapshot_rows(&self) -> Vec<TerminalRowSnapshot> {
        let Ok(p) = self.parser.lock() else {
            return Vec::new();
        };
        extract_vt100_rows(p.screen())
    }

    pub fn terminate(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for PersistentPtySession {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

pub fn extract_vt100_rows(screen: &vt100::Screen) -> Vec<TerminalRowSnapshot> {
    let (rows, cols) = screen.size();
    let mut out = Vec::with_capacity(rows as usize);

    for r in 0..rows {
        let mut spans: Vec<StyledSpan> = Vec::new();
        let mut cur_text = String::new();
        let mut cur_fg = (212u8, 220u8, 232u8);
        let mut cur_bg: Option<(u8, u8, u8)> = None;

        for c in 0..cols {
            let cell_owned;
            let (ch_str, fg, bg) = if let Some(cell) = screen.cell(r, c) {
                cell_owned = cell.contents();
                let text = if cell_owned.is_empty() {
                    " "
                } else {
                    cell_owned.as_str()
                };
                let mut fg = vt100_color_to_rgb(cell.fgcolor());
                let mut bg = match cell.bgcolor() {
                    vt100::Color::Default => None,
                    other => Some(vt100_color_to_rgb(other)),
                };
                if cell.inverse() {
                    let prev_fg = fg;
                    fg = bg.unwrap_or((16, 17, 20));
                    bg = Some(prev_fg);
                }
                (text, fg, bg)
            } else {
                (" ", (212, 220, 232), None)
            };

            if (fg != cur_fg || bg != cur_bg) && !cur_text.is_empty() {
                spans.push(StyledSpan {
                    text: std::mem::take(&mut cur_text),
                    fg_rgb: cur_fg,
                    bg_rgb: cur_bg,
                });
                cur_fg = fg;
                cur_bg = bg;
            } else if cur_text.is_empty() {
                cur_fg = fg;
                cur_bg = bg;
            }
            cur_text.push_str(ch_str);
        }

        let trimmed = if cur_bg.is_some() {
            cur_text
        } else {
            cur_text.trim_end().to_string()
        };
        if !trimmed.is_empty() {
            spans.push(StyledSpan {
                text: trimmed,
                fg_rgb: cur_fg,
                bg_rgb: cur_bg,
            });
        }
        out.push(TerminalRowSnapshot { spans });
    }

    // Trim trailing empty rows at bottom of screen buffer
    while out.last().map(|r| r.spans.is_empty()).unwrap_or(false) && out.len() > 1 {
        out.pop();
    }
    out
}

fn vt100_color_to_rgb(color: vt100::Color) -> (u8, u8, u8) {
    match color {
        vt100::Color::Default => (212, 220, 232),
        vt100::Color::Rgb(r, g, b) => (r, g, b),
        vt100::Color::Idx(idx) => match idx {
            0 => (24, 28, 38),
            1 => (248, 113, 113),  // Red
            2 => (74, 222, 128),   // Green
            3 => (251, 191, 36),   // Yellow
            4 => (96, 165, 250),   // Blue
            5 => (192, 132, 252),  // Magenta
            6 => (56, 189, 248),   // Cyan
            7 => (226, 232, 240),  // White
            8 => (107, 116, 133),  // Bright Black
            9 => (252, 165, 165),  // Bright Red
            10 => (134, 239, 172), // Bright Green
            11 => (253, 224, 71),  // Bright Yellow
            12 => (147, 197, 253), // Bright Blue
            13 => (216, 180, 254), // Bright Magenta
            14 => (103, 232, 249), // Bright Cyan
            _ => (248, 250, 252),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vt100_ansi_color_escape_sequences() {
        let mut parser = vt100::Parser::new(10, 60, 100);
        parser.process(b"\x1b[32mPASS\x1b[0m cargo test");
        let rows = extract_vt100_rows(parser.screen());
        assert!(!rows.is_empty());
        assert_eq!(rows[0].spans[0].text, "PASS");
        assert_eq!(rows[0].spans[0].fg_rgb, (74, 222, 128));
    }
}
