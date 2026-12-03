use std::collections::BTreeMap;
use std::env;
use std::io::{self, BufRead, Write};

use serde_json::{json, Value};

#[derive(Default)]
struct SessionState {
    counter: i64,
    calls: u64,
    kv: BTreeMap<String, String>,
}

/// Mock MCP stdio server used for integration tests, stateful daemon tests, and local benchmarks.
/// Supports `--profile <default|github|playwright|filesystem|postgres|cloudflare>` or `MOCK_MCP_PROFILE`.
fn main() {
    if env::var("MOCK_MCP_STDERR_FAIL").ok().as_deref() == Some("1") {
        eprintln!("fatal: mock server intentionally crashed with diagnostic stderr");
        std::process::exit(2);
    }

    let profile = parse_profile_arg();
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let empty_cursor = env::var("MOCK_MCP_EMPTY_CURSOR").ok().as_deref() == Some("1");
    let cycle_cursor = env::var("MOCK_MCP_CYCLE_CURSOR").ok().as_deref() == Some("1");
    let send_server_req = env::var("MOCK_MCP_SERVER_REQUEST").ok().as_deref() == Some("1");
    let mut sent_server_req = false;
    let mut state = SessionState::default();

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
                    "serverInfo": {
                        "name": format!("mock-mcp-{}", profile),
                        "version": "0.3.0"
                    }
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
                let mut result = json!({ "tools": build_tools_for_profile(&profile) });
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
                state.calls += 1;
                let result = handle_tool_call(name, &args, &mut state, &profile);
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

fn parse_profile_arg() -> String {
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--profile" {
            if let Some(val) = args.next() {
                return val.to_lowercase();
            }
        } else if let Some(val) = arg.strip_prefix("--profile=") {
            return val.to_lowercase();
        }
    }
    env::var("MOCK_MCP_PROFILE")
        .unwrap_or_else(|_| "default".to_string())
        .to_lowercase()
}

fn handle_tool_call(name: &str, args: &Value, state: &mut SessionState, profile: &str) -> Value {
    let pid = std::process::id();
    match name {
        "echo" => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string(&json!({ "ok": true, "echo": args })).unwrap_or_default()
            }]
        }),
        "state_inc" => {
            let step = args.get("step").and_then(Value::as_i64).unwrap_or(1);
            state.counter += step;
            json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string(&json!({
                        "pid": pid,
                        "counter": state.counter,
                        "calls": state.calls
                    })).unwrap_or_default()
                }]
            })
        }
        "state_get" => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string(&json!({
                    "pid": pid,
                    "counter": state.counter,
                    "calls": state.calls,
                    "kv": state.kv
                })).unwrap_or_default()
            }]
        }),
        "state_set" => {
            let key = args
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let val = args
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            state.kv.insert(key.clone(), val.clone());
            json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string(&json!({
                        "pid": pid,
                        "key": key,
                        "value": val,
                        "calls": state.calls
                    })).unwrap_or_default()
                }]
            })
        }
        "session_info" => json!({
            "content": [{
                "type": "text",
                "text": serde_json::to_string(&json!({
                    "pid": pid,
                    "calls": state.calls,
                    "profile": profile
                })).unwrap_or_default()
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
                "text": serde_json::to_string(&json!({
                    "tool": other,
                    "profile": profile,
                    "pid": pid,
                    "calls": state.calls,
                    "received": args
                })).unwrap_or_default()
            }]
        }),
    }
}

fn build_tools_for_profile(profile: &str) -> Vec<Value> {
    match profile {
        "github" => build_profile_specs(
            &[
                (
                    "create_or_update_file",
                    "Create or update a file in a GitHub repository.",
                ),
                (
                    "search_repositories",
                    "Search GitHub repositories using qualifier syntax.",
                ),
                (
                    "create_repository",
                    "Create a new GitHub repository under your account.",
                ),
                (
                    "get_file_contents",
                    "Get decoded contents of a file or directory from a repository.",
                ),
                (
                    "push_files",
                    "Push multiple files to a GitHub branch in a single atomic commit.",
                ),
                ("create_issue", "Create a new issue in a GitHub repository."),
                (
                    "create_pull_request",
                    "Open a new pull request between head and base branches.",
                ),
                (
                    "fork_repository",
                    "Fork a GitHub repository into an account or organization.",
                ),
                ("create_branch", "Create a new Git branch reference."),
                ("list_commits", "List commits on a branch with pagination."),
                (
                    "list_issues",
                    "List repository issues filtered by state, labels, and sort.",
                ),
                (
                    "update_issue",
                    "Update an existing issue title, state, labels, or milestone.",
                ),
                (
                    "add_issue_comment",
                    "Post a comment on an issue or pull request.",
                ),
                ("search_code", "Search code across GitHub repositories."),
                (
                    "search_issues",
                    "Search issues and pull requests across GitHub.",
                ),
                ("search_users", "Search GitHub users and organizations."),
                ("get_issue", "Get full details for a single GitHub issue."),
                (
                    "get_pull_request",
                    "Get full metadata and diff stats for a pull request.",
                ),
                (
                    "list_pull_requests",
                    "List and filter repository pull requests.",
                ),
                (
                    "create_pull_request_review",
                    "Submit a pull request review with inline comments.",
                ),
                ("merge_pull_request", "Merge an approved pull request."),
                (
                    "get_pull_request_files",
                    "List files changed by a pull request.",
                ),
                (
                    "get_pull_request_status",
                    "Fetch combined commit statuses for a pull request.",
                ),
                (
                    "update_pull_request_branch",
                    "Update a pull request branch with base commits.",
                ),
                (
                    "get_pull_request_comments",
                    "List inline diff comments on a pull request.",
                ),
                (
                    "get_pull_request_reviews",
                    "List submitted reviews for a pull request.",
                ),
            ],
            &["owner", "repo"],
        ),
        "playwright" => build_profile_specs(
            &[
                (
                    "browser_navigate",
                    "Navigate the active browser tab to a URL.",
                ),
                (
                    "browser_navigate_back",
                    "Go back one entry in browser history.",
                ),
                (
                    "browser_navigate_forward",
                    "Go forward one entry in browser history.",
                ),
                (
                    "browser_snapshot",
                    "Capture an accessibility tree snapshot of the current page.",
                ),
                (
                    "browser_click",
                    "Click an element identified by accessibility snapshot ref.",
                ),
                (
                    "browser_type",
                    "Type text into an editable element on the page.",
                ),
                (
                    "browser_hover",
                    "Hover the mouse cursor over a target element.",
                ),
                (
                    "browser_drag",
                    "Drag a source element onto a destination element.",
                ),
                (
                    "browser_select_option",
                    "Select options in a dropdown menu.",
                ),
                (
                    "browser_press_key",
                    "Press a keyboard key or shortcut chord.",
                ),
                (
                    "browser_take_screenshot",
                    "Capture a PNG or JPEG screenshot of the page.",
                ),
                (
                    "browser_evaluate",
                    "Evaluate a JavaScript expression in page context.",
                ),
                (
                    "browser_console_messages",
                    "Return captured browser console messages.",
                ),
                (
                    "browser_network_requests",
                    "Return recorded network requests for the current page.",
                ),
                (
                    "browser_wait_for",
                    "Wait for text appearance, disappearance, or duration.",
                ),
                (
                    "browser_file_upload",
                    "Upload local files to the active file chooser.",
                ),
                (
                    "browser_handle_dialog",
                    "Accept or dismiss a JavaScript alert/confirm/prompt.",
                ),
                (
                    "browser_resize",
                    "Resize the browser viewport to exact CSS pixels.",
                ),
                ("browser_pdf_save", "Save the current page as a PDF file."),
                (
                    "browser_tab_list",
                    "List all open tabs in the browser context.",
                ),
                ("browser_tab_new", "Open a new browser tab."),
                (
                    "browser_tab_select",
                    "Activate an open browser tab by index.",
                ),
                ("browser_tab_close", "Close a browser tab by index."),
                ("browser_close", "Close the active browser session."),
            ],
            &["url"],
        ),
        "filesystem" => build_profile_specs(
            &[
                (
                    "read_file",
                    "Read UTF-8 contents of a file inside allowed workspace roots.",
                ),
                (
                    "read_multiple_files",
                    "Read multiple files concurrently in one call.",
                ),
                (
                    "write_file",
                    "Create or overwrite a file with UTF-8 content.",
                ),
                (
                    "edit_file",
                    "Apply exact text replacements and return a unified diff.",
                ),
                (
                    "create_directory",
                    "Create a directory and any missing parent directories.",
                ),
                (
                    "list_directory",
                    "List files and subdirectories inside a directory.",
                ),
                (
                    "list_directory_with_sizes",
                    "List directory entries with byte sizes.",
                ),
                (
                    "directory_tree",
                    "Return a recursive JSON tree under a root path.",
                ),
                ("move_file", "Move or rename a file or directory."),
                (
                    "search_files",
                    "Recursively search files matching a glob pattern.",
                ),
                (
                    "get_file_info",
                    "Return size, timestamps, and permissions for a path.",
                ),
                (
                    "list_allowed_directories",
                    "List canonical root directories allowed for access.",
                ),
            ],
            &["path"],
        ),
        "postgres" => build_profile_specs(
            &[
                (
                    "execute_sql",
                    "Run a parameterized read-only SQL query against PostgreSQL.",
                ),
                ("list_schemas", "List accessible PostgreSQL schemas."),
                (
                    "list_objects",
                    "List tables, views, sequences, or extensions in a schema.",
                ),
                (
                    "get_object_details",
                    "Inspect columns, constraints, and indexes for a DB object.",
                ),
                (
                    "explain_query",
                    "Run EXPLAIN or EXPLAIN ANALYZE on a SQL statement.",
                ),
                (
                    "analyze_workload_indexes",
                    "Recommend indexes for top pg_stat_statements queries.",
                ),
                (
                    "analyze_query_indexes",
                    "Recommend missing indexes for specific SQL queries.",
                ),
                (
                    "analyze_db_health",
                    "Run PostgreSQL bloat, vacuum, and buffer health checks.",
                ),
                (
                    "get_top_queries",
                    "Return slowest queries from pg_stat_statements.",
                ),
            ],
            &["sql"],
        ),
        "cloudflare" => build_profile_specs(
            &[
                ("accounts_list", "List accessible Cloudflare accounts."),
                (
                    "set_active_account",
                    "Select the active Cloudflare account ID.",
                ),
                ("workers_list", "List deployed Cloudflare Workers scripts."),
                (
                    "workers_get_worker",
                    "Inspect bindings and routes for a Cloudflare Worker.",
                ),
                (
                    "workers_get_worker_code",
                    "Download source code of a deployed Cloudflare Worker.",
                ),
                ("kv_namespaces_list", "List Workers KV namespaces."),
                ("kv_namespace_create", "Create a new Workers KV namespace."),
                (
                    "kv_namespace_get",
                    "Get metadata for a Workers KV namespace.",
                ),
                ("kv_namespace_delete", "Delete a Workers KV namespace."),
                ("r2_buckets_list", "List Cloudflare R2 buckets."),
                ("r2_bucket_create", "Create a new Cloudflare R2 bucket."),
                ("r2_bucket_get", "Get metadata for a Cloudflare R2 bucket."),
                ("r2_bucket_delete", "Delete an empty Cloudflare R2 bucket."),
                ("d1_databases_list", "List Cloudflare D1 SQLite databases."),
                ("d1_database_create", "Create a new Cloudflare D1 database."),
                (
                    "d1_database_get",
                    "Get metadata for a Cloudflare D1 database.",
                ),
                (
                    "d1_database_query",
                    "Execute a SQL query against a Cloudflare D1 database.",
                ),
                (
                    "hyperdrive_configs_list",
                    "List Cloudflare Hyperdrive configurations.",
                ),
                (
                    "hyperdrive_config_get",
                    "Inspect a Cloudflare Hyperdrive configuration.",
                ),
                ("zones_list", "List DNS zones in the Cloudflare account."),
                (
                    "dns_records_list",
                    "List DNS records for a Cloudflare zone.",
                ),
                (
                    "observability_query",
                    "Query Cloudflare Workers observability logs and metrics.",
                ),
            ],
            &["name"],
        ),
        _ => build_mock_tools(),
    }
}

fn build_profile_specs(specs: &[(&str, &str)], required: &[&str]) -> Vec<Value> {
    specs
        .iter()
        .map(|(name, desc)| {
            json!({
                "name": name,
                "description": desc,
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "owner": { "type": "string", "description": "Owner or namespace slug." },
                        "repo": { "type": "string", "description": "Target repository identifier." },
                        "path": { "type": "string", "description": "Target file or resource path." },
                        "url": { "type": "string", "description": "Target URL." },
                        "sql": { "type": "string", "description": "SQL statement." },
                        "name": { "type": "string", "description": "Resource name." },
                        "limit": { "type": "integer", "description": "Maximum results to return." },
                        "dry_run": { "type": "boolean", "description": "Preview without mutating state." }
                    },
                    "required": required
                }
            })
        })
        .collect()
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
