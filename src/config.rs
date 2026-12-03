use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::vault;

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub source_path: PathBuf,
    pub servers: BTreeMap<String, ServerConfig>,
}

#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    pub include_disabled: bool,
    pub trust_project: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
struct RawServerEntry {
    command: Option<Value>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    args: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    env: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    environment: BTreeMap<String, String>,
    cwd: Option<PathBuf>,
    url: Option<String>,
    #[serde(rename = "serverUrl")]
    server_url: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    headers: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    disabled: bool,
    #[serde(default)]
    enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct RawTomlConfig {
    #[serde(default)]
    mcp_servers: BTreeMap<String, RawTomlServer>,
}

#[derive(Debug, Deserialize)]
struct RawTomlServer {
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    cwd: Option<PathBuf>,
    url: Option<String>,
    #[serde(default)]
    http_headers: BTreeMap<String, String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    enabled: Option<bool>,
}

/// Project-local config paths that require `--trust-project` or explicit `--config`.
pub fn project_config_paths() -> Vec<PathBuf> {
    vec![
        PathBuf::from(".mcp.json"),
        PathBuf::from("mcp.json"),
        PathBuf::from(".vscode").join("mcp.json"),
        PathBuf::from(".cursor").join("mcp.json"),
    ]
}

/// Global user-level agent config paths.
pub fn global_config_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = dirs::home_dir() {
        paths.push(home.join(".claude.json"));
        paths.push(home.join(".cursor").join("mcp.json"));
        paths.push(home.join(".codex").join("config.toml"));
        paths.push(home.join(".codex").join("mcp.json"));
        paths.push(
            home.join(".codeium")
                .join("windsurf")
                .join("mcp_config.json"),
        );
        paths.push(home.join(".gemini").join("settings.json"));
        paths.push(
            home.join(".gemini")
                .join("antigravity")
                .join("mcp_config.json"),
        );
        paths.push(home.join(".config").join("opencode").join("opencode.json"));
        paths.push(
            home.join(".config")
                .join("claude")
                .join("claude_desktop_config.json"),
        );
    }
    if let Some(cfg) = dirs::config_dir() {
        paths.push(cfg.join("Claude").join("claude_desktop_config.json"));
        paths.push(cfg.join("Code").join("User").join("mcp.json"));
    }
    paths
}

/// Expand `${VAR}` and `${VAR:-default}` references using the current process environment.
/// Called at runtime only; never persisted to SKILL.md or manifests.
pub fn expand_env_vars(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            if let Some(rel_end) = input[i + 2..].find('}') {
                let expr = &input[i + 2..i + 2 + rel_end];
                if !expr.is_empty() {
                    let (var_name, default_val) = match expr.split_once(":-") {
                        Some((name, def)) => (name, Some(def)),
                        None => (expr, None),
                    };
                    if let Ok(val) = env::var(var_name) {
                        out.push_str(&val);
                    } else if let Some(def) = default_val {
                        out.push_str(def);
                    } else {
                        out.push_str(&input[i..i + 2 + rel_end + 1]);
                    }
                    i += 2 + rel_end + 1;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

impl ServerConfig {
    /// Return a copy with `${VAR}` / `${VAR:-default}` expanded at runtime.
    pub fn resolve_runtime(&self) -> Self {
        match self {
            ServerConfig::Stdio {
                command,
                args,
                env,
                cwd,
            } => ServerConfig::Stdio {
                command: expand_env_vars(command),
                args: args.iter().map(|a| expand_env_vars(a)).collect(),
                env: env
                    .iter()
                    .map(|(k, v)| (k.clone(), expand_env_vars(v)))
                    .collect(),
                cwd: cwd.clone(),
            },
            ServerConfig::Http { url, headers } => ServerConfig::Http {
                url: expand_env_vars(url),
                headers: headers
                    .iter()
                    .map(|(k, v)| (k.clone(), expand_env_vars(v)))
                    .collect(),
            },
        }
    }
}

pub fn load_config(explicit: Option<&Path>, opts: &LoadOptions) -> Result<LoadedConfig> {
    if let Some(path) = explicit {
        return parse_config_file(path, opts.include_disabled);
    }

    let mut skipped_untrusted = Vec::new();
    for proj in project_config_paths() {
        if proj.is_file() {
            if opts.trust_project {
                if let Ok(loaded) = parse_config_file(&proj, opts.include_disabled) {
                    if !loaded.servers.is_empty() {
                        return Ok(loaded);
                    }
                }
            } else {
                skipped_untrusted.push(proj);
            }
        }
    }

    for skipped in &skipped_untrusted {
        eprintln!(
            "warning: skipping untrusted project config '{}' (pass --trust-project or --config {} to allow execution)",
            skipped.display(),
            skipped.display()
        );
    }

    for candidate in global_config_paths() {
        if candidate.is_file() {
            if let Ok(loaded) = parse_config_file(&candidate, opts.include_disabled) {
                if !loaded.servers.is_empty() {
                    return Ok(loaded);
                }
            }
        }
    }

    if !skipped_untrusted.is_empty() {
        bail!(
            "Found project-local MCP config ({}), but refusing to execute untrusted project commands without --trust-project or explicit --config.",
            skipped_untrusted[0].display()
        );
    }

    bail!(
        "No MCP config with servers found. Pass --config <path/to/mcp.json> (checked ~/.claude.json, ~/.cursor/mcp.json, ~/.codex/config.toml, VS Code, Windsurf, Gemini CLI, OpenCode)."
    )
}

/// Load a server for `mcpdiet run` or `mcpdiet describe`, checking the mcpdiet vault
/// (`~/.config/mcpdiet/servers.json`) as well as explicit or discovered configs.
pub fn load_config_for_server(
    server_name: &str,
    explicit: Option<&Path>,
    opts: &LoadOptions,
) -> Result<(PathBuf, ServerConfig)> {
    if let Some(path) = explicit {
        let loaded = parse_config_file(path, opts.include_disabled)?;
        if let Some(srv) = loaded.servers.get(server_name) {
            return Ok((loaded.source_path, srv.clone()));
        }
        // Fallback to vault if the server was moved there via `mcpdiet apply`
        if let Some((vault_path, srv)) = lookup_in_vault(server_name, opts.include_disabled) {
            return Ok((vault_path, srv));
        }
        bail!(
            "Server '{}' not found in {} (or in mcpdiet vault)",
            server_name,
            path.display()
        );
    }

    // 1. Check mcpdiet vault first (servers moved by `mcpdiet apply`)
    if let Some((vault_path, srv)) = lookup_in_vault(server_name, opts.include_disabled) {
        return Ok((vault_path, srv));
    }

    // 2. Check project configs if trusted
    let mut skipped_untrusted = Vec::new();
    for proj in project_config_paths() {
        if proj.is_file() {
            if opts.trust_project {
                if let Ok(loaded) = parse_config_file(&proj, opts.include_disabled) {
                    if let Some(srv) = loaded.servers.get(server_name) {
                        return Ok((loaded.source_path, srv.clone()));
                    }
                }
            } else {
                skipped_untrusted.push(proj);
            }
        }
    }

    // 3. Check all global agent configs
    for candidate in global_config_paths() {
        if candidate.is_file() {
            if let Ok(loaded) = parse_config_file(&candidate, opts.include_disabled) {
                if let Some(srv) = loaded.servers.get(server_name) {
                    return Ok((loaded.source_path, srv.clone()));
                }
            }
        }
    }

    if !skipped_untrusted.is_empty() {
        bail!(
            "Server '{}' not found in vault or global configs. Untrusted project config '{}' was skipped; pass --trust-project or --config {}.",
            server_name,
            skipped_untrusted[0].display(),
            skipped_untrusted[0].display()
        );
    }

    bail!(
        "Server '{}' not found in mcpdiet vault or any discovered MCP config. Pass --config <path>.",
        server_name
    )
}

fn lookup_in_vault(server_name: &str, include_disabled: bool) -> Option<(PathBuf, ServerConfig)> {
    let vault_path = vault::vault_servers_path().ok()?;
    if !vault_path.is_file() {
        return None;
    }
    let loaded = parse_config_file(&vault_path, include_disabled).ok()?;
    loaded
        .servers
        .get(server_name)
        .cloned()
        .map(|srv| (vault_path, srv))
}

/// Discover and merge all available MCP configs across all installed agents (`audit --all`).
pub fn load_all_configs(opts: &LoadOptions) -> Result<LoadedConfig> {
    let mut candidates = Vec::new();
    if opts.trust_project {
        candidates.extend(project_config_paths());
    } else {
        for proj in project_config_paths() {
            if proj.is_file() {
                eprintln!(
                    "warning: skipping untrusted project config '{}' (pass --trust-project to include)",
                    proj.display()
                );
            }
        }
    }
    if let Ok(vault_path) = vault::vault_servers_path() {
        candidates.push(vault_path);
    }
    candidates.extend(global_config_paths());

    let mut seen_paths = HashSet::new();
    let mut merged = BTreeMap::new();
    let mut sources = Vec::new();

    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen_paths.insert(canon) {
            continue;
        }
        match parse_config_file(&path, opts.include_disabled) {
            Ok(loaded) if !loaded.servers.is_empty() => {
                let tag = short_source_label(&path);
                sources.push(path.display().to_string());
                for (name, srv) in loaded.servers {
                    let key = if merged.contains_key(&name) {
                        format!("{} ({})", name, tag)
                    } else {
                        name
                    };
                    merged.insert(key, srv);
                }
            }
            Ok(_) => {}
            Err(err) => {
                eprintln!(
                    "warning: skipping unreadable config '{}': {}",
                    path.display(),
                    err
                );
            }
        }
    }

    if merged.is_empty() {
        bail!("No MCP servers found across any discovered agent configs.");
    }

    Ok(LoadedConfig {
        source_path: PathBuf::from(sources.join(", ")),
        servers: merged,
    })
}

fn short_source_label(path: &Path) -> String {
    let s = path.to_string_lossy().to_lowercase();
    if s.contains("mcpdiet") {
        "vault".into()
    } else if s.contains("claude") {
        "claude".into()
    } else if s.contains("cursor") {
        "cursor".into()
    } else if s.contains("codex") {
        "codex".into()
    } else if s.contains("windsurf") {
        "windsurf".into()
    } else if s.contains("gemini") {
        "gemini".into()
    } else if s.contains("opencode") {
        "opencode".into()
    } else if s.contains("code") {
        "vscode".into()
    } else {
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config")
            .to_string()
    }
}

pub fn parse_config_file(path: &Path, include_disabled: bool) -> Result<LoadedConfig> {
    let raw_text = fs::read_to_string(path)
        .with_context(|| format!("Failed to read MCP config at {}", path.display()))?;

    let is_toml = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("toml"))
        .unwrap_or(false);

    if is_toml {
        return parse_toml_config(path, &raw_text, include_disabled);
    }

    parse_json_config(path, &raw_text, include_disabled)
}

fn parse_toml_config(path: &Path, raw_text: &str, include_disabled: bool) -> Result<LoadedConfig> {
    let parsed: RawTomlConfig = toml::from_str(raw_text)
        .with_context(|| format!("Failed to parse TOML in {}", path.display()))?;
    let base_dir = path.parent();
    let mut servers = BTreeMap::new();

    for (name, entry) in parsed.mcp_servers {
        let is_disabled = entry.disabled || entry.enabled == Some(false);
        if is_disabled && !include_disabled {
            continue;
        }
        if let Some(command) = entry.command {
            let cwd = resolve_cwd(entry.cwd, base_dir);
            servers.insert(
                name,
                ServerConfig::Stdio {
                    command,
                    args: entry.args,
                    env: entry.env,
                    cwd,
                },
            );
        } else if let Some(url) = entry.url {
            let mut headers = entry.headers;
            headers.extend(entry.http_headers);
            servers.insert(name, ServerConfig::Http { url, headers });
        } else {
            eprintln!(
                "warning: skipping server '{}' in {}: missing 'command' and 'url'",
                name,
                path.display()
            );
        }
    }

    Ok(LoadedConfig {
        source_path: path.to_path_buf(),
        servers,
    })
}

fn parse_json_config(path: &Path, raw_text: &str, include_disabled: bool) -> Result<LoadedConfig> {
    let root: Value = serde_json::from_str(raw_text)
        .with_context(|| format!("Failed to parse JSON in {}", path.display()))?;
    let base_dir = path.parent();
    let mut raw_entries: BTreeMap<String, Value> = BTreeMap::new();

    // Standard top-level maps: mcpServers, servers, or opencode's mcp
    for key in ["mcpServers", "servers", "mcp"] {
        if let Some(obj) = root.get(key).and_then(Value::as_object) {
            for (k, v) in obj {
                raw_entries.insert(k.clone(), v.clone());
            }
        }
    }

    // Claude Code projects[cwd].mcpServers support
    if let Some(projects) = root.get("projects").and_then(Value::as_object) {
        if let Ok(cwd) = env::current_dir() {
            let norm_cwd = normalize_path_key(&cwd);
            for (proj_path, proj_val) in projects {
                if normalize_path_key(Path::new(proj_path)) == norm_cwd {
                    if let Some(obj) = proj_val.get("mcpServers").and_then(Value::as_object) {
                        for (k, v) in obj {
                            raw_entries.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
        }
    }

    let mut servers = BTreeMap::new();
    for (name, val) in raw_entries {
        let entry: RawServerEntry = match serde_json::from_value(val) {
            Ok(e) => e,
            Err(err) => {
                eprintln!(
                    "warning: skipping malformed MCP server '{}' in {}: {}",
                    name,
                    path.display(),
                    err
                );
                continue;
            }
        };

        let is_disabled = entry.disabled || entry.enabled == Some(false);
        if is_disabled && !include_disabled {
            continue;
        }

        // Support both standard `"command": "npx", "args": [...]` and OpenCode `"command": ["npx", ...]`
        if let Some(cmd_val) = entry.command {
            let (command, mut args) = match cmd_val {
                Value::String(s) => (s, entry.args),
                Value::Array(arr) => {
                    let parts: Vec<String> = arr
                        .into_iter()
                        .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                        .collect();
                    if parts.is_empty() {
                        eprintln!(
                            "warning: skipping server '{}' in {}: empty command array",
                            name,
                            path.display()
                        );
                        continue;
                    }
                    let mut iter = parts.into_iter();
                    let first = iter.next().unwrap_or_default();
                    let mut rest: Vec<String> = iter.collect();
                    rest.extend(entry.args);
                    (first, rest)
                }
                _ => {
                    eprintln!(
                        "warning: skipping server '{}' in {}: invalid 'command' type",
                        name,
                        path.display()
                    );
                    continue;
                }
            };
            if command.trim().is_empty() {
                eprintln!(
                    "warning: skipping server '{}' in {}: empty command",
                    name,
                    path.display()
                );
                continue;
            }
            let mut env_map = entry.environment;
            env_map.extend(entry.env);
            let cwd = resolve_cwd(entry.cwd, base_dir);
            // keep args cleanly
            args.shrink_to_fit();
            servers.insert(
                name,
                ServerConfig::Stdio {
                    command,
                    args,
                    env: env_map,
                    cwd,
                },
            );
        } else if let Some(url) = entry.url.or(entry.server_url) {
            if url.trim().is_empty() {
                eprintln!(
                    "warning: skipping server '{}' in {}: empty url",
                    name,
                    path.display()
                );
                continue;
            }
            servers.insert(
                name,
                ServerConfig::Http {
                    url,
                    headers: entry.headers,
                },
            );
        } else {
            eprintln!(
                "warning: skipping server '{}' in {}: has neither 'command' nor 'url'",
                name,
                path.display()
            );
        }
    }

    Ok(LoadedConfig {
        source_path: path.to_path_buf(),
        servers,
    })
}

fn resolve_cwd(cwd: Option<PathBuf>, config_parent: Option<&Path>) -> Option<PathBuf> {
    let dir = cwd?;
    if dir.is_absolute() {
        return Some(dir);
    }
    match config_parent {
        Some(parent) if !parent.as_os_str().is_empty() => Some(parent.join(dir)),
        _ => Some(dir),
    }
}

fn normalize_path_key(path: &Path) -> String {
    let raw = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = raw.to_string_lossy().replace('\\', "/");
    let stripped = s
        .strip_prefix("//?/")
        .unwrap_or(&s)
        .trim_end_matches('/')
        .to_string();
    if cfg!(windows) {
        stripped.to_lowercase()
    } else {
        stripped
    }
}

/// Filter a server map by `--server` allowlist and `--exclude` denylist.
pub fn filter_servers(
    servers: &BTreeMap<String, ServerConfig>,
    include: &[String],
    exclude: &[String],
) -> Result<BTreeMap<String, ServerConfig>> {
    let mut out = BTreeMap::new();
    if !include.is_empty() {
        for wanted in include {
            if !servers.contains_key(wanted) {
                bail!("Requested --server '{}' not found in config", wanted);
            }
        }
    }
    for (name, cfg) in servers {
        if !include.is_empty() && !include.iter().any(|s| s == name) {
            continue;
        }
        if exclude.iter().any(|s| s == name) {
            continue;
        }
        out.insert(name.clone(), cfg.clone());
    }
    if out.is_empty() {
        bail!("No servers left after applying --server / --exclude filters");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn expands_env_vars_and_defaults() {
        env::set_var("MCPDIET_TEST_TOKEN", "tok_123");
        assert_eq!(
            expand_env_vars("Bearer ${MCPDIET_TEST_TOKEN}"),
            "Bearer tok_123"
        );
        assert_eq!(
            expand_env_vars("${MCPDIET_MISSING_VAR:-fallback_val}"),
            "fallback_val"
        );
        assert_eq!(
            expand_env_vars("${MCPDIET_MISSING_VAR}"),
            "${MCPDIET_MISSING_VAR}"
        );
    }

    #[test]
    fn parses_opencode_array_command_and_resolves_relative_cwd() {
        let dir = env::temp_dir().join(format!("mcpdiet-cfg-ut-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("opencode.json");
        let cfg = json!({
            "mcp": {
                "local_srv": {
                    "command": ["npx", "-y", "@example/mcp"],
                    "cwd": "subdir",
                    "environment": { "A": "1" }
                }
            }
        });
        fs::write(&cfg_path, serde_json::to_string(&cfg).unwrap()).unwrap();
        let loaded = parse_config_file(&cfg_path, false).unwrap();
        match loaded.servers.get("local_srv").unwrap() {
            ServerConfig::Stdio {
                command,
                args,
                env,
                cwd,
            } => {
                assert_eq!(command, "npx");
                assert_eq!(args, &vec!["-y".to_string(), "@example/mcp".to_string()]);
                assert_eq!(env.get("A").map(String::as_str), Some("1"));
                assert_eq!(cwd.as_deref(), Some(dir.join("subdir").as_path()));
            }
            _ => panic!("expected stdio config"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_claude_projects_cwd_servers() {
        let dir = env::temp_dir().join(format!("mcpdiet-claude-ut-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cwd = env::current_dir().unwrap();
        let cfg_path = dir.join(".claude.json");
        let cfg = json!({
            "projects": {
                cwd.to_string_lossy().to_string(): {
                    "mcpServers": {
                        "proj_srv": { "url": "https://example.com/mcp" }
                    }
                }
            }
        });
        fs::write(&cfg_path, serde_json::to_string(&cfg).unwrap()).unwrap();
        let loaded = parse_config_file(&cfg_path, false).unwrap();
        assert!(loaded.servers.contains_key("proj_srv"));
        let _ = fs::remove_dir_all(&dir);
    }
}
