use crate::engine::workspace::{load_workspace_from_disk, write_confined_file, WorkspaceFile};
use anyhow::{Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const CHECKPOINT_DIR: &str = ".castforge-checkpoints";
const CHECKPOINT_FILE: &str = "timeline.json";
const MAX_CHECKPOINTS: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckpointTrigger {
    Manual,
    PreMission,
    PreInlineEdit,
    PreMerge,
}

impl CheckpointTrigger {
    pub fn label(self) -> &'static str {
        match self {
            CheckpointTrigger::Manual => "Manual Snapshot",
            CheckpointTrigger::PreMission => "Before Autonomous Mission",
            CheckpointTrigger::PreInlineEdit => "Before Ctrl+K Inline Edit",
            CheckpointTrigger::PreMerge => "Before Worktree Merge",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointFileSnapshot {
    pub relative_path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceCheckpoint {
    pub id: String,
    pub label: String,
    pub trigger: CheckpointTrigger,
    pub created_at: String,
    pub file_count: usize,
    pub files: Vec<CheckpointFileSnapshot>,
    #[serde(default)]
    pub tracks_full_tree: bool,
}

fn checkpoint_store_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(CHECKPOINT_DIR).join(CHECKPOINT_FILE)
}

/// Loads persisted workspace checkpoints from `.castforge-checkpoints/timeline.json`.
pub fn load_checkpoints(workspace_root: &Path) -> Vec<WorkspaceCheckpoint> {
    let store = checkpoint_store_path(workspace_root);
    let Ok(raw) = fs::read_to_string(&store) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// Persists checkpoint history atomically via temp file + rename.
pub fn save_checkpoints(workspace_root: &Path, checkpoints: &[WorkspaceCheckpoint]) -> Result<()> {
    let store = checkpoint_store_path(workspace_root);
    if let Some(parent) = store.parent() {
        fs::create_dir_all(parent)?;
    }
    let trimmed: Vec<WorkspaceCheckpoint> = checkpoints.iter().take(MAX_CHECKPOINTS).cloned().collect();
    let serialized = serde_json::to_string_pretty(&trimmed)?;
    let tmp = store.with_extension("json.tmp");
    fs::write(&tmp, serialized)?;
    if fs::rename(&tmp, &store).is_err() {
        let _ = fs::remove_file(&store);
        fs::rename(&tmp, &store)?;
    }
    Ok(())
}

/// Captures a point-in-time snapshot of all indexed workspace files and prepends it to disk history.
pub fn create_checkpoint(
    workspace_root: &Path,
    label: &str,
    trigger: CheckpointTrigger,
    files: &[WorkspaceFile],
) -> Result<(WorkspaceCheckpoint, Vec<WorkspaceCheckpoint>)> {
    // Capture full disk tree if `files` is empty or potentially incomplete, overlaying unsaved UI buffers
    let mut map: std::collections::BTreeMap<String, String> = load_workspace_from_disk(workspace_root)
        .unwrap_or_default()
        .into_iter()
        .map(|f| (f.relative_path, f.content))
        .collect();
    for f in files {
        map.insert(f.relative_path.clone(), f.content.clone());
    }
    let snapshots: Vec<CheckpointFileSnapshot> = map
        .into_iter()
        .map(|(relative_path, content)| CheckpointFileSnapshot {
            relative_path,
            content,
        })
        .collect();

    let checkpoint = WorkspaceCheckpoint {
        id: format!("cp-{}", uuid::Uuid::new_v4().simple()),
        label: if label.trim().is_empty() {
            trigger.label().to_string()
        } else {
            label.trim().to_string()
        },
        trigger,
        created_at: Utc::now().format("%H:%M:%S UTC").to_string(),
        file_count: snapshots.len(),
        files: snapshots,
        tracks_full_tree: true,
    };

    let mut timeline = load_checkpoints(workspace_root);
    timeline.insert(0, checkpoint.clone());
    timeline.truncate(MAX_CHECKPOINTS);
    save_checkpoints(workspace_root, &timeline)?;

    Ok((checkpoint, timeline))
}

/// Restores every file in a checkpoint back to the confined workspace root and removes files created after the snapshot.
pub fn restore_checkpoint(
    workspace_root: &Path,
    checkpoint: &WorkspaceCheckpoint,
) -> Result<Vec<WorkspaceFile>> {
    if checkpoint.tracks_full_tree {
        let snap_paths: std::collections::HashSet<&str> = checkpoint
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();
        if let Ok(current_disk) = load_workspace_from_disk(workspace_root) {
            for cur in current_disk {
                if !snap_paths.contains(cur.relative_path.as_str()) {
                    if let Ok(abs) = crate::engine::workspace::resolve_confined_path(
                        workspace_root,
                        &cur.relative_path,
                    ) {
                        let _ = fs::remove_file(abs);
                    }
                }
            }
        }
    }

    for snap in &checkpoint.files {
        write_confined_file(workspace_root, &snap.relative_path, &snap.content)
            .with_context(|| format!("Failed restoring checkpoint file {}", snap.relative_path))?;
    }
    load_workspace_from_disk(workspace_root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_restores_full_workspace_checkpoint() {
        let dir = std::env::temp_dir().join(format!("cf-cp-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("src")).unwrap();
        write_confined_file(&dir, "src/lib.rs", "pub fn version() -> u32 { 1 }").unwrap();

        let initial_files = load_workspace_from_disk(&dir).unwrap();
        let (cp, timeline) = create_checkpoint(
            &dir,
            "Before refactor",
            CheckpointTrigger::Manual,
            &initial_files,
        )
        .unwrap();
        assert_eq!(timeline.len(), 1);

        // Mutate file on disk
        write_confined_file(&dir, "src/lib.rs", "pub fn version() -> u32 { 999 }").unwrap();
        let mutated = load_workspace_from_disk(&dir).unwrap();
        assert!(mutated[0].content.contains("999"));

        // Restore checkpoint -> must revert back to 1
        let restored = restore_checkpoint(&dir, &cp).unwrap();
        let lib = restored
            .iter()
            .find(|f| f.relative_path == "src/lib.rs")
            .unwrap();
        assert_eq!(lib.content, "pub fn version() -> u32 { 1 }");

        let _ = fs::remove_dir_all(&dir);
    }
}
