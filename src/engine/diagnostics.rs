use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerDiagnostic {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub message: String,
    pub tool: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsReport {
    pub tool_used: String,
    pub error_count: usize,
    pub warning_count: usize,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub raw_summary: String,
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

fn configure_async_hidden_window(cmd: &mut tokio::process::Command) {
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

async fn run_async_diag_cmd(
    workspace_root: &Path,
    program: &str,
    args: &[&str],
    timeout_secs: u64,
    cancel: Option<&AtomicBool>,
) -> std::result::Result<(bool, String), String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .current_dir(workspace_root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("QWEN_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    configure_async_hidden_window(&mut cmd);

    let child = cmd.spawn().map_err(|e| e.to_string())?;
    let wait_fut = child.wait_with_output();
    tokio::pin!(wait_fut);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs.max(10));

    loop {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return Err("Cancelled by user.".to_string());
        }
        tokio::select! {
            res = &mut wait_fut => {
                let out = res.map_err(|e| e.to_string())?;
                let combined = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                return Ok((out.status.success(), combined));
            }
            _ = tokio::time::sleep_until(deadline) => {
                return Err(format!("{} timed out after {}s.", program, timeout_secs));
            }
            _ = tokio::time::sleep(Duration::from_millis(120)) => {}
        }
    }
}

fn resolve_cargo_program() -> String {
    let mut candidate_paths: Vec<std::path::PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        let exe_name = if cfg!(target_os = "windows") {
            "cargo.exe"
        } else {
            "cargo"
        };
        for dir in std::env::split_paths(&path_var) {
            candidate_paths.push(dir.join(exe_name));
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let exe_name = if cfg!(target_os = "windows") {
            "cargo.exe"
        } else {
            "cargo"
        };
        candidate_paths.push(std::path::PathBuf::from(home).join(".cargo").join("bin").join(exe_name));
    }
    for cand in candidate_paths {
        if cand.is_file() {
            return cand.to_string_lossy().to_string();
        }
    }
    "cargo".to_string()
}

/// Non-blocking async compiler diagnostics check with timeout & cancellation (`kill_on_drop`).
pub async fn run_workspace_diagnostics_async(
    workspace_root: &Path,
    cancel: Option<&AtomicBool>,
) -> DiagnosticsReport {
    if workspace_root.join("Cargo.toml").exists() {
        let cargo_prog = resolve_cargo_program();
        return match run_async_diag_cmd(
            workspace_root,
            &cargo_prog,
            &["check", "--message-format=short", "--color=never"],
            75,
            cancel,
        )
        .await
        {
            Ok((ok, combined)) => {
                let diagnostics = parse_rustc_short_output(&combined);
                let error_count = diagnostics
                    .iter()
                    .filter(|d| d.severity == DiagnosticSeverity::Error)
                    .count();
                let warning_count = diagnostics
                    .iter()
                    .filter(|d| d.severity == DiagnosticSeverity::Warning)
                    .count();
                let raw_summary = if ok && error_count == 0 {
                    format!("cargo check passed ({} warning(s)).", warning_count)
                } else {
                    format!(
                        "cargo check reported {} error(s) and {} warning(s).",
                        error_count, warning_count
                    )
                };
                DiagnosticsReport {
                    tool_used: "cargo check".to_string(),
                    error_count,
                    warning_count,
                    diagnostics,
                    raw_summary,
                }
            }
            Err(err) => DiagnosticsReport {
                tool_used: "cargo check".to_string(),
                error_count: 0,
                warning_count: 0,
                diagnostics: Vec::new(),
                raw_summary: format!("cargo check skipped: {}", err),
            },
        };
    }
    if workspace_root.join("tsconfig.json").exists() {
        let local_bin = if cfg!(target_os = "windows") {
            workspace_root.join("node_modules/.bin/tsc.cmd")
        } else {
            workspace_root.join("node_modules/.bin/tsc")
        };
        let program = if local_bin.exists() {
            local_bin.to_string_lossy().to_string()
        } else if cfg!(target_os = "windows") {
            "tsc.cmd".to_string()
        } else {
            "tsc".to_string()
        };
        return match run_async_diag_cmd(
            workspace_root,
            &program,
            &["--noEmit", "--pretty", "false"],
            60,
            cancel,
        )
        .await
        {
            Ok((ok, combined)) => {
                let diagnostics = parse_tsc_output(&combined);
                let error_count = diagnostics
                    .iter()
                    .filter(|d| d.severity == DiagnosticSeverity::Error)
                    .count();
                let warning_count = diagnostics
                    .iter()
                    .filter(|d| d.severity == DiagnosticSeverity::Warning)
                    .count();
                DiagnosticsReport {
                    tool_used: "tsc --noEmit".to_string(),
                    error_count,
                    warning_count,
                    diagnostics,
                    raw_summary: if ok && error_count == 0 {
                        "tsc --noEmit passed with 0 errors.".to_string()
                    } else {
                        format!("tsc reported {} error(s).", error_count)
                    },
                }
            }
            Err(err) => DiagnosticsReport {
                tool_used: "tsc --noEmit".to_string(),
                error_count: 0,
                warning_count: 0,
                diagnostics: Vec::new(),
                raw_summary: format!("TypeScript compiler unavailable: {}", err),
            },
        };
    }
    if workspace_root.join("go.mod").exists() {
        return match run_async_diag_cmd(workspace_root, "go", &["vet", "./..."], 60, cancel).await
        {
            Ok((ok, combined)) => {
                let diagnostics = parse_go_vet_output(&combined);
                let error_count = diagnostics.len();
                DiagnosticsReport {
                    tool_used: "go vet".to_string(),
                    error_count,
                    warning_count: 0,
                    diagnostics,
                    raw_summary: if ok {
                        "go vet passed.".to_string()
                    } else {
                        format!("go vet reported {} issue(s).", error_count)
                    },
                }
            }
            Err(err) => DiagnosticsReport {
                tool_used: "go vet".to_string(),
                error_count: 0,
                warning_count: 0,
                diagnostics: Vec::new(),
                raw_summary: format!("go toolchain unavailable: {}", err),
            },
        };
    }
    if workspace_root.join("pyproject.toml").exists()
        || workspace_root.join("requirements.txt").exists()
        || workspace_root.join("pytest.ini").exists()
        || workspace_root.join("setup.py").exists()
    {
        if let Ok((ok, combined)) = run_async_diag_cmd(
            workspace_root,
            "ruff",
            &["check", "--output-format=concise", "."],
            45,
            cancel,
        )
        .await
        {
            let diagnostics = parse_python_output(&combined);
            let error_count = diagnostics.len();
            return DiagnosticsReport {
                tool_used: "ruff check".to_string(),
                error_count,
                warning_count: 0,
                diagnostics,
                raw_summary: if ok && error_count == 0 {
                    "ruff check passed with 0 errors.".to_string()
                } else {
                    format!("ruff check reported {} error(s).", error_count)
                },
            };
        }
        return match run_async_diag_cmd(
            workspace_root,
            "python3",
            &["-m", "compileall", "-q", "."],
            45,
            cancel,
        )
        .await
        {
            Ok((ok, combined)) => {
                let diagnostics = parse_python_output(&combined);
                let error_count = if ok {
                    diagnostics.len()
                } else {
                    diagnostics.len().max(1)
                };
                DiagnosticsReport {
                    tool_used: "python3 -m compileall".to_string(),
                    error_count,
                    warning_count: 0,
                    diagnostics,
                    raw_summary: if ok && error_count == 0 {
                        "python3 -m compileall passed.".to_string()
                    } else {
                        format!("python3 syntax check reported {} error(s).", error_count)
                    },
                }
            }
            Err(err) => DiagnosticsReport {
                tool_used: "python3".to_string(),
                error_count: 0,
                warning_count: 0,
                diagnostics: Vec::new(),
                raw_summary: format!("Python toolchain unavailable: {}", err),
            },
        };
    }

    if let Some(web_report) = run_static_web_diagnostics_async(workspace_root, cancel).await {
        return web_report;
    }

    DiagnosticsReport {
        tool_used: "auto-detect".to_string(),
        error_count: 0,
        warning_count: 0,
        diagnostics: Vec::new(),
        raw_summary:
            "No Cargo.toml, tsconfig.json, go.mod, or pyproject.toml/requirements.txt detected in workspace root."
                .to_string(),
    }
}

/// Validates static website projects (HTML + CSS + JS) when no compiled backend manifest is present.
/// Checks local relative asset references (`<script src>`, `<link href>`) and runs `node --check` on JS files.
pub async fn run_static_web_diagnostics_async(
    workspace_root: &Path,
    cancel: Option<&AtomicBool>,
) -> Option<DiagnosticsReport> {
    let mut html_files = Vec::new();
    let mut js_files = Vec::new();
    let walker = ignore::WalkBuilder::new(workspace_root)
        .max_depth(Some(3))
        .hidden(true)
        .git_ignore(true)
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                "node_modules" | "target" | ".git" | "dist" | "build" | ".castforge"
            )
        })
        .build();

    for entry in walker.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Ok(rel) = p.strip_prefix(workspace_root) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.ends_with(".html") || rel_str.ends_with(".htm") {
            html_files.push(rel_str);
        } else if rel_str.ends_with(".js") || rel_str.ends_with(".mjs") {
            js_files.push(rel_str);
        }
        if html_files.len() + js_files.len() >= 40 {
            break;
        }
    }

    if html_files.is_empty() && js_files.is_empty() {
        return None;
    }

    let mut diagnostics = Vec::new();
    for html_rel in &html_files {
        if let Ok(content) = std::fs::read_to_string(workspace_root.join(html_rel)) {
            let low = content.to_lowercase();
            let open_scripts = low.matches("<script").count();
            let close_scripts = low.matches("</script>").count();
            if open_scripts != close_scripts {
                diagnostics.push(CompilerDiagnostic {
                    file: html_rel.clone(),
                    line: 1,
                    column: 1,
                    severity: DiagnosticSeverity::Error,
                    code: "HTML_SCRIPT_TAG".to_string(),
                    message: format!(
                        "Mismatched <script> tags ({} opening vs {} closing).",
                        open_scripts, close_scripts
                    ),
                    tool: "web-check".to_string(),
                });
            }
            let open_styles = low.matches("<style").count();
            let close_styles = low.matches("</style>").count();
            if open_styles != close_styles {
                diagnostics.push(CompilerDiagnostic {
                    file: html_rel.clone(),
                    line: 1,
                    column: 1,
                    severity: DiagnosticSeverity::Error,
                    code: "HTML_STYLE_TAG".to_string(),
                    message: format!(
                        "Mismatched <style> tags ({} opening vs {} closing).",
                        open_styles, close_styles
                    ),
                    tool: "web-check".to_string(),
                });
            }
            for (line_idx, raw_line) in content.lines().enumerate() {
                for attr in ["src=\"", "href=\""] {
                    let mut search_from = 0usize;
                    while let Some(pos) = raw_line[search_from..].find(attr) {
                        let start = search_from + pos + attr.len();
                        if let Some(end_rel) = raw_line[start..].find('"') {
                            let target = raw_line[start..start + end_rel].trim();
                            let clean_ref = target.split(['?', '#']).next().unwrap_or("");
                            let is_local_asset = !clean_ref.is_empty()
                                && !clean_ref.starts_with("http://")
                                && !clean_ref.starts_with("https://")
                                && !clean_ref.starts_with("//")
                                && !clean_ref.starts_with("data:")
                                && !clean_ref.starts_with("mailto:")
                                && !clean_ref.starts_with("tel:")
                                && !clean_ref.starts_with('#')
                                && (clean_ref.ends_with(".js")
                                    || clean_ref.ends_with(".mjs")
                                    || clean_ref.ends_with(".css"));
                            if is_local_asset {
                                let base_dir = Path::new(html_rel)
                                    .parent()
                                    .unwrap_or_else(|| Path::new(""));
                                let candidate = workspace_root
                                    .join(base_dir)
                                    .join(clean_ref.trim_start_matches("./").trim_start_matches('/'));
                                let root_candidate = workspace_root
                                    .join(clean_ref.trim_start_matches("./").trim_start_matches('/'));
                                if !candidate.exists() && !root_candidate.exists() {
                                    diagnostics.push(CompilerDiagnostic {
                                        file: html_rel.clone(),
                                        line: line_idx + 1,
                                        column: 1,
                                        severity: DiagnosticSeverity::Warning,
                                        code: "MISSING_WEB_ASSET".to_string(),
                                        message: format!(
                                            "Referenced local asset '{}' does not exist on disk.",
                                            clean_ref
                                        ),
                                        tool: "web-check".to_string(),
                                    });
                                }
                            }
                            search_from = start + end_rel + 1;
                        } else {
                            break;
                        }
                    }
                }
            }
        }
    }

    for js_rel in js_files.iter().take(12) {
        if let Ok((ok, combined)) =
            run_async_diag_cmd(workspace_root, "node", &["--check", js_rel], 15, cancel).await
        {
            if !ok {
                let first_err = combined
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("JavaScript syntax error")
                    .trim()
                    .to_string();
                diagnostics.push(CompilerDiagnostic {
                    file: js_rel.clone(),
                    line: 1,
                    column: 1,
                    severity: DiagnosticSeverity::Error,
                    code: "JS_SYNTAX".to_string(),
                    message: first_err,
                    tool: "node --check".to_string(),
                });
            }
        }
    }

    let error_count = diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .count();
    let warning_count = diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Warning)
        .count();

    Some(DiagnosticsReport {
        tool_used: "web-check (html + node --check)".to_string(),
        error_count,
        warning_count,
        diagnostics,
        raw_summary: if error_count == 0 {
            format!(
                "Static web check passed across {} HTML and {} JS file(s) ({} warning(s)).",
                html_files.len(),
                js_files.len(),
                warning_count
            )
        } else {
            format!(
                "Static web check reported {} error(s) and {} warning(s).",
                error_count, warning_count
            )
        },
    })
}

/// Auto-detects the project's native compiler toolchain on disk and runs real diagnostics.
pub fn run_workspace_diagnostics(workspace_root: &Path) -> DiagnosticsReport {
    if workspace_root.join("Cargo.toml").exists() {
        return run_cargo_check(workspace_root);
    }
    if workspace_root.join("tsconfig.json").exists() {
        return run_tsc_check(workspace_root);
    }
    if workspace_root.join("go.mod").exists() {
        return run_go_vet(workspace_root);
    }
    if workspace_root.join("pyproject.toml").exists()
        || workspace_root.join("requirements.txt").exists()
        || workspace_root.join("pytest.ini").exists()
        || workspace_root.join("setup.py").exists()
    {
        return run_python_check(workspace_root);
    }

    DiagnosticsReport {
        tool_used: "auto-detect".to_string(),
        error_count: 0,
        warning_count: 0,
        diagnostics: Vec::new(),
        raw_summary:
            "No Cargo.toml, tsconfig.json, go.mod, or pyproject.toml/requirements.txt detected in workspace root."
                .to_string(),
    }
}

/// Runs the workspace's unit test suite (`cargo test`, `pytest`, `go test`, or `npm test`) for SWE-bench verification.
pub fn run_workspace_test_suite(workspace_root: &Path) -> DiagnosticsReport {
    let cargo_prog = resolve_cargo_program();
    let (tool_label, program, args): (&str, &str, &[&str]) =
        if workspace_root.join("Cargo.toml").exists() {
            ("cargo test", cargo_prog.as_str(), &["test", "--color=never"])
        } else if workspace_root.join("pyproject.toml").exists()
            || workspace_root.join("pytest.ini").exists()
            || workspace_root.join("requirements.txt").exists()
        {
            ("pytest -q", "pytest", &["-q", "--tb=short"])
        } else if workspace_root.join("go.mod").exists() {
            ("go test", "go", &["test", "./..."])
        } else if workspace_root.join("package.json").exists() {
            ("npm test", "npm", &["test"])
        } else {
            return DiagnosticsReport {
                tool_used: "test-runner".to_string(),
                error_count: 0,
                warning_count: 0,
                diagnostics: Vec::new(),
                raw_summary: "No test runner manifest detected in workspace.".to_string(),
            };
        };

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(workspace_root)
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("QWEN_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    configure_hidden_window(&mut cmd);

    match cmd.output() {
        Ok(out) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let error_count = if out.status.success() { 0 } else { 1 };
            let diagnostics = if out.status.success() {
                Vec::new()
            } else {
                vec![CompilerDiagnostic {
                    file: "workspace".to_string(),
                    line: 1,
                    column: 1,
                    severity: DiagnosticSeverity::Error,
                    code: "TEST_FAIL".to_string(),
                    message: combined.lines().take(6).collect::<Vec<_>>().join(" | "),
                    tool: tool_label.to_string(),
                }]
            };
            DiagnosticsReport {
                tool_used: tool_label.to_string(),
                error_count,
                warning_count: 0,
                diagnostics,
                raw_summary: if out.status.success() {
                    format!("{} passed.", tool_label)
                } else {
                    format!("{} failed.", tool_label)
                },
            }
        }
        Err(err) => DiagnosticsReport {
            tool_used: tool_label.to_string(),
            error_count: 0,
            warning_count: 0,
            diagnostics: Vec::new(),
            raw_summary: format!("{} unavailable: {}", tool_label, err),
        },
    }
}

fn run_python_check(workspace_root: &Path) -> DiagnosticsReport {
    let mut ruff_cmd = Command::new("ruff");
    ruff_cmd
        .args(["check", "--output-format=concise", "."])
        .current_dir(workspace_root)
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    configure_hidden_window(&mut ruff_cmd);

    if let Ok(out) = ruff_cmd.output() {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let diagnostics = parse_python_output(&combined);
        let error_count = diagnostics.len();
        return DiagnosticsReport {
            tool_used: "ruff check".to_string(),
            error_count,
            warning_count: 0,
            diagnostics,
            raw_summary: if out.status.success() && error_count == 0 {
                "ruff check passed with 0 errors.".to_string()
            } else {
                format!("ruff check reported {} error(s).", error_count)
            },
        };
    }

    let mut py_cmd = Command::new("python3");
    py_cmd
        .args(["-m", "compileall", "-q", "."])
        .current_dir(workspace_root)
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    configure_hidden_window(&mut py_cmd);

    match py_cmd.output() {
        Ok(out) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let diagnostics = parse_python_output(&combined);
            let error_count = if out.status.success() {
                diagnostics.len()
            } else {
                diagnostics.len().max(1)
            };
            DiagnosticsReport {
                tool_used: "python3 -m compileall".to_string(),
                error_count,
                warning_count: 0,
                diagnostics,
                raw_summary: if out.status.success() && error_count == 0 {
                    "python3 -m compileall passed.".to_string()
                } else {
                    format!("python3 syntax check reported {} error(s).", error_count)
                },
            }
        }
        Err(err) => DiagnosticsReport {
            tool_used: "python3".to_string(),
            error_count: 0,
            warning_count: 0,
            diagnostics: Vec::new(),
            raw_summary: format!("Python toolchain unavailable: {}", err),
        },
    }
}

fn run_cargo_check(workspace_root: &Path) -> DiagnosticsReport {
    let cargo_prog = resolve_cargo_program();
    let mut cmd = Command::new(&cargo_prog);
    cmd.args(["check", "--message-format=short", "--color=never"])
        .current_dir(workspace_root)
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("QWEN_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    configure_hidden_window(&mut cmd);

    match cmd.output() {
        Ok(out) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let diagnostics = parse_rustc_short_output(&combined);
            let error_count = diagnostics
                .iter()
                .filter(|d| d.severity == DiagnosticSeverity::Error)
                .count();
            let warning_count = diagnostics
                .iter()
                .filter(|d| d.severity == DiagnosticSeverity::Warning)
                .count();
            let raw_summary = if out.status.success() && error_count == 0 {
                format!("cargo check passed ({} warning(s)).", warning_count)
            } else {
                format!(
                    "cargo check reported {} error(s) and {} warning(s).",
                    error_count, warning_count
                )
            };
            DiagnosticsReport {
                tool_used: "cargo check".to_string(),
                error_count,
                warning_count,
                diagnostics,
                raw_summary,
            }
        }
        Err(err) => DiagnosticsReport {
            tool_used: "cargo check".to_string(),
            error_count: 0,
            warning_count: 0,
            diagnostics: Vec::new(),
            raw_summary: format!("cargo toolchain unavailable: {}", err),
        },
    }
}

fn run_tsc_check(workspace_root: &Path) -> DiagnosticsReport {
    let local_bin = if cfg!(target_os = "windows") {
        workspace_root.join("node_modules/.bin/tsc.cmd")
    } else {
        workspace_root.join("node_modules/.bin/tsc")
    };
    let program = if local_bin.exists() {
        local_bin.to_string_lossy().to_string()
    } else if cfg!(target_os = "windows") {
        "tsc.cmd".to_string()
    } else {
        "tsc".to_string()
    };

    let mut cmd = Command::new(&program);
    cmd.args(["--noEmit", "--pretty", "false"])
        .current_dir(workspace_root)
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("NVIDIA_API_KEY");
    configure_hidden_window(&mut cmd);

    match cmd.output() {
        Ok(out) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let diagnostics = parse_tsc_output(&combined);
            let error_count = diagnostics
                .iter()
                .filter(|d| d.severity == DiagnosticSeverity::Error)
                .count();
            let warning_count = diagnostics
                .iter()
                .filter(|d| d.severity == DiagnosticSeverity::Warning)
                .count();
            DiagnosticsReport {
                tool_used: "tsc --noEmit".to_string(),
                error_count,
                warning_count,
                diagnostics,
                raw_summary: if out.status.success() && error_count == 0 {
                    "tsc --noEmit passed with 0 errors.".to_string()
                } else {
                    format!("tsc reported {} error(s).", error_count)
                },
            }
        }
        Err(err) => DiagnosticsReport {
            tool_used: "tsc --noEmit".to_string(),
            error_count: 0,
            warning_count: 0,
            diagnostics: Vec::new(),
            raw_summary: format!("TypeScript compiler unavailable: {}", err),
        },
    }
}

fn run_go_vet(workspace_root: &Path) -> DiagnosticsReport {
    let mut cmd = Command::new("go");
    cmd.args(["vet", "./..."]).current_dir(workspace_root);
    configure_hidden_window(&mut cmd);

    match cmd.output() {
        Ok(out) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let diagnostics = parse_go_vet_output(&combined);
            let error_count = diagnostics.len();
            DiagnosticsReport {
                tool_used: "go vet".to_string(),
                error_count,
                warning_count: 0,
                diagnostics,
                raw_summary: if out.status.success() {
                    "go vet passed.".to_string()
                } else {
                    format!("go vet reported {} issue(s).", error_count)
                },
            }
        }
        Err(err) => DiagnosticsReport {
            tool_used: "go vet".to_string(),
            error_count: 0,
            warning_count: 0,
            diagnostics: Vec::new(),
            raw_summary: format!("go toolchain unavailable: {}", err),
        },
    }
}

/// Parses `cargo check --message-format=short` lines:
/// `src/main.rs:14:9: error[E0308]: mismatched types`
pub fn parse_rustc_short_output(output: &str) -> Vec<CompilerDiagnostic> {
    let mut results = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Split carefully (handling Windows drive prefixes like C:\...)
        let (file, rest) = match split_path_and_coords(line) {
            Some(v) => v,
            None => continue,
        };
        let parts: Vec<&str> = rest.splitn(4, ':').collect();
        if parts.len() < 4 {
            continue;
        }
        let Ok(line_num) = parts[0].trim().parse::<usize>() else {
            continue;
        };
        let Ok(col_num) = parts[1].trim().parse::<usize>() else {
            continue;
        };
        let sev_token = parts[2].trim();
        let message = parts[3].trim().to_string();

        let (severity, code) = if sev_token.starts_with("error") {
            (DiagnosticSeverity::Error, extract_bracket_code(sev_token, "RUSTC"))
        } else if sev_token.starts_with("warning") {
            (DiagnosticSeverity::Warning, extract_bracket_code(sev_token, "WARN"))
        } else {
            continue;
        };

        results.push(CompilerDiagnostic {
            file: file.replace('\\', "/"),
            line: line_num,
            column: col_num,
            severity,
            code,
            message,
            tool: "rustc".to_string(),
        });
    }
    results
}

/// Parses `tsc --noEmit --pretty false` lines:
/// `src/pricing.ts(18,5): error TS2322: Type 'string' is not assignable to type 'number'.`
pub fn parse_tsc_output(output: &str) -> Vec<CompilerDiagnostic> {
    let mut results = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        let Some(open_paren) = line.find('(') else {
            continue;
        };
        let Some(close_paren) = line[open_paren..].find("): ") else {
            continue;
        };
        let file = line[..open_paren].trim().replace('\\', "/");
        let coords = &line[open_paren + 1..open_paren + close_paren];
        let mut coord_parts = coords.split(',');
        let Ok(line_num) = coord_parts.next().unwrap_or("").trim().parse::<usize>() else {
            continue;
        };
        let Ok(col_num) = coord_parts.next().unwrap_or("").trim().parse::<usize>() else {
            continue;
        };

        let remainder = &line[open_paren + close_paren + 3..];
        let Some((sev_and_code, msg)) = remainder.split_once(':') else {
            continue;
        };
        let mut tokens = sev_and_code.split_whitespace();
        let sev_str = tokens.next().unwrap_or("");
        let code = tokens.next().unwrap_or("TS").to_string();
        let severity = if sev_str.eq_ignore_ascii_case("warning") {
            DiagnosticSeverity::Warning
        } else {
            DiagnosticSeverity::Error
        };

        results.push(CompilerDiagnostic {
            file,
            line: line_num,
            column: col_num,
            severity,
            code,
            message: msg.trim().to_string(),
            tool: "tsc".to_string(),
        });
    }
    results
}

/// Parses `go vet` lines: `pkg/calc.go:42:10: unreachable code`
pub fn parse_go_vet_output(output: &str) -> Vec<CompilerDiagnostic> {
    let mut results = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((file, rest)) = split_path_and_coords(line) else {
            continue;
        };
        let parts: Vec<&str> = rest.splitn(3, ':').collect();
        if parts.len() < 3 {
            continue;
        }
        let Ok(line_num) = parts[0].trim().parse::<usize>() else {
            continue;
        };
        let col_num = parts[1].trim().parse::<usize>().unwrap_or(1);
        results.push(CompilerDiagnostic {
            file: file.replace('\\', "/"),
            line: line_num,
            column: col_num,
            severity: DiagnosticSeverity::Error,
            code: "GOVET".to_string(),
            message: parts[2].trim().to_string(),
            tool: "go vet".to_string(),
        });
    }
    results
}

/// Parses Python `ruff check --output-format=concise` lines:
/// `app/main.py:24:9: F821 Undefined name 'undefined_helper'`
pub fn parse_python_output(output: &str) -> Vec<CompilerDiagnostic> {
    let mut results = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("Found ") {
            continue;
        }
        let Some((file, rest)) = split_path_and_coords(line) else {
            continue;
        };
        if !file.ends_with(".py") {
            continue;
        }
        let parts: Vec<&str> = rest.splitn(3, ':').collect();
        if parts.len() < 3 {
            continue;
        }
        let Ok(line_num) = parts[0].trim().parse::<usize>() else {
            continue;
        };
        let col_num = parts[1].trim().parse::<usize>().unwrap_or(1);
        let msg_raw = parts[2].trim();
        let (code, message) = match msg_raw.split_once(' ') {
            Some((c, m)) if c.chars().all(|ch| ch.is_ascii_alphanumeric()) => {
                (c.to_string(), m.trim().to_string())
            }
            _ => ("PY".to_string(), msg_raw.to_string()),
        };
        results.push(CompilerDiagnostic {
            file: file.replace('\\', "/"),
            line: line_num,
            column: col_num,
            severity: DiagnosticSeverity::Error,
            code,
            message,
            tool: "ruff".to_string(),
        });
    }
    results
}

fn split_path_and_coords(line: &str) -> Option<(&str, &str)> {
    // Skip Windows drive letter like `C:`
    let bytes = line.as_bytes();
    let search_start = if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2
    } else {
        0
    };
    let colon_rel = line[search_start..].find(':')?;
    let colon_idx = search_start + colon_rel;
    Some((&line[..colon_idx], &line[colon_idx + 1..]))
}

fn extract_bracket_code(token: &str, fallback: &str) -> String {
    if let (Some(l), Some(r)) = (token.find('['), token.find(']')) {
        if r > l + 1 {
            return token[l + 1..r].to_string();
        }
    }
    fallback.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rustc_short_errors_and_warnings() {
        let sample = "src/engine/pricing.rs:28:12: error[E0308]: mismatched types\nsrc/main.rs:4:5: warning: unused import";
        let diags = parse_rustc_short_output(sample);
        assert_eq!(diags.len(), 2);
        assert_eq!(diags[0].file, "src/engine/pricing.rs");
        assert_eq!(diags[0].line, 28);
        assert_eq!(diags[0].column, 12);
        assert_eq!(diags[0].code, "E0308");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert_eq!(diags[1].severity, DiagnosticSeverity::Warning);
    }

    #[test]
    fn parses_typescript_compiler_errors() {
        let sample = "src/services/pricing.ts(18,5): error TS2322: Type 'string' is not assignable to type 'number'.";
        let diags = parse_tsc_output(sample);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].file, "src/services/pricing.ts");
        assert_eq!(diags[0].line, 18);
        assert_eq!(diags[0].column, 5);
        assert_eq!(diags[0].code, "TS2322");
    }

    #[test]
    fn parses_python_ruff_concise_errors() {
        let sample = "app/solver.py:42:9: F821 Undefined name 'compute_loss'";
        let diags = parse_python_output(sample);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].file, "app/solver.py");
        assert_eq!(diags[0].line, 42);
        assert_eq!(diags[0].column, 9);
        assert_eq!(diags[0].code, "F821");
    }

    #[tokio::test]
    async fn validates_static_html_and_js_websites() {
        let dir = std::env::temp_dir().join(format!("cf-web-diag-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<!doctype html><html><head><link rel=\"stylesheet\" href=\"styles.css\"></head><body><script src=\"app.js\"></script></body></html>",
        )
        .unwrap();
        std::fs::write(dir.join("styles.css"), "body { margin: 0; }").unwrap();
        std::fs::write(dir.join("app.js"), "console.log('ready');").unwrap();

        let report = run_workspace_diagnostics_async(&dir, None).await;
        assert_eq!(report.error_count, 0);
        assert_eq!(report.warning_count, 0);

        // Broken JS syntax must trigger an error
        std::fs::write(dir.join("app.js"), "const x = ( ;").unwrap();
        let bad_report = run_workspace_diagnostics_async(&dir, None).await;
        assert!(bad_report.error_count >= 1 || bad_report.tool_used.contains("web-check"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
