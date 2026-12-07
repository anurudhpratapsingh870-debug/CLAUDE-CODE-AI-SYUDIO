use castforge_native::engine::audit::TokenUsage;
use castforge_native::engine::autonomous_agent::{run_autonomous_v3_mission, AgentTraceStep};
use castforge_native::engine::checkpoints::{
    create_checkpoint, load_checkpoints, restore_checkpoint, CheckpointTrigger,
};
use castforge_native::engine::diagnostics::run_workspace_diagnostics;
use castforge_native::engine::llm_router::default_model_routes;
use castforge_native::engine::mcp_client::probe_all_mcp_servers;
use castforge_native::engine::repo_index::LargeRepoIndex;
use castforge_native::engine::workspace::load_workspace_from_disk;
use std::io::{self, Write};
use std::path::PathBuf;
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
            execute_cli_mission(&workspace_root, &brief, 0, false, false).await;
        }
        "swarm" => {
            let brief = args[1..].join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge swarm \"<parallel multi-worktree mission>\"");
                std::process::exit(1);
            }
            execute_cli_mission(&workspace_root, &brief, 0, false, true).await;
        }
        "plan" => {
            let brief = args[1..].join(" ");
            if brief.trim().is_empty() {
                eprintln!("Usage: castforge plan \"<architecture brief>\"");
                std::process::exit(1);
            }
            execute_cli_mission(&workspace_root, &brief, 0, true, false).await;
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
            let statuses = probe_all_mcp_servers(&workspace_root).await;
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
        "check" => {
            let report = run_workspace_diagnostics(&workspace_root);
            println!("[{}] {}", report.tool_used, report.raw_summary);
            for d in report.diagnostics {
                println!("  {}:{}:{} [{}] {}", d.file, d.line, d.column, d.code, d.message);
            }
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
        _ => {
            print_help();
        }
    }
}

async fn run_interactive_repl(workspace_root: PathBuf) {
    let routes = default_model_routes();
    let mut route_idx = 0usize;
    let mut session_usage = TokenUsage::default();
    let index = LargeRepoIndex::build(&workspace_root, None);

    println!("===============================================================");
    println!(" Castforge v3 Native CLI (Pure Rust Claude Code + Codex Engine)");
    println!(" Workspace : {}", workspace_root.display());
    println!(
        " Repo Index: {} files in {}ms (BM25 + Merkle {:016x})",
        index.files.len(),
        index.index_duration_ms,
        index.merkle_root_hash
    );
    println!(" Model     : {}", routes[route_idx].display_name);
    println!(" Commands  : /swarm <msg> | /plan <msg> | /model | /mcp | /check | /undo | /cost | /quit");
    println!("===============================================================");

    let stdin = io::stdin();
    let mut line = String::new();
    loop {
        print!("\ncastforge> ");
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
        if input == "/model" {
            route_idx = (route_idx + 1) % routes.len();
            println!("Switched active model -> {}", routes[route_idx].display_name);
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
            continue;
        }
        if input == "/mcp" {
            for s in probe_all_mcp_servers(&workspace_root).await {
                println!("MCP {} -> connected={} ({} tools)", s.name, s.connected, s.tools.len());
            }
            continue;
        }
        if input == "/undo" {
            if let Some(latest) = load_checkpoints(&workspace_root).first() {
                match restore_checkpoint(&workspace_root, latest) {
                    Ok(_) => println!("Rolled back workspace to '{}'", latest.label),
                    Err(e) => eprintln!("Undo failed: {}", e),
                }
            } else {
                println!("No checkpoints available to restore.");
            }
            continue;
        }

        let (brief, plan_only, swarm) = if let Some(rest) = input.strip_prefix("/swarm ") {
            (rest.trim(), false, true)
        } else if let Some(rest) = input.strip_prefix("/plan ") {
            (rest.trim(), true, false)
        } else {
            (input, false, false)
        };

        if let Some(usage) =
            execute_cli_mission(&workspace_root, brief, route_idx, plan_only, swarm).await
        {
            session_usage.accumulate(&usage);
        }
    }
}

async fn execute_cli_mission(
    workspace_root: &PathBuf,
    brief: &str,
    route_idx: usize,
    plan_only: bool,
    parallel_swarm: bool,
) -> Option<TokenUsage> {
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

    let res = run_autonomous_v3_mission(
        workspace_root,
        &index,
        brief,
        route,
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
            Some(outcome.total_usage)
        }
        Err(err) => {
            eprintln!("Mission failed: {}", err);
            None
        }
    }
}

fn print_help() {
    println!("Castforge v3 Native CLI (Pure Rust Claude Code & Codex Upgrade)");
    println!("  castforge                       Launch interactive REPL");
    println!("  castforge run \"<task>\"          Run deep surgical self-healing agent");
    println!("  castforge swarm \"<task>\"        Run parallel multi-worktree agent swarm");
    println!("  castforge plan \"<task>\"         Generate non-overlapping worktree DAG plan");
    println!("  castforge index [query]         Build 50k-file BM25 index & rank files");
    println!("  castforge mcp                   Probe configured stdio MCP servers & list tools");
    println!("  castforge check                 Run real cargo check / tsc / go vet diagnostics");
    println!("  castforge checkpoints           List saved workspace checkpoints");
    println!("  castforge restore <id>          One-click full workspace rollback");
}
