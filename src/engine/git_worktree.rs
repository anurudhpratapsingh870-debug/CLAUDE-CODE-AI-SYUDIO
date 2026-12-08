use crate::engine::web_search::validate_public_url;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitWorktreeInfo {
    pub path: String,
    pub branch: String,
    pub head: String,
    pub agent_name: Option<String>,
    pub owned_files: Vec<String>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileLockConflict {
    pub file_path: String,
    pub agents: Vec<String>,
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

fn sanitize_branch_name(raw: &str) -> Result<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
        .collect();
    if cleaned.is_empty() || cleaned.contains("..") || cleaned.starts_with('-') {
        bail!("Invalid Git branch name: {}", raw);
    }
    Ok(cleaned)
}

/// Validates and shallow-clones a public HTTPS Git repository directly to disk (`git clone --depth 1`).
/// Blocks private/loopback SSRF addresses and non-HTTPS schemes.
pub fn clone_public_repo(repo_url: &str, destination_parent: &Path) -> Result<PathBuf> {
    let validated = validate_public_url(repo_url)?;
    if !validated.starts_with("https://") {
        bail!("Only public https:// Git repository URLs are permitted.");
    }

    let raw_slug = validated
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("cloned-repo")
        .trim_end_matches(".git");
    let safe_slug: String = raw_slug
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    let folder_name = if safe_slug.is_empty() {
        format!("repo-{}", uuid::Uuid::new_v4().simple())
    } else {
        format!("{}-{}", safe_slug, &uuid::Uuid::new_v4().simple().to_string()[..6])
    };

    let target_dir = destination_parent.join(folder_name);
    std::fs::create_dir_all(destination_parent)?;

    let mut cmd = Command::new("git");
    cmd.args([
        "clone",
        "--depth",
        "1",
        "--single-branch",
        "--",
        &validated,
        target_dir.to_string_lossy().as_ref(),
    ])
    .env_remove("GEMINI_API_KEY")
    .env_remove("ANTHROPIC_API_KEY")
    .env_remove("OPENAI_API_KEY")
    .env_remove("DEEPSEEK_API_KEY")
    .env_remove("QWEN_API_KEY")
    .env_remove("NVIDIA_API_KEY");
    configure_hidden_window(&mut cmd);

    let output = cmd.output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("Git clone failed: {}", stderr.trim());
    }
    Ok(target_dir)
}

/// Returns the short HEAD commit SHA if `workspace_root` is a Git repository.
pub fn current_commit_head(workspace_root: &Path) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.args(["rev-parse", "HEAD"]).current_dir(workspace_root);
    configure_hidden_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

pub fn current_branch(workspace_root: &Path) -> String {
    let mut cmd = Command::new("git");
    cmd.args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(workspace_root);
    configure_hidden_window(&mut cmd);

    match cmd.output() {
        Ok(out) if out.status.success() => {
            let b = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if b.is_empty() {
                "main".to_string()
            } else {
                b
            }
        }
        _ => "main".to_string(),
    }
}

/// Lists real Git worktrees using `git worktree list --porcelain`.
pub fn list_worktrees(workspace_root: &Path) -> Result<Vec<GitWorktreeInfo>> {
    let mut cmd = Command::new("git");
    cmd.args(["worktree", "list", "--porcelain"])
        .current_dir(workspace_root);
    configure_hidden_window(&mut cmd);

    let output = cmd.output()?;
    if !output.status.success() {
        return Ok(Vec::new());
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut worktrees = Vec::new();
    let mut cur_path = String::new();
    let mut cur_head = String::new();
    let mut cur_branch = String::new();

    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            if !cur_path.is_empty() {
                worktrees.push(GitWorktreeInfo {
                    path: cur_path.clone(),
                    branch: if cur_branch.is_empty() {
                        "detached".to_string()
                    } else {
                        cur_branch.clone()
                    },
                    head: cur_head.clone(),
                    agent_name: None,
                    owned_files: Vec::new(),
                    status: "active".to_string(),
                });
            }
            cur_path = p.trim().to_string();
            cur_head.clear();
            cur_branch.clear();
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            cur_head = h.trim().chars().take(8).collect();
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            cur_branch = b.trim().to_string();
        }
    }

    if !cur_path.is_empty() {
        worktrees.push(GitWorktreeInfo {
            path: cur_path,
            branch: if cur_branch.is_empty() {
                "detached".to_string()
            } else {
                cur_branch
            },
            head: cur_head,
            agent_name: None,
            owned_files: Vec::new(),
            status: "active".to_string(),
        });
    }

    Ok(worktrees)
}

/// Creates an isolated Git worktree branch for a specialist coding agent under `.castforge-worktrees/`.
pub fn create_agent_worktree(
    workspace_root: &Path,
    branch_name: &str,
    agent_name: &str,
    owned_files: Vec<String>,
) -> Result<GitWorktreeInfo> {
    let safe_branch = sanitize_branch_name(branch_name)?;
    let dir_slug = safe_branch.replace('/', "-");
    let wt_dir = workspace_root.join(".castforge-worktrees").join(&dir_slug);

    if let Some(parent) = wt_dir.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let mut cmd = Command::new("git");
    cmd.args([
        "worktree",
        "add",
        "-B",
        &safe_branch,
        wt_dir.to_string_lossy().as_ref(),
    ])
    .current_dir(workspace_root);
    configure_hidden_window(&mut cmd);

    let output = cmd.output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("Failed creating Git worktree '{}': {}", safe_branch, stderr.trim());
    }

    Ok(GitWorktreeInfo {
        path: wt_dir.to_string_lossy().to_string(),
        branch: safe_branch,
        head: "HEAD".to_string(),
        agent_name: Some(agent_name.to_string()),
        owned_files,
        status: "active".to_string(),
    })
}

/// Commits staged/modified files inside an isolated agent worktree branch. Returns Ok(true) if a commit was created.
pub fn commit_worktree_changes(worktree_dir: &Path, commit_message: &str) -> Result<bool> {
    let mut status_cmd = Command::new("git");
    status_cmd
        .args(["status", "--porcelain"])
        .current_dir(worktree_dir);
    configure_hidden_window(&mut status_cmd);
    let status_out = status_cmd.output()?;
    if !status_out.status.success() {
        bail!("git status failed in worktree {}", worktree_dir.display());
    }
    if String::from_utf8_lossy(&status_out.stdout).trim().is_empty() {
        return Ok(false);
    }

    let mut add_cmd = Command::new("git");
    add_cmd.args(["add", "-A"]).current_dir(worktree_dir);
    configure_hidden_window(&mut add_cmd);
    let add_out = add_cmd.output()?;
    if !add_out.status.success() {
        bail!(
            "git add -A failed in worktree {}: {}",
            worktree_dir.display(),
            String::from_utf8_lossy(&add_out.stderr).trim()
        );
    }

    let clean_msg: String = commit_message
        .chars()
        .filter(|c| !matches!(c, '\0' | '\r' | '\n'))
        .take(140)
        .collect();
    let msg = if clean_msg.trim().is_empty() {
        "Castforge swarm agent patch".to_string()
    } else {
        clean_msg
    };

    let mut commit_cmd = Command::new("git");
    commit_cmd
        .args(["commit", "--no-gpg-sign", "-m", &msg])
        .current_dir(worktree_dir);
    configure_hidden_window(&mut commit_cmd);
    let commit_out = commit_cmd.output()?;
    if !commit_out.status.success() {
        bail!(
            "git commit failed in worktree {}: {}{}",
            worktree_dir.display(),
            String::from_utf8_lossy(&commit_out.stdout).trim(),
            String::from_utf8_lossy(&commit_out.stderr).trim()
        );
    }
    Ok(true)
}

/// Merges a verified agent worktree branch back into the active main branch using `--no-ff`.
pub fn merge_agent_worktree(workspace_root: &Path, branch_name: &str) -> Result<String> {
    let safe_branch = sanitize_branch_name(branch_name)?;
    let mut cmd = Command::new("git");
    cmd.args([
        "merge",
        "--no-ff",
        "-m",
        &format!("Merge verified agent worktree {}", safe_branch),
        &safe_branch,
    ])
    .current_dir(workspace_root);
    configure_hidden_window(&mut cmd);

    let output = cmd.output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Abort conflicting merge cleanly so main working tree doesn't remain mid-conflict
        let mut abort = Command::new("git");
        abort.args(["merge", "--abort"]).current_dir(workspace_root);
        configure_hidden_window(&mut abort);
        let _ = abort.output();
        bail!("Git merge failed for '{}': {}", safe_branch, stderr.trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Removes an isolated agent worktree directory cleanly after merge/cleanup.
pub fn remove_agent_worktree(workspace_root: &Path, worktree_dir: &Path) -> Result<()> {
    let mut cmd = Command::new("git");
    cmd.args([
        "worktree",
        "remove",
        "--force",
        worktree_dir.to_string_lossy().as_ref(),
    ])
    .current_dir(workspace_root);
    configure_hidden_window(&mut cmd);
    let out = cmd.output()?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(worktree_dir);
    }
    Ok(())
}

/// Enforces Castforge's strict non-overlapping file ownership rule across parallel coding agents.
pub fn detect_file_lock_conflicts(
    assignments: &[(String, Vec<String>)],
) -> Vec<FileLockConflict> {
    let mut owners: HashMap<String, Vec<String>> = HashMap::new();
    for (agent, files) in assignments {
        let unique: HashSet<&String> = files.iter().collect();
        for f in unique {
            owners.entry(f.clone()).or_default().push(agent.clone());
        }
    }

    let mut conflicts: Vec<FileLockConflict> = owners
        .into_iter()
        .filter(|(_, agents)| agents.len() > 1)
        .map(|(file_path, agents)| FileLockConflict { file_path, agents })
        .collect();
    conflicts.sort_by(|a, b| a.file_path.cmp(&b.file_path));
    conflicts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_overlapping_file_ownership() {
        let conflicts = detect_file_lock_conflicts(&[
            ("Coding Agent A".into(), vec!["src/pricing.ts".into()]),
            (
                "Coding Agent B".into(),
                vec!["src/pricing.ts".into(), "src/inventory.ts".into()],
            ),
        ]);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].file_path, "src/pricing.ts");
    }

    #[test]
    fn rejects_invalid_branch_names() {
        assert!(sanitize_branch_name("wt/feature-1").is_ok());
        assert!(sanitize_branch_name("--exec=bad").is_err());
        assert!(sanitize_branch_name("wt/..escape").is_err());
    }

    #[test]
    fn blocks_ssrf_and_non_https_git_clones() {
        let tmp = std::env::temp_dir();
        assert!(clone_public_repo("https://127.0.0.1/private/repo.git", &tmp).is_err());
        assert!(clone_public_repo("http://github.com/org/repo.git", &tmp).is_err());
    }
}
