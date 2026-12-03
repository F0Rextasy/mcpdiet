use std::env;
use std::io::{self, BufRead, Write};

use serde_json::{json, Value};

/// Zero-dependency 30-tool mock MCP stdio server used for integration tests and local benchmarks.
fn main() {
    if env::var("MOCK_MCP_STDERR_FAIL").ok().as_deref() == Some("1") {
        eprintln!("fatal: mock server intentionally crashed with diagnostic stderr");
        std::process::exit(2);
    }

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let empty_cursor = env::var("MOCK_MCP_EMPTY_CURSOR").ok().as_deref() == Some("1");
    let cycle_cursor = env::var("MOCK_MCP_CYCLE_CURSOR").ok().as_deref() == Some("1");
    let send_server_req = env::var("MOCK_MCP_SERVER_REQUEST").ok().as_deref() == Some("1");
    let mut sent_server_req = false;

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();

        // Ignore JSON-RPC responses sent back to our server-initiated request
        if method.is_empty() && id.is_some() {
            continue;
        }

        let response = match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "mock-mcp", "version": "0.2.0" }
                }
            })),
            "notifications/initialized" => None,
            "tools/list" => {
                if send_server_req && !sent_server_req {
                    sent_server_req = true;
                    let srv_req = json!({
                        "jsonrpc": "2.0",
                        "id": 999,
                        "method": "roots/list",
                        "params": {}
                    });
                    let _ = writeln!(stdout, "{}", srv_req);
                    let _ = stdout.flush();
                }
                let mut result = json!({ "tools": build_mock_tools() });
                if empty_cursor {
                    result["nextCursor"] = json!("");
                } else if cycle_cursor {
                    result["nextCursor"] = json!("loop-cursor-1");
                }
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": result
                }))
            }
            "tools/call" => {
                let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let result = handle_tool_call(name, &args);
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": result
                }))
            }
            _ => id.map(|req_id| {
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": { "code": -32601, "message": format!("Method not found: {}", method) }
                })
            }),
        };

        if let Some(resp) = response {
            let _ = writeln!(stdout, "{}", resp);
            let _ = stdout.flush();
        }
    }
}

fn handle_tool_call(name: &str, args: &Value) -> Value {
    match name {
        "echo" => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string(&json!({ "ok": true, "echo": args })).unwrap_or_default()
            }]
        }),
        "fail_tool" => json!({
            "isError": true,
            "content": [{
                "type": "text",
                "text": "Permission denied: repository is archived"
            }]
        }),
        "structured_tool" => json!({
            "structuredContent": {
                "status": "ok",
                "count": 42,
                "items": [
                    { "id": 1, "name": "alpha" },
                    { "id": 2, "name": "beta" }
                ]
            },
            "content": [{ "type": "text", "text": "fallback text" }]
        }),
        "multi_block_tool" => json!({
            "content": [
                { "type": "text", "text": "{\"part\":1}" },
                { "type": "text", "text": "{\"part\":2}" }
            ]
        }),
        "wrapped_issues" => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string(&json!({
                    "total_count": 2,
                    "items": [
                        {
                            "id": 201,
                            "title": "Fix Streamable HTTP",
                            "user": { "login": "alice", "avatar_url": "https://example.com/a.png" },
                            "body": "Long body"
                        },
                        {
                            "id": 202,
                            "title": "Add apply/restore",
                            "user": { "login": "bob", "avatar_url": "https://example.com/b.png" },
                            "body": "Second body"
                        }
                    ]
                })).unwrap_or_default()
            }]
        }),
        "search_issues" => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string(&json!([
                    {
                        "id": 101,
                        "title": "Reduce MCP context token bloat",
                        "user": { "login": "alice", "avatar_url": "https://example.com/a.png" },
                        "body": "Long issue body text that wastes context tokens when unfiltered."
                    },
                    {
                        "id": 102,
                        "title": "Add Rust CLI compilation",
                        "user": { "login": "bob", "avatar_url": "https://example.com/b.png" },
                        "body": "Second long issue body."
                    }
                ])).unwrap_or_default()
            }]
        }),
        "huge_payload" => {
            let items: Vec<Value> = (0..250)
                .map(|i| {
                    json!({
                        "id": i,
                        "title": format!("Verbose telemetry event #{}", i),
                        "metadata": "padding_payload_block_0123456789_abcdefghijklmnopqrstuvwxyz"
                    })
                })
                .collect();
            json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string(&items).unwrap_or_default()
                }]
            })
        }
        other => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string(&json!({ "tool": other, "received": args })).unwrap_or_default()
            }]
        }),
    }
}

fn build_mock_tools() -> Vec<Value> {
    let specs = [
        ("echo", "Echo back structured arguments for connectivity testing."),
        ("search_issues", "Search repository issues using GitHub query syntax, labels, assignees, and pagination."),
        ("huge_payload", "Return a large 20 KB JSON telemetry array for output truncation benchmarks."),
        ("create_issue", "Create a new repository issue with title, markdown body, labels, assignees, and milestone."),
        ("update_issue", "Update an existing issue title, state, labels, or milestone."),
        ("list_pull_requests", "List open or closed pull requests with head/base branch filtering and sort order."),
        ("create_pull_request", "Open a new pull request between head and base branches with draft support."),
        ("merge_pull_request", "Merge an approved pull request using merge, squash, or rebase strategy."),
        ("get_pull_request_diff", "Fetch unified diff hunks and changed file statistics for a pull request."),
        ("create_pr_review", "Submit a pull request review comment with line-level diff positions."),
        ("list_workflow_runs", "Inspect GitHub Actions workflow runs filtered by branch, actor, or status."),
        ("get_workflow_logs", "Download and return failed step logs for a GitHub Actions workflow run."),
        ("rerun_workflow", "Trigger a rerun of failed jobs in a GitHub Actions workflow run."),
        ("list_releases", "List published releases, tags, and downloadable release assets."),
        ("create_release", "Create a tagged GitHub release with generated notes and prerelease flags."),
        ("search_code", "Search code across repositories by symbol, path, language, or extension."),
        ("get_file_contents", "Read file or directory contents at a specific git ref or commit SHA."),
        ("create_or_update_file", "Create or modify a single repository file with an explicit commit message."),
        ("list_commits", "List commits on a branch filtered by path, author, and ISO timestamp range."),
        ("compare_commits", "Compare two git refs and return ahead/behind counts and changed file summaries."),
        ("list_branches", "List repository branches and branch protection enforcement status."),
        ("create_branch", "Create a new git branch reference from an existing commit SHA."),
        ("list_deployments", "Query environment deployments and recent deployment statuses."),
        ("list_security_alerts", "Fetch Dependabot and CodeQL code-scanning security alerts."),
        ("run_sql_query", "Execute a read-only parameterized SQL query against the configured PostgreSQL database."),
        ("describe_table", "Inspect database table columns, constraints, foreign keys, and indexes."),
        ("explain_query", "Run EXPLAIN ANALYZE on a SQL statement and return query planner costs."),
        ("navigate_page", "Navigate a headless browser tab to a target URL and wait for network idle."),
        ("capture_screenshot", "Capture a PNG screenshot of the active browser viewport or CSS selector."),
        ("inspect_network", "List recent XHR and fetch network requests with status codes and timings."),
    ];

    specs
        .iter()
        .map(|(name, desc)| {
            json!({
                "name": name,
                "description": format!("{} Supports structured filtering, strict pagination cursors, and deterministic JSON output.", desc),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "owner": { "type": "string", "description": "Repository or workspace owner slug." },
                        "repo": { "type": "string", "description": "Target repository or project identifier." },
                        "query": { "type": "string", "description": "Filter expression or search query string." },
                        "page": { "type": "integer", "description": "1-based pagination page index.", "default": 1 },
                        "per_page": { "type": "integer", "description": "Maximum number of results per page (1-100).", "default": 30 },
                        "include_metadata": { "type": "boolean", "description": "Include verbose audit and timing metadata fields.", "default": false }
                    },
                    "required": ["owner", "repo"]
                }
            })
        })
        .collect()
}
