use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::mcp::ToolInfo;

pub const MANIFEST_FILENAME: &str = ".mcpdiet-manifest.json";

/// Offline manifest stored next to SKILL.md.
/// Security invariant: NEVER stores env vars or HTTP header secrets from mcp.json.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DietManifest {
    pub version: String,
    pub config_path: String,
    pub servers: BTreeMap<String, Vec<ToolInfo>>,
}

pub fn render_skill_md(
    skill_name: &str,
    config_path: &Path,
    servers: &BTreeMap<String, Vec<ToolInfo>>,
) -> String {
    let total_tools: usize = servers.values().map(Vec::len).sum();
    let server_names: Vec<&str> = servers.keys().map(String::as_str).collect();

    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("name: {}\n", skill_name));
    out.push_str(&format!(
        "description: On-demand CLI bridge for {} MCP servers ({} tools: {}). Use mcpdiet describe/run instead of loading full MCP tool schemas into context.\n",
        servers.len(),
        total_tools,
        server_names.join(", ")
    ));
    out.push_str("---\n\n");
    out.push_str(&format!("# {} (Compiled MCP Tools)\n\n", skill_name));
    out.push_str("Call MCP tools on demand without loading full JSON schemas into the prompt:\n\n");
    out.push_str("```bash\n");
    out.push_str("# 1. Inspect a tool's exact parameters (instant, offline)\n");
    out.push_str("mcpdiet describe <server> <tool>\n\n");
    out.push_str("# 2. Execute with typed args and output truncation\n");
    out.push_str(&format!(
        "mcpdiet run <server> <tool> --config \"{}\" --arg key=value --max-bytes 4096\n",
        config_path.display()
    ));
    out.push_str("```\n\n");

    for (server_name, tools) in servers {
        out.push_str(&format!("## `{}` ({} tools)\n", server_name, tools.len()));
        for tool in tools {
            let short_desc = tool
                .description
                .as_deref()
                .map(compact_first_sentence)
                .unwrap_or_default();
            if short_desc.is_empty() {
                out.push_str(&format!("- `{}`\n", tool.name));
            } else {
                out.push_str(&format!("- `{}`: {}\n", tool.name, short_desc));
            }
        }
        out.push('\n');
    }

    out
}

fn compact_first_sentence(raw: &str) -> String {
    let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let first = clean.split('.').next().unwrap_or(&clean).trim();
    if first.chars().count() <= 96 {
        first.to_string()
    } else {
        let mut s: String = first.chars().take(93).collect();
        s.push_str("...");
        s
    }
}

pub fn write_artifacts(
    out_dir: &Path,
    skill_name: &str,
    config_path: &Path,
    servers: &BTreeMap<String, Vec<ToolInfo>>,
) -> Result<(PathBuf, PathBuf, String)> {
    fs::create_dir_all(out_dir)
        .with_context(|| format!("Failed to create output directory {}", out_dir.display()))?;

    let skill_md = render_skill_md(skill_name, config_path, servers);
    let skill_path = out_dir.join("SKILL.md");
    fs::write(&skill_path, &skill_md)
        .with_context(|| format!("Failed to write {}", skill_path.display()))?;

    let manifest = DietManifest {
        version: env!("CARGO_PKG_VERSION").to_string(),
        config_path: config_path.display().to_string(),
        servers: servers.clone(),
    };
    let manifest_path = out_dir.join(MANIFEST_FILENAME);
    let manifest_json = serde_json::to_string_pretty(&manifest)?;
    fs::write(&manifest_path, manifest_json)
        .with_context(|| format!("Failed to write {}", manifest_path.display()))?;

    Ok((skill_path, manifest_path, skill_md))
}

pub fn load_manifest(path: &Path) -> Result<DietManifest> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("Failed to read manifest at {}", path.display()))?;
    serde_json::from_str(&raw).with_context(|| format!("Failed to parse {}", path.display()))
}
