use crate::engine::workspace::WorkspaceFile;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub file: String,
    pub line: usize,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeSymbol {
    pub name: String,
    pub kind: String,
    pub file: String,
    pub line: usize,
}

/// Fast pure-Rust case-insensitive substring grep across all indexed workspace buffers.
pub fn search_workspace(files: &[WorkspaceFile], query: &str, max_hits: usize) -> Vec<SearchHit> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }

    let mut hits = Vec::new();
    for file in files {
        for (idx, line) in file.content.lines().enumerate() {
            if line.to_lowercase().contains(&q) {
                hits.push(SearchHit {
                    file: file.relative_path.clone(),
                    line: idx + 1,
                    preview: line.trim().chars().take(140).collect(),
                });
                if hits.len() >= max_hits {
                    return hits;
                }
            }
        }
    }
    hits
}

/// Extracts top-level functions, structs, enums, traits, classes, and interfaces for instant navigation.
pub fn extract_symbols(files: &[WorkspaceFile]) -> Vec<CodeSymbol> {
    let mut symbols = Vec::new();
    for file in files {
        for (idx, raw) in file.content.lines().enumerate() {
            let line = raw.trim();
            if let Some((kind, name)) = parse_symbol_line(line) {
                symbols.push(CodeSymbol {
                    name,
                    kind,
                    file: file.relative_path.clone(),
                    line: idx + 1,
                });
            }
        }
    }
    symbols
}

fn parse_symbol_line(line: &str) -> Option<(String, String)> {
    // Strip common visibility / async prefixes
    let mut rest = line;
    for prefix in [
        "pub(crate) ",
        "pub(super) ",
        "pub ",
        "export default ",
        "export ",
        "async ",
    ] {
        if let Some(stripped) = rest.strip_prefix(prefix) {
            rest = stripped.trim_start();
        }
    }

    let matchers = [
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
    ];

    for (kw, kind) in matchers {
        if let Some(after) = rest.strip_prefix(kw) {
            let name: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                return Some((kind.to_string(), name));
            }
        }
    }
    None
}

/// Fuzzy subsequence matcher for Ctrl+P Command Palette file jump.
pub fn fuzzy_filter_files<'a>(files: &'a [WorkspaceFile], query: &str) -> Vec<(usize, &'a WorkspaceFile)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return files.iter().enumerate().collect();
    }

    let mut scored: Vec<(usize, usize, &'a WorkspaceFile)> = files
        .iter()
        .enumerate()
        .filter_map(|(idx, f)| {
            let path_lower = f.relative_path.to_lowercase();
            if let Some(pos) = path_lower.find(&q) {
                return Some((pos, idx, f));
            }
            // Subsequence match
            let mut q_chars = q.chars().peekable();
            for ch in path_lower.chars() {
                if q_chars.peek() == Some(&ch) {
                    q_chars.next();
                }
            }
            if q_chars.peek().is_none() {
                Some((1000 + path_lower.len(), idx, f))
            } else {
                None
            }
        })
        .collect();

    scored.sort_by_key(|(score, idx, _)| (*score, *idx));
    scored.into_iter().map(|(_, idx, f)| (idx, f)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_files() -> Vec<WorkspaceFile> {
        vec![WorkspaceFile {
            relative_path: "src/engine/pricing.rs".to_string(),
            language: "rust".to_string(),
            content: "pub struct QuoteEngine {}\npub async fn compute_quote(x: u64) -> u64 { x * 2 }\n".to_string(),
            original_content: String::new(),
            owner_agent: None,
            worktree_branch: None,
        }]
    }

    #[test]
    fn searches_and_extracts_symbols() {
        let files = sample_files();
        let hits = search_workspace(&files, "compute_quote", 20);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 2);

        let syms = extract_symbols(&files);
        assert_eq!(syms.len(), 2);
        assert_eq!(syms[0].name, "QuoteEngine");
        assert_eq!(syms[1].name, "compute_quote");
    }

    #[test]
    fn fuzzy_matches_workspace_files() {
        let files = sample_files();
        let matched = fuzzy_filter_files(&files, "engpri");
        assert_eq!(matched.len(), 1);
    }
}
