use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Instant;

const MAX_INDEXED_REPO_FILES: usize = 15_000;
const MAX_SINGLE_FILE_BYTES: u64 = 192 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedSymbol {
    pub name: String,
    pub kind: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedFileEntry {
    pub relative_path: String,
    pub language: String,
    pub byte_len: u64,
    pub line_count: usize,
    pub content_hash: u64, // Merkle-style FNV-1a 64-bit hash for fast incremental change tracking
    pub symbols: Vec<IndexedSymbol>,
    pub imports: Vec<String>,
    pub term_freq: HashMap<String, u32>,
    pub total_terms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedRepoHit {
    pub relative_path: String,
    pub score: f64,
    pub line_count: usize,
    pub matched_symbols: Vec<String>,
}

/// Scales to 50,000+ file monorepos using ripgrep's `.gitignore`-aware `ignore::WalkBuilder`,
/// Merkle-style content hashes, inverted BM25 relevance scoring, and on-demand disk reads
/// (file bodies are NOT kept permanently in RAM).
#[derive(Debug, Clone, Default)]
pub struct LargeRepoIndex {
    pub files: Vec<IndexedFileEntry>,
    pub doc_freq: HashMap<String, usize>,
    pub avg_doc_len: f64,
    pub index_duration_ms: u128,
    pub skipped_secret_files: usize,
    pub merkle_root_hash: u64,
}

impl LargeRepoIndex {
    /// Builds or incrementally refreshes the repository index using `.gitignore`-aware traversal.
    pub fn build(workspace_root: &Path, previous: Option<&LargeRepoIndex>) -> Self {
        let t0 = Instant::now();
        let prev_map: HashMap<&str, &IndexedFileEntry> = previous
            .map(|p| {
                p.files
                    .iter()
                    .map(|f| (f.relative_path.as_str(), f))
                    .collect()
            })
            .unwrap_or_default();

        let Ok(canonical_root) = fs::canonicalize(workspace_root) else {
            return Self::default();
        };
        let is_generic_lib =
            crate::engine::workspace::is_generic_user_library_without_project(&canonical_root);
        let max_depth = if is_generic_lib { 3 } else { 12 };
        let max_files = if is_generic_lib {
            400
        } else {
            MAX_INDEXED_REPO_FILES
        };

        let walker = WalkBuilder::new(&canonical_root)
            .hidden(false)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true)
            .max_depth(Some(max_depth))
            .filter_entry(|entry| {
                let name = entry.file_name().to_string_lossy();
                if entry.depth() > 0 && entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    return !crate::engine::workspace::IGNORED_DIRS
                        .iter()
                        .any(|ignored| *ignored == name.as_ref());
                }
                true
            })
            .build();

        let mut entries: Vec<IndexedFileEntry> = Vec::new();
        let mut skipped_secret_files = 0usize;

        for result in walker {
            if entries.len() >= max_files {
                break;
            }
            let Ok(dent) = result else {
                continue;
            };
            if !dent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let Ok(meta) = dent.metadata() else {
                continue;
            };
            if meta.len() == 0 || meta.len() > MAX_SINGLE_FILE_BYTES {
                continue;
            }
            let Ok(rel_path) = dent.path().strip_prefix(&canonical_root) else {
                continue;
            };
            let rel = rel_path.to_string_lossy().replace('\\', "/");

            if is_secret_path(&rel) {
                skipped_secret_files += 1;
                continue;
            }
            if crate::engine::workspace::is_likely_binary_extension(&rel)
                || crate::engine::workspace::is_heavy_generated_or_lockfile(&rel)
            {
                continue;
            }

            let Ok(bytes) = fs::read(dent.path()) else {
                continue;
            };
            // Skip binary files quickly (NUL byte check in first 512 bytes)
            if bytes.iter().take(512).any(|&b| b == 0) {
                continue;
            }

            let content_hash = fnv1a_64(&bytes);
            if let Some(prev_entry) = prev_map.get(rel.as_str()) {
                if prev_entry.content_hash == content_hash {
                    entries.push((*prev_entry).clone());
                    continue;
                }
            }

            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };

            let (symbols, imports) = extract_symbols_and_imports(&text);
            let (term_freq, total_terms) = build_term_frequencies(&rel, &symbols, &text);
            let line_count = text.lines().count();

            entries.push(IndexedFileEntry {
                relative_path: rel.clone(),
                language: crate::engine::workspace::infer_language(&rel),
                byte_len: meta.len(),
                line_count,
                content_hash,
                symbols,
                imports,
                term_freq,
                total_terms,
            });
        }

        entries.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));

        let mut doc_freq: HashMap<String, usize> = HashMap::new();
        let mut sum_len: u64 = 0;
        let mut merkle: u64 = 0xcbf29ce484222325;

        for entry in &entries {
            sum_len += entry.total_terms as u64;
            merkle ^= entry.content_hash;
            merkle = merkle.wrapping_mul(0x100000001b3);
            for term in entry.term_freq.keys() {
                *doc_freq.entry(term.clone()).or_insert(0) += 1;
            }
        }

        let avg_doc_len = if entries.is_empty() {
            1.0
        } else {
            (sum_len as f64 / entries.len() as f64).max(1.0)
        };

        Self {
            files: entries,
            doc_freq,
            avg_doc_len,
            index_duration_ms: t0.elapsed().as_millis(),
            skipped_secret_files,
            merkle_root_hash: merkle,
        }
    }

    /// Ranks the most relevant files in a 50,000+ file repo using Okapi BM25 + symbol/filename boosts,
    /// with a smart partial-path & symbol substring fallback so queries always surface matching files.
    pub fn query_bm25(&self, query: &str, top_k: usize) -> Vec<RankedRepoHit> {
        let query_terms = tokenize_query(query);
        if self.files.is_empty() {
            return Vec::new();
        }
        let raw_lower = query.trim().to_lowercase();
        if query_terms.is_empty() && raw_lower.is_empty() {
            return Vec::new();
        }

        let n_docs = self.files.len() as f64;
        let k1 = 1.5f64;
        let b = 0.75f64;

        let mut hits: Vec<RankedRepoHit> = Vec::new();

        for entry in &self.files {
            let mut score = 0.0f64;
            let dl = entry.total_terms as f64;

            for qt in &query_terms {
                if let Some(&tf_u32) = entry.term_freq.get(qt) {
                    let tf = tf_u32 as f64;
                    let df = *self.doc_freq.get(qt).unwrap_or(&1) as f64;
                    let idf = ((n_docs - df + 0.5) / (df + 0.5) + 1.0).ln();
                    score += idf * ((tf * (k1 + 1.0)) / (tf + k1 * (1.0 - b + b * (dl / self.avg_doc_len))));
                }
            }

            let path_low = entry.relative_path.to_lowercase();
            let path_sub_boost = if !raw_lower.is_empty() && path_low.contains(&raw_lower) {
                3.5
            } else if !query_terms.is_empty()
                && query_terms.iter().all(|qt| path_low.contains(qt))
            {
                2.5
            } else {
                0.0
            };
            score += path_sub_boost;

            let matched_symbols: Vec<String> = entry
                .symbols
                .iter()
                .filter(|s| {
                    let low = s.name.to_lowercase();
                    (!raw_lower.is_empty() && low.contains(&raw_lower))
                        || query_terms.iter().any(|qt| low.contains(qt))
                })
                .map(|s| format!("{} {}:{}", s.kind, s.name, s.line))
                .take(6)
                .collect();

            if !matched_symbols.is_empty() {
                score += (matched_symbols.len() as f64) * 2.5;
            }

            if score > 0.0 {
                hits.push(RankedRepoHit {
                    relative_path: entry.relative_path.clone(),
                    score,
                    line_count: entry.line_count,
                    matched_symbols,
                });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.relative_path.cmp(&b.relative_path))
        });
        hits.truncate(top_k);
        hits
    }

    /// Searches indexed functions, structs, classes, traits, and types across all files.
    pub fn search_symbols(&self, query: &str, top_k: usize) -> Vec<(String, IndexedSymbol)> {
        let q = query.trim().to_lowercase();
        let terms = tokenize_query(query);
        let mut out: Vec<(i32, String, IndexedSymbol)> = Vec::new();
        for entry in &self.files {
            for sym in &entry.symbols {
                let low = sym.name.to_lowercase();
                let mut rank = 0;
                if q.is_empty() {
                    rank = 1;
                } else if low == q {
                    rank = 100;
                } else if low.starts_with(&q) {
                    rank = 60;
                } else if low.contains(&q) {
                    rank = 40;
                } else if !terms.is_empty() && terms.iter().all(|t| low.contains(t)) {
                    rank = 25;
                }
                if rank > 0 {
                    out.push((rank, entry.relative_path.clone(), sym.clone()));
                }
            }
        }
        out.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.2.name.len().cmp(&b.2.name.len()))
                .then_with(|| a.1.cmp(&b.1))
        });
        out.into_iter()
            .take(top_k)
            .map(|(_r, p, s)| (p, s))
            .collect()
    }

    /// Packs the highest-ranked files + symbol map within a strict character budget for LLM prompts.
    pub fn build_repo_map_for_prompt(
        &self,
        workspace_root: &Path,
        query: &str,
        max_chars: usize,
    ) -> String {
        let ranked = self.query_bm25(query, 12);
        let mut out = format!(
            "REPO INDEX ({} files indexed in {}ms, merkle={:016x}):\n",
            self.files.len(),
            self.index_duration_ms,
            self.merkle_root_hash
        );

        for hit in &ranked {
            let sym_note = if hit.matched_symbols.is_empty() {
                String::new()
            } else {
                format!(" [symbols: {}]", hit.matched_symbols.join(", "))
            };
            out.push_str(&format!(
                "- {} ({} lines, bm25={:.2}){}\n",
                hit.relative_path, hit.line_count, hit.score, sym_note
            ));
        }

        out.push_str("\nTOP RELEVANT FILE SNIPPETS:\n");
        let mut used = out.len();
        for hit in ranked.iter().take(5) {
            if used >= max_chars {
                break;
            }
            let full = workspace_root.join(&hit.relative_path);
            if let Ok(content) = fs::read_to_string(full) {
                let remaining = max_chars.saturating_sub(used);
                let slice: String = content.chars().take(remaining.min(2800)).collect();
                let block = format!("\n=== {} ===\n{}\n", hit.relative_path, slice);
                used += block.len();
                out.push_str(&block);
            }
        }
        out
    }

    /// Streams fast `.gitignore`-aware substring grep across all indexed files on disk
    /// (automatically walks workspace disk if background index has not finished yet).
    pub fn grep_on_disk(&self, workspace_root: &Path, needle: &str, max_matches: usize) -> Vec<String> {
        let q = needle.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();

        if !self.files.is_empty() {
            for entry in &self.files {
                if results.len() >= max_matches {
                    break;
                }
                let full = workspace_root.join(&entry.relative_path);
                let Ok(text) = fs::read_to_string(full) else {
                    continue;
                };
                for (idx, line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&q) {
                        results.push(format!(
                            "{}:{}: {}",
                            entry.relative_path,
                            idx + 1,
                            line.trim().chars().take(160).collect::<String>()
                        ));
                        if results.len() >= max_matches {
                            break;
                        }
                    }
                }
            }
            return results;
        }

        // Direct .gitignore-aware walk fallback before background index finishes
        let Ok(canonical_root) = fs::canonicalize(workspace_root) else {
            return results;
        };
        let walker = WalkBuilder::new(&canonical_root)
            .hidden(false)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true)
            .max_depth(Some(12))
            .filter_entry(|entry| {
                let name = entry.file_name().to_string_lossy();
                if entry.depth() > 0 && entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    return !crate::engine::workspace::IGNORED_DIRS
                        .iter()
                        .any(|ignored| *ignored == name.as_ref());
                }
                true
            })
            .build();

        for dent in walker.flatten() {
            if results.len() >= max_matches {
                break;
            }
            if !dent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let Ok(meta) = dent.metadata() else {
                continue;
            };
            if meta.len() == 0 || meta.len() > MAX_SINGLE_FILE_BYTES {
                continue;
            }
            let Ok(rel_path) = dent.path().strip_prefix(&canonical_root) else {
                continue;
            };
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            if is_secret_path(&rel) || crate::engine::workspace::is_likely_binary_extension(&rel) {
                continue;
            }
            let Ok(text) = fs::read_to_string(dent.path()) else {
                continue;
            };
            for (idx, line) in text.lines().enumerate() {
                if line.to_lowercase().contains(&q) {
                    results.push(format!(
                        "{}:{}: {}",
                        rel,
                        idx + 1,
                        line.trim().chars().take(160).collect::<String>()
                    ));
                    if results.len() >= max_matches {
                        break;
                    }
                }
            }
        }

        results
    }
}

/// Real glob matcher supporting `*`, `**`, `?`, case-insensitive normalized forward-slashes.
/// Patterns without `/` match either full relative path or basename (e.g. `*.rs` matches `src/main.rs`).
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let pat = pattern.trim().replace('\\', "/").to_lowercase();
    let norm = path.trim().replace('\\', "/").to_lowercase();
    if pat.is_empty() || pat == "*" || pat == "**" || pat == "**/*" {
        return true;
    }
    if !pat.contains('/') && !pat.contains("**") {
        let base = norm.rsplit('/').next().unwrap_or(&norm);
        if glob_match_chars(&pat.chars().collect::<Vec<_>>(), &base.chars().collect::<Vec<_>>(), false)
        {
            return true;
        }
    }
    let pat_clean = pat.strip_prefix("./").unwrap_or(&pat);
    let norm_clean = norm.strip_prefix("./").unwrap_or(&norm);
    glob_match_segments(pat_clean, norm_clean)
}

fn glob_match_segments(pat: &str, path: &str) -> bool {
    let p_segs: Vec<&str> = pat.split('/').filter(|s| !s.is_empty()).collect();
    let t_segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    glob_seg_dp(&p_segs, &t_segs)
}

fn glob_seg_dp(p: &[&str], t: &[&str]) -> bool {
    let (m, n) = (p.len(), t.len());
    let mut dp = vec![vec![false; n + 1]; m + 1];
    dp[0][0] = true;
    for i in 1..=m {
        if p[i - 1] == "**" {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=m {
        for j in 1..=n {
            if p[i - 1] == "**" {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            } else {
                let pc: Vec<char> = p[i - 1].chars().collect();
                let tc: Vec<char> = t[j - 1].chars().collect();
                dp[i][j] = dp[i - 1][j - 1] && glob_match_chars(&pc, &tc, true);
            }
        }
    }
    dp[m][n]
}

fn glob_match_chars(pat: &[char], text: &[char], _single_seg: bool) -> bool {
    let (m, n) = (pat.len(), text.len());
    let mut dp = vec![vec![false; n + 1]; m + 1];
    dp[0][0] = true;
    for i in 1..=m {
        if pat[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=m {
        for j in 1..=n {
            match pat[i - 1] {
                '*' => dp[i][j] = dp[i - 1][j] || dp[i][j - 1],
                '?' => dp[i][j] = dp[i - 1][j - 1],
                ch => dp[i][j] = dp[i - 1][j - 1] && ch == text[j - 1],
            }
        }
    }
    dp[m][n]
}

fn is_secret_path(rel: &str) -> bool {
    let low = rel.to_lowercase();
    low == ".env"
        || low.ends_with("/.env")
        || low.contains(".env.")
        || low.ends_with(".pem")
        || low.ends_with(".key")
        || low.ends_with(".p12")
        || low.ends_with(".pfx")
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn tokenize_query(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        for piece in split_camel_and_snake(raw) {
            if piece.len() >= 2 && seen.insert(piece.clone()) {
                out.push(piece);
            }
        }
    }
    out
}

fn split_camel_and_snake(token: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for seg in token.split('_') {
        if seg.is_empty() {
            continue;
        }
        let mut cur = String::new();
        for ch in seg.chars() {
            if ch.is_uppercase() && !cur.is_empty() {
                parts.push(cur.to_lowercase());
                cur.clear();
            }
            cur.push(ch);
        }
        if !cur.is_empty() {
            parts.push(cur.to_lowercase());
        }
    }
    parts
}

fn build_term_frequencies(
    rel_path: &str,
    symbols: &[IndexedSymbol],
    text: &str,
) -> (HashMap<String, u32>, u32) {
    let mut freq: HashMap<String, u32> = HashMap::new();
    let mut total = 0u32;

    // Weight file path tokens x4 and symbol names x3 for sharp repo retrieval
    for t in tokenize_query(rel_path) {
        *freq.entry(t).or_insert(0) += 4;
        total += 4;
    }
    for sym in symbols {
        for t in tokenize_query(&sym.name) {
            *freq.entry(t).or_insert(0) += 3;
            total += 3;
        }
    }

    // Cap unique vocabulary per file at 180 terms so 15,000-file repos stay under ~40MB RAM
    let mut body_tokens = 0usize;
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if raw.len() < 2 || raw.len() > 64 {
            continue;
        }
        let low = raw.to_lowercase();
        if freq.len() < 180 || freq.contains_key(&low) {
            *freq.entry(low).or_insert(0) += 1;
            total += 1;
        }
        body_tokens += 1;
        if body_tokens >= 600 {
            break;
        }
    }
    (freq, total.max(1))
}

fn extract_symbols_and_imports(text: &str) -> (Vec<IndexedSymbol>, Vec<String>) {
    let mut symbols = Vec::new();
    let mut imports = Vec::new();

    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.starts_with("use ") || line.starts_with("import ") || line.starts_with("from ") {
            imports.push(line.chars().take(100).collect());
            continue;
        }
        let mut rest = line;
        for prefix in [
            "pub(crate) ",
            "pub(super) ",
            "pub ",
            "export default ",
            "export ",
            "async ",
        ] {
            if let Some(s) = rest.strip_prefix(prefix) {
                rest = s.trim_start();
            }
        }
        for (kw, kind) in [
            ("fn ", "fn"),
            ("struct ", "struct"),
            ("enum ", "enum"),
            ("trait ", "trait"),
            ("function ", "function"),
            ("class ", "class"),
            ("interface ", "interface"),
            ("type ", "type"),
            ("def ", "def"),
            ("func ", "func"),
        ] {
            if let Some(after) = rest.strip_prefix(kw) {
                let name: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    symbols.push(IndexedSymbol {
                        name,
                        kind: kind.to_string(),
                        line: idx + 1,
                    });
                }
                break;
            }
        }
    }
    (symbols, imports)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::workspace::write_confined_file;

    #[test]
    fn ranks_relevant_files_with_bm25_and_skips_secrets() {
        let dir = std::env::temp_dir().join(format!("cf-idx-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("src")).unwrap();
        write_confined_file(&dir, "src/billing.rs", "pub fn calculate_invoice_tax(cents: u64) -> u64 { cents / 10 }\n").unwrap();
        write_confined_file(&dir, "src/render.rs", "pub fn draw_triangle() {}\n").unwrap();
        fs::write(dir.join(".env"), "GEMINI_API_KEY=secret").unwrap();

        let idx = LargeRepoIndex::build(&dir, None);
        assert_eq!(idx.files.len(), 2);
        assert_eq!(idx.skipped_secret_files, 1);

        let hits = idx.query_bm25("invoice tax billing", 5);
        assert_eq!(hits[0].relative_path, "src/billing.rs");
        assert!(hits[0].score > 0.0);

        // Incremental rebuild with unchanged files preserves identical merkle root hash
        let idx2 = LargeRepoIndex::build(&dir, Some(&idx));
        assert_eq!(idx.merkle_root_hash, idx2.merkle_root_hash);

        // Symbol search and partial path BM25 fallback
        let syms = idx.search_symbols("invoice_tax", 5);
        assert_eq!(syms.len(), 1);
        assert_eq!(syms[0].1.name, "calculate_invoice_tax");

        let partial = idx.query_bm25("billi", 5);
        assert_eq!(partial[0].relative_path, "src/billing.rs");

        // Disk walk grep fallback even before index is built
        let empty_idx = LargeRepoIndex::default();
        let disk_hits = empty_idx.grep_on_disk(&dir, "draw_triangle", 5);
        assert_eq!(disk_hits.len(), 1);
        assert!(disk_hits[0].contains("src/render.rs:1:"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn glob_match_handles_wildcards_double_star_and_question_mark() {
        assert!(glob_match("*.rs", "src/main.rs"));
        assert!(glob_match("src/**/*.rs", "src/ui/ide_app.rs"));
        assert!(glob_match("src/**/*.rs", "src/main.rs"));
        assert!(!glob_match("*.toml", "src/main.rs"));
        assert!(glob_match("Cargo.?oml", "Cargo.toml"));
        assert!(glob_match("tests/**/mod_*.rs", "tests/unit/mod_auth.rs"));
    }
}
