use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};

fn mcpdiet_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mcpdiet"))
}

fn mock_mcp_bin() -> PathBuf {
    // `cargo test` builds examples when invoked with `--all-targets` or we build it once here.
    let mut path = mcpdiet_bin();
    path.pop(); // target/debug
    let exe_name = if cfg!(windows) {
        "mock_mcp.exe"
    } else {
        "mock_mcp"
    };
    let candidate = path.join("examples").join(exe_name);
    if !candidate.is_file() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "--example", "mock_mcp"])
            .status()
            .expect("failed to build mock_mcp example");
        assert!(status.success(), "cargo build --example mock_mcp failed");
    }
    candidate
}

fn write_test_config(dir: &std::path::Path) -> PathBuf {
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
    let tmp = std::env::temp_dir().join(format!("mcpdiet-it-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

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
    assert!(
        raw_tokens > 3000,
        "expected >3000 raw tokens, got {}",
        raw_tokens
    );
    assert!(
        skill_tokens < raw_tokens / 3,
        "expected >66% savings, got {} -> {}",
        raw_tokens,
        skill_tokens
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
    assert!(skill_md.contains("name: mcpdiet"));
    assert!(skill_md.contains("search_issues"));
    assert!(
        !skill_md.contains("sk-live-secret-never-leak-999"),
        "SECRET LEAKED INTO SKILL.md!"
    );
    assert!(
        !manifest_json.contains("sk-live-secret-never-leak-999"),
        "SECRET LEAKED INTO MANIFEST!"
    );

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
    assert!(desc_val["inputSchema"]["properties"]["owner"].is_object());

    // 4. Run with typed --arg values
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
        ])
        .output()
        .unwrap();
    assert!(run_echo.status.success());
    let echo_val: Value = serde_json::from_slice(&run_echo.stdout).unwrap();
    assert_eq!(echo_val["echo"]["text"], json!("hello"));
    assert_eq!(echo_val["echo"]["count"], json!(3));
    assert_eq!(echo_val["echo"]["enabled"], json!(true));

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

    // 6. Run with --max-bytes truncates 20 KB payload safely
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
    assert!(huge_stdout.contains("[truncated"));
    assert!(huge_stdout.len() < 700);

    // 7. Bench outputs valid Markdown Before/After table
    let bench_out = Command::new(mcpdiet_bin())
        .args([
            "bench",
            "--config",
            cfg_path.to_str().unwrap(),
            "--format",
            "markdown",
        ])
        .output()
        .unwrap();
    assert!(bench_out.status.success());
    let bench_md = String::from_utf8_lossy(&bench_out.stdout);
    assert!(bench_md.contains("| Metric | Raw MCP"));
    assert!(bench_md.contains("Prompt Context Tokens"));

    let _ = fs::remove_dir_all(&tmp);
}
