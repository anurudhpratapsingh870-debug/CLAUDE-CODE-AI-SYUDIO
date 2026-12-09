use castforge_native::engine::audit::TokenUsage;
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
use chrono::Utc;
use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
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
            "--dir" | "-C" => {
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
            _ => {}
        }
        opts.positional.push(raw_args[i].clone());
        i += 1;
    }
    opts
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let default_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if args.is_empty() || args[0].starts_with("--") && args[0] != "--bench" {
        let opts = parse_cli_options(&args, ReasoningEffort::Medium);
        let root = opts.workspace_override.clone().unwrap_or(default_root);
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

    match args[0].as_str() {
        "run" => {
            let opts = parse_cli_options(&args[1..], ReasoningEffort::Medium);
            let brief = opts.positional.join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge run [--model <id>] [--effort <low|medium|high|extra-high>] [--mode <plan|ask|auto>] [--web] \"<mission>\"");
                std::process::exit(1);
            }
            let root = opts.workspace_override.unwrap_or(default_root);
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
            let opts = parse_cli_options(&args[1..], ReasoningEffort::High);
            let brief = opts.positional.join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge swarm [--model <id>] [--effort <high|extra-high>] [--web] \"<mission>\"");
                std::process::exit(1);
            }
            let root = opts.workspace_override.unwrap_or(default_root);
            execute_cli_mission(
                &root,
                None,
                &brief,
                opts.route_idx,
                opts.effort,
                opts.enable_web_search,
                PermissionMode::Auto,
                true,
            )
            .await;
        }
        "plan" => {
            let opts = parse_cli_options(&args[1..], ReasoningEffort::Medium);
            let brief = opts.positional.join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge plan [--model <id>] [--effort <low|medium|high|extra-high>] [--web] \"<brief>\"");
                std::process::exit(1);
            }
            let root = opts.workspace_override.unwrap_or(default_root);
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
            print_investor_benchmark(&default_root);
        }
        "workflows" | "workflow" => {
            handle_cli_workflows(&default_root, &args[1..]).await;
        }
        "index" => {
            let index = LargeRepoIndex::build(&default_root, None);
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
            print_mcp_status(&default_root).await;
        }
        "hooks" => {
            print_hooks(&default_root);
        }
        "memory" => {
            if args.get(1).map(|s| s.as_str()) == Some("init") {
                match save_agents_md(&default_root, "AGENTS.md", &default_agents_md_template()) {
                    Ok(p) => println!("Created {}", p.display()),
                    Err(e) => eprintln!("Failed writing AGENTS.md: {}", e),
                }
            } else {
                print_memory(&default_root);
            }
        }
        "check" => {
            let report = run_workspace_diagnostics_async(&default_root, None).await;
            println!("[{}] {}", report.tool_used, report.raw_summary);
            for d in report.diagnostics {
                println!(
                    "  {}:{}:{} [{}] {}",
                    d.file, d.line, d.column, d.code, d.message
                );
            }
        }
        "diff" => {
            print_git_diff(&default_root).await;
        }
        "checkpoints" => {
            let list = load_checkpoints(&default_root);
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
            let list = load_checkpoints(&default_root);
            if let Some(cp) = list.iter().find(|c| c.id == *target_id) {
                match restore_checkpoint(&default_root, cp) {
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
            handle_cli_vault(&default_root, &args[1..]);
        }
        "doctor" => {
            run_doctor(&default_root).await;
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
    let mut automations = load_automations(workspace_root);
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
                automations = load_automations(workspace_root);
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
    println!("Flags: --model <id|slug>  --effort <low|medium|high|extra-high>  --mode <plan|ask|auto>  --web  --dir <path>");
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
}
