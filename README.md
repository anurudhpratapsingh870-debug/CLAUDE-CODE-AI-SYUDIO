# Castforge v3 — Native Rust Autonomous Coding Agent

Castforge v3 is a native Rust desktop workbench (`castforge-native.exe`) and headless interactive CLI (`castforge.exe`) built as a fast, multi-model, zero-Electron coding studio.

## Highlights

- **Native Rust Engine + Shared Desktop UI** — Windows desktop hosts the shared `web-preview` frontend inside a lightweight Wry/WebView2 window backed by the embedded Rust engine (`webview_host`); non-Windows desktop uses the separately gated `eframe`/`egui` GUI path; `castforge.exe` runs as a standalone pure Rust CLI.
- **Serene Claude Code + Codex Workbench UI** — Light Alabaster default (`#F9F9F8`) with instant Warm Charcoal Dark toggle (`#191918`), collapsible left rail with real persisted sessions (`.castforge/sessions.json`), floating composer with Permission Modes (`Plan` / `Ask` / `Auto in worktree`), Model Route switcher, and Reasoning Effort (`Low` / `Medium` / `High`).
- **Slide-Out Split Diff & Inline Review Comments** — LCS per-hunk Accept / Reject / Revert plus clickable line-level review comments with one-click **Send Comments to Agent**.
- **Parallel Git Worktree Swarms** — Decomposes missions into non-overlapping file-locked worktree branches executed concurrently via `tokio::task::JoinSet`, with one-click `--no-ff` merge and automatic PreMerge checkpoints.
- **Live `AGENTS.md` + Deterministic Hooks** — Automatically injects `AGENTS.md` / `CLAUDE.md` into the agent system prompt and deterministically enforces `PreToolUse`, `PostToolUse`, and `Stop` hooks (`.castforge/hooks.json`).
- **Real Persistent ConPTY / PTY Terminal** — Native Windows PowerShell / WSL (`portable-pty` + `vt100` ANSI grid) with deterministic command policy gating and inline human approval banners.
- **Full Claude Code CLI Parity (`castforge.exe`)** — Interactive REPL with `/model`, `/mode`, `/effort`, `/swarm`, `/plan`, `/diff`, `/check`, `/search`, `/checkpoint`, `/undo`, `/hooks`, `/memory`, `/mcp`, `/worktree`, `/compact`, `/clear`, `/cost`, `/doctor`, and `@path/to/file.rs` inline context attachment.
- **Multi-Provider Freedom + Windows DPAPI Vault** — Gemini, Claude (with prompt caching), OpenAI, DeepSeek, Qwen, and 100% offline local Ollama stored strictly in OS Credential Manager (`keyring`).

## Build on Windows 11 (x64)

```powershell
.\build-windows-native.ps1
```

Or directly via Cargo:

```bash
cargo test --all-targets
cargo build --release --bins
```

Binaries are output to `target/release/castforge-native` (Desktop) and `target/release/castforge` (CLI).
