use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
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

/// Active stdio JSON-RPC 2.0 connection to an external MCP server (Claude Code / Cursor compatible).
pub struct McpStdioClient {
    pub server_name: String,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl McpStdioClient {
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
            .stderr(Stdio::null())
            .env_remove("GEMINI_API_KEY")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("OPENAI_API_KEY")
            .env_remove("DEEPSEEK_API_KEY")
            .env_remove("QWEN_API_KEY")
            .env_remove("NVIDIA_API_KEY");

        for (k, v) in &cfg.env {
            cmd.env(k, v);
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

        let mut client = Self {
            server_name: server_name.to_string(),
            child,
            stdin,
            stdout: BufReader::new(stdout),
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

        // Read lines until matching response id arrives (skipping server log notifications)
        let response = tokio::time::timeout(Duration::from_secs(15), async {
            let mut line = String::new();
            loop {
                line.clear();
                let n = self.stdout.read_line(&mut line).await?;
                if n == 0 {
                    bail!("MCP server '{}' closed stdout unexpectedly.", self.server_name);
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
        .with_context(|| format!("MCP request '{}' timed out on '{}'", method, self.server_name))??;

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

/// Discovers tools across all enabled MCP servers configured in the workspace and warms the connection pool.
pub async fn probe_all_mcp_servers(workspace_root: &Path) -> Vec<McpServerStatus> {
    let cfg = load_mcp_config(workspace_root);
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
        let key = pool_key(workspace_root, &name);
        let mut pool_guard = mcp_pool().lock().await;
        if let Some(existing) = pool_guard.get_mut(&key) {
            if let Ok(tools) = existing.list_tools().await {
                statuses.push(McpServerStatus {
                    name,
                    command: server.command,
                    connected: true,
                    tools,
                    last_error: None,
                });
                continue;
            }
            if let Some(stale) = pool_guard.remove(&key) {
                stale.shutdown().await;
            }
        }
        drop(pool_guard);

        match McpStdioClient::connect(&name, &server, workspace_root).await {
            Ok(mut client) => {
                let res = client.list_tools().await;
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
/// reusing a persistent stdio connection from `MCP_POOL` and automatically reconnecting on pipe break.
pub async fn invoke_workspace_mcp_tool(
    workspace_root: &Path,
    server_name: &str,
    tool_name: &str,
    arguments: serde_json::Value,
) -> Result<String> {
    let cfg = load_mcp_config(workspace_root);
    let Some(server) = cfg.mcp_servers.get(server_name) else {
        bail!("MCP server '{}' is not configured in .castforge/mcp.json.", server_name);
    };
    let key = pool_key(workspace_root, server_name);

    {
        let mut pool_guard = mcp_pool().lock().await;
        if let Some(client) = pool_guard.get_mut(&key) {
            if let Ok(out) = client.call_tool(tool_name, arguments.clone()).await {
                return Ok(out);
            }
            if let Some(stale) = pool_guard.remove(&key) {
                stale.shutdown().await;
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
    }
}
