use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

pub const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".castforge",
    ".castforge-checkpoints",
    ".castforge-worktrees",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".venv",
    "venv",
    "__pycache__",
    "AppData",
    "OneDrive",
    "Music",
    "Pictures",
    "Videos",
    ".cache",
    ".cargo",
    ".rustup",
    ".nuget",
    "obj",
    "bin",
    ".vs",
    "vendor",
    ".gradle",
    ".turbo",
    ".vercel",
    ".svelte-kit",
    ".nuxt",
    ".output",
    "coverage",
    "__snapshots__",
    "Pods",
    ".expo",
];

pub fn is_likely_binary_extension(rel_or_name: &str) -> bool {
    let lower = rel_or_name.to_lowercase();
    const EXTS: &[&str] = &[
        ".exe", ".dll", ".so", ".dylib", ".pdb", ".lib", ".a", ".o", ".obj", ".class", ".jar",
        ".pdf", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".zip", ".7z", ".rar",
        ".tar", ".gz", ".bz2", ".xz", ".iso", ".msi", ".cab", ".png", ".jpg", ".jpeg", ".gif",
        ".bmp", ".webp", ".ico", ".mp3", ".mp4", ".mkv", ".avi", ".mov", ".wav", ".flac",
        ".ttf", ".otf", ".woff", ".woff2", ".db", ".sqlite", ".sqlite3", ".lockb",
    ];
    EXTS.iter().any(|ext| lower.ends_with(ext))
}

pub fn is_heavy_generated_or_lockfile(rel_or_name: &str) -> bool {
    let lower = rel_or_name.to_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    matches!(
        base,
        "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" | "cargo.lock" | "bun.lock"
    ) || lower.ends_with(".min.js")
        || lower.ends_with(".min.css")
        || lower.ends_with(".js.map")
        || lower.ends_with(".css.map")
}

const MAX_INDEXED_FILES: usize = 600;
const MAX_FILE_BYTES: u64 = 160 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceFile {
    pub relative_path: String,
    pub language: String,
    pub content: String,
    pub original_content: String,
    pub owner_agent: Option<String>,
    pub worktree_branch: Option<String>,
}

impl WorkspaceFile {
    pub fn is_modified(&self) -> bool {
        self.content != self.original_content
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffRow {
    pub kind: DiffKind,
    pub line_number: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

/// Opens the native Windows 11 IFileDialog folder picker using `rfd`.
pub fn pick_local_folder() -> Option<PathBuf> {
    #[cfg(feature = "desktop-gui")]
    {
        rfd::FileDialog::new()
            .set_title("Open Workspace Folder in Castforge Native")
            .pick_folder()
    }
    #[cfg(not(feature = "desktop-gui"))]
    {
        std::env::current_dir().ok()
    }
}

/// Returns `true` if a workspace-relative path targets secrets, Git hooks/config,
/// encrypted vaults, or agent hook/MCP configs that agents must never overwrite or delete.
pub fn is_protected_workspace_path(relative_path: &str) -> bool {
    let norm = relative_path
        .trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_lowercase();
    if norm.is_empty() {
        return false;
    }
    let file_name = norm.rsplit('/').next().unwrap_or(&norm);
    file_name == ".env"
        || file_name.starts_with(".env.")
        || file_name.ends_with(".pem")
        || file_name.ends_with(".key")
        || file_name.starts_with("id_rsa")
        || file_name.starts_with("id_ed25519")
        || file_name == ".castforge-vault.enc.json"
        || file_name == ".mcp.json"
        || file_name == "secrets.json"
        || file_name == "credentials.json"
        || norm == ".git/config"
        || norm.starts_with(".git/hooks/")
        || norm == ".castforge/hooks.json"
        || norm == ".castforge/mcp.json"
}

fn is_windows_reserved_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment).to_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Resolves a user/agent-supplied relative path strictly inside `workspace_root`,
/// preventing path traversal (`..`, absolute paths, drive prefixes, Windows reserved names,
/// NTFS alternate data streams, or nested symlink/junction escapes).
pub fn resolve_confined_path(workspace_root: &Path, relative_path: &str) -> Result<PathBuf> {
    let canonical_root = fs::canonicalize(workspace_root)
        .with_context(|| format!("Workspace root not accessible: {}", workspace_root.display()))?;

    if relative_path.contains('\0') {
        bail!("Null byte rejected in relative path.");
    }
    let cleaned = relative_path.trim().trim_start_matches(['/', '\\']);
    if cleaned.is_empty() {
        bail!("Relative file path cannot be empty.");
    }
    if cleaned.contains(':') {
        bail!(
            "Drive prefix or alternate data stream blocked in relative path: {}",
            relative_path
        );
    }

    let rel = Path::new(cleaned);
    for comp in rel.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Path traversal blocked outside workspace: {}", relative_path);
            }
            Component::Normal(os_seg) => {
                let seg = os_seg.to_string_lossy();
                if is_windows_reserved_name(&seg) {
                    bail!(
                        "Reserved OS device filename blocked in workspace path: {}",
                        relative_path
                    );
                }
            }
            Component::CurDir => {}
        }
    }

    let candidate = canonical_root.join(rel);
    if candidate.exists() {
        let canonical_target = fs::canonicalize(&candidate)?;
        if !canonical_target.starts_with(&canonical_root) {
            bail!("Symlink escape blocked outside workspace: {}", relative_path);
        }
        return Ok(canonical_target);
    }

    // Walk up the ancestor chain to the nearest existing directory and verify its canonical path
    // stays strictly inside `canonical_root` (prevents nested mkdir through a symlink pointing outside).
    let mut anc = candidate.parent();
    while let Some(dir) = anc {
        if dir.exists() {
            let canonical_anc = fs::canonicalize(dir)?;
            if !canonical_anc.starts_with(&canonical_root) {
                bail!(
                    "Symlink ancestor escape blocked outside workspace: {}",
                    relative_path
                );
            }
            break;
        }
        anc = dir.parent();
    }

    Ok(candidate)
}

pub fn infer_language(path: &str) -> String {
    let lower = path.to_lowercase();
    if lower.ends_with(".rs") {
        "rust".to_string()
    } else if lower.ends_with(".ts") || lower.ends_with(".tsx") {
        "typescript".to_string()
    } else if lower.ends_with(".js") || lower.ends_with(".jsx") {
        "javascript".to_string()
    } else if lower.ends_with(".toml") {
        "toml".to_string()
    } else if lower.ends_with(".json") {
        "json".to_string()
    } else if lower.ends_with(".html") {
        "html".to_string()
    } else if lower.ends_with(".css") {
        "css".to_string()
    } else if lower.ends_with(".md") {
        "markdown".to_string()
    } else if lower.ends_with(".ps1") {
        "powershell".to_string()
    } else {
        "text".to_string()
    }
}

/// Scans a real directory on Windows/macOS/Linux disk into memory buffers for fast IDE editing.
pub fn load_workspace_from_disk(workspace_root: &Path) -> Result<Vec<WorkspaceFile>> {
    let canonical_root = fs::canonicalize(workspace_root)?;
    let is_generic_lib = is_generic_user_library_without_project(&canonical_root);
    let max_depth = if is_generic_lib { 3 } else { 9 };
    let file_cap = if is_generic_lib { 120 } else { MAX_INDEXED_FILES };
    let mut files = Vec::new();

    for entry in WalkDir::new(&canonical_root)
        .max_depth(max_depth)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            if e.depth() > 0 && e.file_type().is_dir() {
                return !IGNORED_DIRS.iter().any(|ignored| *ignored == name.as_ref());
            }
            true
        })
        .filter_map(|e| e.ok())
    {
        if entry.path_is_symlink() {
            let Ok(target) = fs::canonicalize(entry.path()) else {
                continue;
            };
            if !target.starts_with(&canonical_root) {
                continue;
            }
        }
        if !entry.file_type().is_file() {
            continue;
        }
        if files.len() >= file_cap {
            break;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let rel = match entry.path().strip_prefix(&canonical_root) {
            Ok(p) => p.to_string_lossy().replace('\\', "/"),
            Err(_) => continue,
        };
        let lower_rel = rel.to_lowercase();
        if is_protected_workspace_path(&rel)
            || is_likely_binary_extension(&lower_rel)
            || is_heavy_generated_or_lockfile(&lower_rel)
        {
            continue;
        }
        if let Ok(content) = fs::read_to_string(entry.path()) {
            let language = infer_language(&rel);
            files.push(WorkspaceFile {
                relative_path: rel,
                language,
                original_content: content.clone(),
                content,
                owner_agent: None,
                worktree_branch: None,
            });
        }
    }

    files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(files)
}

/// Refreshes workspace files from disk while keeping any existing unsaved/review-pending baseline diffs intact.
pub fn merge_disk_refresh_preserving_dirty(
    workspace_root: &Path,
    existing: &[WorkspaceFile],
) -> Result<Vec<WorkspaceFile>> {
    let mut fresh = load_workspace_from_disk(workspace_root)?;
    let dirty_map: std::collections::HashMap<&str, &WorkspaceFile> = existing
        .iter()
        .filter(|f| f.is_modified())
        .map(|f| (f.relative_path.as_str(), f))
        .collect();
    for item in &mut fresh {
        if let Some(prev) = dirty_map.get(item.relative_path.as_str()) {
            item.original_content = prev.original_content.clone();
            item.owner_agent = prev.owner_agent.clone();
            item.worktree_branch = prev.worktree_branch.clone();
        }
    }
    Ok(fresh)
}

/// Persists a single file safely inside the workspace root using an atomic sibling temp file + rename
/// so that interrupted or disk-full writes never corrupt or truncate the existing target file.
pub fn write_confined_file(
    workspace_root: &Path,
    relative_path: &str,
    content: &str,
) -> Result<PathBuf> {
    if is_protected_workspace_path(relative_path) {
        bail!(
            "Security policy forbids modifying protected secret, Git hook, vault, or agent config file '{}'.",
            relative_path
        );
    }
    let target = resolve_confined_path(workspace_root, relative_path)?;
    let parent = target
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid target path without parent directory"))?;
    fs::create_dir_all(parent)?;

    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "target".to_string());
    let tmp_path = parent.join(format!(
        ".{}.castforge-atomic-{}.tmp",
        file_name,
        uuid::Uuid::new_v4()
    ));

    if let Err(write_err) = fs::write(&tmp_path, content) {
        let _ = fs::remove_file(&tmp_path);
        return Err(write_err.into());
    }

    if fs::rename(&tmp_path, &target).is_err() {
        let _ = fs::remove_file(&target);
        if let Err(rename_err) = fs::rename(&tmp_path, &target) {
            let _ = fs::remove_file(&tmp_path);
            return Err(rename_err.into());
        }
    }

    Ok(target)
}

/// Computes a deterministic line-by-line diff between original and modified buffers.
pub fn compute_simple_diff(original: &str, modified: &str) -> Vec<DiffRow> {
    let old_lines: Vec<&str> = original.lines().collect();
    let new_lines: Vec<&str> = modified.lines().collect();
    let mut rows = Vec::new();
    let max_len = old_lines.len().max(new_lines.len());

    for i in 0..max_len {
        match (old_lines.get(i), new_lines.get(i)) {
            (Some(o), Some(n)) if o == n => rows.push(DiffRow {
                kind: DiffKind::Context,
                line_number: i + 1,
                text: (*n).to_string(),
            }),
            (Some(o), Some(n)) => {
                rows.push(DiffRow {
                    kind: DiffKind::Removed,
                    line_number: i + 1,
                    text: (*o).to_string(),
                });
                rows.push(DiffRow {
                    kind: DiffKind::Added,
                    line_number: i + 1,
                    text: (*n).to_string(),
                });
            }
            (Some(o), None) => rows.push(DiffRow {
                kind: DiffKind::Removed,
                line_number: i + 1,
                text: (*o).to_string(),
            }),
            (None, Some(n)) => rows.push(DiffRow {
                kind: DiffKind::Added,
                line_number: i + 1,
                text: (*n).to_string(),
            }),
            (None, None) => {}
        }
    }
    rows
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppPreferences {
    pub last_workspace: Option<PathBuf>,
    pub recent_workspaces: Vec<PathBuf>,
    pub theme_mode: Option<String>,
    pub selected_route_id: Option<String>,
}

/// Returns the per-user configuration directory (`%APPDATA%\Castforge` on Windows, `~/.config/castforge` on Unix).
pub fn user_config_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("Castforge");
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("castforge");
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".config").join("castforge");
    }
    std::env::temp_dir().join("castforge-config")
}

pub fn app_preferences_path() -> PathBuf {
    user_config_dir().join("workbench_state.json")
}

pub fn load_app_preferences() -> AppPreferences {
    let Ok(raw) = fs::read_to_string(app_preferences_path()) else {
        return AppPreferences::default();
    };
    serde_json::from_str::<AppPreferences>(&raw).unwrap_or_default()
}

pub fn save_app_preferences(prefs: &AppPreferences) -> Result<()> {
    let path = app_preferences_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(prefs)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path)?;
    }
    Ok(())
}

pub fn push_recent_workspace(prefs: &mut AppPreferences, workspace: &Path) {
    let canonical = fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    prefs.last_workspace = Some(canonical.clone());
    prefs.recent_workspaces.retain(|p| p != &canonical);
    prefs.recent_workspaces.insert(0, canonical);
    prefs.recent_workspaces.truncate(8);
}

/// Returns a sensible default parent folder when cloning repos on Windows/Unix (`Documents\Projects` or `HOME`).
pub fn default_projects_parent_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let docs = PathBuf::from(&profile).join("Documents");
        if docs.is_dir() {
            return docs.join("CastforgeProjects");
        }
        return PathBuf::from(profile).join("CastforgeProjects");
    }
    std::env::temp_dir().join("CastforgeProjects")
}

/// Returns true if `path` points to an OS system folder, install directory, or filesystem root
/// where launching an IDE workspace index/ConPTY would fail or corrupt permissions.
pub fn is_system_or_install_dir(path: &Path) -> bool {
    let norm = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase();
    if norm.is_empty() || norm == "\\" || (norm.len() == 2 && norm.ends_with(':')) {
        return true;
    }
    let blocked_prefixes = [
        "c:\\windows",
        "c:\\program files",
        "c:\\program files (x86)",
        "\\usr\\bin",
        "\\bin",
        "\\sbin",
    ];
    if blocked_prefixes
        .iter()
        .any(|prefix| norm == *prefix || norm.starts_with(&format!("{}\\", prefix)))
    {
        return true;
    }
    norm.ends_with("\\appdata\\local\\castforgenative")
        || norm.contains("\\appdata\\local\\castforgenative\\")
}

/// Returns true when the opened directory looks like a generic OS user library
/// (`Documents`, `Downloads`, `Desktop`, `USERPROFILE`) WITHOUT any project manifest (`.git`, `Cargo.toml`, etc.).
pub fn is_generic_user_library_without_project(path: &Path) -> bool {
    let norm = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase();
    let tail_is_library = norm.ends_with("\\documents")
        || norm.ends_with("\\downloads")
        || norm.ends_with("\\desktop")
        || norm.ends_with("\\onedrive")
        || {
            // Match bare user home roots like C:\Users\Alice or /home/alice
            let comps: Vec<&str> = norm.split('\\').filter(|s| !s.is_empty()).collect();
            (comps.len() == 3 && comps[1] == "users")
                || (comps.len() == 2 && (comps[0] == "home" || comps[0] == "users"))
        };
    if !tail_is_library {
        return false;
    }
    const MARKERS: &[&str] = &[
        ".git",
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
        "requirements.txt",
        "go.mod",
        "CMakeLists.txt",
        "Makefile",
    ];
    !MARKERS.iter().any(|m| path.join(m).exists())
}

/// Picks a safe initial workspace directory when launched via CLI, Explorer, Start Menu shortcut, or MSI.
pub fn resolve_startup_workspace(
    cli_arg: Option<&Path>,
    cwd: Option<&Path>,
    exe_dir: Option<&Path>,
    saved_last: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(arg) = cli_arg {
        if arg.is_dir() && !is_system_or_install_dir(arg) {
            return Some(fs::canonicalize(arg).unwrap_or_else(|_| arg.to_path_buf()));
        }
    }
    if let Some(dir) = cwd {
        if dir.is_dir()
            && !is_system_or_install_dir(dir)
            && !is_generic_user_library_without_project(dir)
        {
            let same_as_exe = exe_dir.map(|e| e == dir).unwrap_or(false);
            if !same_as_exe {
                return Some(fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()));
            }
        }
    }
    if let Some(last) = saved_last {
        if last.is_dir()
            && !is_system_or_install_dir(last)
            && !is_generic_user_library_without_project(last)
        {
            return Some(fs::canonicalize(last).unwrap_or_else(|_| last.to_path_buf()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_path_traversal_outside_workspace() {
        let dir = std::env::temp_dir().join(format!("cf-ws-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(resolve_confined_path(&dir, "../Windows/System32/cmd.exe").is_err());
        assert!(resolve_confined_path(&dir, "src/main.rs").is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blocks_secret_and_protected_config_file_writes() {
        let dir = std::env::temp_dir().join(format!("cf-ws-sec-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(write_confined_file(&dir, ".env", "API_KEY=123").is_err());
        assert!(write_confined_file(&dir, ".env.local", "API_KEY=123").is_err());
        assert!(write_confined_file(&dir, ".git/hooks/pre-commit", "#!/bin/sh").is_err());
        assert!(write_confined_file(&dir, ".mcp.json", "{}").is_err());
        assert!(write_confined_file(&dir, ".castforge/hooks.json", "[]").is_err());
        assert!(resolve_confined_path(&dir, "src/NUL.txt").is_err());
        assert!(resolve_confined_path(&dir, "src/main.rs:hidden").is_err());
        assert!(write_confined_file(&dir, "src/lib.rs", "pub fn ok() -> bool { true }").is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_windows_system_and_install_dirs_on_startup() {
        assert!(is_system_or_install_dir(Path::new(r"C:\Windows\System32")));
        assert!(is_system_or_install_dir(Path::new(r"C:\Program Files\CastforgeNative")));
        assert!(is_system_or_install_dir(Path::new(
            r"C:\Users\Anurudh\AppData\Local\CastforgeNative"
        )));
        assert!(!is_system_or_install_dir(Path::new(
            r"C:\Users\Anurudh\Documents\my-repo"
        )));

        let temp_proj = std::env::temp_dir().join(format!("cf-startup-{}", uuid::Uuid::new_v4()));
        let exe_dir = std::env::temp_dir().join(format!("cf-exedir-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp_proj).unwrap();
        fs::create_dir_all(&exe_dir).unwrap();

        // When launched from the exe install folder with no saved workspace, return None (welcome picker)
        assert_eq!(
            resolve_startup_workspace(None, Some(&exe_dir), Some(&exe_dir), None),
            None
        );
        // When launched from exe folder WITH a saved last project, restore that project
        let resolved =
            resolve_startup_workspace(None, Some(&exe_dir), Some(&exe_dir), Some(&temp_proj));
        assert!(resolved.is_some());

        let _ = fs::remove_dir_all(&temp_proj);
        let _ = fs::remove_dir_all(&exe_dir);
    }
}
