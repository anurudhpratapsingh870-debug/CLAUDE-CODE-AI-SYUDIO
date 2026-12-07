use castforge_native::engine::audit::TokenUsage;
use castforge_native::engine::autonomous_agent::{
    run_autonomous_v3_mission_with_effort, AgentTraceStep,
};
use castforge_native::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
};
use castforge_native::engine::credentials::inspect_vault_status;
use castforge_native::engine::diagnostics::run_workspace_diagnostics;
use castforge_native::engine::git_worktree::{current_branch, list_worktrees};
use castforge_native::engine::hooks_memory::{
    default_agents_md_template, load_agents_md, load_hooks_config, save_agents_md,
};
use castforge_native::engine::llm_router::default_model_routes;
use castforge_native::engine::mcp_client::probe_all_mcp_servers;
use castforge_native::engine::repo_index::LargeRepoIndex;
use castforge_native::engine::sandbox::{execute_workspace_command, ShellBackend};
use castforge_native::engine::sessions::{PermissionMode, ReasoningEffort};
use castforge_native::engine::workspace::load_workspace_from_disk;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let workspace_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if args.is_empty() {
        run_interactive_repl(workspace_root).await;
        return;
    }

    match args[0].as_str() {
        "run" => {
            let brief = args[1..].join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge run \"<engineering mission>\"");
                std::process::exit(1);
            }
            execute_cli_mission(
                &workspace_root,
                &brief,
                0,
                ReasoningEffort::Medium,
                false,
                false,
            )
            .await;
        }
        "swarm" => {
            let brief = args[1..].join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge swarm \"<parallel multi-worktree mission>\"");
                std::process::exit(1);
            }
            execute_cli_mission(
                &workspace_root,
                &brief,
                0,
                ReasoningEffort::High,
                false,
                true,
            )
            .await;
        }
        "plan" => {
            let brief = args[1..].join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge plan \"<architecture brief>\"");
                std::process::exit(1);
            }
            execute_cli_mission(
                &workspace_root,
                &brief,
                0,
                ReasoningEffort::Medium,
                true,
                false,
            )
            .await;
        }
        "index" => {
            let index = LargeRepoIndex::build(&workspace_root, None);
            println!(
                "Indexed {} files in {}ms (merkle={:016x}, skipped {} secret files)",
                index.files.len(),
                index.index_duration_ms,
                index.merkle_root_hash,
                index.skipped_secret_files
            );
            if args.len() > 1 {
                let q = args[1..].join(" ");
                for hit in index.query_bm25(&q, 12) {
                    println!(
                        "  {:6.2}  {} ({}L) {:?}",
                        hit.score, hit.relative_path, hit.line_count, hit.matched_symbols
                    );
                }
            }
        }
        "mcp" => {
            print_mcp_status(&workspace_root).await;
        }
        "hooks" => {
            print_hooks(&workspace_root);
        }
        "memory" => {
            if args.get(1).map(|s| s.as_str()) == Some("init") {
                match save_agents_md(&workspace_root, "AGENTS.md", &default_agents_md_template()) {
                    Ok(p) => println!("Created {}", p.display()),
                    Err(e) => eprintln!("Failed writing AGENTS.md: {}", e),
                }
            } else {
                print_memory(&workspace_root);
            }
        }
        "check" => {
            let report = run_workspace_diagnostics(&workspace_root);
            println!("[{}] {}", report.tool_used, report.raw_summary);
            for d in report.diagnostics {
                println!(
                    "  {}:{}:{} [{}] {}",
                    d.file, d.line, d.column, d.code, d.message
                );
            }
        }
        "diff" => {
            print_git_diff(&workspace_root);
        }
        "checkpoints" => {
            let list = load_checkpoints(&workspace_root);
            if list.is_empty() {
                println!("No checkpoints saved yet.");
            } else {
                for cp in list {
                    println!(
                        "{}  |  {}  |  {} files  |  {}",
                        cp.id, cp.label, cp.file_count, cp.created_at
                    );
                }
            }
        }
        "restore" => {
            let Some(target_id) = args.get(1) else {
                eprintln!("Usage: castforge restore <checkpoint-id>");
                std::process::exit(1);
            };
            let list = load_checkpoints(&workspace_root);
            if let Some(cp) = list.iter().find(|c| c.id == *target_id) {
                match restore_checkpoint(&workspace_root, cp) {
                    Ok(files) => println!(
                        "Restored checkpoint '{}' ({} workspace files).",
                        cp.label,
                        files.len()
                    ),
                    Err(e) => eprintln!("Restore failed: {}", e),
                }
            } else {
                eprintln!("Checkpoint '{}' not found.", target_id);
            }
        }
        "doctor" => {
            run_doctor(&workspace_root).await;
        }
        _ => {
            print_help();
        }
    }
}

async fn run_interactive_repl(workspace_root: PathBuf) {
    let routes = default_model_routes();
    let mut route_idx = 0usize;
    let mut permission_mode = PermissionMode::Ask;
    let mut effort = ReasoningEffort::Medium;
    let mut session_usage = TokenUsage::default();
    let mut session_history_summaries: Vec<String> = Vec::new();
    let mut index = LargeRepoIndex::build(&workspace_root, None);
    let branch = current_branch(&workspace_root);
    let agents_doc = load_agents_md(&workspace_root);

    println!("==================================================================");
    println!(" Castforge v3 — 100% Pure Rust Autonomous Agent CLI");
    println!(" Workspace : {} ({})", workspace_root.display(), branch);
    println!(
        " Repo Index: {} files in {}ms (BM25 + Merkle {:016x})",
        index.files.len(),
        index.index_duration_ms,
        index.merkle_root_hash
    );
    println!(
        " Active    : {} · Mode: {} · Effort: {}",
        routes[route_idx].display_name,
        permission_mode.label(),
        effort.label()
    );
    println!(
        " Contract  : {} ({})",
        agents_doc.filename,
        if agents_doc.exists_on_disk {
            "loaded from disk"
        } else {
            "not initialized — run /memory init"
        }
    );
    println!(" Tip       : Type /help for Claude Code slash commands or @file.rs");
    println!("==================================================================");

    let stdin = io::stdin();
    let mut line = String::new();
    loop {
        print!(
            "\ncastforge [{} | {} | {}]> ",
            routes[route_idx].id,
            permission_mode.short_label(),
            effort.label()
        );
        let _ = io::stdout().flush();
        line.clear();
        if stdin.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let input = line.trim();
        if input.is_empty() {
            continue;
        }

        if input == "/quit" || input == "/exit" {
            break;
        }
        if input == "/help" {
            print_repl_slash_help();
            continue;
        }
        if input == "/clear" {
            session_history_summaries.clear();
            print!("\x1B[2J\x1B[1;1H");
            let _ = io::stdout().flush();
            println!("Cleared REPL session history.");
            continue;
        }
        if input == "/compact" {
            if session_history_summaries.len() <= 1 {
                println!("Session history is already compact.");
            } else {
                let merged = session_history_summaries
                    .iter()
                    .rev()
                    .take(4)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" | ");
                session_history_summaries.clear();
                session_history_summaries.push(format!("Compacted summary: {}", merged));
                println!("Compacted REPL session context to 1 concise memory summary.");
            }
            continue;
        }
        if input == "/model" || input.starts_with("/model ") {
            let arg = input.strip_prefix("/model").unwrap_or("").trim();
            if arg.is_empty() {
                println!("Available Model Routes:");
                for (i, r) in routes.iter().enumerate() {
                    let marker = if i == route_idx { "*" } else { " " };
                    println!("  {} [{}] {} ({})", marker, i, r.display_name, r.id);
                }
                println!("Use `/model <index|id>` to switch.");
            } else if let Ok(idx) = arg.parse::<usize>() {
                if idx < routes.len() {
                    route_idx = idx;
                    println!("Active model -> {}", routes[route_idx].display_name);
                } else {
                    println!("Model index out of range (0..{}).", routes.len() - 1);
                }
            } else if let Some(pos) = routes.iter().position(|r| {
                r.id.to_lowercase().contains(&arg.to_lowercase())
                    || r.display_name.to_lowercase().contains(&arg.to_lowercase())
            }) {
                route_idx = pos;
                println!("Active model -> {}", routes[route_idx].display_name);
            } else {
                println!("No model route matching '{}'. Run `/model` to list routes.", arg);
            }
            continue;
        }
        if input == "/mode" || input.starts_with("/mode ") {
            let arg = input.strip_prefix("/mode").unwrap_or("").trim();
            if arg.is_empty() {
                println!(
                    "Current mode: {} (options: plan | ask | auto)",
                    permission_mode.label()
                );
            } else if let Some(next_mode) = PermissionMode::parse_loose(arg) {
                permission_mode = next_mode;
                println!("Permission mode -> {}", permission_mode.label());
            } else {
                println!("Unknown mode '{}'. Use: /mode plan | /mode ask | /mode auto", arg);
            }
            continue;
        }
        if input == "/effort" || input.starts_with("/effort ") {
            let arg = input.strip_prefix("/effort").unwrap_or("").trim();
            if arg.is_empty() {
                println!(
                    "Current effort: {} (max {} turns; options: low | medium | high)",
                    effort.label(),
                    effort.max_turns()
                );
            } else if let Some(next_effort) = ReasoningEffort::parse_loose(arg) {
                effort = next_effort;
                println!(
                    "Reasoning effort -> {} (max {} turns)",
                    effort.label(),
                    effort.max_turns()
                );
            } else {
                println!("Unknown effort '{}'. Use: /effort low | medium | high", arg);
            }
            continue;
        }
        if input == "/cost" {
            println!(
                "Session Usage: {} input ({} cached), {} output · Est. ${:.4}",
                session_usage.input_tokens,
                session_usage.cached_input_tokens,
                session_usage.output_tokens,
                session_usage.estimated_cost_usd
            );
            continue;
        }
        if input == "/check" {
            let report = run_workspace_diagnostics(&workspace_root);
            println!("[{}] {}", report.tool_used, report.raw_summary);
            for d in report.diagnostics.iter().take(15) {
                println!(
                    "  {}:{}:{} [{}] {}",
                    d.file, d.line, d.column, d.code, d.message
                );
            }
            continue;
        }
        if input == "/diff" {
            print_git_diff(&workspace_root);
            continue;
        }
        if input == "/mcp" {
            print_mcp_status(&workspace_root).await;
            continue;
        }
        if input == "/hooks" {
            print_hooks(&workspace_root);
            continue;
        }
        if input == "/memory" {
            print_memory(&workspace_root);
            continue;
        }
        if input == "/memory init" {
            match save_agents_md(&workspace_root, "AGENTS.md", &default_agents_md_template()) {
                Ok(p) => println!("Created {}", p.display()),
                Err(e) => eprintln!("Failed writing AGENTS.md: {}", e),
            }
            continue;
        }
        if input == "/worktree" {
            match list_worktrees(&workspace_root) {
                Ok(list) if !list.is_empty() => {
                    for wt in list {
                        println!("  [{}] {} ({})", wt.branch, wt.path, wt.head);
                    }
                }
                _ => println!("No Git worktrees found in this directory."),
            }
            continue;
        }
        if let Some(q) = input.strip_prefix("/search ") {
            index = LargeRepoIndex::build(&workspace_root, Some(&index));
            for hit in index.query_bm25(q.trim(), 10) {
                println!(
                    "  {:6.2}  {} ({}L) {:?}",
                    hit.score, hit.relative_path, hit.line_count, hit.matched_symbols
                );
            }
            continue;
        }
        if input == "/checkpoint" || input.starts_with("/checkpoint ") {
            let label = input.strip_prefix("/checkpoint").unwrap_or("").trim();
            match load_workspace_from_disk(&workspace_root) {
                Ok(files) => match create_checkpoint(
                    &workspace_root,
                    if label.is_empty() {
                        "Manual CLI checkpoint"
                    } else {
                        label
                    },
                    CheckpointTrigger::Manual,
                    &files,
                ) {
                    Ok((cp, _)) => println!(
                        "Saved checkpoint {} ('{}', {} files).",
                        cp.id, cp.label, cp.file_count
                    ),
                    Err(e) => eprintln!("Checkpoint failed: {}", e),
                },
                Err(e) => eprintln!("Workspace load failed: {}", e),
            }
            continue;
        }
        if input == "/undo" {
            if let Some(latest) = load_checkpoints(&workspace_root).first() {
                match restore_checkpoint(&workspace_root, latest) {
                    Ok(files) => println!(
                        "Rolled back workspace to '{}' ({} files).",
                        latest.label,
                        files.len()
                    ),
                    Err(e) => eprintln!("Undo failed: {}", e),
                }
            } else {
                println!("No checkpoints available to restore.");
            }
            continue;
        }
        if input == "/doctor" {
            run_doctor(&workspace_root).await;
            continue;
        }

        let (raw_brief, plan_only, swarm) = if let Some(rest) = input.strip_prefix("/swarm ") {
            (rest.trim(), false, true)
        } else if let Some(rest) = input.strip_prefix("/plan ") {
            (rest.trim(), true, false)
        } else {
            (
                input,
                permission_mode == PermissionMode::Plan,
                permission_mode == PermissionMode::Auto,
            )
        };

        let full_brief = if session_history_summaries.is_empty() {
            raw_brief.to_string()
        } else {
            format!(
                "PRIOR SESSION CONTEXT:\n{}\n\nCURRENT REQUEST:\n{}",
                session_history_summaries.join("\n"),
                raw_brief
            )
        };

        if let Some((usage, summary)) = execute_cli_mission(
            &workspace_root,
            &full_brief,
            route_idx,
            effort,
            plan_only,
            swarm,
        )
        .await
        {
            session_usage.accumulate(&usage);
            session_history_summaries.push(format!(
                "User: {} -> Agent: {}",
                raw_brief.chars().take(100).collect::<String>(),
                summary.chars().take(160).collect::<String>()
            ));
            if session_history_summaries.len() > 6 {
                session_history_summaries.remove(0);
            }
        }
    }
}

async fn execute_cli_mission(
    workspace_root: &Path,
    brief: &str,
    route_idx: usize,
    effort: ReasoningEffort,
    plan_only: bool,
    parallel_swarm: bool,
) -> Option<(TokenUsage, String)> {
    let routes = default_model_routes();
    let route = &routes[route_idx.min(routes.len() - 1)];

    if !plan_only {
        if let Ok(files) = load_workspace_from_disk(workspace_root) {
            let _ = create_checkpoint(
                workspace_root,
                &format!("CLI before: {}", brief.chars().take(32).collect::<String>()),
                CheckpointTrigger::PreMission,
                &files,
            );
        }
    }

    let index = LargeRepoIndex::build(workspace_root, None);
    let (tx, mut rx) = mpsc::unbounded_channel::<AgentTraceStep>();
    let printer = tokio::spawn(async move {
        while let Some(step) = rx.recv().await {
            let branch_tag = step
                .worktree_branch
                .as_deref()
                .map(|b| format!(" [{}]", b))
                .unwrap_or_default();
            println!(
                "  [{}] {}{} T{} {} -> {}",
                step.timestamp, step.agent_name, branch_tag, step.turn, step.tool, step.summary
            );
        }
    });

    let res = run_autonomous_v3_mission_with_effort(
        workspace_root,
        &index,
        brief,
        route,
        effort,
        false,
        plan_only,
        parallel_swarm,
        tx,
    )
    .await;
    let _ = printer.await;

    match res {
        Ok(outcome) => {
            println!("\n=== MISSION COMPLETE ({}) ===", outcome.model_used);
            println!("{}", outcome.architecture_summary);
            println!("Diagnostics : {}", outcome.diagnostics.raw_summary);
            println!("Files edited: {}", outcome.edited_files.len());
            println!(
                "Tokens/Cost : {} in ({} cached), {} out · ${:.4}",
                outcome.total_usage.input_tokens,
                outcome.total_usage.cached_input_tokens,
                outcome.total_usage.output_tokens,
                outcome.total_usage.estimated_cost_usd
            );
            Some((outcome.total_usage, outcome.architecture_summary))
        }
        Err(err) => {
            eprintln!("Mission failed: {}", err);
            None
        }
    }
}

async fn print_mcp_status(workspace_root: &Path) {
    let statuses = probe_all_mcp_servers(workspace_root).await;
    if statuses.is_empty() {
        println!("No MCP servers configured in .castforge/mcp.json or .mcp.json.");
    } else {
        for s in statuses {
            println!(
                "- {} ({}) -> {}",
                s.name,
                s.command,
                if s.connected {
                    format!("{} tools discovered", s.tools.len())
                } else {
                    s.last_error.unwrap_or_else(|| "offline".to_string())
                }
            );
            for t in s.tools {
                println!("    * {} — {}", t.name, t.description);
            }
        }
    }
}

fn print_hooks(workspace_root: &Path) {
    let rules = load_hooks_config(workspace_root);
    println!("Deterministic Lifecycle Hooks (.castforge/hooks.json):");
    for r in rules {
        println!(
            "  [{}] {} | {} | matcher='{}' | {} -> {}",
            if r.enabled { "ON " } else { "OFF" },
            r.event.label(),
            r.name,
            r.matcher,
            r.action.label(),
            r.command_or_pattern
        );
    }
}

fn print_memory(workspace_root: &Path) {
    let doc = load_agents_md(workspace_root);
    println!(
        "=== {} ({}) ===",
        doc.filename,
        if doc.exists_on_disk {
            "live on disk"
        } else {
            "starter template — run /memory init to save"
        }
    );
    println!("{}", doc.content);
}

fn print_git_diff(workspace_root: &Path) {
    let res = execute_workspace_command(workspace_root, "git diff --stat", ShellBackend::DirectTool, false);
    if res.stdout.is_empty() && res.stderr.is_empty() {
        println!("Working tree has no uncommitted git diff.");
    } else {
        for l in res.stdout.iter().chain(res.stderr.iter()) {
            println!("{}", l);
        }
    }
}

async fn run_doctor(workspace_root: &Path) {
    println!("Castforge v3 Native Health Check (Doctor)");
    println!("  Workspace  : {}", workspace_root.display());
    println!("  Git Branch : {}", current_branch(workspace_root));

    let doc = load_agents_md(workspace_root);
    println!(
        "  AGENTS.md  : {} ({})",
        doc.filename,
        if doc.exists_on_disk { "present" } else { "not created yet" }
    );

    let hooks = load_hooks_config(workspace_root);
    let enabled_hooks = hooks.iter().filter(|h| h.enabled).count();
    println!("  Hooks      : {}/{} enabled", enabled_hooks, hooks.len());

    let vault = inspect_vault_status();
    let configured: Vec<String> = vault
        .iter()
        .filter(|v| v.configured)
        .map(|v| v.label.clone())
        .collect();
    println!(
        "  OS Vault   : {}",
        if configured.is_empty() {
            "No API keys configured yet (add keys in Castforge Desktop -> Customize -> Models & Vault or env vars)".to_string()
        } else {
            configured.join(", ")
        }
    );

    let mcp = probe_all_mcp_servers(workspace_root).await;
    let connected = mcp.iter().filter(|s| s.connected).count();
    println!("  MCP Servers: {}/{} connected", connected, mcp.len());

    let diag = run_workspace_diagnostics(workspace_root);
    println!("  Compiler   : [{}] {}", diag.tool_used, diag.raw_summary);
}

fn print_repl_slash_help() {
    println!("Castforge v3 Claude Code Slash Commands:");
    println!("  /help                    Show this command reference");
    println!("  /model [index|name]      List or switch active LLM provider route");
    println!("  /mode [plan|ask|auto]    Switch permission mode (Plan / Ask / Auto worktree)");
    println!("  /effort [low|med|high]   Switch reasoning effort & turn budget");
    println!("  /swarm <task>            Launch parallel multi-worktree agent swarm");
    println!("  /plan <task>             Generate read-only non-overlapping worktree plan");
    println!("  /diff                    Show uncommitted workspace git diff summary");
    println!("  /check                   Run real local compiler diagnostics");
    println!("  /search <query>          Instant BM25 symbol search across indexed repo");
    println!("  /checkpoint [label]      Capture manual workspace rollback snapshot");
    println!("  /undo                    Restore latest workspace checkpoint immediately");
    println!("  /hooks                   Inspect deterministic PreToolUse/PostToolUse/Stop hooks");
    println!("  /memory [init]           Inspect or initialize workspace AGENTS.md contract");
    println!("  /mcp                     Probe configured stdio MCP servers");
    println!("  /worktree                List active Git worktrees");
    println!("  /compact                 Compact session history to save tokens");
    println!("  /clear                   Clear screen and reset session history");
    println!("  /cost                    Show token usage, cache hits, and estimated USD cost");
    println!("  /doctor                  Run full native environment health diagnostics");
    println!("  /exit | /quit            Exit Castforge CLI");
    println!("  @path/to/file.rs         Inline file attachment inside any prompt");
}

fn print_help() {
    println!("Castforge v3 Native CLI (100% Pure Rust Claude Code & Codex Upgrade)");
    println!("  castforge                       Launch interactive REPL with slash commands");
    println!("  castforge run \"<task>\"          Run deep surgical self-healing agent");
    println!("  castforge swarm \"<task>\"        Run parallel multi-worktree agent swarm");
    println!("  castforge plan \"<task>\"         Generate non-overlapping worktree DAG plan");
    println!("  castforge index [query]         Build 50k-file BM25 index & rank files");
    println!("  castforge mcp                   Probe configured stdio MCP servers & list tools");
    println!("  castforge hooks                 List deterministic PreToolUse/PostToolUse/Stop hooks");
    println!("  castforge memory [init]         Show or create workspace AGENTS.md contract");
    println!("  castforge check                 Run real cargo check / tsc / go vet diagnostics");
    println!("  castforge diff                  Show workspace git diff summary");
    println!("  castforge checkpoints           List saved workspace checkpoints");
    println!("  castforge restore <id>          One-click full workspace rollback");
    println!("  castforge doctor                Verify vault keys, Git, MCP, hooks, and compiler");
}
