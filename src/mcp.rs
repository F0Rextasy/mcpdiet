use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::time::timeout;
use url::Url;

use crate::config::ServerConfig;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
const MAX_STDERR_TAIL_BYTES: usize = 4096;
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024; // 16 MiB
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024; // 16 MiB
const MAX_PAGINATION_PAGES: usize = 100;

static HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn shared_http_client() -> Result<&'static reqwest::Client> {
    if let Some(c) = HTTP_CLIENT.get() {
        return Ok(c);
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("mcpdiet/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Failed to initialize HTTP client")?;
    let _ = HTTP_CLIENT.set(client);
    HTTP_CLIENT
        .get()
        .ok_or_else(|| anyhow!("Failed to access shared HTTP client"))
}

/// Strip userinfo, query parameters, and fragments from a URL before logging or returning errors.
pub fn sanitize_url_for_log(raw: &str) -> String {
    if let Ok(mut parsed) = Url::parse(raw) {
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.to_string();
    }
    // Fallback for unparseable URLs
    let without_query = raw.split(['?', '#']).next().unwrap_or(raw);
    if let Some((scheme, rest)) = without_query.split_once("://") {
        if let Some((_, after_at)) = rest.split_once('@') {
            return format!("{}://{}", scheme, after_at);
        }
    }
    without_query.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "inputSchema", default)]
    pub input_schema: Value,
}

#[derive(Debug, Deserialize)]
struct JsonRpcMessage {
    id: Option<Value>,
    method: Option<String>,
    result: Option<Value>,
    error: Option<Value>,
}

pub async fn list_tools(server: &ServerConfig, timeout_secs: u64) -> Result<Vec<ToolInfo>> {
    let resolved = server.resolve_runtime();
    let dur = Duration::from_secs(timeout_secs);
    match &resolved {
        ServerConfig::Stdio {
            command,
            args,
            env,
            cwd,
        } => timeout(dur, stdio_list_tools(command, args, env, cwd.as_deref()))
            .await
            .map_err(|_| {
                anyhow!(
                    "Timed out after {}s listing tools from '{}'",
                    timeout_secs,
                    command
                )
            })?,
        ServerConfig::Http { url, headers } => timeout(dur, http_list_tools(url, headers))
            .await
            .map_err(|_| {
                anyhow!(
                    "Timed out after {}s listing tools from {}",
                    timeout_secs,
                    sanitize_url_for_log(url)
                )
            })?,
    }
}

pub async fn call_tool(
    server: &ServerConfig,
    tool_name: &str,
    arguments: Value,
    timeout_secs: u64,
) -> Result<Value> {
    let resolved = server.resolve_runtime();
    let dur = Duration::from_secs(timeout_secs);
    match &resolved {
        ServerConfig::Stdio {
            command,
            args,
            env,
            cwd,
        } => timeout(
            dur,
            stdio_call_tool(command, args, env, cwd.as_deref(), tool_name, arguments),
        )
        .await
        .map_err(|_| {
            anyhow!(
                "Timed out after {}s calling tool '{}'",
                timeout_secs,
                tool_name
            )
        })?,
        ServerConfig::Http { url, headers } => {
            timeout(dur, http_call_tool(url, headers, tool_name, arguments))
                .await
                .map_err(|_| {
                    anyhow!(
                        "Timed out after {}s calling tool '{}'",
                        timeout_secs,
                        tool_name
                    )
                })?
        }
    }
}

// ============================================================================
// Stdio Transport (Windows PATH/PATHEXT + StdioSession)
// ============================================================================

fn build_stdio_command(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
) -> Result<Command> {
    #[cfg(windows)]
    let mut cmd = {
        if command.contains(['\r', '\n', '\0']) {
            bail!("Refusing to spawn command containing CR/LF/NUL characters");
        }
        for arg in args {
            if arg.contains(['\r', '\n', '\0']) {
                bail!("Refusing to spawn command with argument containing CR/LF/NUL characters");
            }
        }
        let resolved = resolve_windows_command(command);
        let is_batch = resolved
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
            .unwrap_or(false);

        if is_batch {
            let mut c = Command::new("cmd.exe");
            c.arg("/d").arg("/s").arg("/c").arg(&resolved).args(args);
            c
        } else {
            let mut c = Command::new(&resolved);
            c.args(args);
            c
        }
    };

    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new(command);
        c.args(args);
        c
    };

    cmd.envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    Ok(cmd)
}

#[cfg(windows)]
fn resolve_windows_command(command: &str) -> std::path::PathBuf {
    use std::path::PathBuf;

    let pathext_raw =
        std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    let exts: Vec<String> = pathext_raw
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('.') {
                s.to_string()
            } else {
                format!(".{}", s)
            }
        })
        .collect();

    let raw_path = PathBuf::from(command);
    let has_sep = command.contains('\\') || command.contains('/');

    if has_sep {
        if raw_path.is_file() {
            return raw_path;
        }
        if raw_path.extension().is_none() {
            for ext in &exts {
                let candidate = PathBuf::from(format!("{}{}", command, ext));
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
        return raw_path;
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        let has_ext = raw_path.extension().is_some();
        for dir in std::env::split_paths(&path_var) {
            if has_ext {
                let candidate = dir.join(command);
                if candidate.is_file() {
                    return candidate;
                }
            } else {
                for ext in &exts {
                    let candidate = dir.join(format!("{}{}", command, ext));
                    if candidate.is_file() {
                        return candidate;
                    }
                }
                let exact = dir.join(command);
                if exact.is_file() {
                    return exact;
                }
            }
        }
    }

    raw_path
}

struct StdioSession {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<Vec<u8>>>,
    next_id: u64,
}

impl StdioSession {
    async fn connect(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&Path>,
    ) -> Result<Self> {
        let mut cmd = build_stdio_command(command, args, env, cwd)?;
        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn MCP server command '{}'", command))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("Failed to open stdin for '{}'", command))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("Failed to open stdout for '{}'", command))?;
        let stderr = child.stderr.take();

        let stderr_tail = Arc::new(Mutex::new(Vec::new()));
        if let Some(mut err_stream) = stderr {
            let tail_ref = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut chunk = [0u8; 1024];
                loop {
                    match err_stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut buf) = tail_ref.lock() {
                                buf.extend_from_slice(&chunk[..n]);
                                if buf.len() > MAX_STDERR_TAIL_BYTES {
                                    let drain = buf.len() - MAX_STDERR_TAIL_BYTES;
                                    buf.drain(..drain);
                                }
                            }
                        }
                    }
                }
            });
        }

        let mut session = Self {
            child,
            stdin,
            reader: BufReader::new(stdout),
            stderr_tail,
            next_id: 1,
        };

        // 1. Initialize handshake
        let _ = session
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "mcpdiet", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;

        // 2. Send notifications/initialized
        session.notify("notifications/initialized", None).await?;

        Ok(session)
    }

    fn stderr_context(&self) -> String {
        let raw = self
            .stderr_tail
            .lock()
            .map(|b| String::from_utf8_lossy(&b).trim().to_string())
            .unwrap_or_default();
        if raw.is_empty() {
            String::new()
        } else {
            format!(" (stderr: {})", raw)
        }
    }

    async fn write_json_line(&mut self, payload: &Value) -> Result<()> {
        let mut line = serde_json::to_string(payload)?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn notify(&mut self, method: &str, params: Option<Value>) -> Result<()> {
        let payload = match params {
            Some(p) => json!({ "jsonrpc": "2.0", "method": method, "params": p }),
            None => json!({ "jsonrpc": "2.0", "method": method }),
        };
        self.write_json_line(&payload).await
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;

        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        self.write_json_line(&req).await.with_context(|| {
            format!(
                "Failed to write JSON-RPC request '{}'{}",
                method,
                self.stderr_context()
            )
        })?;

        self.read_rpc_response(id).await
    }

    async fn read_rpc_response(&mut self, expected_id: u64) -> Result<Value> {
        let mut raw_line = Vec::new();
        loop {
            raw_line.clear();
            let n = read_bounded_line(&mut self.reader, &mut raw_line, MAX_LINE_BYTES).await?;
            if n == 0 {
                bail!(
                    "MCP server closed stdout before replying to request id {}{}",
                    expected_id,
                    self.stderr_context()
                );
            }
            let text = String::from_utf8_lossy(&raw_line);
            let trimmed = text.trim();
            if trimmed.is_empty() || !trimmed.starts_with('{') {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<JsonRpcMessage>(trimmed) else {
                continue;
            };

            // Server-initiated request (has both `method` and `id`): reply -32601 so server never deadlocks
            if msg.method.is_some() {
                if let Some(req_id) = msg.id {
                    let err_reply = json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": {
                            "code": -32601,
                            "message": "Method not found"
                        }
                    });
                    let _ = self.write_json_line(&err_reply).await;
                }
                continue;
            }

            let matches_id = msg
                .id
                .as_ref()
                .and_then(Value::as_u64)
                .map(|id| id == expected_id)
                .unwrap_or(false);
            if !matches_id {
                continue;
            }
            if let Some(err) = msg.error {
                bail!("MCP JSON-RPC error: {}{}", err, self.stderr_context());
            }
            return Ok(msg.result.unwrap_or(Value::Null));
        }
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn close(mut self) {
        drop(self.stdin);
        let _ = self.child.kill().await;
    }
}

async fn read_bounded_line(
    reader: &mut BufReader<ChildStdout>,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if total + take > max_bytes {
                bail!(
                    "MCP stdio response exceeded maximum size limit ({} bytes)",
                    max_bytes
                );
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(total + take);
        }
        let len = available.len();
        if total + len > max_bytes {
            bail!(
                "MCP stdio response exceeded maximum size limit ({} bytes)",
                max_bytes
            );
        }
        buf.extend_from_slice(available);
        reader.consume(len);
        total += len;
    }
}

async fn stdio_list_tools(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
) -> Result<Vec<ToolInfo>> {
    let mut session = StdioSession::connect(command, args, env, cwd).await?;
    let mut all_tools = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut cursor: Option<String> = None;
    let mut seen_cursors: HashSet<String> = HashSet::new();

    for _ in 0..MAX_PAGINATION_PAGES {
        let params = match &cursor {
            Some(c) => json!({ "cursor": c }),
            None => json!({}),
        };
        let res = session.request("tools/list", params).await?;
        let page_tools: Vec<ToolInfo> =
            serde_json::from_value(res.get("tools").cloned().unwrap_or_else(|| json!([])))
                .context("Failed to deserialize tools/list response")?;
        for t in page_tools {
            if seen_names.insert(t.name.clone()) {
                all_tools.push(t);
            }
        }

        cursor = extract_next_cursor(&res, &mut seen_cursors);
        if cursor.is_none() {
            break;
        }
    }

    session.close().await;
    Ok(all_tools)
}

async fn stdio_call_tool(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: Option<&Path>,
    tool_name: &str,
    arguments: Value,
) -> Result<Value> {
    let mut session = StdioSession::connect(command, args, env, cwd).await?;
    let res = session
        .request(
            "tools/call",
            json!({ "name": tool_name, "arguments": arguments }),
        )
        .await;
    session.close().await;
    res
}

fn extract_next_cursor(res: &Value, seen: &mut HashSet<String>) -> Option<String> {
    let next = res
        .get("nextCursor")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if !seen.insert(next.to_string()) {
        return None;
    }
    Some(next.to_string())
}

// ============================================================================
// Streamable HTTP (2025-06-18) + Legacy GET /sse Transport
// ============================================================================

struct HttpSession {
    client: &'static reqwest::Client,
    url: String,
    headers: BTreeMap<String, String>,
    session_id: Option<String>,
    protocol_version: String,
    next_id: u64,
}

impl HttpSession {
    async fn connect(url: &str, headers: &BTreeMap<String, String>) -> Result<Self> {
        let client = shared_http_client()?;
        let mut session = Self {
            client,
            url: url.to_string(),
            headers: headers.clone(),
            session_id: None,
            protocol_version: PROTOCOL_VERSION.to_string(),
            next_id: 1,
        };

        let init_res = session
            .post_rpc(
                1,
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "mcpdiet", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        session.next_id = 2;

        if let Some(ver) = init_res
            .get("protocolVersion")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
        {
            session.protocol_version = ver.to_string();
        }

        // Send notifications/initialized (required by 2025-06-18 Streamable HTTP servers)
        session
            .post_notification("notifications/initialized")
            .await?;

        Ok(session)
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.post_rpc(id, method, params).await
    }

    async fn post_notification(&self, method: &str) -> Result<()> {
        let body = json!({ "jsonrpc": "2.0", "method": method });
        let mut req = self
            .client
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .header("MCP-Protocol-Version", &self.protocol_version)
            .json(&body);

        for (k, v) in &self.headers {
            req = req.header(k, v);
        }
        if let Some(sid) = &self.session_id {
            req = req.header("Mcp-Session-Id", sid);
        }

        let resp = req.send().await.with_context(|| {
            format!(
                "HTTP MCP notification '{}' to {} failed",
                method,
                sanitize_url_for_log(&self.url)
            )
        })?;
        let status = resp.status();
        if status.is_redirection() {
            bail!(
                "HTTP MCP server {} attempted redirect ({}); redirects are disabled for security",
                sanitize_url_for_log(&self.url),
                status
            );
        }
        // Accept 200, 202, 204 for notifications
        if !status.is_success() {
            let err_body = read_bounded_http_text(resp, 4096).await.unwrap_or_default();
            bail!(
                "HTTP MCP server {} rejected '{}' with {}: {}",
                sanitize_url_for_log(&self.url),
                method,
                status,
                err_body
            );
        }
        Ok(())
    }

    async fn post_rpc(&mut self, expected_id: u64, method: &str, params: Value) -> Result<Value> {
        let body = json!({
            "jsonrpc": "2.0",
            "id": expected_id,
            "method": method,
            "params": params
        });

        let mut req = self
            .client
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .header("MCP-Protocol-Version", &self.protocol_version)
            .json(&body);

        for (k, v) in &self.headers {
            req = req.header(k, v);
        }
        if let Some(sid) = &self.session_id {
            req = req.header("Mcp-Session-Id", sid);
        }

        let resp = req.send().await.with_context(|| {
            format!(
                "HTTP MCP request '{}' to {} failed",
                method,
                sanitize_url_for_log(&self.url)
            )
        })?;

        let status = resp.status();
        if status.is_redirection() {
            bail!(
                "HTTP MCP server {} attempted redirect ({}); redirects are disabled for security",
                sanitize_url_for_log(&self.url),
                status
            );
        }

        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
        {
            self.session_id = Some(sid.to_string());
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();

        if !status.is_success() {
            let err_body = read_bounded_http_text(resp, 4096).await.unwrap_or_default();
            bail!(
                "HTTP MCP server {} returned {}: {}",
                sanitize_url_for_log(&self.url),
                status,
                err_body
            );
        }

        if content_type.contains("text/event-stream") {
            let parsed = read_sse_rpc_response(resp, expected_id).await?;
            if let Some(err) = parsed.error {
                bail!("HTTP MCP JSON-RPC error: {}", err);
            }
            return Ok(parsed.result.unwrap_or(Value::Null));
        }

        let text = read_bounded_http_text(resp, MAX_HTTP_BODY_BYTES).await?;
        let parsed = parse_json_or_sse_matching(&text, expected_id)?;
        if let Some(err) = parsed.error {
            bail!("HTTP MCP JSON-RPC error: {}", err);
        }
        Ok(parsed.result.unwrap_or(Value::Null))
    }

    async fn close(self) {
        if let Some(sid) = self.session_id {
            let mut req = self
                .client
                .delete(&self.url)
                .header("Mcp-Session-Id", sid)
                .header("MCP-Protocol-Version", &self.protocol_version);
            for (k, v) in &self.headers {
                req = req.header(k, v);
            }
            let _ = timeout(Duration::from_secs(2), req.send()).await;
        }
    }
}

async fn read_bounded_http_text(mut resp: reqwest::Response, max_bytes: usize) -> Result<String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if buf.len() + chunk.len() > max_bytes {
            bail!(
                "HTTP MCP response exceeded maximum size limit ({} bytes)",
                max_bytes
            );
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Stream an SSE HTTP response incrementally and return as soon as a JSON-RPC message
/// matching `expected_id` arrives (supporting multi-line `data:` and ignoring notifications).
async fn read_sse_rpc_response(
    mut resp: reqwest::Response,
    expected_id: u64,
) -> Result<JsonRpcMessage> {
    let mut raw_buf = Vec::new();
    let mut total_bytes = 0usize;
    let mut data_lines: Vec<String> = Vec::new();

    while let Some(chunk) = resp.chunk().await? {
        total_bytes += chunk.len();
        if total_bytes > MAX_HTTP_BODY_BYTES {
            bail!(
                "SSE HTTP MCP stream exceeded maximum size limit ({} bytes)",
                MAX_HTTP_BODY_BYTES
            );
        }
        raw_buf.extend_from_slice(&chunk);

        while let Some(nl_pos) = raw_buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = raw_buf.drain(..=nl_pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            let line = line.trim_end_matches(['\r', '\n']);

            if line.is_empty() {
                if let Some(matched) = flush_sse_event(&mut data_lines, expected_id) {
                    return Ok(matched);
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("data:") {
                let payload = rest.strip_prefix(' ').unwrap_or(rest);
                data_lines.push(payload.to_string());
            }
        }
    }

    // Handle trailing partial line without newline
    if !raw_buf.is_empty() {
        let line = String::from_utf8_lossy(&raw_buf);
        let line = line.trim_end_matches(['\r', '\n']);
        if let Some(rest) = line.strip_prefix("data:") {
            let payload = rest.strip_prefix(' ').unwrap_or(rest);
            data_lines.push(payload.to_string());
        }
    }
    if let Some(matched) = flush_sse_event(&mut data_lines, expected_id) {
        return Ok(matched);
    }

    bail!(
        "SSE stream ended without a JSON-RPC response matching id {}",
        expected_id
    )
}

fn flush_sse_event(data_lines: &mut Vec<String>, expected_id: u64) -> Option<JsonRpcMessage> {
    if data_lines.is_empty() {
        return None;
    }
    let combined = data_lines.join("\n");
    data_lines.clear();
    let trimmed = combined.trim();
    if trimmed.is_empty() {
        return None;
    }
    let msg: JsonRpcMessage = serde_json::from_str(trimmed).ok()?;
    let matches = msg
        .id
        .as_ref()
        .and_then(Value::as_u64)
        .map(|id| id == expected_id)
        .unwrap_or(false);
    if matches {
        Some(msg)
    } else {
        None
    }
}

fn parse_json_or_sse_matching(text: &str, expected_id: u64) -> Result<JsonRpcMessage> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        return serde_json::from_str(trimmed).context("Failed to parse JSON-RPC HTTP response");
    }
    // Parse SSE frames with multi-line `data:` support and match `expected_id`
    let mut data_lines = Vec::new();
    for raw_line in trimmed.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            if let Some(matched) = flush_sse_event(&mut data_lines, expected_id) {
                return Ok(matched);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            let payload = rest.strip_prefix(' ').unwrap_or(rest);
            data_lines.push(payload.to_string());
        }
    }
    if let Some(matched) = flush_sse_event(&mut data_lines, expected_id) {
        return Ok(matched);
    }
    bail!(
        "Unrecognized HTTP MCP response body (expected JSON or SSE frame matching id {})",
        expected_id
    )
}

fn should_try_legacy_sse(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("returned 404")
        || msg.contains("returned 405")
        || msg.contains("returned 400")
        || msg.contains("returned 501")
}

/// Legacy MCP HTTP+SSE transport fallback (`GET /sse` -> `event: endpoint` -> POST requests).
struct LegacySseSession {
    client: &'static reqwest::Client,
    post_url: String,
    headers: BTreeMap<String, String>,
    sse_resp: reqwest::Response,
    raw_buf: Vec<u8>,
    total_bytes: usize,
    next_id: u64,
}

impl LegacySseSession {
    async fn connect(sse_url: &str, headers: &BTreeMap<String, String>) -> Result<Self> {
        let client = shared_http_client()?;
        let mut req = client.get(sse_url).header("Accept", "text/event-stream");
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("Legacy SSE GET {} failed", sanitize_url_for_log(sse_url)))?;
        let status = resp.status();
        if status.is_redirection() {
            bail!(
                "Legacy SSE server {} attempted redirect ({}); redirects are disabled",
                sanitize_url_for_log(sse_url),
                status
            );
        }
        if !status.is_success() {
            bail!(
                "Legacy SSE server {} returned {}",
                sanitize_url_for_log(sse_url),
                status
            );
        }

        let mut session = Self {
            client,
            post_url: String::new(),
            headers: headers.clone(),
            sse_resp: resp,
            raw_buf: Vec::new(),
            total_bytes: 0,
            next_id: 1,
        };

        // Wait for `event: endpoint`
        let endpoint_raw = session.read_endpoint_event().await?;
        let base = Url::parse(sse_url)
            .with_context(|| format!("Invalid SSE URL {}", sanitize_url_for_log(sse_url)))?;
        let resolved = base
            .join(endpoint_raw.trim())
            .with_context(|| "Failed to resolve legacy SSE endpoint URL")?;
        session.post_url = resolved.to_string();

        // Handshake: initialize + notifications/initialized
        let _ = session
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "mcpdiet", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        session
            .post_notification("notifications/initialized")
            .await?;

        Ok(session)
    }

    async fn read_next_sse_event(&mut self) -> Result<(Option<String>, String)> {
        let mut event_name: Option<String> = None;
        let mut data_lines: Vec<String> = Vec::new();

        loop {
            while let Some(nl_pos) = self.raw_buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = self.raw_buf.drain(..=nl_pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                let line = line.trim_end_matches(['\r', '\n']);

                if line.is_empty() {
                    if !data_lines.is_empty() {
                        return Ok((event_name.take(), data_lines.join("\n")));
                    }
                    event_name = None;
                    continue;
                }
                if let Some(ev) = line.strip_prefix("event:") {
                    event_name = Some(ev.trim().to_string());
                } else if let Some(rest) = line.strip_prefix("data:") {
                    let payload = rest.strip_prefix(' ').unwrap_or(rest);
                    data_lines.push(payload.to_string());
                }
            }

            match self.sse_resp.chunk().await? {
                Some(chunk) => {
                    self.total_bytes += chunk.len();
                    if self.total_bytes > MAX_HTTP_BODY_BYTES {
                        bail!("Legacy SSE stream exceeded maximum size limit");
                    }
                    self.raw_buf.extend_from_slice(&chunk);
                }
                None => {
                    if !data_lines.is_empty() {
                        return Ok((event_name.take(), data_lines.join("\n")));
                    }
                    bail!("Legacy SSE stream closed unexpectedly");
                }
            }
        }
    }

    async fn read_endpoint_event(&mut self) -> Result<String> {
        loop {
            let (ev, data) = self.read_next_sse_event().await?;
            if ev.as_deref() == Some("endpoint") && !data.trim().is_empty() {
                return Ok(data);
            }
        }
    }

    async fn post_notification(&self, method: &str) -> Result<()> {
        let mut req = self
            .client
            .post(&self.post_url)
            .header("Content-Type", "application/json")
            .json(&json!({ "jsonrpc": "2.0", "method": method }));
        for (k, v) in &self.headers {
            req = req.header(k, v);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            bail!(
                "Legacy SSE endpoint {} rejected '{}' with {}",
                sanitize_url_for_log(&self.post_url),
                method,
                resp.status()
            );
        }
        Ok(())
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;

        let mut req = self
            .client
            .post(&self.post_url)
            .header("Content-Type", "application/json")
            .json(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params
            }));
        for (k, v) in &self.headers {
            req = req.header(k, v);
        }

        let resp = req.send().await?;
        if !resp.status().is_success() {
            bail!(
                "Legacy SSE endpoint {} returned {} for '{}'",
                sanitize_url_for_log(&self.post_url),
                resp.status(),
                method
            );
        }

        // Read matching JSON-RPC response from the open GET /sse stream
        loop {
            let (_, data) = self.read_next_sse_event().await?;
            let Ok(msg) = serde_json::from_str::<JsonRpcMessage>(data.trim()) else {
                continue;
            };
            let matches = msg
                .id
                .as_ref()
                .and_then(Value::as_u64)
                .map(|mid| mid == id)
                .unwrap_or(false);
            if !matches {
                continue;
            }
            if let Some(err) = msg.error {
                bail!("Legacy SSE MCP JSON-RPC error: {}", err);
            }
            return Ok(msg.result.unwrap_or(Value::Null));
        }
    }
}

async fn http_list_tools(url: &str, headers: &BTreeMap<String, String>) -> Result<Vec<ToolInfo>> {
    match HttpSession::connect(url, headers).await {
        Ok(mut session) => {
            let mut all_tools = Vec::new();
            let mut seen_names: HashSet<String> = HashSet::new();
            let mut cursor: Option<String> = None;
            let mut seen_cursors: HashSet<String> = HashSet::new();

            for _ in 0..MAX_PAGINATION_PAGES {
                let params = match &cursor {
                    Some(c) => json!({ "cursor": c }),
                    None => json!({}),
                };
                let res = session.request("tools/list", params).await?;
                let page: Vec<ToolInfo> =
                    serde_json::from_value(res.get("tools").cloned().unwrap_or_else(|| json!([])))?;
                for t in page {
                    if seen_names.insert(t.name.clone()) {
                        all_tools.push(t);
                    }
                }
                cursor = extract_next_cursor(&res, &mut seen_cursors);
                if cursor.is_none() {
                    break;
                }
            }
            session.close().await;
            Ok(all_tools)
        }
        Err(err) if should_try_legacy_sse(&err) => {
            let mut session = LegacySseSession::connect(url, headers).await?;
            let mut all_tools = Vec::new();
            let mut seen_names: HashSet<String> = HashSet::new();
            let mut cursor: Option<String> = None;
            let mut seen_cursors: HashSet<String> = HashSet::new();

            for _ in 0..MAX_PAGINATION_PAGES {
                let params = match &cursor {
                    Some(c) => json!({ "cursor": c }),
                    None => json!({}),
                };
                let res = session.request("tools/list", params).await?;
                let page: Vec<ToolInfo> =
                    serde_json::from_value(res.get("tools").cloned().unwrap_or_else(|| json!([])))?;
                for t in page {
                    if seen_names.insert(t.name.clone()) {
                        all_tools.push(t);
                    }
                }
                cursor = extract_next_cursor(&res, &mut seen_cursors);
                if cursor.is_none() {
                    break;
                }
            }
            Ok(all_tools)
        }
        Err(err) => Err(err),
    }
}

async fn http_call_tool(
    url: &str,
    headers: &BTreeMap<String, String>,
    tool_name: &str,
    arguments: Value,
) -> Result<Value> {
    match HttpSession::connect(url, headers).await {
        Ok(mut session) => {
            let res = session
                .request(
                    "tools/call",
                    json!({ "name": tool_name, "arguments": arguments }),
                )
                .await;
            session.close().await;
            res
        }
        Err(err) if should_try_legacy_sse(&err) => {
            let mut session = LegacySseSession::connect(url, headers).await?;
            session
                .request(
                    "tools/call",
                    json!({ "name": tool_name, "arguments": arguments }),
                )
                .await
        }
        Err(err) => Err(err),
    }
}

/// Persistent warm MCP session pooled by `mcpdiet daemon` across multiple tool calls.
pub struct McpSession(McpSessionInner);

enum McpSessionInner {
    Stdio(Box<StdioSession>),
    Http(HttpSession),
    LegacySse(Box<LegacySseSession>),
}

impl McpSession {
    pub async fn connect(server: &ServerConfig, timeout_secs: u64) -> Result<Self> {
        let resolved = server.resolve_runtime();
        let dur = Duration::from_secs(timeout_secs);
        match &resolved {
            ServerConfig::Stdio {
                command,
                args,
                env,
                cwd,
            } => {
                let sess = timeout(
                    dur,
                    StdioSession::connect(command, args, env, cwd.as_deref()),
                )
                .await
                .map_err(|_| {
                    anyhow!(
                        "Timed out after {}s connecting to stdio MCP server '{}'",
                        timeout_secs,
                        command
                    )
                })??;
                Ok(Self(McpSessionInner::Stdio(Box::new(sess))))
            }
            ServerConfig::Http { url, headers } => {
                let connect_fut = async {
                    match HttpSession::connect(url, headers).await {
                        Ok(s) => Ok(Self(McpSessionInner::Http(s))),
                        Err(err) if should_try_legacy_sse(&err) => {
                            let s = LegacySseSession::connect(url, headers).await?;
                            Ok(Self(McpSessionInner::LegacySse(Box::new(s))))
                        }
                        Err(err) => Err(err),
                    }
                };
                timeout(dur, connect_fut).await.map_err(|_| {
                    anyhow!(
                        "Timed out after {}s connecting to HTTP MCP server {}",
                        timeout_secs,
                        sanitize_url_for_log(url)
                    )
                })?
            }
        }
    }

    pub fn is_alive(&mut self) -> bool {
        match &mut self.0 {
            McpSessionInner::Stdio(s) => s.is_alive(),
            McpSessionInner::Http(_) | McpSessionInner::LegacySse(_) => true,
        }
    }

    pub fn transport_kind(&self) -> &'static str {
        match &self.0 {
            McpSessionInner::Stdio(_) => "stdio",
            McpSessionInner::Http(_) => "streamable-http",
            McpSessionInner::LegacySse(_) => "legacy-sse",
        }
    }

    pub async fn call_tool(
        &mut self,
        tool_name: &str,
        arguments: Value,
        timeout_secs: u64,
    ) -> Result<Value> {
        let dur = Duration::from_secs(timeout_secs);
        let params = json!({ "name": tool_name, "arguments": arguments });
        let fut = async {
            match &mut self.0 {
                McpSessionInner::Stdio(s) => s.request("tools/call", params).await,
                McpSessionInner::Http(s) => s.request("tools/call", params).await,
                McpSessionInner::LegacySse(s) => s.request("tools/call", params).await,
            }
        };
        timeout(dur, fut).await.map_err(|_| {
            anyhow!(
                "Timed out after {}s calling tool '{}'",
                timeout_secs,
                tool_name
            )
        })?
    }

    pub async fn close(self) {
        match self.0 {
            McpSessionInner::Stdio(s) => s.close().await,
            McpSessionInner::Http(s) => s.close().await,
            McpSessionInner::LegacySse(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_urls_by_stripping_userinfo_query_and_fragment() {
        assert_eq!(
            sanitize_url_for_log("https://user:secret@api.example.com:8443/mcp?api_key=123#frag"),
            "https://api.example.com:8443/mcp"
        );
        assert_eq!(
            sanitize_url_for_log("http://127.0.0.1:8080/sse?token=abc"),
            "http://127.0.0.1:8080/sse"
        );
    }

    #[test]
    fn parse_sse_matches_expected_id_and_multiline_data() {
        let sse = concat!(
            "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/log\"}\n\n",
            "data: {\"jsonrpc\":\"2.0\",\"id\":7,\n",
            "data: \"result\":{\"ok\":true}}\n\n",
            "data: {\"jsonrpc\":\"2.0\",\"id\":99,\"result\":{\"wrong\":true}}\n\n"
        );
        let msg = parse_json_or_sse_matching(sse, 7).unwrap();
        assert_eq!(msg.result, Some(json!({"ok": true})));
    }

    #[test]
    fn extract_next_cursor_ignores_empty_and_detects_cycles() {
        let mut seen = HashSet::new();
        assert_eq!(
            extract_next_cursor(&json!({"nextCursor": ""}), &mut seen),
            None
        );
        assert_eq!(
            extract_next_cursor(&json!({"nextCursor": "  "}), &mut seen),
            None
        );
        assert_eq!(
            extract_next_cursor(&json!({"nextCursor": "p2"}), &mut seen),
            Some("p2".to_string())
        );
        // Repeating p2 is detected as a cycle
        assert_eq!(
            extract_next_cursor(&json!({"nextCursor": "p2"}), &mut seen),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_spawn_rejects_crlf_in_command_or_args() {
        let env = BTreeMap::new();
        assert!(build_stdio_command("npx\r\nevil", &[], &env, None).is_err());
        assert!(
            build_stdio_command("npx", &["ok".into(), "bad\ninject".into()], &env, None).is_err()
        );
    }
}
