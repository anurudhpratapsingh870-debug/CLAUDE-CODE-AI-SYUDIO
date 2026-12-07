# Castforge Native v2 (100% Pure Standalone Rust IDE — Zero Web)

A standalone, GPU-accelerated **100% Pure Rust** (`eframe` / `egui` / DirectX 12) autonomous software engineering IDE with **zero Electron, zero WebView2, zero Chromium, zero Node.js, and zero embedded web server**.

## Pure Native Capabilities (Cursor + Antigravity + Claude Code in Rust)

- **Multi-Turn Self-Healing Autonomous Agent (`autonomous_agent.rs`)**: Real ReAct tool loop (`read_file`, `grep_search`, `write_file`, `run_diagnostics`, `run_tests`) with live collapsible tool-call timeline, Plan-First DAG mode, and automatic compiler-error self-healing retries.
- **Floating `Ctrl+K` Inline AI Code Edit**: Targeted file & line-range editing across Google Gemini, Anthropic Claude, OpenAI GPT, DeepSeek, Alibaba Qwen, and 100% offline Local Ollama.
- **Pure Rust LCS Per-Hunk Diff Engine (`diff_hunks.rs`)**: Selective `Accept Hunk`, `Reject Hunk`, `Accept All`, and `Revert File` directly on disk.
- **Workspace Checkpoint Timeline (`checkpoints.rs`)**: Automatic pre-mission, pre-inline-edit, and pre-merge snapshots persisted atomically under `.castforge-checkpoints/` with 1-click full workspace rollback.
- **Real Multi-Language Compiler Diagnostics (`diagnostics.rs`)**: Runs real `cargo check --message-format=short`, `tsc --noEmit`, or `go vet ./...` with clickable **Problems** rows jumping straight to exact `file:line`.
- **Async Streaming Terminal & Policy Gate (`sandbox.rs`)**: Live PowerShell, WSL, or DirectTool stdout/stderr streaming with red **Stop Process** kill support, Up/Down command history, hard-locked `.env`/secret denial, and human approval queue for installs/deletes/pushes.
- **Real Git Worktrees & Public HTTPS Clone (`git_worktree.rs`)**: Isolated `--no-ff` agent worktree branches with non-overlapping file lock verification plus SSRF-validated shallow `git clone --depth 1`.
- **Windows 11 Mica, System Tray & DPAPI Credential Vault (`windows_shell.rs`, `credentials.rs`)**: Frameless DWM Mica titlebar, native folder picker (`rfd`), full VS Code keyboard shortcuts (`Ctrl+K`, `Ctrl+P`, `Ctrl+B`, `Ctrl+J`, `Ctrl+S`), and encrypted Windows Credential Manager storage.

## Build on Windows 11

```powershell
.\build-windows-native.ps1
```

Or trigger `.github/workflows/build-windows-native.yml` on GitHub Actions (`windows-latest`) to run `cargo test`, build `CastforgeNative.exe`, and package both the portable ZIP and `.msi` installer automatically.
