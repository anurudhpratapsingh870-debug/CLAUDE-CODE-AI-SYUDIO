use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HunkLineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkLine {
    pub kind: HunkLineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub id: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub header: String,
    pub lines: Vec<HunkLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Equal(usize, usize),
    Remove(usize),
    Add(usize),
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').collect()
    }
}

/// Computes an exact Longest Common Subsequence (LCS) edit script between `old_lines` and `new_lines`.
fn compute_lcs_ops(old_lines: &[&str], new_lines: &[&str]) -> Vec<EditOp> {
    let m = old_lines.len();
    let n = new_lines.len();

    // Guard against quadratic blowup on massive generated files by trimming shared prefix/suffix
    let mut prefix = 0;
    while prefix < m && prefix < n && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }

    let mut suffix = 0;
    while suffix < (m - prefix)
        && suffix < (n - prefix)
        && old_lines[m - 1 - suffix] == new_lines[n - 1 - suffix]
    {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(m.max(n));
    for i in 0..prefix {
        ops.push(EditOp::Equal(i, i));
    }

    let mid_old = &old_lines[prefix..m - suffix];
    let mid_new = &new_lines[prefix..n - suffix];
    let mo = mid_old.len();
    let mn = mid_new.len();

    if mo * mn <= 400_000 {
        let mut dp = vec![vec![0u32; mn + 1]; mo + 1];
        for i in (0..mo).rev() {
            for j in (0..mn).rev() {
                if mid_old[i] == mid_new[j] {
                    dp[i][j] = dp[i + 1][j + 1] + 1;
                } else {
                    dp[i][j] = dp[i + 1][j].max(dp[i][j + 1]);
                }
            }
        }

        let mut i = 0;
        let mut j = 0;
        while i < mo && j < mn {
            if mid_old[i] == mid_new[j] {
                ops.push(EditOp::Equal(prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                ops.push(EditOp::Remove(prefix + i));
                i += 1;
            } else {
                ops.push(EditOp::Add(prefix + j));
                j += 1;
            }
        }
        while i < mo {
            ops.push(EditOp::Remove(prefix + i));
            i += 1;
        }
        while j < mn {
            ops.push(EditOp::Add(prefix + j));
            j += 1;
        }
    } else {
        for i in 0..mo {
            ops.push(EditOp::Remove(prefix + i));
        }
        for j in 0..mn {
            ops.push(EditOp::Add(prefix + j));
        }
    }

    for k in 0..suffix {
        ops.push(EditOp::Equal(m - suffix + k, n - suffix + k));
    }

    ops
}

/// Computes unified diff hunks with up to 2 lines of surrounding context per hunk.
pub fn compute_diff_hunks(original: &str, modified: &str) -> Vec<DiffHunk> {
    if original == modified {
        return Vec::new();
    }

    let old_lines = split_lines(original);
    let new_lines = split_lines(modified);
    let ops = compute_lcs_ops(&old_lines, &new_lines);

    // Group contiguous non-Equal operations separated by <= 2 Equal context lines
    let mut change_ranges: Vec<(usize, usize)> = Vec::new();
    let mut idx = 0;
    while idx < ops.len() {
        if !matches!(ops[idx], EditOp::Equal(_, _)) {
            let start = idx;
            let mut end = idx + 1;
            while end < ops.len() {
                if !matches!(ops[end], EditOp::Equal(_, _)) {
                    end += 1;
                } else {
                    // Look ahead to see if another change occurs within 3 context lines
                    let mut eq_run = 0;
                    while end + eq_run < ops.len()
                        && matches!(ops[end + eq_run], EditOp::Equal(_, _))
                    {
                        eq_run += 1;
                    }
                    if end + eq_run < ops.len() && eq_run <= 2 {
                        end += eq_run;
                    } else {
                        break;
                    }
                }
            }
            change_ranges.push((start, end));
            idx = end;
        } else {
            idx += 1;
        }
    }

    let mut hunks = Vec::with_capacity(change_ranges.len());
    for (h_idx, (c_start, c_end)) in change_ranges.into_iter().enumerate() {
        let win_start = c_start.saturating_sub(2);
        let win_end = (c_end + 2).min(ops.len());

        let mut lines = Vec::new();
        let mut old_first: Option<usize> = None;
        let mut new_first: Option<usize> = None;
        let mut old_count = 0usize;
        let mut new_count = 0usize;

        for op in &ops[win_start..win_end] {
            match *op {
                EditOp::Equal(oi, ni) => {
                    if old_first.is_none() {
                        old_first = Some(oi + 1);
                    }
                    if new_first.is_none() {
                        new_first = Some(ni + 1);
                    }
                    old_count += 1;
                    new_count += 1;
                    lines.push(HunkLine {
                        kind: HunkLineKind::Context,
                        old_line: Some(oi + 1),
                        new_line: Some(ni + 1),
                        text: old_lines[oi].to_string(),
                    });
                }
                EditOp::Remove(oi) => {
                    if old_first.is_none() {
                        old_first = Some(oi + 1);
                    }
                    old_count += 1;
                    lines.push(HunkLine {
                        kind: HunkLineKind::Removed,
                        old_line: Some(oi + 1),
                        new_line: None,
                        text: old_lines[oi].to_string(),
                    });
                }
                EditOp::Add(ni) => {
                    if new_first.is_none() {
                        new_first = Some(ni + 1);
                    }
                    new_count += 1;
                    lines.push(HunkLine {
                        kind: HunkLineKind::Added,
                        old_line: None,
                        new_line: Some(ni + 1),
                        text: new_lines[ni].to_string(),
                    });
                }
            }
        }

        let old_start = old_first.unwrap_or(1);
        let new_start = new_first.unwrap_or(1);
        let header = format!(
            "@@ -{},{} +{},{} @@",
            old_start, old_count, new_start, new_count
        );

        hunks.push(DiffHunk {
            id: format!("hunk-{}", h_idx + 1),
            old_start,
            old_count,
            new_start,
            new_count,
            header,
            lines,
        });
    }

    hunks
}

/// Accepts a single diff hunk by applying its changes into `original`,
/// returning `(updated_original, unchanged_modified)` so all other hunks remain reviewable.
pub fn accept_diff_hunk(original: &str, modified: &str, hunk_id: &str) -> (String, String) {
    let hunks = compute_diff_hunks(original, modified);
    let Some(target) = hunks.iter().find(|h| h.id == hunk_id) else {
        return (original.to_string(), modified.to_string());
    };

    let old_lines: Vec<String> = split_lines(original)
        .into_iter()
        .map(|s| s.to_string())
        .collect();

    let start_idx = target.old_start.saturating_sub(1).min(old_lines.len());
    let end_idx = (start_idx + target.old_count).min(old_lines.len());

    let replacement: Vec<String> = target
        .lines
        .iter()
        .filter(|l| l.kind != HunkLineKind::Removed)
        .map(|l| l.text.clone())
        .collect();

    let mut next_original = Vec::with_capacity(old_lines.len() + replacement.len());
    next_original.extend_from_slice(&old_lines[..start_idx]);
    next_original.extend(replacement);
    next_original.extend_from_slice(&old_lines[end_idx..]);

    (next_original.join("\n"), modified.to_string())
}

/// Rejects a single diff hunk by reverting only that hunk inside `modified` back to `original`,
/// leaving every other hunk intact.
pub fn reject_diff_hunk(original: &str, modified: &str, hunk_id: &str) -> String {
    let hunks = compute_diff_hunks(original, modified);
    let Some(target) = hunks.iter().find(|h| h.id == hunk_id) else {
        return modified.to_string();
    };

    let new_lines: Vec<String> = split_lines(modified)
        .into_iter()
        .map(|s| s.to_string())
        .collect();

    let start_idx = target.new_start.saturating_sub(1).min(new_lines.len());
    let end_idx = (start_idx + target.new_count).min(new_lines.len());

    let restored: Vec<String> = target
        .lines
        .iter()
        .filter(|l| l.kind != HunkLineKind::Added)
        .map(|l| l.text.clone())
        .collect();

    let mut next_modified = Vec::with_capacity(new_lines.len() + restored.len());
    next_modified.extend_from_slice(&new_lines[..start_idx]);
    next_modified.extend(restored);
    next_modified.extend_from_slice(&new_lines[end_idx..]);

    next_modified.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_separate_hunks_and_allows_selective_accept_and_reject() {
        let orig = "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10";
        let mod_text =
            "line 1\nLINE TWO\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nLINE NINE\nline 10";

        let hunks = compute_diff_hunks(orig, mod_text);
        assert_eq!(hunks.len(), 2);

        // Reject only hunk-1 -> hunk-2 must survive
        let after_reject = reject_diff_hunk(orig, mod_text, "hunk-1");
        assert!(after_reject.contains("line 2"));
        assert!(after_reject.contains("LINE NINE"));
        assert_eq!(compute_diff_hunks(orig, &after_reject).len(), 1);

        // Accept only hunk-1 -> original updates hunk-1, leaving hunk-2 still pending
        let (next_orig, next_mod) = accept_diff_hunk(orig, mod_text, "hunk-1");
        assert!(next_orig.contains("LINE TWO"));
        assert!(next_orig.contains("line 9"));
        assert_eq!(compute_diff_hunks(&next_orig, &next_mod).len(), 1);
    }
}
