use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const AUDIT_REL_PATH: &str = ".castforge/audit.jsonl";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskTier {
    ReadOnly,
    WorkspaceWrite,
    ExternalSideEffect,
    Blocked,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub estimated_cost_usd: f64,
}

impl TokenUsage {
    pub fn accumulate(&mut self, other: &TokenUsage) {
        self.input_tokens += other.input_tokens;
        self.cached_input_tokens += other.cached_input_tokens;
        self.output_tokens += other.output_tokens;
        self.estimated_cost_usd += other.estimated_cost_usd;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub timestamp: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub risk: RiskTier,
    pub status: String,
    pub detail: String,
}

pub fn estimate_cost_usd(
    model_slug: &str,
    input_tokens: u64,
    cached_input_tokens: u64,
    output_tokens: u64,
) -> f64 {
    let lower = model_slug.to_lowercase();
    if lower.contains("ollama") || lower.contains("qwen2.5-coder") || lower.contains("llama") {
        return 0.0;
    }
    let (in_per_m, cached_per_m, out_per_m) = if lower.contains("flash-lite") {
        (0.10, 0.025, 0.40)
    } else if lower.contains("gemini") {
        (1.25, 0.31, 5.00)
    } else if lower.contains("claude") {
        (3.00, 0.30, 15.00)
    } else if lower.contains("deepseek") {
        (0.55, 0.14, 2.19)
    } else if lower.contains("nemotron") || lower.contains("nvidia") {
        (0.40, 0.10, 1.20)
    } else {
        (2.00, 0.50, 8.00)
    };
    let uncached = input_tokens.saturating_sub(cached_input_tokens) as f64;
    (uncached / 1_000_000.0) * in_per_m
        + (cached_input_tokens as f64 / 1_000_000.0) * cached_per_m
        + (output_tokens as f64 / 1_000_000.0) * out_per_m
}

pub fn audit_log_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(AUDIT_REL_PATH)
}

/// Appends a structured JSONL audit event to `.castforge/audit.jsonl`.
pub fn append_audit_event(workspace_root: &Path, event: &AuditEvent) {
    let path = audit_log_path(workspace_root);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(line) = serde_json::to_string(event) {
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(file, "{}", line);
        }
    }
}

pub fn record_event(
    workspace_root: &Path,
    actor: &str,
    action: &str,
    target: &str,
    risk: RiskTier,
    status: &str,
    detail: &str,
) -> AuditEvent {
    let ev = AuditEvent {
        id: format!("aud-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
        timestamp: Utc::now().format("%H:%M:%S UTC").to_string(),
        actor: actor.to_string(),
        action: action.to_string(),
        target: target.to_string(),
        risk,
        status: status.to_string(),
        detail: detail.to_string(),
    };
    append_audit_event(workspace_root, &ev);
    ev
}

pub fn load_recent_audit_events(workspace_root: &Path, max_items: usize) -> Vec<AuditEvent> {
    let Ok(raw) = fs::read_to_string(audit_log_path(workspace_root)) else {
        return Vec::new();
    };
    let mut events: Vec<AuditEvent> = raw
        .lines()
        .filter_map(|line| serde_json::from_str::<AuditEvent>(line).ok())
        .collect();
    events.reverse();
    events.truncate(max_items);
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_and_reloads_jsonl_audit_events() {
        let dir = std::env::temp_dir().join(format!("cf-audit-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        record_event(
            &dir,
            "PolicyGate",
            "BLOCK_ENV",
            ".env",
            RiskTier::Blocked,
            "denied",
            "Credential isolation policy",
        );
        let loaded = load_recent_audit_events(&dir, 10);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].risk, RiskTier::Blocked);
        let _ = fs::remove_dir_all(&dir);
    }
}
