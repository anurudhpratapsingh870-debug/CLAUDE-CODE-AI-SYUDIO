use crate::engine::diff_hunks::{compute_diff_hunks, HunkLineKind};
use crate::engine::workspace::{resolve_confined_path, write_confined_file};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurgicalPatchRequest {
    pub path: String,
    pub old_str: String,
    pub new_str: String,
    pub replace_all: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchOutcome {
    pub path: String,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub hunks_count: usize,
    pub updated_content: String,
    pub original_content: String,
    pub diff_preview: String,
}

/// Applies a surgical search-and-replace edit directly to a confined workspace file
/// without requiring the LLM to regenerate the entire file.
/// Enforces uniqueness (unless `replace_all` is true) just like Claude Code's Edit tool.
pub fn apply_surgical_edit(
    workspace_root: &Path,
    req: &SurgicalPatchRequest,
) -> Result<PatchOutcome> {
    if req.old_str.is_empty() {
        bail!("old_str cannot be empty; use create_file for new files.");
    }
    if req.old_str == req.new_str {
        bail!("No-op edit rejected: old_str and new_str are identical.");
    }

    let target = resolve_confined_path(workspace_root, &req.path)?;
    if !target.exists() {
        bail!("File '{}' does not exist. Use create_file instead.", req.path);
    }

    let original = fs::read_to_string(&target)
        .with_context(|| format!("Failed reading {}", req.path))?;

    let updated = apply_exact_or_trimmed_replace(
        &original,
        &req.old_str,
        &req.new_str,
        req.replace_all,
        &req.path,
    )?;

    write_confined_file(workspace_root, &req.path, &updated)?;
    Ok(build_patch_outcome(&req.path, original, updated))
}

/// Replaces an exact 1-indexed inclusive line range (`start_line..=end_line`) in a confined file.
pub fn apply_line_range_edit(
    workspace_root: &Path,
    path: &str,
    start_line: usize,
    end_line: usize,
    replacement: &str,
) -> Result<PatchOutcome> {
    if start_line == 0 || end_line < start_line {
        bail!("Invalid 1-indexed line range {}..={}", start_line, end_line);
    }

    let target = resolve_confined_path(workspace_root, path)?;
    let original = fs::read_to_string(&target)
        .with_context(|| format!("Failed reading {}", path))?;

    let lines: Vec<&str> = original.split('\n').collect();
    if start_line > lines.len() {
        bail!(
            "start_line {} exceeds file length ({} lines) in {}",
            start_line,
            lines.len(),
            path
        );
    }
    let clamped_end = end_line.min(lines.len());

    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for l in &lines[..start_line - 1] {
        out.push((*l).to_string());
    }
    if !replacement.is_empty() {
        for r in replacement.split('\n') {
            out.push(r.to_string());
        }
    }
    for l in &lines[clamped_end..] {
        out.push((*l).to_string());
    }

    let updated = out.join("\n");
    write_confined_file(workspace_root, path, &updated)?;
    Ok(build_patch_outcome(path, original, updated))
}

/// Reads an exact 1-indexed line slice from disk (with line numbers) so agents never blow context on huge files.
pub fn read_file_line_slice(
    workspace_root: &Path,
    path: &str,
    start_line: usize,
    max_lines: usize,
) -> Result<String> {
    let lower = path.to_lowercase();
    if lower == ".env"
        || lower.ends_with("/.env")
        || lower.contains(".env.")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
    {
        bail!("Security policy forbids reading secret or credential files: {}", path);
    }

    let target = resolve_confined_path(workspace_root, path)?;
    let content = fs::read_to_string(&target)
        .with_context(|| format!("File not readable: {}", path))?;
    let lines: Vec<&str> = content.split('\n').collect();
    let total = lines.len();
    let start_idx = start_line.saturating_sub(1).min(total);
    let end_idx = (start_idx + max_lines.max(1).min(400)).min(total);

    let mut out = format!("FILE: {} (lines {}-{} of {})\n", path, start_idx + 1, end_idx, total);
    for (offset, line) in lines[start_idx..end_idx].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start_idx + offset + 1, line));
    }
    Ok(out)
}

fn apply_exact_or_trimmed_replace(
    original: &str,
    old_str: &str,
    new_str: &str,
    replace_all: bool,
    path: &str,
) -> Result<String> {
    let matches: Vec<(usize, &str)> = original.match_indices(old_str).collect();
    if !matches.is_empty() {
        if matches.len() > 1 && !replace_all {
            bail!(
                "Ambiguous edit in {}: old_str matched {} locations. Include more surrounding lines or set replace_all=true.",
                path,
                matches.len()
            );
        }
        if replace_all {
            return Ok(original.replace(old_str, new_str));
        }
        let (pos, _) = matches[0];
        let mut out = String::with_capacity(original.len() + new_str.len());
        out.push_str(&original[..pos]);
        out.push_str(new_str);
        out.push_str(&original[pos + old_str.len()..]);
        return Ok(out);
    }

    // Fallback: line-trimmed matching when indentation differs slightly by trailing spaces
    let orig_lines: Vec<&str> = original.split('\n').collect();
    let needle_lines: Vec<&str> = old_str.split('\n').map(|l| l.trim_end()).collect();
    if needle_lines.is_empty() || needle_lines.len() > orig_lines.len() {
        bail!("old_str not found in {}. Read the exact lines first.", path);
    }

    let mut found_starts = Vec::new();
    for start in 0..=(orig_lines.len() - needle_lines.len()) {
        let mut ok = true;
        for (k, nl) in needle_lines.iter().enumerate() {
            if orig_lines[start + k].trim_end() != *nl {
                ok = false;
                break;
            }
        }
        if ok {
            found_starts.push(start);
        }
    }

    if found_starts.is_empty() {
        bail!("old_str not found in {}. Read the exact lines first.", path);
    }
    if found_starts.len() > 1 && !replace_all {
        bail!(
            "Ambiguous trimmed edit in {}: matched {} locations.",
            path,
            found_starts.len()
        );
    }

    let start = found_starts[0];
    let mut out: Vec<String> = Vec::with_capacity(orig_lines.len());
    for l in &orig_lines[..start] {
        out.push((*l).to_string());
    }
    for l in new_str.split('\n') {
        out.push(l.to_string());
    }
    for l in &orig_lines[start + needle_lines.len()..] {
        out.push((*l).to_string());
    }
    Ok(out.join("\n"))
}

fn build_patch_outcome(path: &str, original: String, updated: String) -> PatchOutcome {
    let hunks = compute_diff_hunks(&original, &updated);
    let mut added_lines = 0usize;
    let mut removed_lines = 0usize;
    let mut preview_lines = Vec::new();

    for h in &hunks {
        preview_lines.push(h.header.clone());
        for l in &h.lines {
            match l.kind {
                HunkLineKind::Added => {
                    added_lines += 1;
                    preview_lines.push(format!("+ {}", l.text));
                }
                HunkLineKind::Removed => {
                    removed_lines += 1;
                    preview_lines.push(format!("- {}", l.text));
                }
                HunkLineKind::Context => {
                    preview_lines.push(format!("  {}", l.text));
                }
            }
        }
    }

    PatchOutcome {
        path: path.to_string(),
        added_lines,
        removed_lines,
        hunks_count: hunks.len(),
        updated_content: updated,
        original_content: original,
        diff_preview: preview_lines.into_iter().take(40).collect::<Vec<_>>().join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_unique_surgical_edit_and_rejects_ambiguous_matches() {
        let dir = std::env::temp_dir().join(format!("cf-patch-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("src")).unwrap();
        write_confined_file(
            &dir,
            "src/calc.rs",
            "pub fn a() -> i32 { 1 }\npub fn b() -> i32 { 1 }\n",
        )
        .unwrap();

        // Ambiguous match must fail unless replace_all is true
        let err = apply_surgical_edit(
            &dir,
            &SurgicalPatchRequest {
                path: "src/calc.rs".into(),
                old_str: "-> i32 { 1 }".into(),
                new_str: "-> i32 { 2 }".into(),
                replace_all: false,
            },
        );
        assert!(err.is_err());

        // Unique match succeeds cleanly
        let ok = apply_surgical_edit(
            &dir,
            &SurgicalPatchRequest {
                path: "src/calc.rs".into(),
                old_str: "pub fn b() -> i32 { 1 }".into(),
                new_str: "pub fn b() -> i32 { 42 }".into(),
                replace_all: false,
            },
        )
        .unwrap();
        assert_eq!(ok.added_lines, 1);
        assert_eq!(ok.removed_lines, 1);
        assert!(ok.updated_content.contains("42"));
        assert!(ok.updated_content.contains("pub fn a() -> i32 { 1 }"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blocks_reading_secret_env_files() {
        let dir = std::env::temp_dir().join(format!("cf-patch-sec-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(read_file_line_slice(&dir, ".env", 1, 20).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
