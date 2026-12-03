use std::process::Stdio;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::config::ServerConfig;

const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "inputSchema", default)]
    pub input_schema: Value,
}

#[derive(Debug, Deserialize)]
struct JsonRpcResponse {
    id: Option<Value>,
    result: Option<Value>,
    error: Option<Value>,
}

pub async fn list_tools(server: &ServerConfig, timeout_secs: u64) -> Result<Vec<ToolInfo>> {
    let dur = Duration::from_secs(timeout_secs);
    match server {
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
                    url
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
    let dur = Duration::from_secs(timeout_secs);
    match server {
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

async fn stdio_exchange(
    command: &str,
    args: &[String],
    env: &std::collections::BTreeMap<String, String>,
    cwd: Option<&std::path::Path>,
    requests: Vec<(u64, &str, Value)>,
) -> Result<Vec<Value>> {
    let mut cmd = Command::new(command);
    cmd.args(args)
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Failed to spawn MCP server command '{}'", command))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("Failed to open stdin for '{}'", command))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("Failed to open stdout for '{}'", command))?;
    let mut reader = BufReader::new(stdout);

    // 1. Initialize handshake
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "mcpdiet", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    write_json_line(&mut stdin, &init_req).await?;
    let _ = read_rpc_response(&mut reader, 1).await?;

    let initialized_notif = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    write_json_line(&mut stdin, &initialized_notif).await?;

    // 2. Execute requested RPC calls sequentially
    let mut results = Vec::with_capacity(requests.len());
    for (id, method, params) in requests {
        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        write_json_line(&mut stdin, &req).await?;
        let res = read_rpc_response(&mut reader, id).await?;
        results.push(res);
    }

    drop(stdin);
    let _ = child.kill().await;
    Ok(results)
}

async fn stdio_list_tools(
    command: &str,
    args: &[String],
    env: &std::collections::BTreeMap<String, String>,
    cwd: Option<&std::path::Path>,
) -> Result<Vec<ToolInfo>> {
    let mut cmd = Command::new(command);
    cmd.args(args)
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Failed to spawn MCP server command '{}'", command))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("Failed to open stdin for '{}'", command))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("Failed to open stdout for '{}'", command))?;
    let mut reader = BufReader::new(stdout);

    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "mcpdiet", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    write_json_line(&mut stdin, &init_req).await?;
    let _ = read_rpc_response(&mut reader, 1).await?;

    write_json_line(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await?;

    let mut all_tools = Vec::new();
    let mut cursor: Option<String> = None;
    let mut next_id = 2u64;

    loop {
        let params = match &cursor {
            Some(c) => json!({ "cursor": c }),
            None => json!({}),
        };
        let req = json!({
            "jsonrpc": "2.0",
            "id": next_id,
            "method": "tools/list",
            "params": params
        });
        write_json_line(&mut stdin, &req).await?;
        let res = read_rpc_response(&mut reader, next_id).await?;
        next_id += 1;

        let page_tools: Vec<ToolInfo> =
            serde_json::from_value(res.get("tools").cloned().unwrap_or_else(|| json!([])))
                .context("Failed to deserialize tools/list response")?;
        all_tools.extend(page_tools);

        cursor = res
            .get("nextCursor")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        if cursor.is_none() || next_id > 50 {
            break;
        }
    }

    drop(stdin);
    let _ = child.kill().await;
    Ok(all_tools)
}

async fn stdio_call_tool(
    command: &str,
    args: &[String],
    env: &std::collections::BTreeMap<String, String>,
    cwd: Option<&std::path::Path>,
    tool_name: &str,
    arguments: Value,
) -> Result<Value> {
    let mut responses = stdio_exchange(
        command,
        args,
        env,
        cwd,
        vec![(
            2,
            "tools/call",
            json!({ "name": tool_name, "arguments": arguments }),
        )],
    )
    .await?;
    responses
        .pop()
        .ok_or_else(|| anyhow!("MCP server returned no response for tools/call"))
}

async fn write_json_line(stdin: &mut tokio::process::ChildStdin, payload: &Value) -> Result<()> {
    let mut line = serde_json::to_string(payload)?;
    line.push('\n');
    stdin.write_all(line.as_bytes()).await?;
    stdin.flush().await?;
    Ok(())
}

async fn read_rpc_response(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    expected_id: u64,
) -> Result<Value> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            bail!(
                "MCP server closed stdout before replying to request id {}",
                expected_id
            );
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || !trimmed.starts_with('{') {
            continue;
        }
        let Ok(resp) = serde_json::from_str::<JsonRpcResponse>(trimmed) else {
            continue;
        };
        let matches_id = resp
            .id
            .as_ref()
            .and_then(Value::as_u64)
            .map(|id| id == expected_id)
            .unwrap_or(false);
        if !matches_id {
            continue;
        }
        if let Some(err) = resp.error {
            bail!("MCP JSON-RPC error: {}", err);
        }
        return Ok(resp.result.unwrap_or(Value::Null));
    }
}

async fn http_post_rpc(
    client: &reqwest::Client,
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
    session_id: Option<&str>,
    body: &Value,
) -> Result<(Option<String>, Value)> {
    let mut req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .json(body);

    for (k, v) in headers {
        req = req.header(k, v);
    }
    if let Some(sid) = session_id {
        req = req.header("Mcp-Session-Id", sid);
    }

    let resp = req
        .send()
        .await
        .with_context(|| format!("HTTP MCP request to {} failed", url))?;
    let status = resp.status();
    let new_sid = resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let text = resp.text().await?;
    if !status.is_success() {
        bail!("HTTP MCP server returned {}: {}", status, text);
    }

    let parsed = parse_json_or_sse(&text)?;
    if let Some(err) = parsed.error {
        bail!("HTTP MCP JSON-RPC error: {}", err);
    }
    Ok((new_sid, parsed.result.unwrap_or(Value::Null)))
}

fn parse_json_or_sse(text: &str) -> Result<JsonRpcResponse> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        return serde_json::from_str(trimmed).context("Failed to parse JSON-RPC HTTP response");
    }
    // Streamable HTTP SSE format: extract last `data: {...}` line
    for line in trimmed.lines().rev() {
        let l = line.trim();
        if let Some(data) = l.strip_prefix("data:") {
            let payload = data.trim();
            if payload.starts_with('{') {
                return serde_json::from_str(payload)
                    .context("Failed to parse SSE JSON-RPC data frame");
            }
        }
    }
    bail!("Unrecognized HTTP MCP response body (expected JSON or SSE data frame)")
}

async fn http_list_tools(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<ToolInfo>> {
    let client = reqwest::Client::new();
    let (sid, _) = http_post_rpc(
        &client,
        url,
        headers,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "mcpdiet", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
    )
    .await?;

    let mut all_tools = Vec::new();
    let mut cursor: Option<String> = None;
    let mut next_id = 2u64;
    loop {
        let params = match &cursor {
            Some(c) => json!({ "cursor": c }),
            None => json!({}),
        };
        let (_, res) = http_post_rpc(
            &client,
            url,
            headers,
            sid.as_deref(),
            &json!({
                "jsonrpc": "2.0",
                "id": next_id,
                "method": "tools/list",
                "params": params
            }),
        )
        .await?;
        next_id += 1;
        let page: Vec<ToolInfo> =
            serde_json::from_value(res.get("tools").cloned().unwrap_or_else(|| json!([])))?;
        all_tools.extend(page);
        cursor = res
            .get("nextCursor")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        if cursor.is_none() || next_id > 50 {
            break;
        }
    }
    Ok(all_tools)
}

async fn http_call_tool(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
    tool_name: &str,
    arguments: Value,
) -> Result<Value> {
    let client = reqwest::Client::new();
    let (sid, _) = http_post_rpc(
        &client,
        url,
        headers,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "mcpdiet", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
    )
    .await?;

    let (_, res) = http_post_rpc(
        &client,
        url,
        headers,
        sid.as_deref(),
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": tool_name, "arguments": arguments }
        }),
    )
    .await?;
    Ok(res)
}
