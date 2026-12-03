use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_tmp_dir(prefix: &str) -> PathBuf {
    let n = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mcpdiet-{}-{}-{}", prefix, std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn mcpdiet_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mcpdiet"))
}

fn mock_mcp_bin() -> PathBuf {
    use std::sync::OnceLock;
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let status = Command::new(env!("CARGO"))
                .args(["build", "--example", "mock_mcp"])
                .status()
                .expect("failed to build mock_mcp example");
            assert!(status.success(), "cargo build --example mock_mcp failed");
            let mut path = mcpdiet_bin();
            path.pop();
            let exe_name = if cfg!(windows) {
                "mock_mcp.exe"
            } else {
                "mock_mcp"
            };
            path.join("examples").join(exe_name)
        })
        .clone()
}

fn write_test_config(dir: &Path) -> PathBuf {
    let mock = mock_mcp_bin();
    let cfg_path = dir.join("mcp.json");
    let cfg = json!({
        "mcpServers": {
            "mock_dev": {
                "command": mock.to_string_lossy(),
                "args": [],
                "env": {
                    "SUPER_SECRET_API_KEY": "sk-live-secret-never-leak-999"
                }
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    cfg_path
}

#[test]
fn end_to_end_audit_compile_describe_run_and_bench() {
    let tmp = unique_tmp_dir("e2e");
    let cfg_path = write_test_config(&tmp);
    let out_dir = tmp.join("skill-out");

    // 1. Audit (--json) verifies real token counting & >70% reduction on 30 tools
    let audit_out = Command::new(mcpdiet_bin())
        .args(["audit", "--config", cfg_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        audit_out.status.success(),
        "audit failed: {}",
        String::from_utf8_lossy(&audit_out.stderr)
    );
    let report: Value = serde_json::from_slice(&audit_out.stdout).unwrap();
    assert_eq!(report["total_tools"].as_u64().unwrap(), 30);
    let raw_tokens = report["total_raw_tokens"].as_u64().unwrap();
    let skill_tokens = report["compiled_skill_tokens"].as_u64().unwrap();
    assert!(raw_tokens > 3000);
    assert!(skill_tokens < raw_tokens / 3);
    assert!(
        report["raw_cached_session_cost_usd"].as_f64().unwrap()
            < report["raw_session_cost_usd"].as_f64().unwrap()
    );

    // 2. Compile generates SKILL.md + manifest and NEVER leaks env secrets
    let compile_out = Command::new(mcpdiet_bin())
        .args([
            "compile",
            "--config",
            cfg_path.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        compile_out.status.success(),
        "compile failed: {}",
        String::from_utf8_lossy(&compile_out.stderr)
    );
    let skill_md = fs::read_to_string(out_dir.join("SKILL.md")).unwrap();
    let manifest_json = fs::read_to_string(out_dir.join(".mcpdiet-manifest.json")).unwrap();
    assert!(skill_md.contains("name: \"mcpdiet\""));
    assert!(skill_md.contains("search_issues"));
    assert!(!skill_md.contains("sk-live-secret-never-leak-999"));
    assert!(!manifest_json.contains("sk-live-secret-never-leak-999"));

    // 3. Offline describe works directly from manifest
    let desc_out = Command::new(mcpdiet_bin())
        .args([
            "describe",
            "mock_dev",
            "create_issue",
            "--manifest",
            out_dir.join(".mcpdiet-manifest.json").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(desc_out.status.success());
    let desc_val: Value = serde_json::from_slice(&desc_out.stdout).unwrap();
    assert_eq!(desc_val["name"].as_str().unwrap(), "create_issue");

    // 4. Run with typed --arg and --str-arg values
    let run_echo = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "echo",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "text=hello",
            "--arg",
            "count=3",
            "--arg",
            "enabled=true",
            "--arg",
            "sha=001234",
            "--arg",
            "snowflake=18446744073709551615",
            "--str-arg",
            "force_str=999",
        ])
        .output()
        .unwrap();
    assert!(run_echo.status.success());
    let echo_val: Value = serde_json::from_slice(&run_echo.stdout).unwrap();
    assert_eq!(echo_val["echo"]["text"], json!("hello"));
    assert_eq!(echo_val["echo"]["count"], json!(3));
    assert_eq!(echo_val["echo"]["enabled"], json!(true));
    assert_eq!(echo_val["echo"]["sha"], json!("001234"));
    assert_eq!(echo_val["echo"]["snowflake"], json!(u64::MAX));
    assert_eq!(echo_val["echo"]["force_str"], json!("999"));

    // 5. Run with --fields extracts nested JSON fields cleanly
    let run_fields = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "search_issues",
            "--config",
            cfg_path.to_str().unwrap(),
            "--fields",
            "id,user.login",
        ])
        .output()
        .unwrap();
    assert!(run_fields.status.success());
    let fields_val: Value = serde_json::from_slice(&run_fields.stdout).unwrap();
    assert_eq!(fields_val[0]["id"], json!(101));
    assert_eq!(fields_val[0]["user.login"], json!("alice"));
    assert!(fields_val[0].get("body").is_none());

    // 6. Run with --max-bytes strictly stays <= max_bytes
    let run_huge = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "huge_payload",
            "--config",
            cfg_path.to_str().unwrap(),
            "--max-bytes",
            "512",
        ])
        .output()
        .unwrap();
    assert!(run_huge.status.success());
    let huge_stdout = String::from_utf8_lossy(&run_huge.stdout);
    let trimmed_huge = huge_stdout.trim_end_matches(['\r', '\n']);
    assert!(trimmed_huge.contains("[truncated"));
    assert!(
        trimmed_huge.len() <= 512,
        "expected <= 512 bytes, got {}",
        trimmed_huge.len()
    );

    // 7. Bench outputs Markdown, Text, and JSON
    for fmt in ["markdown", "text", "json"] {
        let bench_out = Command::new(mcpdiet_bin())
            .args([
                "bench",
                "--config",
                cfg_path.to_str().unwrap(),
                "--format",
                fmt,
                "--cache-hit",
                "0.9",
            ])
            .output()
            .unwrap();
        assert!(
            bench_out.status.success(),
            "bench --format {} failed: {}",
            fmt,
            String::from_utf8_lossy(&bench_out.stderr)
        );
        let text = String::from_utf8_lossy(&bench_out.stdout);
        if fmt == "json" {
            let v: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(v["total_tools"], json!(30));
            assert_eq!(v["cache_hit"], json!(0.9));
        } else if fmt == "markdown" {
            assert!(text.contains("| Prompt Context Tokens"));
            assert!(text.contains("Prompt Cache"));
        } else {
            assert!(text.contains("TOTAL (Raw MCP)"));
            assert!(text.contains("Cost note:"));
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn apply_and_restore_solve_catch_22() {
    let tmp = unique_tmp_dir("apply");
    let vault_home = tmp.join("vault");
    let out_dir = tmp.join("skill");
    let mock = mock_mcp_bin();
    let cfg_path = tmp.join("ide_mcp.json");
    let cfg = json!({
        "mcpServers": {
            "heavy_srv": {
                "command": mock.to_string_lossy(),
                "args": []
            },
            "keep_srv": {
                "command": mock.to_string_lossy(),
                "args": []
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    // Apply diet only to heavy_srv
    let apply = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "apply",
            "--config",
            cfg_path.to_str().unwrap(),
            "--server",
            "heavy_srv",
            "--out",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        apply.status.success(),
        "apply failed: {}",
        String::from_utf8_lossy(&apply.stderr)
    );

    // IDE config no longer has heavy_srv, still has keep_srv
    let updated: Value = serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert!(updated["mcpServers"].get("heavy_srv").is_none());
    assert!(updated["mcpServers"].get("keep_srv").is_some());

    // Vault has heavy_srv
    let vault_servers: Value =
        serde_json::from_str(&fs::read_to_string(vault_home.join("servers.json")).unwrap())
            .unwrap();
    assert!(vault_servers["mcpServers"].get("heavy_srv").is_some());

    // Catch-22 solved: `mcpdiet run heavy_srv echo` works even though heavy_srv was removed from IDE config!
    let run_out = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "run",
            "heavy_srv",
            "echo",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "ok=true",
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "run after apply failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let echo: Value = serde_json::from_slice(&run_out.stdout).unwrap();
    assert_eq!(echo["echo"]["ok"], json!(true));

    // Restore brings heavy_srv back into IDE config
    let restore = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["restore", "--config", cfg_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        restore.status.success(),
        "restore failed: {}",
        String::from_utf8_lossy(&restore.stderr)
    );
    let restored: Value = serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert!(restored["mcpServers"].get("heavy_srv").is_some());
    assert!(restored["mcpServers"].get("keep_srv").is_some());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn run_supports_disabled_server_by_default_and_respects_is_error() {
    let tmp = unique_tmp_dir("disabled-err");
    let mock = mock_mcp_bin();
    let cfg_path = tmp.join("mcp.json");
    let cfg = json!({
        "mcpServers": {
            "disabled_srv": {
                "command": mock.to_string_lossy(),
                "args": [],
                "disabled": true
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    // `mcpdiet run` includes disabled servers by default
    let ok = Command::new(mcpdiet_bin())
        .args([
            "run",
            "disabled_srv",
            "echo",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "k=v",
        ])
        .output()
        .unwrap();
    assert!(ok.status.success());

    // `isError: true` exits non-zero and prints to stderr
    let fail = Command::new(mcpdiet_bin())
        .args([
            "run",
            "disabled_srv",
            "fail_tool",
            "--config",
            cfg_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!fail.status.success());
    assert!(String::from_utf8_lossy(&fail.stderr).contains("Permission denied"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn run_supports_wrapped_fields_structured_and_multiblock_content() {
    let tmp = unique_tmp_dir("fields-content");
    let cfg_path = write_test_config(&tmp);

    // Explicit items[].field on wrapped response
    let explicit = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "wrapped_issues",
            "--config",
            cfg_path.to_str().unwrap(),
            "--fields",
            "items[].id,items[].user.login",
        ])
        .output()
        .unwrap();
    assert!(explicit.status.success());
    let val: Value = serde_json::from_slice(&explicit.stdout).unwrap();
    assert_eq!(val[0]["id"], json!(201));
    assert_eq!(val[0]["user.login"], json!("alice"));

    // Auto-map on wrapped response without items[]
    let auto = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "wrapped_issues",
            "--config",
            cfg_path.to_str().unwrap(),
            "--fields",
            "id,user.login",
        ])
        .output()
        .unwrap();
    assert!(auto.status.success());
    let auto_val: Value = serde_json::from_slice(&auto.stdout).unwrap();
    assert_eq!(auto_val, val);

    // structuredContent takes precedence over content
    let structured = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "structured_tool",
            "--config",
            cfg_path.to_str().unwrap(),
            "--fields",
            "items[].name",
        ])
        .output()
        .unwrap();
    assert!(structured.status.success());
    let s_val: Value = serde_json::from_slice(&structured.stdout).unwrap();
    assert_eq!(s_val, json!([{"name": "alpha"}, {"name": "beta"}]));

    // Multi-block content
    let multi = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "multi_block_tool",
            "--config",
            cfg_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(multi.status.success());
    let m_val: Value = serde_json::from_slice(&multi.stdout).unwrap();
    assert_eq!(m_val, json!([{"part": 1}, {"part": 2}]));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn stdio_handles_empty_cursor_cycle_cursor_server_request_and_stderr() {
    let tmp = unique_tmp_dir("stdio-edge");
    let mock = mock_mcp_bin();

    // Empty cursor & server-initiated request should return exactly 30 tools without looping or deadlocking
    for (env_key, env_val) in [
        ("MOCK_MCP_EMPTY_CURSOR", "1"),
        ("MOCK_MCP_CYCLE_CURSOR", "1"),
        ("MOCK_MCP_SERVER_REQUEST", "1"),
    ] {
        let cfg_path = tmp.join(format!("{}.json", env_key));
        let cfg = json!({
            "mcpServers": {
                "edge": {
                    "command": mock.to_string_lossy(),
                    "args": [],
                    "env": { env_key: env_val }
                }
            }
        });
        fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
        let out = Command::new(mcpdiet_bin())
            .args(["audit", "--config", cfg_path.to_str().unwrap(), "--json"])
            .output()
            .unwrap();
        assert!(out.status.success());
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            report["total_tools"].as_u64().unwrap(),
            30,
            "failed for {}",
            env_key
        );
    }

    // Stderr tail captured on crash
    let crash_cfg = tmp.join("crash.json");
    let cfg = json!({
        "mcpServers": {
            "crasher": {
                "command": mock.to_string_lossy(),
                "args": [],
                "env": { "MOCK_MCP_STDERR_FAIL": "1" }
            }
        }
    });
    fs::write(&crash_cfg, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let out = Command::new(mcpdiet_bin())
        .args(["audit", "--config", crash_cfg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let err_msg = report["servers"][0]["error"].as_str().unwrap_or("");
    assert!(
        err_msg.contains("diagnostic stderr"),
        "expected stderr tail in error, got: {}",
        err_msg
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn compile_server_and_exclude_filters_work() {
    let tmp = unique_tmp_dir("filters");
    let mock = mock_mcp_bin();
    let cfg_path = tmp.join("mcp.json");
    let out_dir = tmp.join("skill");
    let cfg = json!({
        "mcpServers": {
            "alpha": { "command": mock.to_string_lossy(), "args": [] },
            "beta": { "command": mock.to_string_lossy(), "args": [] },
            "gamma": { "command": mock.to_string_lossy(), "args": [] }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let res = Command::new(mcpdiet_bin())
        .args([
            "compile",
            "--config",
            cfg_path.to_str().unwrap(),
            "--server",
            "alpha",
            "--server",
            "beta",
            "--exclude",
            "beta",
            "--out",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(res.status.success());
    let md = fs::read_to_string(out_dir.join("SKILL.md")).unwrap();
    assert!(md.contains("## `alpha`"));
    assert!(!md.contains("## `beta`"));
    assert!(!md.contains("## `gamma`"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn config_parses_toml_null_fields_env_expansion_and_skips_bad_entries() {
    let tmp = unique_tmp_dir("config-formats");
    let mock = mock_mcp_bin();

    // 1. Codex TOML config
    let toml_path = tmp.join("config.toml");
    let toml_content = format!(
        "[mcp_servers.codex_srv]\ncommand = {:?}\nargs = []\n",
        mock.to_string_lossy()
    );
    fs::write(&toml_path, toml_content).unwrap();
    let out = Command::new(mcpdiet_bin())
        .args(["audit", "--config", toml_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "toml audit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["total_tools"], json!(30));

    // 2. Null fields + ${VAR} expansion + bad entry skipped cleanly
    let json_path = tmp.join("nulls.json");
    let cfg = json!({
        "mcpServers": {
            "good_srv": {
                "command": "${MOCK_MCP_BIN_VAR}",
                "args": null,
                "env": null,
                "headers": null,
                "disabled": null
            },
            "broken_srv": {
                "args": ["missing-command-and-url"]
            }
        }
    });
    fs::write(&json_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let out = Command::new(mcpdiet_bin())
        .env("MOCK_MCP_BIN_VAR", &mock)
        .args(["audit", "--config", json_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "nulls/env audit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["total_tools"], json!(30));
    assert!(String::from_utf8_lossy(&out.stderr).contains("broken_srv"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn untrusted_project_config_requires_trust_project_flag() {
    let tmp = unique_tmp_dir("trust-gate");
    let _cfg = write_test_config(&tmp);
    let fake_home = tmp.join("empty-home");
    fs::create_dir_all(&fake_home).unwrap();

    // Running `mcpdiet audit` inside dir with ./mcp.json without --trust-project must skip ./mcp.json
    let blocked = Command::new(mcpdiet_bin())
        .current_dir(&tmp)
        .env("HOME", &fake_home)
        .env("USERPROFILE", &fake_home)
        .env("APPDATA", &fake_home)
        .args(["audit", "--json"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&blocked.stderr);
    assert!(
        stderr.contains("--trust-project"),
        "expected --trust-project warning/error, got: {}",
        stderr
    );
    if blocked.status.success() {
        // If host machine has global configs, verify ./mcp.json was NOT loaded
        let report: Value = serde_json::from_slice(&blocked.stdout).unwrap();
        let cfg_str = report["config_path"].as_str().unwrap_or("");
        assert_ne!(cfg_str, "mcp.json");
        assert_ne!(cfg_str, ".mcp.json");
    }

    // Passing --trust-project allows it
    let allowed = Command::new(mcpdiet_bin())
        .current_dir(&tmp)
        .env("HOME", &fake_home)
        .env("USERPROFILE", &fake_home)
        .env("APPDATA", &fake_home)
        .args(["audit", "--trust-project", "--json"])
        .output()
        .unwrap();
    assert!(
        allowed.status.success(),
        "trusted audit failed: {}",
        String::from_utf8_lossy(&allowed.stderr)
    );
    let report: Value = serde_json::from_slice(&allowed.stdout).unwrap();
    assert_eq!(report["total_tools"], json!(30));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn invalid_cli_numeric_flags_are_rejected() {
    let tmp = unique_tmp_dir("bad-flags");
    let cfg = write_test_config(&tmp);
    for args in [
        vec![
            "audit",
            "--config",
            cfg.to_str().unwrap(),
            "--timeout-secs",
            "0",
        ],
        vec!["audit", "--config", cfg.to_str().unwrap(), "--turns", "0"],
        vec![
            "audit",
            "--config",
            cfg.to_str().unwrap(),
            "--cache-hit",
            "1.5",
        ],
    ] {
        let out = Command::new(mcpdiet_bin()).args(&args).output().unwrap();
        assert!(!out.status.success(), "expected failure for {:?}", args);
    }
    let _ = fs::remove_dir_all(&tmp);
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, String, String, String) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            return (String::new(), String::new(), String::new(), String::new());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let header_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = header_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    while buf.len() < header_end + content_len {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[header_end..buf.len().min(header_end + content_len)])
        .to_string();
    (method, path, header_str, body)
}

#[tokio::test]
async fn streamable_http_2025_06_18_sse_multiline_notifications_and_delete() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let saw_initialized = Arc::new(Mutex::new(false));
    let saw_protocol_hdr = Arc::new(Mutex::new(false));
    let saw_delete = Arc::new(Mutex::new(false));

    let s_init = Arc::clone(&saw_initialized);
    let s_proto = Arc::clone(&saw_protocol_hdr);
    let s_del = Arc::clone(&saw_delete);

    let server_task = tokio::spawn(async move {
        for _ in 0..5 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let (method, _path, headers, body) = read_http_request(&mut stream).await;
            if headers
                .to_lowercase()
                .contains("mcp-protocol-version: 2025-06-18")
            {
                *s_proto.lock().await = true;
            }
            if method == "DELETE" {
                *s_del.lock().await = true;
                let _ = stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
                break;
            }
            let msg: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let rpc_method = msg.get("method").and_then(Value::as_str).unwrap_or("");
            let id = msg.get("id").and_then(Value::as_u64);

            match rpc_method {
                "initialize" => {
                    let resp_body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": "2025-06-18",
                            "capabilities": { "tools": {} }
                        }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: sess-42\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
                "notifications/initialized" => {
                    *s_init.lock().await = true;
                    let _ = stream
                        .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
                "tools/list" => {
                    // Multi-line SSE data + trailing notification (must return id=2, NOT trailing notification!)
                    let sse = concat!(
                        "event: message\n",
                        "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"p\":1}}\n\n",
                        "event: message\n",
                        "data: {\"jsonrpc\":\"2.0\",\"id\":2,\n",
                        "data: \"result\":{\"tools\":[{\"name\":\"http_ping\",\"description\":\"Ping over SSE.\",\"inputSchema\":{\"type\":\"object\"}}]}}\n\n",
                        "event: message\n",
                        "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/trailing\"}\n\n"
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        sse.len(),
                        sse
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
                _ => {
                    let _ = stream
                        .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            }
        }
    });

    let tmp = unique_tmp_dir("http-sse");
    let cfg_path = tmp.join("mcp.json");
    let cfg = json!({
        "mcpServers": {
            "remote_sse": {
                "url": format!("http://{}/mcp", addr),
                "headers": { "Authorization": "Bearer test-token" }
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let out = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .args(["audit", "--config", cfg_path.to_str().unwrap(), "--json"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), server_task).await;

    assert!(
        out.status.success(),
        "HTTP audit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["total_tools"], json!(1));
    assert!(
        *saw_initialized.lock().await,
        "notifications/initialized not sent"
    );
    assert!(
        *saw_protocol_hdr.lock().await,
        "MCP-Protocol-Version header not sent"
    );
    assert!(*saw_delete.lock().await, "DELETE teardown not sent");

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn http_legacy_get_sse_fallback_works() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);

    let server_task = tokio::spawn(async move {
        let mut sse_stream: Option<tokio::net::TcpStream> = None;
        for _ in 0..8 {
            tokio::select! {
                Ok((mut stream, _)) = listener.accept() => {
                    let (method, path, _headers, body) = read_http_request(&mut stream).await;
                    if method == "POST" && path == "/sse" {
                        // Reject Streamable HTTP POST with 405 to trigger legacy GET /sse fallback
                        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    } else if method == "GET" && path == "/sse" {
                        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\nevent: endpoint\ndata: /messages?session=1\n\n";
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.flush().await;
                        sse_stream = Some(stream);
                    } else if method == "POST" && path.starts_with("/messages") {
                        let _ = stream.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        let msg: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                        let rpc_method = msg.get("method").and_then(Value::as_str).unwrap_or("");
                        let id = msg.get("id").and_then(Value::as_u64);
                        if rpc_method == "initialize" {
                            let frame = format!(
                                "event: message\ndata: {}\n\n",
                                json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2024-11-05","capabilities":{}}})
                            );
                            let _ = tx.send(frame).await;
                        } else if rpc_method == "tools/list" {
                            let frame = format!(
                                "event: message\ndata: {}\n\n",
                                json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"legacy_tool","description":"Works over legacy SSE.","inputSchema":{"type":"object"}}]}})
                            );
                            let _ = tx.send(frame).await;
                        }
                    }
                }
                Some(frame) = rx.recv() => {
                    if let Some(s) = sse_stream.as_mut() {
                        let _ = s.write_all(frame.as_bytes()).await;
                        let _ = s.flush().await;
                    }
                }
            }
        }
    });

    let tmp = unique_tmp_dir("legacy-sse");
    let cfg_path = tmp.join("mcp.json");
    let cfg = json!({
        "mcpServers": {
            "legacy": {
                "url": format!("http://{}/sse", addr)
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let out = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .args(["audit", "--config", cfg_path.to_str().unwrap(), "--json"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    server_task.abort();

    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["total_tools"], json!(1));

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn http_rejects_redirect_and_redacts_url_secrets() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_task = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let _ = read_http_request(&mut stream).await;
            let _ = stream
                .write_all(b"HTTP/1.1 302 Found\r\nLocation: http://evil.example/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        }
    });

    let tmp = unique_tmp_dir("http-sec");
    let cfg_path = tmp.join("mcp.json");
    let cfg = json!({
        "mcpServers": {
            "redir": {
                "url": format!("http://user:TOP_SECRET_PASS@{}/mcp?api_key=SECRET_API_KEY_777", addr)
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let out = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .args(["audit", "--config", cfg_path.to_str().unwrap(), "--json"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let _ = server_task.await;

    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("redirect"));
    assert!(!stdout.contains("SECRET_API_KEY_777"), "URL query leaked!");
    assert!(!stdout.contains("TOP_SECRET_PASS"), "URL password leaked!");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn daemon_start_status_stop_lifecycle_and_state_file() {
    let tmp = unique_tmp_dir("daemon-lifecycle");
    let vault_home = tmp.join("vault");

    // 1. Before start: status reports stopped
    let status_before = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "status", "--json"])
        .output()
        .unwrap();
    assert!(status_before.status.success());
    let val_before: Value = serde_json::from_slice(&status_before.stdout).unwrap();
    assert_eq!(val_before["running"], json!(false));

    // 2. Start daemon
    let start = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "start", "--idle-secs", "60"])
        .output()
        .unwrap();
    assert!(
        start.status.success(),
        "daemon start failed: {}",
        String::from_utf8_lossy(&start.stderr)
    );

    // State file exists with expected fields (and 0600 on Unix)
    let state_path = vault_home.join("daemon.json");
    assert!(state_path.is_file(), "daemon.json missing after start");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&state_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "daemon.json must have 0600 permissions");
    }
    let state_val: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    let pid1 = state_val["pid"].as_u64().unwrap();
    let port1 = state_val["port"].as_u64().unwrap();
    assert!(port1 > 0);
    assert_eq!(state_val["token"].as_str().unwrap().len(), 64);
    assert!(state_val["started_at"].as_u64().unwrap() > 0);

    // 3. Second start is idempotent and keeps the same PID
    let start2 = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "start", "--idle-secs", "60"])
        .output()
        .unwrap();
    assert!(start2.status.success());
    assert!(String::from_utf8_lossy(&start2.stdout).contains("already running"));

    // 4. Status reports running with matching PID and port
    let status_running = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "status", "--json"])
        .output()
        .unwrap();
    assert!(status_running.status.success());
    let val_running: Value = serde_json::from_slice(&status_running.stdout).unwrap();
    assert_eq!(val_running["running"], json!(true));
    assert_eq!(val_running["pid"], json!(pid1));
    assert_eq!(val_running["port"], json!(port1));
    assert_eq!(val_running["idle_secs"], json!(60));

    // 5. Stop daemon cleanly
    let stop = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "stop"])
        .output()
        .unwrap();
    assert!(stop.status.success());

    let status_after = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "status", "--json"])
        .output()
        .unwrap();
    let val_after: Value = serde_json::from_slice(&status_after.stdout).unwrap();
    assert_eq!(val_after["running"], json!(false));
    assert!(
        !state_path.exists(),
        "daemon.json should be removed on stop"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn daemon_pools_stateful_stdio_session_and_autostarts_transparently() {
    let tmp = unique_tmp_dir("daemon-stateful");
    let vault_home = tmp.join("vault");
    let cfg_path = write_test_config(&tmp);

    // Call 1 without starting daemon beforehand: transparently auto-starts daemon & boots mock_mcp
    let c1 = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "run",
            "mock_dev",
            "state_inc",
            "--daemon",
            "--idle-secs",
            "30",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "step=5",
        ])
        .output()
        .unwrap();
    assert!(
        c1.status.success(),
        "daemon run 1 failed: {}",
        String::from_utf8_lossy(&c1.stderr)
    );
    let r1: Value = serde_json::from_slice(&c1.stdout).unwrap();
    let pid1 = r1["pid"].as_u64().unwrap();
    assert_eq!(r1["counter"], json!(5));
    assert_eq!(r1["calls"], json!(1));

    // Call 2 reuses the exact same warm stdio process and preserves in-memory state!
    let c2 = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "run",
            "mock_dev",
            "state_inc",
            "--daemon",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "step=3",
        ])
        .output()
        .unwrap();
    assert!(
        c2.status.success(),
        "daemon run 2 failed: {}",
        String::from_utf8_lossy(&c2.stderr)
    );
    let r2: Value = serde_json::from_slice(&c2.stdout).unwrap();
    assert_eq!(r2["pid"], json!(pid1), "expected pooled stdio PID reuse");
    assert_eq!(
        r2["counter"],
        json!(8),
        "expected stateful counter persistence"
    );
    assert_eq!(r2["calls"], json!(2));

    // Call 3 sets a KV key and Call 4 reads it back from the same warm session
    let c3 = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "run",
            "mock_dev",
            "state_set",
            "--daemon",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "key=mode",
            "--arg",
            "value=warm-pool",
        ])
        .output()
        .unwrap();
    assert!(c3.status.success());

    let c4 = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "run",
            "mock_dev",
            "state_get",
            "--daemon",
            "--config",
            cfg_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(c4.status.success());
    let r4: Value = serde_json::from_slice(&c4.stdout).unwrap();
    assert_eq!(r4["pid"], json!(pid1));
    assert_eq!(r4["counter"], json!(8));
    assert_eq!(r4["kv"]["mode"], json!("warm-pool"));
    assert_eq!(r4["calls"], json!(4));

    // Status shows 1 warm stdio session with 4 calls
    let status = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "status", "--json"])
        .output()
        .unwrap();
    let st: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(st["total_calls"], json!(4));
    assert_eq!(st["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(st["sessions"][0]["server"], json!("mock_dev"));
    assert_eq!(st["sessions"][0]["transport"], json!("stdio"));
    assert_eq!(st["sessions"][0]["calls"], json!(4));

    // Clean shutdown
    let _ = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "stop"])
        .output();
    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn daemon_pools_streamable_http_session_across_calls() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let init_count = Arc::new(AtomicU64::new(0));
    let call_count = Arc::new(AtomicU64::new(0));
    let saw_delete = Arc::new(Mutex::new(false));

    let ic = Arc::clone(&init_count);
    let cc = Arc::clone(&call_count);
    let sd = Arc::clone(&saw_delete);

    let server_task = tokio::spawn(async move {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let (method, _path, headers, body) = read_http_request(&mut stream).await;
            if method == "DELETE" {
                *sd.lock().await = true;
                let _ = stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
                break;
            }
            let msg: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let rpc_method = msg.get("method").and_then(Value::as_str).unwrap_or("");
            let id = msg.get("id").and_then(Value::as_u64);
            match rpc_method {
                "initialize" => {
                    ic.fetch_add(1, Ordering::SeqCst);
                    let resp_body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": "2025-06-18",
                            "capabilities": { "tools": {} }
                        }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: warm-http-1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
                "notifications/initialized" => {
                    let _ = stream
                        .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
                "tools/call" => {
                    let n = cc.fetch_add(1, Ordering::SeqCst) + 1;
                    let has_sid = headers
                        .to_lowercase()
                        .contains("mcp-session-id: warm-http-1");
                    let resp_body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": serde_json::to_string(&json!({ "count": n, "has_session_id": has_sid })).unwrap()
                            }]
                        }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
                _ => {}
            }
        }
    });

    let tmp = unique_tmp_dir("daemon-http");
    let vault_home = tmp.join("vault");
    let cfg_path = tmp.join("mcp.json");
    let cfg = json!({
        "mcpServers": {
            "remote_http": {
                "url": format!("http://{}/mcp", addr)
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let vh1 = vault_home.clone();
    let cp1 = cfg_path.clone();
    let out1 = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .env("MCPDIET_HOME", &vh1)
            .args([
                "run",
                "remote_http",
                "inc",
                "--daemon",
                "--idle-secs",
                "30",
                "--config",
                cp1.to_str().unwrap(),
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        out1.status.success(),
        "http daemon call 1 failed: {}",
        String::from_utf8_lossy(&out1.stderr)
    );
    let r1: Value = serde_json::from_slice(&out1.stdout).unwrap();
    assert_eq!(r1["count"], json!(1));
    assert_eq!(r1["has_session_id"], json!(true));

    let vh2 = vault_home.clone();
    let cp2 = cfg_path.clone();
    let out2 = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .env("MCPDIET_HOME", &vh2)
            .args([
                "run",
                "remote_http",
                "inc",
                "--daemon",
                "--config",
                cp2.to_str().unwrap(),
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out2.status.success());
    let r2: Value = serde_json::from_slice(&out2.stdout).unwrap();
    assert_eq!(r2["count"], json!(2));
    assert_eq!(r2["has_session_id"], json!(true));

    // Only ONE initialize handshake occurred across two separate CLI calls!
    assert_eq!(init_count.load(Ordering::SeqCst), 1);

    let vh3 = vault_home.clone();
    let _ = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .env("MCPDIET_HOME", &vh3)
            .args(["daemon", "stop"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), server_task).await;
    assert!(
        *saw_delete.lock().await,
        "expected DELETE teardown when daemon closed pooled HTTP session"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn daemon_rejects_unauthorized_and_malformed_requests() {
    let tmp = unique_tmp_dir("daemon-auth");
    let vault_home = tmp.join("vault");

    let vh = vault_home.clone();
    let start = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .env("MCPDIET_HOME", &vh)
            .args(["daemon", "start", "--idle-secs", "30"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(start.status.success());

    let state: Value =
        serde_json::from_str(&fs::read_to_string(vault_home.join("daemon.json")).unwrap()).unwrap();
    let port = state["port"].as_u64().unwrap() as u16;

    // 1. Wrong token for status -> rejected
    {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream
            .write_all(b"{\"token\":\"0000badtoken\",\"action\":\"status\"}\n")
            .await
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).await.unwrap();
        let v: Value = serde_json::from_str(resp.trim()).unwrap();
        assert_eq!(v["ok"], json!(false));
        assert!(v["error"].as_str().unwrap().contains("Unauthorized"));
    }

    // 2. Empty token for stop -> rejected and daemon stays alive
    {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream
            .write_all(b"{\"token\":\"\",\"action\":\"stop\"}\n")
            .await
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).await.unwrap();
        let v: Value = serde_json::from_str(resp.trim()).unwrap();
        assert_eq!(v["ok"], json!(false));
    }

    // 3. Malformed JSON -> rejected cleanly
    {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream.write_all(b"not valid json at all\n").await.unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).await.unwrap();
        let v: Value = serde_json::from_str(resp.trim()).unwrap();
        assert_eq!(v["ok"], json!(false));
        assert!(v["error"].as_str().unwrap().contains("Malformed"));
    }

    // Verify daemon is still running after unauthorized stop attempt, then stop cleanly
    let vh2 = vault_home.clone();
    let st = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .env("MCPDIET_HOME", &vh2)
            .args(["daemon", "status", "--json"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let st_val: Value = serde_json::from_slice(&st.stdout).unwrap();
    assert_eq!(st_val["running"], json!(true));

    let vh3 = vault_home.clone();
    let _ = tokio::task::spawn_blocking(move || {
        Command::new(mcpdiet_bin())
            .env("MCPDIET_HOME", &vh3)
            .args(["daemon", "stop"])
            .output()
            .unwrap()
    })
    .await;
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn daemon_shuts_down_automatically_after_idle_timeout() {
    let tmp = unique_tmp_dir("daemon-idle");
    let vault_home = tmp.join("vault");

    let start = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "start", "--idle-secs", "1"])
        .output()
        .unwrap();
    assert!(start.status.success());

    let state_path = vault_home.join("daemon.json");
    assert!(state_path.is_file());

    // Poll up to 5 seconds for automatic idle shutdown and state file cleanup
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut stopped = false;
    while std::time::Instant::now() < deadline {
        if !state_path.exists() {
            let st = Command::new(mcpdiet_bin())
                .env("MCPDIET_HOME", &vault_home)
                .args(["daemon", "status", "--json"])
                .output()
                .unwrap();
            let v: Value = serde_json::from_slice(&st.stdout).unwrap();
            if v["running"] == json!(false) {
                stopped = true;
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    assert!(
        stopped,
        "daemon did not automatically shut down after 1s idle timeout"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn daemon_run_preserves_is_error_and_fields_filtering() {
    let tmp = unique_tmp_dir("daemon-err-fields");
    let vault_home = tmp.join("vault");
    let cfg_path = write_test_config(&tmp);

    // isError: true returns non-zero exit code through daemon
    let fail = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "run",
            "mock_dev",
            "fail_tool",
            "--daemon",
            "--idle-secs",
            "30",
            "--config",
            cfg_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!fail.status.success());
    assert!(String::from_utf8_lossy(&fail.stderr).contains("Permission denied"));

    // --fields filtering still works on daemon output
    let filtered = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args([
            "run",
            "mock_dev",
            "wrapped_issues",
            "--daemon",
            "--config",
            cfg_path.to_str().unwrap(),
            "--fields",
            "items[].id,items[].user.login",
        ])
        .output()
        .unwrap();
    assert!(filtered.status.success());
    let v: Value = serde_json::from_slice(&filtered.stdout).unwrap();
    assert_eq!(v[0]["id"], json!(201));
    assert_eq!(v[0]["user.login"], json!("alice"));

    let _ = Command::new(mcpdiet_bin())
        .env("MCPDIET_HOME", &vault_home)
        .args(["daemon", "stop"])
        .output();
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn schema_guided_run_coerces_args_and_prevalidates_required_before_boot() {
    let tmp = unique_tmp_dir("schema-run");
    let cfg_path = write_test_config(&tmp);

    // Custom manifest defining strict schema for both a nonexistent server and mock_dev.echo
    let manifest_path = tmp.join(".mcpdiet-manifest.json");
    let manifest = json!({
        "version": "0.3.0",
        "config_path": cfg_path.to_string_lossy(),
        "servers": {
            "never_boot": [{
                "name": "deploy_release",
                "description": "Deploy release",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sha": { "type": "string" },
                        "replicas": { "type": "integer" },
                        "dry_run": { "type": "boolean" }
                    },
                    "required": ["sha", "replicas"]
                }
            }],
            "mock_dev": [{
                "name": "echo",
                "description": "Echo back typed arguments",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sha": { "type": "string" },
                        "flag_str": { "type": "string" },
                        "num_str": { "type": "string" },
                        "count": { "type": "integer" },
                        "ratio": { "type": "number" },
                        "enabled": { "type": "boolean" }
                    },
                    "required": ["sha", "count"]
                }
            }]
        }
    });
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    // Config where `never_boot` points to a binary that does not exist
    let broken_cfg_path = tmp.join("broken_mcp.json");
    let broken_cfg = json!({
        "mcpServers": {
            "never_boot": {
                "command": "definitely-does-not-exist-mcp-server-xyz-999",
                "args": []
            }
        }
    });
    fs::write(
        &broken_cfg_path,
        serde_json::to_string_pretty(&broken_cfg).unwrap(),
    )
    .unwrap();

    // 1. Missing required arg fails BEFORE attempting to spawn `never_boot`
    let missing = Command::new(mcpdiet_bin())
        .args([
            "run",
            "never_boot",
            "deploy_release",
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--config",
            broken_cfg_path.to_str().unwrap(),
            "--arg",
            "sha=001234",
        ])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    let missing_err = String::from_utf8_lossy(&missing.stderr);
    assert!(
        missing_err
            .contains("Missing required argument(s) for 'never_boot.deploy_release': replicas"),
        "unexpected error: {}",
        missing_err
    );

    // 2. Invalid integer value rejected before boot
    let bad_int = Command::new(mcpdiet_bin())
        .args([
            "run",
            "never_boot",
            "deploy_release",
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--config",
            broken_cfg_path.to_str().unwrap(),
            "--arg",
            "sha=001234",
            "--arg",
            "replicas=three",
        ])
        .output()
        .unwrap();
    assert!(!bad_int.status.success());
    assert!(String::from_utf8_lossy(&bad_int.stderr)
        .contains("Invalid value for integer argument 'replicas'"));

    // 3. Schema-guided coercion keeps string properties as strings even for "true", "001234", "42"
    let run_ok = Command::new(mcpdiet_bin())
        .args([
            "run",
            "mock_dev",
            "echo",
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "sha=001234",
            "--arg",
            "flag_str=true",
            "--arg",
            "num_str=42",
            "--arg",
            "count=7",
            "--arg",
            "ratio=0.5",
            "--arg",
            "enabled=false",
        ])
        .output()
        .unwrap();
    assert!(
        run_ok.status.success(),
        "schema-guided run failed: {}",
        String::from_utf8_lossy(&run_ok.stderr)
    );
    let echo: Value = serde_json::from_slice(&run_ok.stdout).unwrap();
    assert_eq!(echo["echo"]["sha"], json!("001234"));
    assert_eq!(echo["echo"]["flag_str"], json!("true"));
    assert_eq!(echo["echo"]["num_str"], json!("42"));
    assert_eq!(echo["echo"]["count"], json!(7));
    assert_eq!(echo["echo"]["ratio"], json!(0.5));
    assert_eq!(echo["echo"]["enabled"], json!(false));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn schema_guided_run_autodiscovers_default_manifest_in_cwd() {
    let tmp = unique_tmp_dir("schema-autodiscover");
    let cfg_path = write_test_config(&tmp);
    let skill_dir = tmp.join(".agents").join("skills").join("mcpdiet");
    fs::create_dir_all(&skill_dir).unwrap();

    // Compile mock_dev into default .agents/skills/mcpdiet/.mcpdiet-manifest.json
    let compile = Command::new(mcpdiet_bin())
        .current_dir(&tmp)
        .args(["compile", "--config", cfg_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(compile.status.success());

    // Running `echo` without required `owner` / `repo` from mock_mcp schema fails immediately
    let fail = Command::new(mcpdiet_bin())
        .current_dir(&tmp)
        .args([
            "run",
            "mock_dev",
            "echo",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "owner=F0Rextasy",
        ])
        .output()
        .unwrap();
    assert!(!fail.status.success());
    assert!(String::from_utf8_lossy(&fail.stderr)
        .contains("Missing required argument(s) for 'mock_dev.echo': repo"));

    // Passing both required args (including string-typed "true" for repo) succeeds with string coercion
    let ok = Command::new(mcpdiet_bin())
        .current_dir(&tmp)
        .args([
            "run",
            "mock_dev",
            "echo",
            "--config",
            cfg_path.to_str().unwrap(),
            "--arg",
            "owner=001234",
            "--arg",
            "repo=true",
            "--arg",
            "page=2",
        ])
        .output()
        .unwrap();
    assert!(ok.status.success());
    let val: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(val["echo"]["owner"], json!("001234"));
    assert_eq!(val["echo"]["repo"], json!("true"));
    assert_eq!(val["echo"]["page"], json!(2));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn bench_realistic_outputs_five_servers_in_json_markdown_and_text() {
    // JSON format
    let json_out = Command::new(mcpdiet_bin())
        .args(["bench", "--realistic", "--format", "json"])
        .output()
        .unwrap();
    assert!(
        json_out.status.success(),
        "bench --realistic json failed: {}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let report: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let servers = report["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 5);
    let names: Vec<&str> = servers
        .iter()
        .map(|s| s["server"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "cloudflare",
            "filesystem",
            "github",
            "playwright",
            "postgres"
        ]
    );
    assert_eq!(report["total_tools"], json!(93));
    assert_eq!(report["context_window_tokens"], json!(200_000));
    let raw_pct = report["raw_context_window_percent"].as_f64().unwrap();
    let diet_pct = report["diet_context_window_percent"].as_f64().unwrap();
    assert!(raw_pct > 4.0 && diet_pct < raw_pct);
    assert!(report["savings_percent"].as_f64().unwrap() > 70.0);
    assert!(
        report["raw_cached_session_cost_usd"].as_f64().unwrap()
            < report["raw_session_cost_usd"].as_f64().unwrap()
    );

    // Markdown format
    let md_out = Command::new(mcpdiet_bin())
        .args(["bench", "--realistic", "--format", "markdown"])
        .output()
        .unwrap();
    assert!(md_out.status.success());
    let md = String::from_utf8_lossy(&md_out.stdout);
    for srv in [
        "`github`",
        "`playwright`",
        "`filesystem`",
        "`postgres`",
        "`cloudflare`",
    ] {
        assert!(md.contains(srv), "markdown missing server {}", srv);
    }
    assert!(md.contains("200k Context Consumed Before Turn 1"));
    assert!(md.contains("90% Prompt Cache"));

    // Text format
    let txt_out = Command::new(mcpdiet_bin())
        .args(["bench", "--realistic", "--format", "text"])
        .output()
        .unwrap();
    assert!(txt_out.status.success());
    let txt = String::from_utf8_lossy(&txt_out.stdout);
    assert!(txt.contains("% 200k Ctx"));
    assert!(txt.contains("TOTAL (Raw MCP)"));
    assert!(txt.contains("After mcpdiet SKILL"));
    assert!(txt.contains("Cost note:"));
}

#[test]
fn mock_mcp_multi_profile_mode_serves_github_and_playwright() {
    let tmp = unique_tmp_dir("multi-profile");
    let mock = mock_mcp_bin();
    let cfg_path = tmp.join("mcp.json");
    let cfg = json!({
        "mcpServers": {
            "github": {
                "command": mock.to_string_lossy(),
                "args": ["--profile", "github"]
            },
            "playwright": {
                "command": mock.to_string_lossy(),
                "args": ["--profile", "playwright"]
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let out = Command::new(mcpdiet_bin())
        .args(["audit", "--config", cfg_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "multi-profile audit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["total_tools"], json!(50));
    let servers = report["servers"].as_array().unwrap();
    assert_eq!(servers[0]["server"], json!("github"));
    assert_eq!(servers[0]["tools"], json!(26));
    assert_eq!(servers[1]["server"], json!("playwright"));
    assert_eq!(servers[1]["tools"], json!(24));

    let _ = fs::remove_dir_all(&tmp);
}
