mod cli;
mod compiler;
mod config;
mod filter;
mod mcp;
mod render;
mod tokens;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use serde_json::{Map, Value};

use crate::cli::{BenchFormat, Cli, Command};
use crate::compiler::{load_manifest, render_skill_md, write_artifacts, MANIFEST_FILENAME};
use crate::config::{load_config, LoadedConfig};
use crate::filter::{extract_fields, parse_kv_arg, truncate_utf8};
use crate::mcp::{call_tool, list_tools, ToolInfo};
use crate::render::{format_audit_table, format_bench_markdown, AuditReport, ServerAuditRow};
use crate::tokens::{estimate_session_cost, TokenCounter};

#[tokio::main]
async fn main() {
    if let Err(err) = run_cli().await {
        eprintln!("error: {:#}", err);
        std::process::exit(1);
    }
}

async fn run_cli() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Audit {
            config,
            timeout_secs,
            turns,
            price_per_1m,
            json,
        } => {
            let loaded = load_config(config.as_deref())?;
            let report = build_audit(&loaded, timeout_secs, turns, price_per_1m).await?;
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
            timeout_secs,
        } => {
            let loaded = load_config(config.as_deref())?;
            let counter = TokenCounter::new()?;
            let (servers_tools, raw_tokens) =
                introspect_all(&loaded, timeout_secs, &counter).await?;
            let (skill_path, manifest_path, skill_md) =
                write_artifacts(&out, &name, &loaded.source_path, &servers_tools)?;
            let skill_tokens = counter.count_str(&skill_md);
            let saved_pct = tokens::savings_pct(raw_tokens, skill_tokens);
            let total_tools: usize = servers_tools.values().map(Vec::len).sum();
            println!(
                "Compiled {} servers ({} tools): {} -> {} tokens (-{:.1}%)",
                servers_tools.len(),
                total_tools,
                raw_tokens,
                skill_tokens,
                saved_pct
            );
            println!("  SKILL.md : {}", skill_path.display());
            println!("  Manifest : {}", manifest_path.display());
        }
        Command::Describe {
            server,
            tool,
            manifest,
            config,
            timeout_secs,
        } => {
            let manifest_path = manifest
                .unwrap_or_else(|| PathBuf::from(".agents/skills/mcpdiet").join(MANIFEST_FILENAME));
            let found = if manifest_path.is_file() {
                let m = load_manifest(&manifest_path)?;
                find_tool(&m.servers, &server, &tool)?
            } else {
                let loaded = load_config(config.as_deref())?;
                let srv = loaded.servers.get(&server).ok_or_else(|| {
                    anyhow!(
                        "Server '{}' not found in {}",
                        server,
                        loaded.source_path.display()
                    )
                })?;
                let tools = list_tools(srv, timeout_secs).await?;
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
            json,
            fields,
            max_bytes,
            config,
            timeout_secs,
        } => {
            let loaded = load_config(config.as_deref())?;
            let srv = loaded.servers.get(&server).ok_or_else(|| {
                anyhow!(
                    "Server '{}' not found in {}",
                    server,
                    loaded.source_path.display()
                )
            })?;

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
                let (k, v) = parse_kv_arg(kv)?;
                arg_map.insert(k, v);
            }

            let raw_result = call_tool(srv, &tool, Value::Object(arg_map), timeout_secs).await?;
            let rendered = format_tool_result(&raw_result, fields.as_deref(), max_bytes)?;
            println!("{}", rendered);
        }
        Command::Bench {
            config,
            timeout_secs,
            turns,
            price_per_1m,
            format,
        } => {
            let loaded = load_config(config.as_deref())?;
            let report = build_audit(&loaded, timeout_secs, turns, price_per_1m).await?;
            match format {
                BenchFormat::Markdown => print!("{}", format_bench_markdown(&report)),
                BenchFormat::Text => print!("{}", format_audit_table(&report)),
            }
        }
    }
    Ok(())
}

async fn introspect_all(
    loaded: &LoadedConfig,
    timeout_secs: u64,
    counter: &TokenCounter,
) -> Result<(BTreeMap<String, Vec<ToolInfo>>, usize)> {
    let mut map = BTreeMap::new();
    let mut raw_total = 0usize;
    for (name, srv) in &loaded.servers {
        let tools = list_tools(srv, timeout_secs).await?;
        raw_total += counter.count_tools(&tools)?;
        map.insert(name.clone(), tools);
    }
    Ok((map, raw_total))
}

async fn build_audit(
    loaded: &LoadedConfig,
    timeout_secs: u64,
    turns: u64,
    price_per_1m: f64,
) -> Result<AuditReport> {
    let counter = TokenCounter::new()?;
    let mut rows = Vec::with_capacity(loaded.servers.len());
    let mut ok_servers = BTreeMap::new();

    for (name, srv) in &loaded.servers {
        match list_tools(srv, timeout_secs).await {
            Ok(tools) => {
                let raw_tokens = counter.count_tools(&tools)?;
                let cost = estimate_session_cost(raw_tokens, turns, price_per_1m);
                rows.push(ServerAuditRow {
                    server: name.clone(),
                    tools: tools.len(),
                    raw_tokens,
                    session_cost_usd: cost,
                    error: None,
                });
                ok_servers.insert(name.clone(), tools);
            }
            Err(err) => {
                rows.push(ServerAuditRow {
                    server: name.clone(),
                    tools: 0,
                    raw_tokens: 0,
                    session_cost_usd: 0.0,
                    error: Some(err.to_string()),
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
    ))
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

fn format_tool_result(
    result: &Value,
    fields_csv: Option<&str>,
    max_bytes: usize,
) -> Result<String> {
    // Unwrap standard MCP content=[{type:"text", text:"..."}] when present
    let extracted_value = if let Some(items) = result.get("content").and_then(Value::as_array) {
        if items.len() == 1 {
            if let Some(txt) = items[0].get("text").and_then(Value::as_str) {
                serde_json::from_str::<Value>(txt)
                    .unwrap_or_else(|_| Value::String(txt.to_string()))
            } else {
                result.clone()
            }
        } else {
            result.clone()
        }
    } else {
        result.clone()
    };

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
