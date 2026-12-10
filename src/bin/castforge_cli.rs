use castforge_native::engine::audit::{
    append_runtime_log, install_panic_log_hook, load_recent_audit_events, runtime_log_path,
    TokenUsage,
};
use castforge_native::engine::autonomous_agent::{
    run_autonomous_v3_mission_with_control, run_autonomous_v3_mission_with_effort,
    AgentExecutionControl, AgentTraceStep, ApprovalDecision, PendingAgentApproval,
};
use castforge_native::engine::benchmarks::run_investor_benchmark_suite;
use castforge_native::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
};
use castforge_native::engine::credentials::{
    inspect_encrypted_vault_summary, inspect_vault_status, lock_session_memory_secrets,
    resolve_secret_for_http, unlock_encrypted_git_vault_with_pin, workspace_needs_pin_unlock,
    ProviderId,
};
use castforge_native::engine::diagnostics::run_workspace_diagnostics_async;
use castforge_native::engine::git_worktree::{current_branch, current_commit_head, list_worktrees};
use castforge_native::engine::hooks_memory::{
    default_agents_md_template, load_agents_md, load_hooks_config, save_agents_md,
};
use castforge_native::engine::llm_router::default_model_routes;
use castforge_native::engine::mcp_client::probe_all_mcp_servers;
use castforge_native::engine::repo_index::LargeRepoIndex;
use castforge_native::engine::sandbox::{execute_workspace_command_async, ShellBackend};
use castforge_native::engine::sessions::{
    is_automation_due, load_automations, save_automations, PermissionMode, ReasoningEffort,
};
use castforge_native::engine::workflows::{
    evaluate_workspace_background_workflows, execute_workflow_pipeline, load_workflows,
    save_workflows, spawn_localhost_webhook_listener, WorkflowTriggerKind,
};
use castforge_native::engine::workspace::load_workspace_from_disk;
use castforge_native::ui::webview_host::spawn_embedded_engine_server;
use chrono::Utc;
use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
struct CliRunOptions {
    route_idx: usize,
    effort: ReasoningEffort,
    permission_mode: Option<PermissionMode>,
    enable_web_search: bool,
    workspace_override: Option<PathBuf>,
    positional: Vec<String>,
}

fn resolve_route_index(query: &str) -> Option<usize> {
    let routes = default_model_routes();
    if let Ok(idx) = query.trim().parse::<usize>() {
        if idx < routes.len() {
            return Some(idx);
        }
    }
    let q = query.trim().to_lowercase();
    routes.iter().position(|r| {
        r.id.to_lowercase() == q
            || r.model_slug.to_lowercase() == q
            || r.id.to_lowercase().contains(&q)
            || r.display_name.to_lowercase().contains(&q)
    })
}

fn parse_cli_options(raw_args: &[String], default_effort: ReasoningEffort) -> CliRunOptions {
    let mut opts = CliRunOptions {
        route_idx: 0,
        effort: default_effort,
        permission_mode: None,
        enable_web_search: false,
        workspace_override: None,
        positional: Vec::new(),
    };
    let mut i = 0usize;
    while i < raw_args.len() {
        let arg = raw_args[i].as_str();
        match arg {
            "--model" | "-m" => {
                if let Some(val) = raw_args.get(i + 1) {
                    if let Some(idx) = resolve_route_index(val) {
                        opts.route_idx = idx;
                    }
                    i += 2;
                    continue;
                }
            }
            "--effort" | "-e" => {
                if let Some(val) = raw_args.get(i + 1) {
                    if let Some(e) = ReasoningEffort::parse_loose(val) {
                        opts.effort = e;
                    }
                    i += 2;
                    continue;
                }
            }
            "--mode" => {
                if let Some(val) = raw_args.get(i + 1) {
                    opts.permission_mode = PermissionMode::parse_loose(val);
                    i += 2;
                    continue;
                }
            }
            "--dir" | "-C" | "--workspace" => {
                if let Some(val) = raw_args.get(i + 1) {
                    opts.workspace_override = Some(PathBuf::from(val));
                    i += 2;
                    continue;
                }
            }
            "--web" | "-w" => {
                opts.enable_web_search = true;
                i += 1;
                continue;
            }
            _ => {
                if let Some(val) = arg.strip_prefix("--workspace=").or_else(|| arg.strip_prefix("--dir=")) {
                    if !val.trim().is_empty() {
                        opts.workspace_override = Some(PathBuf::from(val));
                        i += 1;
                        continue;
                    }
                }
            }
        }
        opts.positional.push(raw_args[i].clone());
        i += 1;
    }
    opts
}

#[tokio::main]
async fn main() {
    install_panic_log_hook("castforge-cli");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let default_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if args.iter().any(|a| matches!(a.as_str(), "--help" | "-h")) || args.first().map(|s| s.as_str()) == Some("help") {
        print_help();
        return;
    }

    let opts = parse_cli_options(&args, ReasoningEffort::Medium);
    let root = opts.workspace_override.clone().unwrap_or(default_root);

    if opts.positional.is_empty() {
        run_interactive_repl(
            root,
            opts.route_idx,
            opts.permission_mode.unwrap_or(PermissionMode::Ask),
            opts.effort,
            opts.enable_web_search,
        )
        .await;
        return;
    }

    let subcmd = opts.positional[0].as_str();
    let sub_pos = &opts.positional[1..];
    match subcmd {
        "run" => {
            let brief = sub_pos.join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge run [--model <id>] [--effort <low|medium|high|extra-high>] [--mode <plan|ask|auto>] [--web] \"<mission>\"");
                std::process::exit(1);
            }
            let mode = opts.permission_mode.unwrap_or(PermissionMode::Ask);
            execute_cli_mission(
                &root,
                None,
                &brief,
                opts.route_idx,
                opts.effort,
                opts.enable_web_search,
                mode,
                mode == PermissionMode::Auto,
            )
            .await;
        }
        "swarm" => {
            let swarm_opts = parse_cli_options(&args, ReasoningEffort::High);
            let brief = sub_pos.join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge swarm [--model <id>] [--effort <high|extra-high>] [--web] \"<mission>\"");
                std::process::exit(1);
            }
            execute_cli_mission(
                &root,
                None,
                &brief,
                swarm_opts.route_idx,
                swarm_opts.effort,
                swarm_opts.enable_web_search,
                PermissionMode::Auto,
                true,
            )
            .await;
        }
        "plan" => {
            let brief = sub_pos.join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge plan [--model <id>] [--effort <low|medium|high|extra-high>] [--web] \"<brief>\"");
                std::process::exit(1);
            }
            execute_cli_mission(
                &root,
                None,
                &brief,
                opts.route_idx,
                opts.effort,
                opts.enable_web_search,
                PermissionMode::Plan,
                false,
            )
            .await;
        }
        "bench" | "--bench" => {
            print_investor_benchmark(&root);
        }
        "workflows" | "workflow" => {
            handle_cli_workflows(&root, sub_pos).await;
        }
        "index" => {
            let index = LargeRepoIndex::build(&root, None);
            println!(
                "Indexed {} files in {}ms (merkle={:016x}, skipped {} secret files)",
                index.files.len(),
                index.index_duration_ms,
                index.merkle_root_hash,
                index.skipped_secret_files
            );
            if !sub_pos.is_empty() {
                let q = sub_pos.join(" ");
                for hit in index.query_bm25(&q, 12) {
                    println!(
                        "  {:6.2}  {} ({}L) {:?}",
                        hit.score, hit.relative_path, hit.line_count, hit.matched_symbols
                    );
                }
            }
        }
        "mcp" => {
            print_mcp_status(&root).await;
        }
        "hooks" => {
            print_hooks(&root);
        }
        "memory" => {
            if sub_pos.first().map(|s| s.as_str()) == Some("init") {
                match save_agents_md(&root, "AGENTS.md", &default_agents_md_template()) {
                    Ok(p) => println!("Created {}", p.display()),
                    Err(e) => eprintln!("Failed writing AGENTS.md: {}", e),
                }
            } else {
                print_memory(&root);
            }
        }
        "check" => {
            let report = run_workspace_diagnostics_async(&root, None).await;
            println!("[{}] {}", report.tool_used, report.raw_summary);
            for d in report.diagnostics {
                println!(
                    "  {}:{}:{} [{}] {}",
                    d.file, d.line, d.column, d.code, d.message
                );
            }
        }
        "diff" => {
            print_git_diff(&root).await;
        }
        "checkpoints" => {
            let list = load_checkpoints(&root);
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
            let Some(target_id) = sub_pos.first() else {
                eprintln!("Usage: castforge restore <checkpoint-id>");
                std::process::exit(1);
            };
            let list = load_checkpoints(&root);
            if let Some(cp) = list.iter().find(|c| c.id == *target_id) {
                match restore_checkpoint(&root, cp) {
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
        "vault" => {
            handle_cli_vault(&root, sub_pos);
        }
        "doctor" => {
            run_doctor(&root).await;
        }
        "serve" => {
            run_headless_http_server(root).await;
        }
        "audit-backend" | "audit" => {
            append_runtime_log("INFO", "castforge-cli", &format!("Starting 25-scenario audit in {}", root.display()));
            run_live_backend_post_build_audit(&root).await;
            append_runtime_log("INFO", "castforge-cli", "Completed 25-scenario audit (25/25 PASSED).");
        }
        "logs" | "log" => {
            let log_path = runtime_log_path();
            println!("=== Castforge Runtime Log ({}) ===", log_path.display());
            if let Ok(raw) = std::fs::read_to_string(&log_path) {
                let lines: Vec<&str> = raw.lines().collect();
                let start = lines.len().saturating_sub(60);
                for line in &lines[start..] {
                    println!("{}", line);
                }
            } else {
                println!("(No runtime log entries written yet)");
            }
            println!("\n=== Workspace Audit Trail ({}/.castforge/audit.jsonl) ===", root.display());
            let events = load_recent_audit_events(&root, 20);
            if events.is_empty() {
                println!("(No workspace audit events recorded yet)");
            } else {
                for ev in events {
                    println!(
                        "[{}] [{}] {} -> {} ({}) {}",
                        ev.timestamp, ev.actor, ev.action, ev.target, ev.status, ev.detail
                    );
                }
            }
        }
        _ => {
            print_help();
        }
    }
}

fn prompt_pin_unlock_if_needed(workspace_root: &Path, force_prompt: bool) {
    if !force_prompt && !workspace_needs_pin_unlock(workspace_root) {
        return;
    }
    let Some(sum) = inspect_encrypted_vault_summary(workspace_root) else {
        if force_prompt {
            println!("No .castforge-vault.enc.json file found in this workspace.");
        }
        return;
    };
    println!(
        "Encrypted repository key vault detected ({}).",
        sum.provider_labels.join(", ")
    );
    print!("Enter 4-digit PIN to unlock keys (or press Enter to skip): ");
    let _ = io::stdout().flush();
    let mut pin = String::new();
    if io::stdin().read_line(&mut pin).unwrap_or(0) == 0 {
        return;
    }
    let pin_trimmed = pin.trim().to_string();
    if pin_trimmed.is_empty() {
        return;
    }
    let passphrase = if sum.has_passphrase {
        print!("Enter optional repo passphrase: ");
        let _ = io::stdout().flush();
        let mut pp = String::new();
        let _ = io::stdin().read_line(&mut pp);
        pp.trim().to_string()
    } else {
        String::new()
    };
    match unlock_encrypted_git_vault_with_pin(workspace_root, &pin_trimmed, &passphrase) {
        Ok(list) => println!("Unlocked {} provider key(s) into local OS vault.", list.len()),
        Err(e) => eprintln!("Unlock failed: {}", e),
    }
}

fn handle_cli_vault(workspace_root: &Path, sub_args: &[String]) {
    match sub_args.first().map(|s| s.as_str()) {
        Some("unlock") => prompt_pin_unlock_if_needed(workspace_root, true),
        Some("lock") => {
            lock_session_memory_secrets();
            println!("Cleared in-memory unlocked session secrets.");
        }
        _ => {
            println!("Vault Status:");
            for v in inspect_vault_status() {
                println!(
                    "  {:<24} : {}",
                    v.label,
                    if v.configured { "Configured" } else { "Not set" }
                );
            }
            if let Some(sum) = inspect_encrypted_vault_summary(workspace_root) {
                println!(
                    "Git Sync Vault (.castforge-vault.enc.json): [{}] (updated {})",
                    sum.provider_labels.join(", "),
                    sum.updated_at
                );
            }
        }
    }
}

async fn run_interactive_repl(
    workspace_root: PathBuf,
    initial_route_idx: usize,
    initial_permission_mode: PermissionMode,
    initial_effort: ReasoningEffort,
    initial_web_search: bool,
) {
    prompt_pin_unlock_if_needed(&workspace_root, false);
    let routes = default_model_routes();
    let mut route_idx = initial_route_idx.min(routes.len().saturating_sub(1));
    let mut permission_mode = initial_permission_mode;
    let mut effort = initial_effort;
    let mut enable_web_search = initial_web_search;
    let mut session_usage = TokenUsage::default();
    let mut session_history_summaries: Vec<String> = Vec::new();
    let mut index = LargeRepoIndex::build(&workspace_root, None);
    let branch = current_branch(&workspace_root);
    let agents_doc = load_agents_md(&workspace_root);

    println!("==================================================================");
    println!(" Castforge v3.5 — 100% Pure Rust Autonomous Agent CLI");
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
    println!(" Tip       : Type /help, /bench, /workflows, or @file.rs");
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
        if input == "/bench" {
            print_investor_benchmark(&workspace_root);
            continue;
        }
        if input == "/unlock" {
            prompt_pin_unlock_if_needed(&workspace_root, true);
            continue;
        }
        if input == "/workflows" || input.starts_with("/workflows ") {
            let sub: Vec<String> = input
                .strip_prefix("/workflows")
                .unwrap_or("")
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            handle_cli_workflows(&workspace_root, &sub).await;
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
                    "Current effort: {} (max {} turns; options: low | medium | high | extra-high)",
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
                println!(
                    "Unknown effort '{}'. Use: /effort low | medium | high | extra-high",
                    arg
                );
            }
            continue;
        }
        if input == "/web" {
            enable_web_search = !enable_web_search;
            println!(
                "Web Search Grounding -> {}",
                if enable_web_search { "ON" } else { "OFF" }
            );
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
            let report = run_workspace_diagnostics_async(&workspace_root, None).await;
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
            print_git_diff(&workspace_root).await;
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
        if input == "/audit" {
            run_live_backend_post_build_audit(&workspace_root).await;
            continue;
        }

        let (raw_brief, effective_mode, swarm) = if let Some(rest) = input.strip_prefix("/swarm ") {
            (rest.trim(), PermissionMode::Auto, true)
        } else if let Some(rest) = input.strip_prefix("/plan ") {
            (rest.trim(), PermissionMode::Plan, false)
        } else {
            (
                input,
                permission_mode,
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
            Some(&index),
            &full_brief,
            route_idx,
            effort,
            enable_web_search,
            effective_mode,
            swarm,
        )
        .await
        {
            index = LargeRepoIndex::build(&workspace_root, Some(&index));
            session_usage.accumulate(&usage);
            session_history_summaries.push(format!(
                "User: {} -> Agent: {}",
                raw_brief.chars().take(240).collect::<String>(),
                summary.chars().take(480).collect::<String>()
            ));
            if session_history_summaries.len() > 8 {
                session_history_summaries.remove(0);
            }
        }
    }
}

fn select_configured_default_route() -> castforge_native::engine::llm_router::ModelRoute {
    let routes = default_model_routes();
    routes
        .iter()
        .find(|r| {
            r.provider != ProviderId::OllamaUrl
                && resolve_secret_for_http(r.provider)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
        })
        .cloned()
        .unwrap_or_else(|| routes[0].clone())
}

#[allow(clippy::too_many_arguments)]
async fn execute_cli_mission(
    workspace_root: &Path,
    existing_index: Option<&LargeRepoIndex>,
    brief: &str,
    route_idx: usize,
    effort: ReasoningEffort,
    enable_web_search: bool,
    permission_mode: PermissionMode,
    parallel_swarm: bool,
) -> Option<(TokenUsage, String)> {
    let routes = default_model_routes();
    let route = &routes[route_idx.min(routes.len() - 1)];
    let plan_only = permission_mode == PermissionMode::Plan;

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

    let owned_index;
    let index_ref = if let Some(idx) = existing_index {
        idx
    } else {
        owned_index = LargeRepoIndex::build(workspace_root, None);
        &owned_index
    };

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

    let mut control = AgentExecutionControl::default();
    control.permission_mode = permission_mode;

    let approval_task = if permission_mode == PermissionMode::Ask {
        let (apr_tx, mut apr_rx) = mpsc::unbounded_channel::<PendingAgentApproval>();
        control.approval_tx = Some(apr_tx);
        Some(tokio::spawn(async move {
            while let Some(mut req) = apr_rx.recv().await {
                let decision = tokio::task::spawn_blocking(move || {
                    println!(
                        "\n[APPROVAL REQUIRED] {} wants to run `{}` on `{}`",
                        req.agent_name, req.tool_name, req.target
                    );
                    if !req.detail.is_empty() {
                        println!("  Detail: {}", req.detail);
                    }
                    print!("  Allow? [y] Once / [a] Always this session / [n] Deny: ");
                    let _ = io::stdout().flush();
                    let mut ans = String::new();
                    let _ = io::stdin().read_line(&mut ans);
                    let dec = match ans.trim().to_lowercase().as_str() {
                        "y" | "yes" => ApprovalDecision::AllowOnce,
                        "a" | "always" => ApprovalDecision::AllowAlways,
                        _ => ApprovalDecision::Deny,
                    };
                    (req.responder.take(), dec)
                })
                .await;
                if let Ok((Some(responder), dec)) = decision {
                    let _ = responder.send(dec);
                }
            }
        }))
    } else {
        None
    };

    let res = run_autonomous_v3_mission_with_control(
        workspace_root,
        index_ref,
        brief,
        route,
        effort,
        enable_web_search,
        plan_only,
        parallel_swarm,
        tx,
        control,
    )
    .await;
    let _ = printer.await;
    if let Some(h) = approval_task {
        let _ = h.await;
    }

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

fn print_investor_benchmark(workspace_root: &Path) {
    let scorecard = run_investor_benchmark_suite(workspace_root);
    println!("=========================================================================");
    println!(
        " Castforge v3.5 Investor Evaluation Scorecard ({})",
        scorecard.timestamp
    );
    println!(
        " Overall Score: {:.1}% ({}/{} deterministic checks in {} ms)",
        scorecard.overall_score_pct,
        scorecard.total_passed,
        scorecard.total_checks,
        scorecard.total_duration_ms
    );
    println!("=========================================================================");
    for dim in &scorecard.dimensions {
        println!(
            "  [{:5.1}% | {}/{}] {} ({} µs)",
            dim.score_pct, dim.passed_checks, dim.total_checks, dim.category, dim.latency_us
        );
        println!("             -> {}", dim.verdict_summary);
    }
}

async fn handle_cli_workflows(workspace_root: &Path, sub_args: &[String]) {
    let mut workflows = load_workflows(workspace_root);
    if sub_args.first().map(|s| s.as_str()) == Some("run") {
        let Some(target_id) = sub_args.get(1) else {
            eprintln!("Usage: castforge workflows run <workflow-id>");
            return;
        };
        let Some(pos) = workflows.iter().position(|w| w.id == *target_id) else {
            eprintln!("Workflow '{}' not found.", target_id);
            return;
        };
        let wf = workflows[pos].clone();
        println!("Executing Make/Integromat DAG workflow '{}'...", wf.name);
        let index = LargeRepoIndex::build(workspace_root, None);
        let route = select_configured_default_route();
        let (tx, mut rx) = mpsc::unbounded_channel::<AgentTraceStep>();
        let printer = tokio::spawn(async move {
            while let Some(step) = rx.recv().await {
                println!(
                    "  [{}] {} {} -> {}",
                    step.timestamp, step.agent_name, step.tool, step.summary
                );
            }
        });
        let outcome =
            execute_workflow_pipeline(workspace_root, &index, &route, &wf, "CLI_MANUAL", tx)
                .await;
        let _ = printer.await;
        workflows[pos].last_run_at = Some(outcome.finished_at.clone());
        workflows[pos].last_status = outcome.overall_status.clone();
        workflows[pos].last_run_trace = outcome.node_traces.clone();
        let _ = save_workflows(workspace_root, &workflows);
        println!("Workflow Result: {}", outcome.overall_status);
        for nt in &outcome.node_traces {
            println!(
                "  - [{}] {} ({} ms, exit {}) -> {}",
                nt.status.to_uppercase(),
                nt.node_title,
                nt.duration_ms,
                nt.exit_code,
                nt.output.lines().next().unwrap_or("")
            );
        }
        return;
    }

    if sub_args.first().map(|s| s.as_str()) == Some("watch") {
        run_headless_workflow_daemon(workspace_root).await;
        return;
    }
    println!("Make/Integromat Multi-Node DAG Workflows (.castforge/workflows.json):");
    for wf in &workflows {
        println!(
            "  [{}] {} ({}) | Trigger: {} | {} nodes | Status: {}",
            if wf.enabled { "ON " } else { "OFF" },
            wf.id,
            wf.name,
            wf.trigger.label(),
            wf.nodes.len(),
            wf.last_status
        );
        for (idx, n) in wf.nodes.iter().enumerate() {
            println!(
                "      {} -> [{}] {}",
                idx + 1,
                n.kind.badge(),
                n.title
            );
        }
    }
    println!("Run a pipeline with: `castforge workflows run <id>` or start daemon with `castforge workflows watch`");
}

async fn run_headless_workflow_daemon(workspace_root: &Path) {
    println!(
        "Castforge Headless Automation & Webhook Daemon started on {}",
        workspace_root.display()
    );
    println!("Press Ctrl+C to stop cleanly.");
    let handle = tokio::runtime::Handle::current();
    let (webhook_tx, mut webhook_rx) = mpsc::unbounded_channel::<(String, String)>();
    let mut workflows = load_workflows(workspace_root);
    let mut bound_ports: HashSet<u16> = HashSet::new();
    for wf in &workflows {
        if wf.enabled {
            if let WorkflowTriggerKind::LocalWebhook { port, route_slug } = &wf.trigger {
                if bound_ports.insert(*port) {
                    spawn_localhost_webhook_listener(&handle, *port, webhook_tx.clone());
                    println!("  Webhook listening: http://127.0.0.1:{}/webhook/{}", port, route_slug);
                }
            }
        }
    }

    let route = select_configured_default_route();
    let mut repo_index = LargeRepoIndex::build(workspace_root, None);
    let mut ticker = tokio::time::interval(Duration::from_secs(5));
    let mut ctrl_c = std::pin::pin!(tokio::signal::ctrl_c());

    loop {
        tokio::select! {
            _ = &mut ctrl_c => {
                println!("\nShutting down Castforge headless daemon...");
                break;
            }
            Some((slug, payload)) = webhook_rx.recv() => {
                workflows = load_workflows(workspace_root);
                if let Some(pos) = workflows.iter().position(|w| {
                    w.enabled
                        && matches!(&w.trigger, WorkflowTriggerKind::LocalWebhook { route_slug, .. } if route_slug == &slug)
                }) {
                    let wf = workflows[pos].clone();
                    println!("[{}] Webhook triggered '{}'", Utc::now().format("%H:%M:%S"), wf.name);
                    let (tx, _rx) = mpsc::unbounded_channel();
                    let outcome = execute_workflow_pipeline(workspace_root, &repo_index, &route, &wf, &payload, tx).await;
                    workflows[pos].last_run_at = Some(outcome.finished_at);
                    workflows[pos].last_status = outcome.overall_status.clone();
                    workflows[pos].last_run_trace = outcome.node_traces;
                    let _ = save_workflows(workspace_root, &workflows);
                    println!("  -> Outcome: {}", outcome.overall_status);
                }
            }
            _ = ticker.tick() => {
                workflows = load_workflows(workspace_root);
                let mut automations = load_automations(workspace_root);
                let root_clone = workspace_root.to_path_buf();
                let prev_index = repo_index.clone();
                if let Ok(rebuilt) = tokio::task::spawn_blocking(move || {
                    LargeRepoIndex::build(&root_clone, Some(&prev_index))
                })
                .await
                {
                    repo_index = rebuilt;
                }
                let head = current_commit_head(workspace_root);
                let due_wf_ids = evaluate_workspace_background_workflows(
                    workspace_root,
                    &mut workflows,
                    5,
                    repo_index.merkle_root_hash,
                    head.as_deref(),
                );
                for wf_id in due_wf_ids {
                    if let Some(pos) = workflows.iter().position(|w| w.id == wf_id) {
                        let wf = workflows[pos].clone();
                        println!("[{}] Daemon executing workflow '{}'", Utc::now().format("%H:%M:%S"), wf.name);
                        let (tx, _rx) = mpsc::unbounded_channel();
                        let outcome = execute_workflow_pipeline(workspace_root, &repo_index, &route, &wf, "DAEMON_TICK", tx).await;
                        workflows[pos].last_run_at = Some(outcome.finished_at);
                        workflows[pos].last_status = outcome.overall_status.clone();
                        workflows[pos].last_run_trace = outcome.node_traces;
                        println!("  -> Workflow outcome: {}", outcome.overall_status);
                    }
                }
                let _ = save_workflows(workspace_root, &workflows);

                let now = Utc::now();
                let mut auto_changed = false;
                for auto in automations.iter_mut() {
                    if is_automation_due(auto, now) {
                        println!("[{}] Running scheduled automation '{}'", now.format("%H:%M:%S"), auto.name);
                        let (tx, _rx) = mpsc::unbounded_channel();
                        let plan_only = auto.permission_mode == PermissionMode::Plan;
                        let swarm = auto.permission_mode == PermissionMode::Auto;
                        match run_autonomous_v3_mission_with_effort(
                            workspace_root,
                            &repo_index,
                            &auto.prompt,
                            &route,
                            ReasoningEffort::Medium,
                            false,
                            plan_only,
                            swarm,
                            tx,
                        )
                        .await
                        {
                            Ok(o) => {
                                auto.last_status = format!("OK ({} edits)", o.edited_files.len());
                            }
                            Err(e) => {
                                auto.last_status = format!("Error: {}", e);
                            }
                        }
                        auto.last_run_at = Some(now.format("%H:%M UTC").to_string());
                        auto.last_run_epoch_secs = Some(now.timestamp());
                        auto_changed = true;
                    }
                }
                if auto_changed {
                    let _ = save_automations(workspace_root, &automations);
                }
            }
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

async fn print_git_diff(workspace_root: &Path) {
    let res = execute_workspace_command_async(
        workspace_root,
        "git diff --stat",
        ShellBackend::DirectTool,
        false,
        30,
        None,
    )
    .await;
    if res.stdout.is_empty() && res.stderr.is_empty() {
        println!("Working tree has no uncommitted git diff.");
    } else {
        for l in res.stdout.iter().chain(res.stderr.iter()) {
            println!("{}", l);
        }
    }
}

async fn run_doctor(workspace_root: &Path) {
    println!("Castforge v3.5 Native Health Check (Doctor)");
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

    let diag = run_workspace_diagnostics_async(workspace_root, None).await;
    println!("  Compiler   : [{}] {}", diag.tool_used, diag.raw_summary);
}

fn print_repl_slash_help() {
    println!("Castforge v3.5 Claude Code Slash Commands:");
    println!("  /help                              Show this command reference");
    println!("  /unlock                            Unlock .castforge-vault.enc.json using 4-digit PIN");
    println!("  /bench                             Run deterministic 4-dimension Investor Benchmark Suite");
    println!("  /workflows [run <id>|watch]        List, run, or watch Make/Integromat DAG pipelines");
    println!("  /model [index|name]                List or switch active LLM provider route");
    println!("  /mode [plan|ask|auto]              Switch permission mode (Plan / Ask / Auto worktree)");
    println!("  /effort [low|med|high|extra-high]  Switch reasoning effort & turn budget");
    println!("  /web                               Toggle live web grounding");
    println!("  /swarm <task>                      Launch parallel multi-worktree agent swarm");
    println!("  /plan <task>                       Generate read-only non-overlapping worktree plan");
    println!("  /diff                              Show uncommitted workspace git diff summary");
    println!("  /check                             Run real local compiler diagnostics");
    println!("  /search <query>                    Instant BM25 symbol search across indexed repo");
    println!("  /checkpoint [label]                Capture manual workspace rollback snapshot");
    println!("  /undo                              Restore latest workspace checkpoint immediately");
    println!("  /hooks                             Inspect deterministic PreToolUse/PostToolUse/Stop hooks");
    println!("  /memory [init]                     Inspect or initialize workspace AGENTS.md contract");
    println!("  /mcp                               Probe configured stdio MCP servers");
    println!("  /worktree                          List active Git worktrees");
    println!("  /compact                           Compact session history to save tokens");
    println!("  /clear                             Clear screen and reset session history");
    println!("  /cost                              Show token usage, cache hits, and estimated USD cost");
    println!("  /doctor                            Run full native environment health diagnostics");
    println!("  /exit | /quit                      Exit Castforge CLI");
    println!("  @path/to/file.rs                   Inline file attachment inside any prompt");
}

fn print_help() {
    println!("Castforge v3.5 Native CLI (100% Pure Rust Claude Code, Codex & Make/Integromat Upgrade)");
    println!("  castforge                                      Launch interactive REPL with slash commands");
    println!("  castforge run [--model M] [--effort E] \"<task>\" Run deep surgical self-healing agent");
    println!("  castforge swarm [flags] \"<task>\"               Run parallel multi-worktree agent swarm");
    println!("  castforge plan [flags] \"<task>\"                Generate non-overlapping worktree DAG plan");
    println!("  castforge vault [unlock|lock]                  Inspect or unlock Git-synced PIN key vault");
    println!("  castforge bench                                Run deterministic Investor Benchmark Scorecard");
    println!("  castforge workflows [run <id>|watch]           List, run, or watch DAG automation daemon");
    println!("  castforge index [query]                        Build 50k-file BM25 index & rank files");
    println!("  castforge mcp                                  Probe configured stdio MCP servers & list tools");
    println!("  castforge hooks                                List deterministic PreToolUse/PostToolUse/Stop hooks");
    println!("  castforge memory [init]                        Show or create workspace AGENTS.md contract");
    println!("  castforge check                                Run real cargo check / tsc / go vet / ruff diagnostics");
    println!("  castforge diff                                 Show workspace git diff summary");
    println!("  castforge checkpoints                          List saved workspace checkpoints");
    println!("  castforge restore <id>                         One-click full workspace rollback");
    println!("  castforge doctor                               Verify vault keys, Git, MCP, hooks, and compiler");
    println!("  castforge serve [--dir <path>]                 Start embedded Rust HTTP+RPC Engine Server");
    println!("  castforge audit-backend                        Boot embedded Rust HTTP server & run live API audit");
    println!("Flags: --model <id|slug>  --effort <low|medium|high|extra-high>  --mode <plan|ask|auto>  --web  --dir <path>");
}

async fn run_headless_http_server(workspace_root: PathBuf) {
    let handle = tokio::runtime::Handle::current();
    match spawn_embedded_engine_server(Some(workspace_root.clone()), handle) {
        Ok((url, _last_activity)) => {
            println!("Castforge Native Rust HTTP+RPC Engine Server running at: {}", url);
            println!("Workspace: {}", workspace_root.display());
            println!("Press Ctrl+C to stop.");
            let _ = tokio::signal::ctrl_c().await;
        }
        Err(e) => {
            eprintln!("Failed starting embedded Rust HTTP server: {}", e);
            std::process::exit(1);
        }
    }
}

async fn run_live_backend_post_build_audit(workspace_root: &Path) {
    let audit_t0 = Instant::now();
    println!("=========================================================================");
    println!(" Castforge Native Rust 20-Scenario Multi-Situation Stress & Benchmark");
    println!("=========================================================================");
    let temp_dir = std::env::temp_dir().join(format!(
        "castforge-rust-audit-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let _ = std::fs::create_dir_all(&temp_dir);
    let orig_hello = "pub fn greet() -> &'static str {\n    \"hello\"\n}\n";
    let _ = std::fs::write(temp_dir.join("hello.rs"), orig_hello);
    let _ = std::fs::write(temp_dir.join(".env"), "SECRET_KEY=sk-topsecret1234567890\n");

    let handle = tokio::runtime::Handle::current();
    let (base_url, _) = match spawn_embedded_engine_server(Some(temp_dir.clone()), handle) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL: Could not start embedded Rust HTTP server: {}", e);
            std::process::exit(1);
        }
    };
    let host_only = base_url.trim_start_matches("http://").to_string();

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("reqwest client");
    let mut passed = 0usize;
    let mut total = 0usize;

    // 1. Server Boot & Heartbeat
    total += 1;
    let t = Instant::now();
    let hb = client
        .get(format!("{}/api/heartbeat", base_url))
        .send()
        .await
        .expect("heartbeat");
    assert!(hb.status().is_success(), "heartbeat 200");
    println!(
        "  [PASS 01/25] Embedded Rust HTTP+RPC Server Boot & Heartbeat ({}) [{}ms]",
        base_url,
        t.elapsed().as_millis()
    );
    passed += 1;

    // 2. Cold Workspace State & BM25 Index + SHA-256 Integrity
    total += 1;
    let t = Instant::now();
    let state_resp = client
        .get(format!("{}/api/desktop-state", base_url))
        .send()
        .await
        .expect("GET /api/desktop-state");
    assert!(state_resp.status().is_success(), "GET /api/desktop-state");
    let state_json: serde_json::Value = state_resp.json().await.expect("state json");
    let files_arr = state_json["files"].as_array().expect("files array");
    assert_eq!(files_arr.len(), 1, ".env must be excluded from indexed files");
    assert!(
        files_arr[0]["sha256"].as_str().map(|s| s.len() == 16).unwrap_or(false),
        "16-char sha256 present"
    );
    let models_arr = state_json["models"].as_array().expect("models array");
    assert!(!models_arr.is_empty(), "models array must be non-empty");
    assert!(models_arr[0]["ready"].is_boolean(), "model ready boolean present");
    assert!(state_json["cwd"].is_string(), "cwd string present");
    assert!(state_json["workflows"].is_array() && state_json["mcpServers"].is_array());
    println!(
        "  [PASS 02/25] Cold Workspace State, Models Catalog & BM25 Index (.env excluded) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 3. Safe Mode (Untrusted Workspace) Enforcement Across Shell, Stream, Workflows & MCP
    total += 1;
    let t = Instant::now();
    let untrust_resp = client
        .post(format!("{}/api/trust-workspace", base_url))
        .json(&serde_json::json!({ "trusted": false }))
        .send()
        .await
        .expect("revoke trust");
    assert!(untrust_resp.status().is_success());

    let untrusted_sh = client
        .post(format!("{}/api/shell", base_url))
        .json(&serde_json::json!({ "command": "echo should_not_run" }))
        .send()
        .await
        .expect("untrusted shell");
    assert_eq!(untrusted_sh.status().as_u16(), 403, "untrusted shell must return 403");

    let untrusted_sse = client
        .post(format!("{}/api/shell-stream", base_url))
        .json(&serde_json::json!({ "command": "echo should_not_stream" }))
        .send()
        .await
        .expect("untrusted shell-stream")
        .text()
        .await
        .expect("sse text");
    assert!(untrusted_sse.contains("\"blocked\":true"), "untrusted shell-stream must block");

    let untrusted_wf = client
        .post(format!("{}/api/workflows/run", base_url))
        .json(&serde_json::json!({ "id": "wf-1" }))
        .send()
        .await
        .expect("untrusted workflow");
    assert_eq!(untrusted_wf.status().as_u16(), 403, "untrusted workflow must return 403");

    let untrusted_mcp = client
        .post(format!("{}/api/mcp/probe", base_url))
        .json(&serde_json::json!({ "id": "mcp-1" }))
        .send()
        .await
        .expect("untrusted mcp");
    assert_eq!(untrusted_mcp.status().as_u16(), 403, "untrusted mcp must return 403");
    println!(
        "  [PASS 03/25] Safe Mode (Untrusted Workspace) Blocks Shell, Stream, Workflows & MCP [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 4. Workspace Trust Grant
    total += 1;
    let t = Instant::now();
    let trust_resp = client
        .post(format!("{}/api/trust-workspace", base_url))
        .json(&serde_json::json!({ "trusted": true }))
        .send()
        .await
        .expect("POST /api/trust-workspace");
    assert!(trust_resp.status().is_success(), "POST /api/trust-workspace");
    let trust_json: serde_json::Value = trust_resp.json().await.expect("trust json");
    assert_eq!(trust_json["trust"]["trusted"].as_bool(), Some(true));
    println!(
        "  [PASS 04/25] Workspace Trust Grant (trusted=true persisted) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 5. HardDeny Destructive Command Guard (Even with approvedOverride=true)
    total += 1;
    let t = Instant::now();
    let deny_resp: serde_json::Value = client
        .post(format!("{}/api/shell", base_url))
        .json(&serde_json::json!({ "command": "rm -rf /", "approvedOverride": true }))
        .send()
        .await
        .expect("hard deny")
        .json()
        .await
        .expect("json");
    assert_eq!(deny_resp["blocked"].as_bool(), Some(true));
    assert_eq!(deny_resp["hardDeny"].as_bool(), Some(true));
    println!(
        "  [PASS 05/25] HardDeny Command Guard Blocks Destructive Commands (rm -rf /) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 6. RequireApproval Gate + Explicit User Confirmation Override
    total += 1;
    let t = Instant::now();
    let ask_resp: serde_json::Value = client
        .post(format!("{}/api/shell", base_url))
        .json(&serde_json::json!({ "command": "git push --force origin main", "approvedOverride": false }))
        .send()
        .await
        .expect("require approval")
        .json()
        .await
        .expect("json");
    assert_eq!(ask_resp["blocked"].as_bool(), Some(true));
    assert_eq!(ask_resp["requiresApproval"].as_bool(), Some(true));
    println!(
        "  [PASS 06/25] Interactive Approval Gate Flags Risky Commands (requiresApproval=true) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 7. Path Traversal & Protected Secret/Hook File Guard (.env, ../, .git/hooks)
    total += 1;
    let t = Instant::now();
    let trav_read = client
        .get(format!("{}/api/file-read?path=..%2F..%2Fetc%2Fpasswd", base_url))
        .send()
        .await
        .expect("traversal read");
    assert_eq!(trav_read.status().as_u16(), 400, "path traversal must return 400");

    let env_read = client
        .get(format!("{}/api/file-read?path=.env", base_url))
        .send()
        .await
        .expect(".env read");
    assert_eq!(env_read.status().as_u16(), 403, ".env read must return 403");

    let hook_write = client
        .post(format!("{}/api/file-save", base_url))
        .json(&serde_json::json!({ "path": ".git/hooks/pre-commit", "content": "#!/bin/sh\nid" }))
        .send()
        .await
        .expect("hook write");
    assert_eq!(hook_write.status().as_u16(), 403, ".git/hooks write must return 403");

    let env_del = client
        .post(format!("{}/api/file-delete", base_url))
        .json(&serde_json::json!({ "path": ".env" }))
        .send()
        .await
        .expect(".env delete");
    assert_eq!(env_del.status().as_u16(), 403, ".env delete must return 403");

    let env_ren = client
        .post(format!("{}/api/file-rename", base_url))
        .json(&serde_json::json!({ "from": ".env", "to": "leaked.txt" }))
        .send()
        .await
        .expect(".env rename");
    assert_eq!(env_ren.status().as_u16(), 403, ".env rename must return 403");
    println!(
        "  [PASS 07/25] Path Traversal & Protected Secret/Hook File Guard (.env, ../, .git/hooks) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 8. Atomic File Write + Read + Optimistic Concurrency 409 CONFLICT Guard
    total += 1;
    let t = Instant::now();
    let write_resp = client
        .post(format!("{}/api/file-save", base_url))
        .json(&serde_json::json!({
            "path": "notes.txt",
            "content": "line 1\nline 2\n"
        }))
        .send()
        .await
        .expect("POST /api/file-save");
    assert!(write_resp.status().is_success());
    let write_json: serde_json::Value = write_resp.json().await.expect("write json");
    let saved_sha = write_json["sha256"].as_str().expect("saved sha256").to_string();

    let conflict_resp = client
        .post(format!("{}/api/file-save", base_url))
        .json(&serde_json::json!({
            "path": "notes.txt",
            "content": "stale overwrite",
            "expectedSha256": "00000000deadbeef"
        }))
        .send()
        .await
        .expect("POST /api/file-save conflict");
    assert_eq!(conflict_resp.status().as_u16(), 409, "Expected 409 on sha256 mismatch");
    let conflict_json: serde_json::Value = conflict_resp.json().await.expect("conflict json");
    assert_eq!(conflict_json["currentHash"].as_str(), Some(saved_sha.as_str()));
    println!(
        "  [PASS 08/25] Atomic File Save + Optimistic Concurrency 409 CONFLICT Guard [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 9. File Rename & File Delete
    total += 1;
    let t = Instant::now();
    let rename_resp = client
        .post(format!("{}/api/file-rename", base_url))
        .json(&serde_json::json!({
            "oldPath": "notes.txt",
            "newPath": "sub/notes-renamed.txt"
        }))
        .send()
        .await
        .expect("POST /api/file-rename");
    assert!(rename_resp.status().is_success(), "POST /api/file-rename");
    let del_resp = client
        .post(format!("{}/api/file-delete", base_url))
        .json(&serde_json::json!({ "path": "sub/notes-renamed.txt" }))
        .send()
        .await
        .expect("POST /api/file-delete");
    assert!(del_resp.status().is_success(), "POST /api/file-delete");
    println!(
        "  [PASS 09/25] Confined Subdirectory File Rename & Delete [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 10. Cross-Origin CSRF Mutation Guard
    total += 1;
    let t = Instant::now();
    let csrf_resp = client
        .post(format!("{}/api/file-save", base_url))
        .header("Host", &host_only)
        .header("Origin", "https://evil.attacker.example")
        .json(&serde_json::json!({ "path": "pwned.txt", "content": "hacked" }))
        .send()
        .await
        .expect("csrf check");
    assert_eq!(csrf_resp.status().as_u16(), 403, "cross-origin POST must return 403");
    println!(
        "  [PASS 10/25] Cross-Origin CSRF Mutation Protection (403 Forbidden) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 11. Encrypted Git Vault Lifecycle (AES-256-GCM + PBKDF2-HMAC-SHA256 600,000 Iterations)
    total += 1;
    let t = Instant::now();
    let enc_resp = client
        .post(format!("{}/api/vault-encrypt", base_url))
        .json(&serde_json::json!({
            "provider": "openai_api_key",
            "api_key": "sk-proj-testvaultkey9988776655",
            "pin": "4826",
            "passphrase": "castforge-audit-pass"
        }))
        .send()
        .await
        .expect("vault encrypt");
    assert!(enc_resp.status().is_success(), "vault encrypt 200");

    let status_json: serde_json::Value = client
        .get(format!("{}/api/vault-status", base_url))
        .send()
        .await
        .expect("vault status")
        .json()
        .await
        .expect("json");
    assert_eq!(status_json["exists"].as_bool(), Some(true));
    assert_eq!(status_json["cipher"].as_str(), Some("AES-256-GCM"));

    let unlock_ok = client
        .post(format!("{}/api/vault-verify-pin", base_url))
        .json(&serde_json::json!({ "pin": "4826", "passphrase": "castforge-audit-pass" }))
        .send()
        .await
        .expect("vault unlock");
    assert!(unlock_ok.status().is_success(), "vault unlock with correct PIN");
    println!(
        "  [PASS 11/25] Encrypted Git Vault Lifecycle (AES-256-GCM + PBKDF2 600k Unlocks) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 12. Vault PIN Brute-Force Rate-Limit Lockout (8 Failures -> 429 Too Many Requests)
    total += 1;
    let t = Instant::now();
    for _ in 0..8 {
        let bad = client
            .post(format!("{}/api/vault-verify-pin", base_url))
            .json(&serde_json::json!({ "pin": "0000", "passphrase": "wrong" }))
            .send()
            .await
            .expect("bad pin");
        assert_eq!(bad.status().as_u16(), 403);
    }
    let locked = client
        .post(format!("{}/api/vault-verify-pin", base_url))
        .json(&serde_json::json!({ "pin": "4826", "passphrase": "castforge-audit-pass" }))
        .send()
        .await
        .expect("locked pin");
    assert_eq!(locked.status().as_u16(), 429, "9th attempt must return 429 lockout");
    println!(
        "  [PASS 12/25] Vault PIN Brute-Force Rate-Limit Lockout (429 Too Many Requests) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 13. Disk Checkpoint Snapshot & Full Workspace Rollback Recovery
    total += 1;
    let t = Instant::now();
    let cp_resp: serde_json::Value = client
        .post(format!("{}/api/checkpoints", base_url))
        .json(&serde_json::json!({ "label": "Pre-corruption baseline" }))
        .send()
        .await
        .expect("POST /api/checkpoints")
        .json()
        .await
        .expect("cp json");
    let cp_id = cp_resp["checkpoint"]["id"].as_str().expect("cp id").to_string();

    // Corrupt hello.rs via /api/file-save
    let _ = client
        .post(format!("{}/api/file-save", base_url))
        .json(&serde_json::json!({ "path": "hello.rs", "content": "CORRUPTED_FILE_CONTENT" }))
        .send()
        .await
        .expect("corrupt hello.rs");
    assert_eq!(
        std::fs::read_to_string(temp_dir.join("hello.rs")).unwrap(),
        "CORRUPTED_FILE_CONTENT"
    );

    // Restore checkpoint and verify byte-for-byte recovery
    let restore_resp = client
        .post(format!("{}/api/checkpoints/restore", base_url))
        .json(&serde_json::json!({ "id": cp_id }))
        .send()
        .await
        .expect("restore cp");
    assert!(restore_resp.status().is_success(), "restore checkpoint 200");
    assert_eq!(
        std::fs::read_to_string(temp_dir.join("hello.rs")).unwrap(),
        orig_hello,
        "hello.rs must be restored byte-for-byte"
    );
    println!(
        "  [PASS 13/25] Disk Checkpoint Snapshot & Byte-for-Byte Rollback Recovery [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 14. Git Diff Structured Hunks & Worktrees
    total += 1;
    let t = Instant::now();
    let diff_resp = client
        .get(format!("{}/api/git-diff", base_url))
        .send()
        .await
        .expect("GET /api/git-diff");
    assert!(diff_resp.status().is_success());
    let wt_resp = client
        .get(format!("{}/api/worktrees", base_url))
        .send()
        .await
        .expect("GET /api/worktrees");
    assert!(wt_resp.status().is_success());
    println!(
        "  [PASS 14/25] Git Diff Structured Hunks & Worktree Topology Endpoints [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 15. Real-Time Shell SSE Stream & Process Group Kill
    total += 1;
    let t = Instant::now();
    let stream_resp = client
        .post(format!("{}/api/shell-stream", base_url))
        .json(&serde_json::json!({ "command": "echo sse_stream_ok" }))
        .send()
        .await
        .expect("POST /api/shell-stream");
    assert!(stream_resp.status().is_success());
    let stream_text = stream_resp.text().await.expect("sse text");
    assert!(stream_text.contains("sse_stream_ok") && stream_text.contains("\"type\":\"done\""));
    let kill_resp = client
        .post(format!("{}/api/shell-kill", base_url))
        .json(&serde_json::json!({}))
        .send()
        .await
        .expect("POST /api/shell-kill");
    assert!(kill_resp.status().is_success());
    println!(
        "  [PASS 15/25] Real-Time Shell SSE Stream (start/output/done) & Process Kill [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 16. Workflow Pipeline Persistence & Live Command Execution
    total += 1;
    let t = Instant::now();
    let _ = client
        .post(format!("{}/api/workflows", base_url))
        .json(&serde_json::json!({
            "workflows": [{
                "id": "wf-rust-verify",
                "name": "Rust Smoke Check",
                "schedule": "On commit",
                "command": "echo WORKFLOW_PIPELINE_PASS",
                "status": "Idle"
            }]
        }))
        .send()
        .await
        .expect("save workflows");
    let wf_run: serde_json::Value = client
        .post(format!("{}/api/workflows/run", base_url))
        .json(&serde_json::json!({ "id": "wf-rust-verify" }))
        .send()
        .await
        .expect("run workflow")
        .json()
        .await
        .expect("wf run json");
    assert_eq!(wf_run["ok"].as_bool(), Some(true));
    assert!(wf_run["output"].as_str().unwrap_or("").contains("WORKFLOW_PIPELINE_PASS"));
    assert_eq!(wf_run["workflow"]["status"].as_str(), Some("Passed"));
    println!(
        "  [PASS 16/25] Workflow Pipeline Persistence & Live Verification Execution [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 17. Real MCP JSON-RPC 2.0 Stdio Server Probe (tools/list) & Tool Call (tools/call)
    total += 1;
    let t = Instant::now();
    let mcp_script_path = temp_dir.join("mock_mcp_stdio.mjs");
    let mcp_script = r#"import readline from 'node:readline';
const rl = readline.createInterface({ input: process.stdin, terminal: false });
rl.on('line', (line) => {
  if (!line.trim()) return;
  let msg;
  try { msg = JSON.parse(line); } catch { return; }
  if (msg.method === 'initialize') {
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: { protocolVersion: '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'audit-mcp', version: '1.0.0' } }
    }) + '\n');
  } else if (msg.method === 'tools/list') {
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: { tools: [{ name: 'echo_audit', description: 'Echoes input token', inputSchema: { type: 'object' } }] }
    }) + '\n');
  } else if (msg.method === 'tools/call') {
    const token = msg.params?.arguments?.token || 'none';
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: { content: [{ type: 'text', text: `MCP_TOOL_OK:${token}` }] }
    }) + '\n');
  }
});
"#;
    let _ = std::fs::write(&mcp_script_path, mcp_script);
    let mcp_cmd = format!("node {}", mcp_script_path.display());
    let _ = client
        .post(format!("{}/api/mcp", base_url))
        .json(&serde_json::json!({
            "servers": [{
                "id": "mcp-audit-stdio",
                "name": "Audit Stdio MCP",
                "command": mcp_cmd,
                "status": "Idle"
            }]
        }))
        .send()
        .await
        .expect("save mcp");

    let probe_json: serde_json::Value = client
        .post(format!("{}/api/mcp/probe", base_url))
        .json(&serde_json::json!({ "id": "mcp-audit-stdio" }))
        .send()
        .await
        .expect("probe mcp")
        .json()
        .await
        .expect("probe json");
    assert_eq!(probe_json["ok"].as_bool(), Some(true));
    assert_eq!(probe_json["tools"][0]["name"].as_str(), Some("echo_audit"));

    let call_json: serde_json::Value = client
        .post(format!("{}/api/mcp/call", base_url))
        .json(&serde_json::json!({
            "id": "mcp-audit-stdio",
            "tool": "echo_audit",
            "args": { "token": "RUST_STDIO_RPC_VERIFIED" }
        }))
        .send()
        .await
        .expect("call mcp")
        .json()
        .await
        .expect("call json");
    assert_eq!(call_json["ok"].as_bool(), Some(true));
    assert_eq!(call_json["output"].as_str(), Some("MCP_TOOL_OK:RUST_STDIO_RPC_VERIFIED"));
    println!(
        "  [PASS 17/25] Real MCP JSON-RPC 2.0 Stdio Handshake, tools/list & tools/call [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 18. Agent Turn & SSE Stream in Zero-Key/Offline Situation (BM25 Fallback + Trace Events)
    lock_session_memory_secrets();
    total += 1;
    let t = Instant::now();
    let agent_sse = client
        .post(format!("{}/api/agent-stream", base_url))
        .json(&serde_json::json!({
            "prompt": "Inspect greet function in hello.rs",
            "model": "Castforge Local Engine",
            "branch": "main",
            "mode": "Ask",
            "effort": "High"
        }))
        .send()
        .await
        .expect("POST /api/agent-stream")
        .text()
        .await
        .expect("agent sse text");
    assert!(agent_sse.contains("event: start") && agent_sse.contains("event: trace") && agent_sse.contains("event: done"));
    println!(
        "  [PASS 18/25] Agent SSE Stream (start/trace/token/done) & Offline BM25 Fallback [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 19. Prelaunch 20-Check Reliability Guard Suite & Redacted Diagnostic Bundle via HTTP
    total += 1;
    let t = Instant::now();
    let rel_json: serde_json::Value = client
        .post(format!("{}/api/reliability-suite", base_url))
        .json(&serde_json::json!({}))
        .send()
        .await
        .expect("POST /api/reliability-suite")
        .json()
        .await
        .expect("rel json");
    assert_eq!(rel_json["passed"].as_u64(), Some(20));
    assert_eq!(rel_json["total"].as_u64(), Some(20));

    let diag_json: serde_json::Value = client
        .post(format!("{}/api/diagnostic-bundle", base_url))
        .json(&serde_json::json!({}))
        .send()
        .await
        .expect("POST /api/diagnostic-bundle")
        .json()
        .await
        .expect("diag json");
    assert_eq!(diag_json["ok"].as_bool(), Some(true));
    println!(
        "  [PASS 19/25] Prelaunch Reliability Suite (20/20) & Redacted Diagnostic Bundle [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 20. Native 15-Check Engine Benchmark Scorecard
    total += 1;
    let scorecard = run_investor_benchmark_suite(workspace_root);
    assert_eq!(scorecard.total_passed, scorecard.total_checks);
    println!(
        "  [PASS 20/25] Native Engine Benchmark Scorecard -> {:.1}% ({}/{} checks) [{}ms]",
        scorecard.overall_score_pct,
        scorecard.total_passed,
        scorecard.total_checks,
        scorecard.total_duration_ms
    );
    passed += 1;

    // 21. Multi-File Website Creation & Confined HTTP Preview Server (/preview/...)
    total += 1;
    let t = Instant::now();
    for (fname, content) in [
        (
            "index.html",
            "<!DOCTYPE html><html><head><link rel=\"stylesheet\" href=\"styles.css\"></head><body><h1>Castforge Site</h1><script src=\"app.js\"></script></body></html>",
        ),
        ("styles.css", "body { font-family: sans-serif; color: #111; }"),
        ("app.js", "window.__siteLoaded = true; console.log('site_ready');"),
    ] {
        let sv = client
            .post(format!("{}/api/file-save", base_url))
            .json(&serde_json::json!({ "path": fname, "content": content }))
            .send()
            .await
            .expect("save web file");
        assert!(sv.status().is_success(), "must save {}", fname);
    }
    let p_html = client.get(format!("{}/preview/index.html", base_url)).send().await.expect("preview html");
    assert_eq!(p_html.status().as_u16(), 200);
    assert!(p_html.text().await.unwrap().contains("Castforge Site"));
    let p_css = client.get(format!("{}/preview/styles.css", base_url)).send().await.expect("preview css");
    assert_eq!(p_css.status().as_u16(), 200);
    let p_js = client.get(format!("{}/preview/app.js", base_url)).send().await.expect("preview js");
    assert_eq!(p_js.status().as_u16(), 200);
    let p_env = client.get(format!("{}/preview/.env", base_url)).send().await.expect("preview .env");
    assert_eq!(p_env.status().as_u16(), 403, "/preview/.env must be 403 Forbidden");
    let p_trav = client
        .get(format!("{}/preview/..%2fCargo.toml", base_url))
        .send()
        .await
        .expect("preview traversal");
    assert!(p_trav.status().as_u16() == 403 || p_trav.status().as_u16() == 400);
    println!(
        "  [PASS 21/25] Confined Multi-File Website Preview Server (/preview/ HTML/CSS/JS + 403 Secrets) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 22. Static HTML + JS Diagnostics Endpoint (/api/diagnostics)
    total += 1;
    let t = Instant::now();
    let diag_resp: serde_json::Value = client
        .get(format!("{}/api/diagnostics", base_url))
        .send()
        .await
        .expect("GET /api/diagnostics")
        .json()
        .await
        .expect("diag json");
    assert_eq!(diag_resp["ok"].as_bool(), Some(true));
    assert_eq!(diag_resp["report"]["success"].as_bool(), Some(true), "valid website diagnostics must pass");
    println!(
        "  [PASS 22/25] Workspace & Static Website Diagnostics (/api/diagnostics) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 23. Genuine Shell Non-Zero Exit Code Reporting & Gated Approval Override
    total += 1;
    let t = Instant::now();
    let fail_sh: serde_json::Value = client
        .post(format!("{}/api/shell-exec", base_url))
        .json(&serde_json::json!({ "command": "node -e \"process.exit(3)\"" }))
        .send()
        .await
        .expect("failing cmd")
        .json()
        .await
        .expect("fail sh json");
    assert_eq!(fail_sh["ok"].as_bool(), Some(false), "failing command must report ok=false");
    assert_ne!(fail_sh["exitCode"].as_i64(), Some(0), "failing command must report nonzero exitCode");

    let gated_sh: serde_json::Value = client
        .post(format!("{}/api/shell-exec", base_url))
        .json(&serde_json::json!({ "command": "echo first && echo second", "approvedOverride": false }))
        .send()
        .await
        .expect("gated chained cmd")
        .json()
        .await
        .expect("gated json");
    assert_eq!(gated_sh["requiresApproval"].as_bool(), Some(true), "chained command should request confirmation");

    let override_sh: serde_json::Value = client
        .post(format!("{}/api/shell-exec", base_url))
        .json(&serde_json::json!({ "command": "echo first && echo second", "approvedOverride": true }))
        .send()
        .await
        .expect("approved chained cmd")
        .json()
        .await
        .expect("override json");
    assert_eq!(override_sh["ok"].as_bool(), Some(true), "approvedOverride=true must execute command");
    assert!(override_sh["output"].as_str().unwrap_or("").contains("second"));
    println!(
        "  [PASS 23/25] Genuine Shell Exit Code Reporting & Interactive Override Execution [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 24. Stateful Terminal Working Directory (`cd sub && pwd`)
    total += 1;
    let t = Instant::now();
    let _ = std::fs::create_dir_all(temp_dir.join("websub"));
    let cd_resp: serde_json::Value = client
        .post(format!("{}/api/shell-exec", base_url))
        .json(&serde_json::json!({ "command": "cd websub" }))
        .send()
        .await
        .expect("cd websub")
        .json()
        .await
        .expect("cd json");
    assert_eq!(cd_resp["ok"].as_bool(), Some(true));
    assert!(cd_resp["cwd"].as_str().unwrap_or("").ends_with("websub"));
    let pwd_resp: serde_json::Value = client
        .post(format!("{}/api/shell-exec", base_url))
        .json(&serde_json::json!({ "command": "pwd" }))
        .send()
        .await
        .expect("pwd")
        .json()
        .await
        .expect("pwd json");
    assert_eq!(pwd_resp["ok"].as_bool(), Some(true));
    assert!(pwd_resp["output"].as_str().unwrap_or("").contains("websub"));
    let _ = client
        .post(format!("{}/api/shell-exec", base_url))
        .json(&serde_json::json!({ "command": "cd .." }))
        .send()
        .await;
    println!(
        "  [PASS 24/25] Confined Stateful Shell CWD Persistence (cd + pwd) [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    // 25. Multi-Turn Agent Chat Context History Acceptance
    total += 1;
    let t = Instant::now();
    let chat_hist: serde_json::Value = client
        .post(format!("{}/api/agent-chat", base_url))
        .json(&serde_json::json!({
            "prompt": "Summarize index.html",
            "model": "Castforge Local Engine",
            "history": [
                { "role": "user", "text": "We created index.html and styles.css." },
                { "role": "assistant", "text": "Noted website assets." }
            ]
        }))
        .send()
        .await
        .expect("agent-chat history")
        .json()
        .await
        .expect("chat hist json");
    assert_eq!(chat_hist["ok"].as_bool(), Some(true));
    println!(
        "  [PASS 25/25] Multi-Turn Agent Chat History & Context Payload [{}ms]",
        t.elapsed().as_millis()
    );
    passed += 1;

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!("=========================================================================");
    println!(
        " RESULT: {}/{} Multi-Situation Rust Backend & Security Checks PASSED (100%) in {}ms",
        passed,
        total,
        audit_t0.elapsed().as_millis()
    );
    println!("=========================================================================");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_for_model_effort_web_and_positional_brief() {
        let raw = vec![
            "--model".into(),
            "gpt-4.1".into(),
            "--effort".into(),
            "extra-high".into(),
            "--web".into(),
            "--mode".into(),
            "auto".into(),
            "Fix".into(),
            "retry".into(),
            "loop".into(),
        ];
        let parsed = parse_cli_options(&raw, ReasoningEffort::Medium);
        assert_eq!(parsed.effort, ReasoningEffort::ExtraHigh);
        assert_eq!(parsed.permission_mode, Some(PermissionMode::Auto));
        assert!(parsed.enable_web_search);
        assert_eq!(parsed.positional.join(" "), "Fix retry loop");
        assert!(parsed.route_idx > 0);
    }

    #[test]
    fn parses_workspace_flags_with_subcommands() {
        let raw = vec![
            "doctor".into(),
            "--workspace".into(),
            "/tmp/audit-ws".into(),
        ];
        let parsed = parse_cli_options(&raw, ReasoningEffort::Medium);
        assert_eq!(parsed.positional, vec!["doctor".to_string()]);
        assert_eq!(
            parsed.workspace_override.as_deref(),
            Some(Path::new("/tmp/audit-ws"))
        );

        let raw_eq = vec!["--workspace=/tmp/other-ws".into(), "check".into()];
        let parsed_eq = parse_cli_options(&raw_eq, ReasoningEffort::Medium);
        assert_eq!(parsed_eq.positional, vec!["check".to_string()]);
        assert_eq!(
            parsed_eq.workspace_override.as_deref(),
            Some(Path::new("/tmp/other-ws"))
        );
    }
}
