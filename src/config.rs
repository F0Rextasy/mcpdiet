use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub source_path: PathBuf,
    pub servers: BTreeMap<String, ServerConfig>,
}

#[derive(Debug, Clone)]
pub enum ServerConfig {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
        cwd: Option<PathBuf>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

#[derive(Debug, Deserialize)]
struct RawConfigFile {
    #[serde(rename = "mcpServers", default)]
    mcp_servers: Option<BTreeMap<String, RawServerEntry>>,
    #[serde(default)]
    servers: Option<BTreeMap<String, RawServerEntry>>,
}

#[derive(Debug, Deserialize)]
struct RawServerEntry {
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    cwd: Option<PathBuf>,
    url: Option<String>,
    #[serde(rename = "serverUrl")]
    server_url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    disabled: bool,
}

/// Standard config locations checked when `--config` is not explicitly provided.
pub fn candidate_config_paths() -> Vec<PathBuf> {
    let mut paths = vec![PathBuf::from(".mcp.json"), PathBuf::from("mcp.json")];
    if let Some(home) = dirs::home_dir() {
        paths.push(home.join(".claude.json"));
        paths.push(home.join(".cursor").join("mcp.json"));
        paths.push(home.join(".codex").join("mcp.json"));
        paths.push(
            home.join(".gemini")
                .join("antigravity")
                .join("mcp_config.json"),
        );
        paths.push(
            home.join(".config")
                .join("claude")
                .join("claude_desktop_config.json"),
        );
    }
    if let Some(cfg) = dirs::config_dir() {
        paths.push(cfg.join("Claude").join("claude_desktop_config.json"));
    }
    paths
}

pub fn load_config(explicit: Option<&Path>) -> Result<LoadedConfig> {
    if let Some(path) = explicit {
        return parse_config_file(path);
    }
    for candidate in candidate_config_paths() {
        if candidate.is_file() {
            if let Ok(loaded) = parse_config_file(&candidate) {
                if !loaded.servers.is_empty() {
                    return Ok(loaded);
                }
            }
        }
    }
    bail!(
        "No MCP config with servers found. Pass --config <path/to/mcp.json> (checked ./.mcp.json, ~/.claude.json, ~/.cursor/mcp.json, ~/.codex/mcp.json, ~/.gemini/antigravity/mcp_config.json)."
    )
}

pub fn parse_config_file(path: &Path) -> Result<LoadedConfig> {
    let raw_text = fs::read_to_string(path)
        .with_context(|| format!("Failed to read MCP config at {}", path.display()))?;
    let parsed: RawConfigFile = serde_json::from_str(&raw_text)
        .with_context(|| format!("Failed to parse JSON in {}", path.display()))?;

    let raw_map = parsed.mcp_servers.or(parsed.servers).unwrap_or_default();

    let mut servers = BTreeMap::new();
    for (name, entry) in raw_map {
        if entry.disabled {
            continue;
        }
        if let Some(command) = entry.command {
            servers.insert(
                name,
                ServerConfig::Stdio {
                    command,
                    args: entry.args,
                    env: entry.env,
                    cwd: entry.cwd,
                },
            );
        } else if let Some(url) = entry.url.or(entry.server_url) {
            servers.insert(
                name,
                ServerConfig::Http {
                    url,
                    headers: entry.headers,
                },
            );
        } else {
            return Err(anyhow!(
                "MCP server '{}' in {} has neither 'command' nor 'url'",
                name,
                path.display()
            ));
        }
    }

    Ok(LoadedConfig {
        source_path: path.to_path_buf(),
        servers,
    })
}
