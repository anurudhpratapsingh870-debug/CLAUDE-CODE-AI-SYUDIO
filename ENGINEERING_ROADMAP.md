# CASTFORGE ENGINEERING MASTER ROADMAP & ARCHITECTURAL AUDIT

**Purpose**: This document is the single source of truth for transforming Castforge into a 10/10 production-grade autonomous coding platform competing directly with **Cursor**, **Claude Code**, **OpenAI Codex**, and **Google Antigravity**. It records every architectural connection, protocol mismatch, performance bottleneck, and missing capability discovered across the entire repository, ordered into sequential, self-contained engineering phases so every defect can be fixed one by one and verified end-to-end.

---

## 1. COMPLETE CONNECTION & ARCHITECTURE TOPOLOGY (Why Runtimes Diverge Today)

Castforge currently contains **two Frontends** and **three Backend Entry Points**. Understanding how they connect — and where those connections break — is the foundation for all future fixes:

```text
                    ┌────────────────────────────────────────────────────────┐
                    │                FRONTEND 1: Web Studio UI               │
                    │  web-preview/index.html + app.js + styles.css + logic  │
                    └───────────────────────────┬────────────────────────────┘
                                                │
                                 web-preview/tauri-bridge.js
                                                │
              ┌─────────────────────────────────┼─────────────────────────────────┐
              │ (If window.__TAURI_INTERNALS__) │ (Else HTTP/SSE fetch('/api/*')) │
              ▼                                 ▼                                 ▼
┌───────────────────────────┐     ┌───────────────────────────┐     ┌───────────────────────────┐
│  BACKEND A: Tauri v2 Host │     │ BACKEND B: Rust Embedded  │     │ BACKEND C: Node.js Server │
│   src-tauri/src/main.rs   │     │   src/ui/webview_host.rs  │     │   web-preview/server.mjs  │
│  (15 #[tauri::command]s)  │     │  (Raw std::net::TcpStream │     │ (Full HTTP + SSE + MCP +  │
│                           │     │   spawned by src/main.rs) │     │  Security + Agent Loop)   │
└─────────────┬─────────────┘     └─────────────┬─────────────┘     └───────────────────────────┘
              │                                 │
              └────────────────┬────────────────┘
                               ▼
         ┌──────────────────────────────────────────┐
         │      RUST NATIVE ENGINE (src/engine/*)   │
         │ autonomous_agent, llm_router, sandbox,   │
         │ mcp_client, pty_terminal, repo_index...  │
         └─────────────────────┬────────────────────┘
                               │
              ┌────────────────┴────────────────┐
              ▼                                 ▼
┌───────────────────────────┐     ┌───────────────────────────┐
│ FRONTEND 2: Native egui   │     │   CLI Binary Entry Point  │
│   src/ui/ide_app.rs       │     │ src/bin/castforge_cli.rs  │
│ ( launched with --egui )  │     │ (Terminal REPL like Claude│
│                           │     │  Code)                    │
└───────────────────────────┘     └───────────────────────────┘
```

### Critical Connection Breaks Discovered Across the 3 Backends

| API / Capability | Backend C: Node.js (`web-preview/server.mjs`) | Backend B: Rust Embedded HTTP (`src/ui/webview_host.rs`) | Backend A: Tauri v2 IPC (`src-tauri/src/main.rs`) | Exact Connection Failure Mode |
|---|---|---|---|---|
| **Live SSE Agent Streaming (`/api/agent-stream`)** | **Implemented** (`start`, `trace`, `token`, `approval`, `done`) | **MISSING (`404 Not Found`)** — only implements blocking `/api/agent-chat` | **MISSING** — `bridgeAgentStream()` falls back to blocking `agent_chat` IPC | In native Rust/Tauri builds, the user gets **zero live token streaming**, **zero live tool traces**, and **zero interactive approval prompts** while the agent runs; the UI freezes until the entire multi-turn mission finishes. |
| **Mid-Run Cancellation (`/api/agent-cancel`) & Interactive Approval (`/api/agent-approve`)** | **Implemented** (`AbortController` + approval promise map) | **MISSING (`404`)** — forces `PermissionMode::Auto` on line 977 | **MISSING** — forces `PermissionMode::Auto` on line 359 | Clicking **Stop** or selecting **Ask edits** mode in native desktop/Tauri does nothing because the Rust hosts hardcode `PermissionMode::Auto` and have no cancel/approval endpoints. |
| **File Delete (`/api/file-delete`) & Rename (`/api/file-rename`)** | **Implemented** (with auto-checkpoint) | **MISSING (`404`)** | **MISSING** | Deleting or renaming a file in the Files drawer fails with 404 when hosted by `src/ui/webview_host.rs` or Tauri. |
| **Optimistic Concurrency (`expectedSha256` on `/api/file-save`)** | **Implemented** (returns `409 CONFLICT`) | **MISSING** (blindly overwrites file) | **MISSING** (blindly overwrites file) | Concurrent agent + user edits silently overwrite each other in Rust desktop mode. |
| **Large File Lazy Loading (`>48 KB`)** | **Implemented** (1 MB cap, 48 KB inline threshold) | **BROKEN** — `webview_host.rs:804` caps at `.take(120)` files and inlines everything | **BROKEN** — `src-tauri/src/main.rs:216` caps at `.take(200)` files and inlines everything | In repositories with >120 files, files alphabetically after #120 are completely invisible in the Rust desktop explorer, and large payloads bloat `/api/desktop-state`. |
| **Parsed Git Diff Hunks (`/api/git-diff`)** | **Implemented** (`parseUnifiedDiffToHunks`) | **BROKEN** — `webview_host.rs:513` returns `"files": []` | **BROKEN** — `src-tauri/src/main.rs:313` returns `"files": []` | The Review drawer shows 0 per-file diff hunks when running on the Rust or Tauri backends. |
| **Worktree Merge (`/api/worktrees/merge`)** | **Implemented** (`POST /api/worktrees/merge`) | **MISMATCHED** — expects `POST /api/worktrees` with `{ action: "merge" }` (`webview_host.rs:615`), and hardcodes `"threadId": "usage-dashboard"` on line 774 | **MISSING** | Clicking **Merge to Main** in the Projects view returns 404 on the Rust embedded server and Tauri host. |
| **Workspace Trust Revocation (`/api/trust-workspace`)** | **Implemented** (reads `body.trusted` boolean) | **BROKEN** — `webview_host.rs:694` ignores request body and **always calls `trust_workspace(&root)` (`trusted: true`)**! | **Implemented** (`set_workspace_trust`) | Clicking **Revoke Trust (Safe Mode)** in the Rust embedded desktop window actually *trusts* the workspace instead of revoking trust. |
| **Sessions, Settings, Tasks, Telemetry, Workflows, MCP (`/api/sessions`, `/api/settings`, `/api/tasks`, `/api/telemetry`, `/api/workflows*`, `/api/mcp*`)** | **Implemented** | **ALL MISSING (`404`)** | **ALL MISSING** | In Rust embedded or Tauri mode, custom workflows, MCP probes, saved threads, appearance settings, and task history fail with 404. |
| **Shell Platform Hardcoding** | Uses `/bin/sh` on Unix, `cmd.exe` on Windows | **BROKEN on Linux/macOS** — `webview_host.rs:881` hardcodes `ShellBackend::PowerShell` | **BROKEN on Linux/macOS** — `src-tauri/src/main.rs:289` hardcodes `ShellBackend::PowerShell` | Running shell commands in Rust/Tauri mode on Linux or macOS fails if `pwsh` is not installed. |

---

## 2. WHY THE CURRENT APP STILL STRUGGLES ON BASIC REAL-WORLD CODING TASKS

Even with the Node.js backend (`web-preview/server.mjs`) hardened and passing 20/20 tests, an honest comparison against **Cursor** and **Claude Code** reveals 6 core reasons why basic day-to-day coding tasks still fall short:

1. **No Live Cloud/Local LLM Credential Configured by Default (Silent Fallback to Static Indexer)**
   - When `GEMINI_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, etc. are unset and local Ollama (`127.0.0.1:11434`) is not running, `runAgentMission()` falls back to `runLocalWorkspaceAnalysis()`.
   - While honest, `runLocalWorkspaceAnalysis()` only lists top BM25 file matches and line counts — it **cannot write code, edit files, or answer logic questions** until a live model key is provided.
2. **MCP Tools Are Not Injected Into the Agent's Tool Loop**
   - `web-preview/backend/mcp.mjs` can probe and call MCP servers from the Customize UI (`POST /api/mcp/probe`, `POST /api/mcp/call`), **but `web-preview/backend/agent.mjs` (`toolDefinitionsForDepth`) only exposes the 8 built-in tools** (`list_files`, `read_file`, `search_code`, `git_diff`, `edit_file`, `write_file`, `delete_file`, `rename_file`, `run_command`, `spawn_subagent`).
   - Tools discovered from enabled MCP servers are never dynamically added to the LLM's `tools` array or dispatched during `executeTool()`.
3. **Brittle Exact-String `edit_file` Matching & Full-File ` read_file` Truncation**
   - `read_file` in `agent.mjs:452` slices file content at `12,000` characters (`f.content.slice(0, 12000)`) with no `start_line` / `end_line` pagination parameters. For any file larger than ~300 lines (such as `web-preview/app.js` at 3,085 lines or `src/ui/ide_app.rs` at 7,819 lines), the agent literally **cannot read past line ~300**.
   - `edit_file` requires an exact character-for-character match of `old_text`. If the model's indentation is off by 2 spaces or uses `\r\n` vs `\n`, `edit_file` fails repeatedly and trips the 3-strike circuit breaker.
4. **No Automatic Compiler/LSP Diagnostics Loop After Edits**
   - Cursor and Claude Code automatically feed syntax/type/linter errors back to the agent immediately after `edit_file` or `write_file`. Castforge only checks if the *last shell command* failed, meaning if the agent doesn't explicitly call `run_command` after editing, broken syntax can be left behind undetected.
5. **Plain `<textarea>` Editor & Discrete Command Runner Instead of Real Code Editor & Interactive PTY**
   - The Files drawer uses a raw HTML `<textarea>` without line numbers, syntax highlighting, find-in-file, or cursor jump-to-line.
   - The Shell drawer sends one-shot HTTP POST requests (`POST /api/shell-exec`) and waits up to 25 seconds for exit; it cannot stream live stdout from `npm run dev`, interactive prompts, or watch-mode test runners.
6. **Single-Turn Context Memory Across Follow-Up Messages**
   - In `web-preview/app.js` (`submitComposer`) and `web-preview/server.mjs` (`POST /api/agent-stream`), only the current `prompt` string is sent to `runAgentMission()`. Prior user/assistant turns in the active thread are **not passed in the request payload**, so follow-up prompts like *"Now fix the second function you mentioned"* lose prior conversation context!

---

## 3. PERFORMANCE & SCALABILITY BOTTLENECKS (100-File Repo vs. 50,000-File Monorepo)

| Subsystem | Current Behavior (Measured on 65 files) | What Happens at 10,000+ Files | Target Engineering Solution |
|---|---|---|---|
| **Workspace Scan (`scanWorkspaceFiles`)** | Synchronous `fs.readdirSync` + `fs.readFileSync` on every `/api/desktop-state` call (**18 ms** for 65 files). | Blocks Node event loop for **1,500–4,000 ms** on every page load or refresh. | Incremental file watcher (`fs.watch` / `notify`) + in-memory file metadata cache indexed by `(mtimeMs, size)` so `/api/desktop-state` responds in **<5 ms** without re-reading unchanged files. |
| **Checkpoints (`createCheckpointSnapshot`)** | Calls `scanWorkspaceFiles()` and hashes up to 400 files synchronously before the first edit of every run. | Misses files beyond #400 and stalls first tool edit by hundreds of milliseconds. | Copy-on-Write (CoW) per-file backup on mutation + Git tree object (`git write-tree`) snapshot when inside a Git repo (**<10 ms**). |
| **BM25 Search & `search_code` Tool** | Reads all files into JS strings and runs regex/token loops in main thread. | High GC pressure and 500ms+ stalls on large repositories. | Persistent trigram / inverted symbol index updated incrementally on file change + streaming `ripgrep` (`rg --json`) fast path when available. |
| **Rust Embedded HTTP Server (`src/ui/webview_host.rs`)** | `std::net::TcpListener` spawning an OS thread per request with `Connection: close` and a fixed 64 KB header buffer. | Thread churn on 2-second `/api/heartbeat` polling; cannot keep HTTP responses open for SSE streaming without blocking threads. | Replace raw `TcpListener` with `axum` or `hyper` on the existing Tokio runtime with keep-alive, native SSE (`text/event-stream`), and WebSocket PTY support. |
| **State Storage (`.castforge/*.json`)** | Full-file JSON serialization + atomic rename on every task update, telemetry tick, or message save. | `sessions.json` grows to megabytes over 100+ long threads, causing write amplification on every token/turn finish. | Embedded SQLite database (`.castforge/state.sqlite` in WAL mode) with indexed tables for `threads`, `messages`, `tasks`, `checkpoints`, and `telemetry`. |

---

## 4. STEP-BY-STEP MASTER EXECUTION PLAN (Fix One by One, Verify Every Stage)

Execute the following 7 phases in strict order. Each phase is scoped so it can be implemented, unit-tested, and browser-verified independently before moving to the next.

---

### PHASE 1: Fix Core Agent Ergonomics & Multi-Turn Conversation Memory (P0 — Immediate Task Reliability)
**Goal**: Make the agent succeed on every basic and multi-step coding task without losing thread history, choking on large files, or failing on minor whitespace mismatches.

1. **Pass Full Thread Conversation History to `/api/agent-stream` and `/api/agent-chat`**
   - *Files*: `web-preview/app.js`, `web-preview/server.mjs`, `web-preview/backend/agent.mjs`
   - *Change*: Include `history: thread.messages.slice(-12)` (role + text/prose) in `submitComposer()` -> `bridgeAgentStream()`. Prepend normalized prior turns into `contents` (Gemini) and `messages` (Anthropic / OpenAI / Ollama) before the current `enrichedPrompt`, guarded by `compactMessageHistory()`.
2. **Add Line-Range Pagination (`start_line`, `end_line`) & Line Numbers to `read_file`**
   - *File*: `web-preview/backend/agent.mjs`
   - *Change*: Update `read_file` tool schema to accept optional `start_line` (1-indexed) and `end_line` (default 250 lines per window). Return numbered lines (`124: const x = 1;`) and `totalLines`, `hasMore` metadata so the agent can inspect 7,000-line files like `src/ui/ide_app.rs` or `web-preview/app.js` cleanly in chunks.
3. **Upgrade `edit_file` with Line-Normalized & Fuzzy Indentation Fallback + Post-Edit Syntax Check**
   - *File*: `web-preview/backend/agent.mjs`
   - *Change*:
     - Normalize `\r\n` -> `\n` before matching `old_text`.
     - If exact match fails, attempt whitespace-trimmed line sequence matching (preserving relative indentation) and report exact surrounding lines on mismatch so the model can self-correct on the next turn instead of guessing blindly.
     - Automatically run `node --check <file>` (for `.js`/`.mjs`) or `JSON.parse` (for `.json`) immediately after `edit_file`/`write_file` and include `syntaxValid: true/false` + any syntax error line right inside the tool result observation.
4. **Dynamically Inject Enabled MCP Server Tools Into the Agent Tool Loop**
   - *Files*: `web-preview/backend/agent.mjs`, `web-preview/backend/mcp.mjs`
   - *Change*: On run start, load enabled servers from `loadMcpConfig(workspaceRoot)`, include their cached/probed tool schemas as `mcp__<serverName>__<toolName>` in `toolDefinitionsForDepth()`, and route matching tool calls in `executeTool()` directly through `callMcpServerTool()`.
5. **Acceptance Test**:
   - Add automated tests in `web-preview/backend.test.mjs` verifying: (a) multi-turn follow-up memory across 2 turns, (b) `read_file` with `start_line: 100, end_line: 150`, (c) `edit_file` CRLF/indentation normalization + automatic syntax error feedback in tool output, and (d) an agent turn invoking a live stdio MCP tool (`mcp__echo__ping`).

---

### PHASE 2: Unify the Rust Embedded HTTP Server (`src/ui/webview_host.rs`) & Tauri Host (`src-tauri/src/main.rs`) with the Node API Contract (P0 — Connection Parity)
**Goal**: Ensure that whether Castforge runs via Node (`npm run dev`), the native Rust single-binary (`cargo run`), or Tauri (`cargo tauri dev`), every single UI action works identically with zero `404`s or silent failures.

1. **Port Missing Endpoints & Fixes to `src/ui/webview_host.rs`**:
   - Fix `POST /api/trust-workspace` (`webview_host.rs:694`) to parse `{"trusted": bool}` and call `revoke_workspace_trust(&root)` when `false` (fixing the bug where revoking trust always set `trusted: true`).
   - Fix `/api/git-diff` (`webview_host.rs:499`) to call `crate::engine::diff_hunks::parse_unified_diff(&raw_diff)` and return populated `files` + `hunks` instead of `"files": []`.
   - Fix `ShellBackend::PowerShell` hardcoding (`webview_host.rs:881` and `src-tauri/src/main.rs:289`) to select `ShellBackend::PowerShell` on `cfg!(target_os = "windows")` and `ShellBackend::Bash` / `/bin/sh` on Linux/macOS.
   - Remove the `.take(120)` file cap in `get_or_build_cached_repo()` (`webview_host.rs:804`) and `.take(200)` in `src-tauri/src/main.rs:216`; inline content only for files `<= 48 KB` and lazy-load larger files via `/api/file-read`.
   - Add `POST /api/worktrees/merge`, `POST /api/file-delete`, `POST /api/file-rename`, `GET/POST /api/sessions`, `GET/POST /api/settings`, `GET /api/tasks`, `GET /api/telemetry`, `GET/POST /api/workflows`, `POST /api/workflows/run`, `GET/POST /api/mcp`, `POST /api/mcp/probe`, `POST /api/mcp/call`.
   - Implement chunked SSE `POST /api/agent-stream`, `POST /api/agent-cancel`, and `POST /api/agent-approve` in `webview_host.rs` wired to `AgentExecutionControl` (`cancel_flag` + approval channel).
2. **Add Contract Parity Test**:
   - Create a shared JSON schema / endpoint contract test verifying that all routes consumed by `web-preview/tauri-bridge.js` exist in both `web-preview/server.mjs` and `src/ui/webview_host.rs`.

---

### PHASE 3: Real Streaming Terminal & Live Command Output (`Shell` Drawer & `Automations`) (P1)
**Goal**: Replace blocking 25-second one-shot command execution with real-time line-by-line stdout/stderr streaming and interactive process control.

1. **Add Streaming Shell Endpoint (`POST /api/shell-stream` + `POST /api/shell-kill`)**
   - *Files*: `web-preview/backend/security.mjs`, `web-preview/server.mjs`, `web-preview/tauri-bridge.js`, `web-preview/app.js`
   - *Change*: Stream `stdout` and `stderr` chunks over SSE as they arrive from the child process group, emit live lines into the Shell drawer and Automations pipeline log in real time, and wire a **Kill Process** button in the Shell drawer header to abort long-running commands immediately.

---

### PHASE 4: Upgraded Code Editor & Inline Diff Workbench (`Files` & `Review` Drawers) (P1)
**Goal**: Replace the raw `<textarea>` with a responsive, developer-grade code view and editor.

1. **Line-Numbered Code Editor with Search, Jump-to-Line, and Dirty-State Conflict Banner**
   - *Files*: `web-preview/app.js`, `web-preview/styles.css`
   - *Change*:
     - Add synchronized line-number gutter, `Ctrl/Cmd+S` save shortcut, `Ctrl/Cmd+F` in-file search/highlight, and jump-to-line support when clicking a BM25 symbol hit (`hit.line`).
     - When `/api/file-save` returns `409 CONFLICT`, render an inline **Disk Conflict Detected: Compare / Overwrite / Reload from Disk** bar instead of just a toast message.
     - Add inline file **Rename** action alongside **Edit** and **Delete** in the Files drawer header.

---

### PHASE 5: High-Speed Incremental Workspace Cache & Copy-on-Write Checkpoints (P1 — Performance at Scale)
**Goal**: Drop `/api/desktop-state` latency from ~170 ms to **<10 ms** and support 10,000+ file repositories smoothly.

1. **In-Memory Workspace Index Cache Invalidated by `fs.watch` / File Mutations**
   - *File*: `web-preview/backend/workspace.mjs`
   - *Change*: Cache scanned file metadata + SHA-256 + BM25 symbol tokens keyed by `absPath -> { mtimeMs, size, sha256, content }`. Only re-read files whose `mtimeMs` or `size` changed, and invalidate immediately on `writeWorkspaceFileAtomic`, `deleteWorkspaceFile`, or `renameWorkspaceFile`.
2. **Copy-on-Write (CoW) Checkpoint Snapshots**
   - *File*: `web-preview/backend/workspace.mjs`
   - *Change*: Reuse cached SHA-256 hashes during `createCheckpointSnapshot()` so unchanged files are not re-hashed or re-written to `.castforge-checkpoints/blobs/`.

---

### PHASE 6: Pooled Long-Lived MCP Daemons & Durable SQLite State Store (P2)
**Goal**: Eliminate per-call process startup overhead for `stdio` MCP servers and scale session/task history to thousands of runs.

1. **Pooled MCP `stdio` Session Manager (`web-preview/backend/mcp.mjs`)**
   - Keep initialized `stdio` child processes warm in a connection pool keyed by `(workspaceRoot, serverId, command)` with automatic health check, idle eviction (5 min), and clean shutdown on server close or trust revocation.
2. **High-Concurrency Storage Engine**
   - Use Node's built-in `node:sqlite` (`DatabaseSync` available in Node 22.5+) to store `threads`, `messages`, `tasks`, and `telemetry` in `.castforge/studio.sqlite` (WAL mode) while maintaining automatic migration from existing `.castforge/*.json` files.

---

### PHASE 7: End-to-End Verification Matrix (Mandatory Gate After Every Phase)
Every phase above must pass all 4 verification layers before moving to the next:
1. **Static Syntax & Contract Gate**: `npm run lint` (`node --check` across all frontend/backend modules + Rust/Node route parity test).
2. **Unit & Adversarial Integration Gate**: `npm test` (path confinement, secret read/write blocks, SSRF guard, shell policy/truncation, vault crypto, optimistic concurrency conflicts, Git worktree/merge, live stdio MCP + hung server timeout, multi-turn agent memory, malformed JSON self-correction, circuit breakers, subagent scope locks, crash recovery, and `<10 ms` cached workspace state).
3. **Real Browser Verification (`playwright-cli` at `1440x900`)**: Visual and functional check of every view, drawer, and workflow with `0` console errors and `0` unexpected failed network requests.
4. **Native Toolchain CI Gate**: Run `cargo check`, `cargo test`, and `cargo build --release` whenever a Rust toolchain host or CI runner is connected.
