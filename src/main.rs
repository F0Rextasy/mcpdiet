mod cli;
mod compiler;
mod config;
mod daemon;
mod filter;
mod mcp;
mod profiles;
mod render;
mod tokens;
mod vault;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use serde_json::{json, Map, Value};
use tokio::task::JoinSet;

use crate::cli::{BenchFormat, Cli, Command, DaemonCommand};
use crate::compiler::{load_manifest, render_skill_md, write_artifacts, MANIFEST_FILENAME};
use crate::config::{
    filter_servers, load_all_configs, load_config, load_config_for_server, LoadOptions,
    LoadedConfig, ServerConfig,
};
use crate::filter::{
    extract_fields, parse_kv_arg_with_schema, parse_str_kv_arg, truncate_utf8,
    validate_required_args,
};
use crate::mcp::{call_tool, list_tools, ToolInfo};
use crate::render::{
    context_window_pct, format_audit_table, format_bench_markdown, format_delta_pct, AuditReport,
    ServerAuditRow, DEFAULT_CONTEXT_WINDOW,
};
use crate::tokens::{estimate_cached_session_cost, estimate_session_cost, TokenCounter};

#[tokio::main]
async fn main() {
    match run_cli().await {
        Ok(code) => {
            if code != 0 {
                std::process::exit(code);
            }
        }
        Err(err) => {
            eprintln!("error: {:#}", err);
            std::process::exit(1);
        }
    }
}

fn validate_common(timeout_secs: u64, turns: Option<u64>, price: Option<f64>) -> Result<()> {
    if timeout_secs == 0 || timeout_secs > 3600 {
        bail!("--timeout-secs must be between 1 and 3600");
    }
    if let Some(t) = turns {
        if t == 0 || t > 1_000_000 {
            bail!("--turns must be between 1 and 1000000");
        }
    }
    if let Some(p) = price {
        if !p.is_finite() || p < 0.0 {
            bail!("--price-per-1m must be a finite, non-negative number");
        }
    }
    Ok(())
}

fn validate_cache_hit(cache_hit: f64) -> Result<()> {
    if !cache_hit.is_finite() || !(0.0..=1.0).contains(&cache_hit) {
        bail!("--cache-hit must be a number between 0.0 and 1.0");
    }
    Ok(())
}

async fn run_cli() -> Result<i32> {
    let cli = Cli::parse();
    match cli.command {
        Command::Audit {
            config,
            all,
            include_disabled,
            trust_project,
            timeout_secs,
            turns,
            price_per_1m,
            cache_hit,
            json,
        } => {
            validate_common(timeout_secs, Some(turns), Some(price_per_1m))?;
            validate_cache_hit(cache_hit)?;
            let opts = LoadOptions {
                include_disabled,
                trust_project,
            };
            let loaded = if all && config.is_none() {
                load_all_configs(&opts)?
            } else {
                load_config(config.as_deref(), &opts)?
            };
            let report = build_audit(&loaded, timeout_secs, turns, price_per_1m, cache_hit).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", format_audit_table(&report));
            }
        }
        Command::Compile {
            config,
            out,
            name,
            servers,
            exclude,
            include_disabled,
            trust_project,
            timeout_secs,
        } => {
            validate_common(timeout_secs, None, None)?;
            let opts = LoadOptions {
                include_disabled,
                trust_project,
            };
            let loaded = load_config(config.as_deref(), &opts)?;
            let selected = filter_servers(&loaded.servers, &servers, &exclude)?;
            let counter = TokenCounter::new()?;
            let (servers_tools, raw_tokens) =
                introspect_all(&selected, timeout_secs, &counter).await?;
            let (skill_path, manifest_path, skill_md) =
                write_artifacts(&out, &name, &loaded.source_path, &servers_tools)?;
            let skill_tokens = counter.count_str(&skill_md);
            let saved_pct = tokens::savings_pct(raw_tokens, skill_tokens);
            let total_tools: usize = servers_tools.values().map(Vec::len).sum();
            println!(
                "Compiled {} servers ({} tools): {} -> {} tokens ({})",
                servers_tools.len(),
                total_tools,
                raw_tokens,
                skill_tokens,
                format_delta_pct(saved_pct)
            );
            println!("  SKILL.md : {}", skill_path.display());
            println!("  Manifest : {}", manifest_path.display());
        }
        Command::Apply {
            config,
            out,
            name,
            servers,
            exclude,
            disable_only,
            trust_project,
            timeout_secs,
        } => {
            validate_common(timeout_secs, None, None)?;
            let opts = LoadOptions {
                include_disabled: false,
                trust_project,
            };
            let loaded = load_config(config.as_deref(), &opts)?;
            let selected = filter_servers(&loaded.servers, &servers, &exclude)?;
            let counter = TokenCounter::new()?;
            // Introspect first so a failure never leaves the IDE config half-modified.
            let (servers_tools, raw_tokens) =
                introspect_all(&selected, timeout_secs, &counter).await?;
            let names: Vec<String> = selected.keys().cloned().collect();
            let result = vault::apply_diet(&loaded.source_path, &names, disable_only, &out)?;
            let (skill_path, manifest_path, skill_md) =
                write_artifacts(&out, &name, &result.vault_servers_path, &servers_tools)?;
            let skill_tokens = counter.count_str(&skill_md);
            let total_tools: usize = servers_tools.values().map(Vec::len).sum();
            println!(
                "Applied diet to {} servers ({} tools): {} -> {} tokens ({})",
                result.moved_names.len(),
                total_tools,
                raw_tokens,
                skill_tokens,
                format_delta_pct(tokens::savings_pct(raw_tokens, skill_tokens))
            );
            println!("  Moved    : {}", result.moved_names.join(", "));
            println!("  Vault    : {}", result.vault_servers_path.display());
            println!("  Backup   : {}", result.backup_path.display());
            println!("  SKILL.md : {}", skill_path.display());
            println!("  Manifest : {}", manifest_path.display());
            println!("Undo with `mcpdiet restore`.");
        }
        Command::Restore {
            config,
            servers,
            from_backup,
        } => {
            let result = vault::restore_diet(config.as_deref(), &servers, from_backup)?;
            println!(
                "Restored {} servers into {}: {}",
                result.restored_names.len(),
                result.ide_config_path.display(),
                result.restored_names.join(", ")
            );
        }
        Command::Describe {
            server,
            tool,
            manifest,
            config,
            include_disabled,
            trust_project,
            timeout_secs,
        } => {
            validate_common(timeout_secs, None, None)?;
            let manifest_path = manifest
                .unwrap_or_else(|| PathBuf::from(".agents/skills/mcpdiet").join(MANIFEST_FILENAME));
            let found = if manifest_path.is_file() {
                let m = load_manifest(&manifest_path)?;
                find_tool(&m.servers, &server, &tool)?
            } else {
                let opts = LoadOptions {
                    include_disabled,
                    trust_project,
                };
                let (_, srv) = load_config_for_server(&server, config.as_deref(), &opts)?;
                let tools = list_tools(&srv, timeout_secs).await?;
                tools
                    .into_iter()
                    .find(|t| t.name == tool)
                    .ok_or_else(|| anyhow!("Tool '{}' not found on server '{}'", tool, server))?
            };
            println!("{}", serde_json::to_string_pretty(&found)?);
        }
        Command::Run {
            server,
            tool,
            args,
            str_args,
            json,
            fields,
            max_bytes,
            manifest,
            daemon,
            idle_secs,
            config,
            include_disabled,
            trust_project,
            timeout_secs,
        } => {
            validate_common(timeout_secs, None, None)?;
            let tool_schema = resolve_tool_schema(manifest.as_deref(), &server, &tool)?;

            let mut arg_map = Map::new();
            if let Some(raw_json) = json {
                let parsed: Value = serde_json::from_str(&raw_json)
                    .context("Failed to parse --json argument as valid JSON")?;
                match parsed {
                    Value::Object(map) => arg_map = map,
                    _ => bail!("--json argument must be a JSON object"),
                }
            }
            for kv in &args {
                let (k, v) = parse_kv_arg_with_schema(kv, tool_schema.as_ref())?;
                arg_map.insert(k, v);
            }
            for kv in &str_args {
                let (k, v) = parse_str_kv_arg(kv)?;
                arg_map.insert(k, v);
            }

            // Pre-validate required schema fields BEFORE paying server boot latency
            if let Some(schema) = tool_schema.as_ref() {
                validate_required_args(&server, &tool, schema, &arg_map)?;
            }

            let opts = LoadOptions {
                include_disabled,
                trust_project,
            };
            let (_, srv) = load_config_for_server(&server, config.as_deref(), &opts)?;

            let raw_result = if daemon {
                daemon::call_tool_via_daemon(
                    &server,
                    &srv,
                    &tool,
                    Value::Object(arg_map),
                    timeout_secs,
                    idle_secs,
                )
                .await?
            } else {
                call_tool(&srv, &tool, Value::Object(arg_map), timeout_secs).await?
            };
            let is_error = raw_result
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let rendered = format_tool_result(&raw_result, fields.as_deref(), max_bytes)?;
            if is_error {
                eprintln!("{}", rendered);
                return Ok(1);
            }
            println!("{}", rendered);
        }
        Command::Daemon { action } => match action {
            DaemonCommand::Start {
                idle_secs,
                foreground,
            } => {
                if foreground {
                    daemon::run_foreground(idle_secs).await?;
                } else {
                    let (status, started_now) = daemon::start_background(idle_secs).await?;
                    if started_now {
                        println!(
                            "Started mcpdiet daemon (pid {}, 127.0.0.1:{}, idle timeout {}s)",
                            status.pid, status.port, status.idle_secs
                        );
                    } else {
                        println!(
                            "mcpdiet daemon already running (pid {}, 127.0.0.1:{}, idle timeout {}s)",
                            status.pid, status.port, status.idle_secs
                        );
                    }
                }
            }
            DaemonCommand::Status { json } => {
                let status = daemon::query_status().await?;
                if json {
                    match status {
                        Some(info) => println!("{}", serde_json::to_string_pretty(&info)?),
                        None => println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({"running": false}))?
                        ),
                    }
                } else {
                    print!("{}", daemon::format_status_text(status.as_ref()));
                }
            }
            DaemonCommand::Stop => {
                if daemon::stop_daemon().await? {
                    println!("Stopped mcpdiet daemon.");
                } else {
                    println!("mcpdiet daemon is not running.");
                }
            }
        },
        Command::Bench {
            realistic,
            config,
            all,
            include_disabled,
            trust_project,
            timeout_secs,
            turns,
            price_per_1m,
            cache_hit,
            format,
        } => {
            validate_common(timeout_secs, Some(turns), Some(price_per_1m))?;
            validate_cache_hit(cache_hit)?;
            let report = if realistic {
                let suite = profiles::realistic_benchmark_profiles();
                build_report_from_tools(
                    "realistic-5-server-suite (github, playwright, filesystem, postgres, cloudflare)",
                    &suite,
                    turns,
                    price_per_1m,
                    cache_hit,
                )?
            } else {
                let opts = LoadOptions {
                    include_disabled,
                    trust_project,
                };
                let loaded = if all && config.is_none() {
                    load_all_configs(&opts)?
                } else {
                    load_config(config.as_deref(), &opts)?
                };
                build_audit(&loaded, timeout_secs, turns, price_per_1m, cache_hit).await?
            };
            match format {
                BenchFormat::Markdown => print!("{}", format_bench_markdown(&report)),
                BenchFormat::Text => print!("{}", format_audit_table(&report)),
                BenchFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
            }
        }
    }
    Ok(0)
}

/// Introspect all servers concurrently, preserving per-server results keyed by name.
async fn introspect_parallel(
    servers: &BTreeMap<String, ServerConfig>,
    timeout_secs: u64,
) -> BTreeMap<String, Result<Vec<ToolInfo>>> {
    let mut set = JoinSet::new();
    for (name, srv) in servers {
        let name = name.clone();
        let srv = srv.clone();
        set.spawn(async move {
            let res = list_tools(&srv, timeout_secs).await;
            (name, res)
        });
    }
    let mut out = BTreeMap::new();
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((name, res)) => {
                out.insert(name, res);
            }
            Err(err) => {
                eprintln!("warning: introspection task failed: {}", err);
            }
        }
    }
    out
}

async fn introspect_all(
    servers: &BTreeMap<String, ServerConfig>,
    timeout_secs: u64,
    counter: &TokenCounter,
) -> Result<(BTreeMap<String, Vec<ToolInfo>>, usize)> {
    let results = introspect_parallel(servers, timeout_secs).await;
    let mut map = BTreeMap::new();
    let mut raw_total = 0usize;
    for (name, res) in results {
        let tools = res.with_context(|| format!("Failed to introspect server '{}'", name))?;
        raw_total += counter.count_tools(&tools)?;
        map.insert(name, tools);
    }
    Ok((map, raw_total))
}

async fn build_audit(
    loaded: &LoadedConfig,
    timeout_secs: u64,
    turns: u64,
    price_per_1m: f64,
    cache_hit: f64,
) -> Result<AuditReport> {
    let counter = TokenCounter::new()?;
    let results = introspect_parallel(&loaded.servers, timeout_secs).await;
    let cache_for_rows = if cache_hit > 0.0 { cache_hit } else { 0.9 };
    let mut rows = Vec::with_capacity(results.len());
    let mut ok_servers = BTreeMap::new();

    for (name, res) in results {
        match res {
            Ok(tools) => {
                let raw_tokens = counter.count_tools(&tools)?;
                rows.push(ServerAuditRow {
                    server: name.clone(),
                    tools: tools.len(),
                    raw_tokens,
                    context_window_percent: context_window_pct(raw_tokens, DEFAULT_CONTEXT_WINDOW),
                    session_cost_usd: estimate_session_cost(raw_tokens, turns, price_per_1m),
                    cached_session_cost_usd: estimate_cached_session_cost(
                        raw_tokens,
                        turns,
                        price_per_1m,
                        cache_for_rows,
                    ),
                    error: None,
                });
                ok_servers.insert(name, tools);
            }
            Err(err) => {
                rows.push(ServerAuditRow {
                    server: name,
                    tools: 0,
                    raw_tokens: 0,
                    context_window_percent: 0.0,
                    session_cost_usd: 0.0,
                    cached_session_cost_usd: 0.0,
                    error: Some(format!("{:#}", err)),
                });
            }
        }
    }

    let skill_md = render_skill_md("mcpdiet", Path::new(&loaded.source_path), &ok_servers);
    let skill_tokens = if ok_servers.is_empty() {
        0
    } else {
        counter.count_str(&skill_md)
    };

    Ok(AuditReport::build(
        loaded.source_path.display().to_string(),
        rows,
        skill_tokens,
        turns,
        price_per_1m,
        cache_hit,
    ))
}

fn build_report_from_tools(
    source_label: &str,
    servers_tools: &BTreeMap<String, Vec<ToolInfo>>,
    turns: u64,
    price_per_1m: f64,
    cache_hit: f64,
) -> Result<AuditReport> {
    let counter = TokenCounter::new()?;
    let cache_for_rows = if cache_hit > 0.0 { cache_hit } else { 0.9 };
    let mut rows = Vec::with_capacity(servers_tools.len());

    for (name, tools) in servers_tools {
        let raw_tokens = counter.count_tools(tools)?;
        rows.push(ServerAuditRow {
            server: name.clone(),
            tools: tools.len(),
            raw_tokens,
            context_window_percent: context_window_pct(raw_tokens, DEFAULT_CONTEXT_WINDOW),
            session_cost_usd: estimate_session_cost(raw_tokens, turns, price_per_1m),
            cached_session_cost_usd: estimate_cached_session_cost(
                raw_tokens,
                turns,
                price_per_1m,
                cache_for_rows,
            ),
            error: None,
        });
    }

    let skill_md = render_skill_md("mcpdiet", Path::new("mcp.json"), servers_tools);
    let skill_tokens = if servers_tools.is_empty() {
        0
    } else {
        counter.count_str(&skill_md)
    };

    Ok(AuditReport::build(
        source_label.to_string(),
        rows,
        skill_tokens,
        turns,
        price_per_1m,
        cache_hit,
    ))
}

fn resolve_tool_schema(
    explicit_manifest: Option<&Path>,
    server: &str,
    tool: &str,
) -> Result<Option<Value>> {
    if let Some(path) = explicit_manifest {
        let manifest = load_manifest(path)?;
        return Ok(find_tool(&manifest.servers, server, tool)
            .ok()
            .map(|t| t.input_schema));
    }

    let default_path = PathBuf::from(".agents/skills/mcpdiet").join(MANIFEST_FILENAME);
    if !default_path.is_file() {
        return Ok(None);
    }
    let Ok(manifest) = load_manifest(&default_path) else {
        return Ok(None);
    };
    Ok(find_tool(&manifest.servers, server, tool)
        .ok()
        .map(|t| t.input_schema))
}

fn find_tool(
    servers: &BTreeMap<String, Vec<ToolInfo>>,
    server: &str,
    tool: &str,
) -> Result<ToolInfo> {
    let tools = servers
        .get(server)
        .ok_or_else(|| anyhow!("Server '{}' not found in manifest", server))?;
    tools
        .iter()
        .find(|t| t.name == tool)
        .cloned()
        .ok_or_else(|| anyhow!("Tool '{}' not found on server '{}'", tool, server))
}

/// Convert an MCP `tools/call` result into a plain JSON value:
/// prefers `structuredContent`, otherwise unwraps `content` blocks (single or multiple).
pub fn unwrap_tool_result(result: &Value) -> Value {
    if let Some(structured) = result.get("structuredContent") {
        if !structured.is_null() {
            return structured.clone();
        }
    }
    let Some(items) = result.get("content").and_then(Value::as_array) else {
        return result.clone();
    };
    let mut values: Vec<Value> = items
        .iter()
        .map(|block| match block.get("text").and_then(Value::as_str) {
            Some(txt) => serde_json::from_str::<Value>(txt)
                .unwrap_or_else(|_| Value::String(txt.to_string())),
            None => block.clone(),
        })
        .collect();
    match values.len() {
        0 => result.clone(),
        1 => values.remove(0),
        _ => Value::Array(values),
    }
}

pub fn format_tool_result(
    result: &Value,
    fields_csv: Option<&str>,
    max_bytes: usize,
) -> Result<String> {
    let extracted_value = unwrap_tool_result(result);

    let filtered = if let Some(csv) = fields_csv {
        let fields: Vec<String> = csv
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if fields.is_empty() {
            extracted_value
        } else {
            extract_fields(&extracted_value, &fields)
        }
    } else {
        extracted_value
    };

    let text = match filtered {
        Value::String(s) => s,
        other => serde_json::to_string_pretty(&other)?,
    };

    Ok(truncate_utf8(&text, max_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unwraps_structured_content_first() {
        let r = json!({"structuredContent": {"a": 1}, "content": [{"type":"text","text":"x"}]});
        assert_eq!(unwrap_tool_result(&r), json!({"a": 1}));
    }

    #[test]
    fn unwraps_multi_block_content() {
        let r = json!({"content": [
            {"type":"text","text":"{\"a\":1}"},
            {"type":"text","text":"plain"}
        ]});
        assert_eq!(unwrap_tool_result(&r), json!([{"a": 1}, "plain"]));
    }

    #[test]
    fn fields_apply_to_wrapped_text_json() {
        let r = json!({"content": [{"type":"text","text":"{\"items\":[{\"id\":1,\"x\":2}]}"}]});
        let out = format_tool_result(&r, Some("items[].id"), 0).unwrap();
        assert!(out.contains("\"id\": 1") && !out.contains("\"x\""));
    }

    #[test]
    fn validation_rejects_bad_numbers() {
        assert!(validate_common(0, None, None).is_err());
        assert!(validate_common(5, Some(0), None).is_err());
        assert!(validate_common(5, Some(5), Some(f64::NAN)).is_err());
        assert!(validate_cache_hit(1.5).is_err());
        assert!(validate_cache_hit(0.5).is_ok());
    }
}
