# Castforge v3 — Pure Native Rust Autonomous Coding Agent (Claude Code & Codex Upgrade)

A **100% Pure Native Rust** autonomous engineering engine and Windows 11 Command Center — **not a bloated IDE clone**, and containing **zero Electron, zero WebView2, zero Chromium, and zero Node.js**.

Ships **two native binaries** from one Rust crate:
1. **`castforge.exe`** — Instant headless CLI & interactive REPL (`castforge run`, `castforge swarm`, `castforge plan`, `castforge index`, `castforge mcp`, `castforge check`, `castforge restore`).
2. **`castforge-native.exe`** — 60fps GPU-accelerated Windows 11 Mica Mission Control for Parallel Worktree Swarms, Surgical Per-Hunk Patch Review, Real Persistent ConPTY Terminal, 50k-File BM25 Indexer, MCP Hub, Checkpoints, and DPAPI Vault.

## Core v3 Architecture

- **Native Tool-Calling & Surgical Patching (`patch_engine.rs`, `autonomous_agent.rs`)**: Exact unique `edit_file` search/replace + `edit_lines` patching (never rewrites whole files), Anthropic ephemeral prompt caching, automatic long-session context compaction, and automatic compiler self-healing loops.
- **True Parallel Multi-Worktree Agent Swarm (`autonomous_agent.rs`, `git_worktree.rs`)**: Decomposes complex tasks into non-overlapping file-locked assignments, spawns isolated Git worktrees, executes specialist agents concurrently via `tokio::task::JoinSet`, and merges verified branches with `--no-ff`.
- **Real Persistent Windows ConPTY / Unix PTY (`pty_terminal.rs`)**: Built on `portable-pty` + `vt100` with persistent `cd`/env state, true ANSI RGB colors, interactive stdin, `Ctrl+C` interrupt, secret env scrubbing, and deterministic policy gating.
- **50,000-File BM25 + Merkle Repo Index (`repo_index.rs`)**: Uses ripgrep's `.gitignore`-aware `ignore` walker, incremental FNV-1a Merkle hashing, Okapi BM25 + symbol ranking, and on-demand disk reads (no massive RAM bloat).
- **Native MCP Client (`mcp_client.rs`)**: Speaks `stdio` JSON-RPC 2.0 (`initialize`, `tools/list`, `tools/call`) reading Claude Code-compatible `.castforge/mcp.json` or `.mcp.json` and dynamically exposing external MCP tools to agents.
- **Security Audit & Multi-Provider Freedom (`audit.rs`, `credentials.rs`, `llm_router.rs`)**: Windows Credential Manager DPAPI storage, JSONL security audit trail (`.castforge/audit.jsonl`), real token/prompt-cache USD tracking, and zero lock-in across Gemini, Claude, OpenAI GPT, DeepSeek, Qwen, and offline Local Ollama.

## Build on Windows 11

```powershell
.\build-windows-native.ps1
```
