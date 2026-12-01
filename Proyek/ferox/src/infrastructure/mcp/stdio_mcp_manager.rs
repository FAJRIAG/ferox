//! Infrastructure MCP Gateway — klien stdio JSON-RPC 2.0 zero-dependency.

use crate::domain::policy::security::sanitized_env;
use crate::domain::ports::McpGatewayPort;
use crate::infrastructure::config::paths::config_dir;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{oneshot, Mutex};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub struct McpServerConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    pub cwd: PathBuf,
    pub source: String,
}

fn sanitize_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn load_mcp_config(cwd: &Path) -> BTreeMap<String, McpServerConfig> {
    let candidates = [
        config_dir().join("mcp.json"),
        cwd.join(".ferox").join("mcp.json"),
    ];
    let mut servers = BTreeMap::new();
    for file in candidates {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let Some(map) = parsed.get("mcpServers").and_then(|v| v.as_object()) else {
            continue;
        };
        for (name, cfg) in map {
            let Some(command) = cfg
                .get("command")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let args = cfg
                .get("args")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let env = cfg
                .get("env")
                .and_then(|v| v.as_object())
                .map(|obj| {
                    obj.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default();
            let server_cwd = cfg
                .get("cwd")
                .and_then(|v| v.as_str())
                .map(|rel| {
                    let p = Path::new(rel);
                    if p.is_absolute() {
                        p.to_path_buf()
                    } else {
                        cwd.join(rel)
                    }
                })
                .unwrap_or_else(|| cwd.to_path_buf());

            servers.insert(
                name.clone(),
                McpServerConfig {
                    command: command.to_string(),
                    args,
                    env,
                    cwd: server_cwd,
                    source: file.to_string_lossy().into_owned(),
                },
            );
        }
    }
    servers
}

pub struct McpServerClient {
    name: String,
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    next_id: AtomicU64,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>,
    tools: Vec<Value>,
}

impl McpServerClient {
    pub async fn connect(name: String, cfg: &McpServerConfig) -> Result<Arc<Self>> {
        let mut cmd = Command::new(&cfg.command);
        let safe_env = sanitized_env(std::env::vars());
        cmd.args(&cfg.args)
            .current_dir(&cfg.cwd)
            .env_clear()
            .envs(safe_env)
            .envs(&cfg.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| anyhow!("spawn failed for \"{name}\": {e}"))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("missing stdout"))?;
        if let Some(mut stderr) = child.stderr.take() {
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let mut sink = [0u8; 4096];
                while let Ok(n) = stderr.read(&mut sink).await {
                    if n == 0 {
                        break;
                    }
                }
            });
        }

        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending_reader = pending.clone();
        let server_name = name.clone();

        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut raw = Vec::new();
            loop {
                raw.clear();
                match reader.read_until(b'\n', &mut raw).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let line = String::from_utf8_lossy(&raw);
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                // Abaikan server-to-client request (`"method"` ada tanpa `result`/`error`) agar tidak membajak ID client
                if msg.get("method").is_some()
                    && msg.get("result").is_none()
                    && msg.get("error").is_none()
                {
                    continue;
                }
                let Some(id) = msg.get("id").and_then(|v| v.as_u64()) else {
                    continue;
                };
                let tx = pending_reader.lock().await.remove(&id);
                if let Some(sender) = tx {
                    if let Some(err) = msg.get("error") {
                        let detail = err
                            .get("message")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| err.to_string());
                        let _ = sender.send(Err(anyhow!("MCP {server_name}: {detail}")));
                    } else {
                        let _ = sender.send(Ok(msg.get("result").cloned().unwrap_or(Value::Null)));
                    }
                }
            }
            // EOF: gagalkan seluruh request yang masih menunggu
            let mut map = pending_reader.lock().await;
            for (_, tx) in map.drain() {
                let _ = tx.send(Err(anyhow!("MCP server \"{server_name}\" exited")));
            }
        });

        let mut client = Self {
            name,
            child: Mutex::new(Some(child)),
            stdin: Mutex::new(stdin),
            next_id: AtomicU64::new(1),
            pending,
            tools: Vec::new(),
        };

        if let Err(e) = client
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "ferox", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await
        {
            client.close();
            return Err(e);
        }
        client.notify("notifications/initialized", json!({})).await;

        let res = match client.request("tools/list", json!({})).await {
            Ok(r) => r,
            Err(e) => {
                client.close();
                return Err(e);
            }
        };
        client.tools = res
            .get("tools")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        Ok(Arc::new(client))
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let payload = format!(
            "{}\n",
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
        );
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);

        let write_res = tokio::time::timeout(REQUEST_TIMEOUT, async {
            let mut guard = self.stdin.lock().await;
            let Some(stdin) = guard.as_mut() else {
                return Err(anyhow!("MCP server \"{}\" is closed", self.name));
            };
            stdin
                .write_all(payload.as_bytes())
                .await
                .map_err(|e| anyhow!("MCP write error: {e}"))?;
            let _ = stdin.flush().await;
            Ok(())
        })
        .await;

        match write_res {
            Err(_) => {
                self.pending.lock().await.remove(&id);
                return Err(anyhow!("MCP {} stdin timeout on {method}", self.name));
            }
            Ok(Err(e)) => {
                self.pending.lock().await.remove(&id);
                return Err(e);
            }
            Ok(Ok(())) => {}
        }

        match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!("MCP \"{}\" channel closed", self.name)),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(anyhow!("MCP {} timeout on {method}", self.name))
            }
        }
    }

    async fn notify(&self, method: &str, params: Value) {
        let payload = format!(
            "{}\n",
            json!({ "jsonrpc": "2.0", "method": method, "params": params })
        );
        let mut guard = self.stdin.lock().await;
        if let Some(stdin) = guard.as_mut() {
            let _ = stdin.write_all(payload.as_bytes()).await;
            let _ = stdin.flush().await;
        }
    }

    pub async fn call_tool(&self, tool_name: &str, args: &Value) -> String {
        let res = match self
            .request(
                "tools/call",
                json!({ "name": tool_name, "arguments": args }),
            )
            .await
        {
            Ok(v) => v,
            Err(e) => return format!("ERROR: {e}"),
        };

        let mut parts = Vec::new();
        if let Some(arr) = res.get("content").and_then(|v| v.as_array()) {
            for block in arr {
                let kind = block.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if kind == "text" {
                    if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        parts.push(t.to_string());
                        continue;
                    }
                } else if kind == "resource" {
                    if let Some(t) = block
                        .get("resource")
                        .and_then(|r| r.get("text"))
                        .and_then(|v| v.as_str())
                    {
                        parts.push(t.to_string());
                        continue;
                    }
                }
                parts.push(block.to_string());
            }
        }
        let text = if parts.is_empty() {
            res.to_string()
        } else {
            parts.join("\n")
        };
        if res.get("isError").and_then(|v| v.as_bool()).unwrap_or(false) {
            format!("ERROR: {text}")
        } else {
            text
        }
    }

    pub fn close(&self) {
        if let Ok(mut guard) = self.stdin.try_lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.child.try_lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.start_kill();
            }
        }
    }
}

struct ServerState {
    name: String,
    connected: bool,
    error: String,
    tools: Vec<String>,
    source: String,
}

struct ToolEntry {
    server_name: String,
    tool_name: String,
    client: Arc<McpServerClient>,
    schema: Value,
}

pub struct StdioMcpManager {
    cwd: PathBuf,
    clients: HashMap<String, Arc<McpServerClient>>,
    tool_map: BTreeMap<String, ToolEntry>,
    states: Vec<ServerState>,
}

impl StdioMcpManager {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            clients: HashMap::new(),
            tool_map: BTreeMap::new(),
            states: Vec::new(),
        }
    }

    pub async fn create(cwd: PathBuf) -> Self {
        let mut mgr = Self::new(cwd);
        mgr.reload().await;
        mgr
    }
}

#[async_trait]
impl McpGatewayPort for StdioMcpManager {
    async fn reload(&mut self) {
        self.close_all();
        let servers = load_mcp_config(&self.cwd);
        if servers.is_empty() {
            return;
        }

        let futs = servers.into_iter().map(|(name, cfg)| async move {
            let res = McpServerClient::connect(name.clone(), &cfg).await;
            (name, cfg, res)
        });
        let results = futures_util::future::join_all(futs).await;

        for (name, cfg, res) in results {
            match res {
                Ok(client) => {
                    let mut tool_names = Vec::new();
                    for t in &client.tools {
                        let Some(tname) = t.get("name").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let qualified = format!("mcp__{}__{}", sanitize_name(&name), sanitize_name(tname));
                        self.tool_map.insert(
                            qualified.clone(),
                            ToolEntry {
                                server_name: name.clone(),
                                tool_name: tname.to_string(),
                                client: client.clone(),
                                schema: t.clone(),
                            },
                        );
                        tool_names.push(qualified);
                    }
                    self.clients.insert(name.clone(), client);
                    self.states.push(ServerState {
                        name,
                        connected: true,
                        error: String::new(),
                        tools: tool_names,
                        source: cfg.source,
                    });
                }
                Err(e) => {
                    self.states.push(ServerState {
                        name,
                        connected: false,
                        error: e.to_string(),
                        tools: Vec::new(),
                        source: cfg.source,
                    });
                }
            }
        }
    }

    fn tool_defs(&self) -> Vec<Value> {
        self.tool_map
            .iter()
            .map(|(qualified, entry)| {
                let desc = entry
                    .schema
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&entry.tool_name);
                let params = entry
                    .schema
                    .get("inputSchema")
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                json!({
                    "type": "function",
                    "function": {
                        "name": qualified,
                        "description": format!("[MCP {}] {desc}", entry.server_name),
                        "parameters": params
                    }
                })
            })
            .collect()
    }

    fn is_mcp_tool(&self, name: &str) -> bool {
        self.tool_map.contains_key(name)
    }

    async fn call_tool(&self, name: &str, args: &Value) -> String {
        match self.tool_map.get(name) {
            Some(entry) => entry.client.call_tool(&entry.tool_name, args).await,
            None => format!("ERROR: unknown MCP tool \"{name}\""),
        }
    }

    fn format_status(&self) -> String {
        if self.states.is_empty() {
            return format!(
                "belum ada server MCP terkonfigurasi\ntambahkan mcpServers di {} atau .ferox/mcp.json",
                config_dir().join("mcp.json").display()
            );
        }
        let mut lines = Vec::new();
        for s in &self.states {
            if s.connected {
                lines.push(format!(
                    "● {} (terhubung, {} tool) — {}",
                    s.name,
                    s.tools.len(),
                    s.source
                ));
                if !s.tools.is_empty() {
                    lines.push(format!("  tools: {}", s.tools.join(", ")));
                }
            } else {
                lines.push(format!("✗ {} (gagal: {}) — {}", s.name, s.error, s.source));
            }
        }
        lines.push("muat ulang: /mcp reload".to_string());
        lines.join("\n")
    }

    fn connected_count(&self) -> usize {
        self.clients.len()
    }

    fn close_all(&mut self) {
        for c in self.clients.values() {
            c.close();
        }
        self.clients.clear();
        self.tool_map.clear();
        self.states.clear();
    }
}
