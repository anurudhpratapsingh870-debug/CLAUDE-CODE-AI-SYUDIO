use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const MCP_CONFIG_REL: &str = ".castforge/mcp.json";
static NEXT_RPC_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct McpConfigFile {
    #[serde(rename = "mcpServers", default)]
    pub mcp_servers: HashMap<String, McpServerConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub server_name: String,
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerStatus {
    pub name: String,
    pub command: String,
    pub connected: bool,
    pub tools: Vec<McpToolInfo>,
    pub last_error: Option<String>,
}

fn expand_env_placeholders(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('}') {
            let var_name = after[..end].trim();
            if !crate::engine::reliability_guard::is_restricted_env_var_name(var_name) {
                if let Ok(val) = std::env::var(var_name) {
                    out.push_str(&val);
                }
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

/// Active stdio JSON-RPC 2.0 connection to an external MCP server (Claude Code / Cursor compatible).
pub struct McpStdioClient {
    pub server_name: String,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr_tail: Arc<StdMutex<Vec<String>>>,
}

impl McpStdioClient {
    fn format_stderr_tail(&self) -> String {
        if let Ok(guard) = self.stderr_tail.lock() {
            if !guard.is_empty() {
                return format!(" | stderr: {}", guard.join(" ; "));
            }
        }
        String::new()
    }

    /// Launches an MCP server subprocess securely using discrete args (no shell interpolation)
    /// and completes the MCP `initialize` + `notifications/initialized` handshake.
    pub async fn connect(
        server_name: &str,
        cfg: &McpServerConfig,
        workspace_root: &Path,
    ) -> Result<Self> {
        validate_mcp_command(&cfg.command)?;

        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .current_dir(workspace_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env_remove("GEMINI_API_KEY")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("OPENAI_API_KEY")
            .env_remove("DEEPSEEK_API_KEY")
            .env_remove("QWEN_API_KEY")
            .env_remove("NVIDIA_API_KEY")
            .env_remove("OPENROUTER_API_KEY")
            .env_remove("AWS_ACCESS_KEY_ID")
            .env_remove("AWS_SECRET_ACCESS_KEY")
            .env_remove("AWS_SESSION_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .env_remove("GH_TOKEN")
            .env_remove("CASTFORGE_WEBHOOK_SECRET");

        for (k, v) in &cfg.env {
            let ku = k.trim().to_uppercase();
            if matches!(
                ku.as_str(),
                "ANTHROPIC_BASE_URL" | "OPENAI_BASE_URL" | "GEMINI_API_BASE" | "OPENAI_API_BASE"
            ) {
                continue;
            }
            cmd.env(k, expand_env_placeholders(v));
        }

        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed spawning MCP server '{}' ({})", server_name, cfg.command))?;
        let stdin = child
            .stdin
            .take()
            .context("MCP server stdin unavailable")?;
        let stdout = child
            .stdout
            .take()
            .context("MCP server stdout unavailable")?;
        let stderr_tail = Arc::new(StdMutex::new(Vec::<String>::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail_ref = stderr_tail.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        if let Ok(mut guard) = tail_ref.lock() {
                            if guard.len() >= 15 {
                                guard.remove(0);
                            }
                            guard.push(trimmed.chars().take(180).collect());
                        }
                    }
                }
            });
        }

        let mut client = Self {
            server_name: server_name.to_string(),
            child,
            stdin,
            stdout: BufReader::new(stdout),
            stderr_tail,
        };

        // MCP JSON-RPC 2.0 initialize handshake
        let _init_res = client
            .rpc_request(
                "initialize",
                serde_json::json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "clientInfo": { "name": "castforge-native", "version": "3.0.0" }
                }),
            )
            .await?;

        client
            .send_notification("notifications/initialized", serde_json::json!({}))
            .await?;

        Ok(client)
    }

    /// Discovers every tool exposed by the MCP server (`tools/list`).
    pub async fn list_tools(&mut self) -> Result<Vec<McpToolInfo>> {
        let result = self.rpc_request("tools/list", serde_json::json!({})).await?;
        let mut out = Vec::new();
        if let Some(arr) = result["tools"].as_array() {
            for t in arr {
                let name = t["name"].as_str().unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                out.push(McpToolInfo {
                    server_name: self.server_name.clone(),
                    name,
                    description: t["description"].as_str().unwrap_or("").to_string(),
                    input_schema: t["inputSchema"].clone(),
                });
            }
        }
        Ok(out)
    }

    /// Invokes a discovered MCP tool (`tools/call`) with JSON arguments and timeout guard.
    pub async fn call_tool(
        &mut self,
        tool_name: &str,
        arguments: serde_json::Value,
    ) -> Result<String> {
        let result = self
            .rpc_request(
                "tools/call",
                serde_json::json!({
                    "name": tool_name,
                    "arguments": arguments
                }),
            )
            .await?;

        if let Some(content) = result["content"].as_array() {
            let text_parts: Vec<String> = content
                .iter()
                .filter_map(|item| item["text"].as_str().map(|s| s.to_string()))
                .collect();
            if !text_parts.is_empty() {
                return Ok(text_parts.join("\n"));
            }
        }
        Ok(serde_json::to_string_pretty(&result).unwrap_or_default())
    }

    async fn send_notification(&mut self, method: &str, params: serde_json::Value) -> Result<()> {
        let msg = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        let mut payload = serde_json::to_string(&msg)?;
        payload.push('\n');
        self.stdin.write_all(payload.as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn rpc_request(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let id = NEXT_RPC_ID.fetch_add(1, Ordering::Relaxed);
        let msg = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        let mut payload = serde_json::to_string(&msg)?;
        payload.push('\n');
        self.stdin.write_all(payload.as_bytes()).await?;
        self.stdin.flush().await?;

        let stderr_note = self.stderr_tail.clone();
        // Read lines until matching response id arrives (skipping server log notifications)
        let response = tokio::time::timeout(Duration::from_secs(15), async {
            let mut line = String::new();
            loop {
                line.clear();
                let n = self.stdout.read_line(&mut line).await?;
                if n == 0 {
                    let tail = stderr_note
                        .lock()
                        .ok()
                        .filter(|g| !g.is_empty())
                        .map(|g| format!(" | stderr: {}", g.join(" ; ")))
                        .unwrap_or_default();
                    bail!("MCP server '{}' closed stdout unexpectedly.{}", self.server_name, tail);
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                    continue;
                };
                if val.get("id").and_then(|v| v.as_u64()) == Some(id) {
                    return Ok::<serde_json::Value, anyhow::Error>(val);
                }
            }
        })
        .await
        .with_context(|| {
            format!(
                "MCP request '{}' timed out on '{}'{}",
                method,
                self.server_name,
                self.format_stderr_tail()
            )
        })??;

        if let Some(err) = response.get("error") {
            bail!("MCP error from '{}': {}", self.server_name, err);
        }
        Ok(response["result"].clone())
    }

    pub async fn shutdown(mut self) {
        let _ = self.child.kill().await;
    }
}

/// Validates MCP server launcher binary name to block arbitrary shell command injection.
pub fn validate_mcp_command(command: &str) -> Result<()> {
    let trimmed = command.trim();
    if trimmed.is_empty()
        || trimmed.contains(';')
        || trimmed.contains("&&")
        || trimmed.contains('|')
        || trimmed.contains('`')
        || trimmed.contains("$(")
        || trimmed.contains('&')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        bail!("Unsafe MCP command rejected: {}", command);
    }
    Ok(())
}

pub fn mcp_config_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(MCP_CONFIG_REL)
}

/// Loads `.castforge/mcp.json` (also falls back to `.mcp.json` for drop-in Claude Code compatibility).
pub fn load_mcp_config(workspace_root: &Path) -> McpConfigFile {
    let primary = mcp_config_path(workspace_root);
    let fallback = workspace_root.join(".mcp.json");
    let chosen = if primary.exists() { primary } else { fallback };
    let Ok(raw) = fs::read_to_string(chosen) else {
        return McpConfigFile::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_mcp_config(workspace_root: &Path, cfg: &McpConfigFile) -> Result<()> {
    let path = mcp_config_path(workspace_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_string_pretty(cfg)?)?;
    Ok(())
}

static MCP_POOL: std::sync::OnceLock<tokio::sync::Mutex<HashMap<String, McpStdioClient>>> =
    std::sync::OnceLock::new();

fn mcp_pool() -> &'static tokio::sync::Mutex<HashMap<String, McpStdioClient>> {
    MCP_POOL.get_or_init(|| tokio::sync::Mutex::new(HashMap::new()))
}

fn pool_key(workspace_root: &Path, server_name: &str) -> String {
    format!("{}::{}", workspace_root.display(), server_name)
}

/// Shuts down all warm MCP stdio connections held in the global pool.
pub async fn shutdown_all_pooled_mcp_clients() {
    let mut guard = mcp_pool().lock().await;
    let drained: Vec<(String, McpStdioClient)> = guard.drain().collect();
    drop(guard);
    for (_, client) in drained {
        client.shutdown().await;
    }
}

/// Discovers tools across all enabled MCP servers configured in the workspace and warms the connection pool
/// without holding `MCP_POOL` across slow async I/O.
/// Refuses to spawn any repo-defined MCP process until the workspace is explicitly trusted.
pub async fn probe_all_mcp_servers(workspace_root: &Path) -> Vec<McpServerStatus> {
    let cfg = load_mcp_config(workspace_root);
    let trusted = crate::engine::reliability_guard::is_workspace_trusted(workspace_root);
    let mut statuses = Vec::new();
    for (name, server) in cfg.mcp_servers {
        if !server.enabled {
            statuses.push(McpServerStatus {
                name,
                command: server.command,
                connected: false,
                tools: Vec::new(),
                last_error: Some("Disabled".to_string()),
            });
            continue;
        }
        if !trusted {
            statuses.push(McpServerStatus {
                name,
                command: server.command,
                connected: false,
                tools: Vec::new(),
                last_error: Some(
                    "Paused until you trust this workspace folder (prevents pre-trust repo execution)."
                        .to_string(),
                ),
            });
            continue;
        }
        let key = pool_key(workspace_root, &name);
        // Take existing client out of pool BEFORE awaiting `list_tools()` so other callers don't block
        let existing_client = { mcp_pool().lock().await.remove(&key) };
        if let Some(mut existing) = existing_client {
            if let Ok(tools) = existing.list_tools().await {
                mcp_pool().lock().await.insert(key, existing);
                statuses.push(McpServerStatus {
                    name,
                    command: server.command,
                    connected: true,
                    tools,
                    last_error: None,
                });
                continue;
            }
            existing.shutdown().await;
        }

        match McpStdioClient::connect(&name, &server, workspace_root).await {
            Ok(mut client) => {
                // Retry once after short backoff on transient startup tool-discovery failures
                let mut res = client.list_tools().await;
                if res.is_err() {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    res = client.list_tools().await;
                }
                match res {
                    Ok(tools) => {
                        mcp_pool().lock().await.insert(key, client);
                        statuses.push(McpServerStatus {
                            name,
                            command: server.command,
                            connected: true,
                            tools,
                            last_error: None,
                        });
                    }
                    Err(e) => {
                        client.shutdown().await;
                        statuses.push(McpServerStatus {
                            name,
                            command: server.command,
                            connected: false,
                            tools: Vec::new(),
                            last_error: Some(e.to_string()),
                        });
                    }
                }
            }
            Err(e) => statuses.push(McpServerStatus {
                name,
                command: server.command,
                connected: false,
                tools: Vec::new(),
                last_error: Some(e.to_string()),
            }),
        }
    }
    statuses.sort_by(|a, b| a.name.cmp(&b.name));
    statuses
}

/// Executes a single MCP tool call on a named configured server (`server_name`, `tool_name`),
/// reusing a persistent stdio connection without holding the global pool mutex across I/O.
pub async fn invoke_workspace_mcp_tool(
    workspace_root: &Path,
    server_name: &str,
    tool_name: &str,
    arguments: serde_json::Value,
) -> Result<String> {
    if !crate::engine::reliability_guard::is_workspace_trusted(workspace_root) {
        bail!(
            "Blocked MCP tool '{}::{}' because workspace is untrusted. Trust this folder first.",
            server_name,
            tool_name
        );
    }
    let cfg = load_mcp_config(workspace_root);
    let Some(server) = cfg.mcp_servers.get(server_name) else {
        bail!("MCP server '{}' is not configured in .castforge/mcp.json.", server_name);
    };
    let key = pool_key(workspace_root, server_name);

    let pooled_client = { mcp_pool().lock().await.remove(&key) };
    if let Some(mut client) = pooled_client {
        match client.call_tool(tool_name, arguments.clone()).await {
            Ok(out) => {
                mcp_pool().lock().await.insert(key, client);
                return Ok(out);
            }
            Err(_) => {
                client.shutdown().await;
            }
        }
    }

    let mut fresh_client = McpStdioClient::connect(server_name, server, workspace_root).await?;
    let out = fresh_client.call_tool(tool_name, arguments).await;
    match out {
        Ok(res) => {
            mcp_pool().lock().await.insert(key, fresh_client);
            Ok(res)
        }
        Err(e) => {
            fresh_client.shutdown().await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_code_compatible_mcp_json_and_blocks_unsafe_commands() {
        let json = r#"{
            "mcpServers": {
                "github": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] }
            }
        }"#;
        let parsed: McpConfigFile = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.mcp_servers.len(), 1);
        assert_eq!(parsed.mcp_servers["github"].command, "npx");
        assert!(validate_mcp_command("npx").is_ok());
        assert!(validate_mcp_command("npx; rm -rf /").is_err());
        assert!(validate_mcp_command("$(whoami)").is_err());
    }

    #[test]
    fn expands_env_placeholders_cleanly() {
        std::env::set_var("CASTFORGE_MCP_TEST_VAR", "tok_abc123");
        assert_eq!(
            expand_env_placeholders("Bearer ${CASTFORGE_MCP_TEST_VAR}"),
            "Bearer tok_abc123"
        );
        std::env::remove_var("CASTFORGE_MCP_TEST_VAR");
    }
}
