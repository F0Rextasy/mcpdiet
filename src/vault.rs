use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

const SERVERS_FILE: &str = "servers.json";
const STATE_FILE: &str = "state.json";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VaultState {
    pub records: Vec<ApplyRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyRecord {
    pub ide_config_path: String,
    pub backup_path: String,
    pub container_key: String,
    pub disable_only: bool,
    pub moved_servers: BTreeMap<String, Value>,
    pub applied_at_unix: u64,
    pub skill_dir: String,
}

#[derive(Debug, Clone)]
pub struct ApplyResult {
    pub vault_servers_path: PathBuf,
    pub backup_path: PathBuf,
    pub moved_names: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct RestoreResult {
    pub ide_config_path: PathBuf,
    pub restored_names: Vec<String>,
}

/// Base directory for mcpdiet vault (`$MCPDIET_HOME` or `~/.config/mcpdiet`).
pub fn vault_dir() -> Result<PathBuf> {
    if let Ok(custom) = env::var("MCPDIET_HOME") {
        if !custom.trim().is_empty() {
            return Ok(PathBuf::from(custom));
        }
    }
    if let Some(home) = dirs::home_dir() {
        return Ok(home.join(".config").join("mcpdiet"));
    }
    if let Some(cfg) = dirs::config_dir() {
        return Ok(cfg.join("mcpdiet"));
    }
    bail!("Could not determine home or config directory for mcpdiet vault")
}

pub fn vault_servers_path() -> Result<PathBuf> {
    Ok(vault_dir()?.join(SERVERS_FILE))
}

fn vault_state_path() -> Result<PathBuf> {
    Ok(vault_dir()?.join(STATE_FILE))
}

fn ensure_private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)
        .with_context(|| format!("Failed to create directory {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Write a file atomically and restrict permissions to `0600` on Unix.
pub fn write_private_atomic(path: &Path, content: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mcpdiet"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, content)
        .with_context(|| format!("Failed to write temporary file {}", tmp_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))
            .with_context(|| format!("Failed to set 0600 perms on {}", tmp_path.display()))?;
    }
    fs::rename(&tmp_path, path).with_context(|| {
        format!(
            "Failed to atomically move {} to {}",
            tmp_path.display(),
            path.display()
        )
    })?;
    Ok(())
}

fn write_atomic_preserve_perms(path: &Path, content: &[u8]) -> Result<()> {
    let existing_perms = fs::metadata(path).ok().map(|m| m.permissions());
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, content)
        .with_context(|| format!("Failed to write temporary file {}", tmp_path.display()))?;
    if let Some(perms) = existing_perms {
        let _ = fs::set_permissions(&tmp_path, perms);
    }
    fs::rename(&tmp_path, path)
        .with_context(|| format!("Failed to atomically update {}", path.display()))?;
    Ok(())
}

/// Move selected servers from a JSON IDE config into `~/.config/mcpdiet/servers.json`,
/// back up the original IDE config, and either remove them or mark them `"disabled": true`.
pub fn apply_diet(
    ide_config_path: &Path,
    selected_names: &[String],
    disable_only: bool,
    skill_dir: &Path,
) -> Result<ApplyResult> {
    if ide_config_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("toml"))
        .unwrap_or(false)
    {
        bail!(
            "`mcpdiet apply` currently supports JSON IDE configs; edit {} manually after `mcpdiet compile`",
            ide_config_path.display()
        );
    }

    let raw_text = fs::read_to_string(ide_config_path)
        .with_context(|| format!("Failed to read IDE config {}", ide_config_path.display()))?;
    let mut root: Value = serde_json::from_str(&raw_text)
        .with_context(|| format!("Failed to parse JSON in {}", ide_config_path.display()))?;

    let container_key = ["mcpServers", "servers", "mcp"]
        .into_iter()
        .find(|k| root.get(*k).and_then(Value::as_object).is_some())
        .ok_or_else(|| {
            anyhow!(
                "No top-level 'mcpServers', 'servers', or 'mcp' object found in {}",
                ide_config_path.display()
            )
        })?
        .to_string();

    let server_obj = root
        .get_mut(&container_key)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| anyhow!("Server map '{}' is not an object", container_key))?;

    let mut moved_servers = BTreeMap::new();
    for name in selected_names {
        if let Some(entry) = server_obj.get(name).cloned() {
            moved_servers.insert(name.clone(), entry);
        }
    }
    if moved_servers.is_empty() {
        bail!(
            "None of the selected servers were found in '{}' of {}",
            container_key,
            ide_config_path.display()
        );
    }

    // 1. Back up the original IDE config into ~/.config/mcpdiet/backups/
    let vdir = vault_dir()?;
    let backups_dir = vdir.join("backups");
    ensure_private_dir(&backups_dir)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stem = ide_config_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("mcp.json")
        .replace(
            |c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-' && c != '_',
            "_",
        );
    let backup_path = backups_dir.join(format!("{}.{}.bak.json", stem, ts));
    write_private_atomic(&backup_path, raw_text.as_bytes())?;

    // 2. Merge moved servers into ~/.config/mcpdiet/servers.json (0600 on Unix)
    let servers_path = vault_servers_path()?;
    let mut vault_root: Value = if servers_path.is_file() {
        let existing = fs::read_to_string(&servers_path)
            .with_context(|| format!("Failed to read {}", servers_path.display()))?;
        serde_json::from_str(&existing).unwrap_or_else(|_| json!({ "mcpServers": {} }))
    } else {
        json!({ "mcpServers": {} })
    };
    if !vault_root
        .get("mcpServers")
        .map(Value::is_object)
        .unwrap_or(false)
    {
        vault_root["mcpServers"] = Value::Object(Map::new());
    }
    if let Some(vault_map) = vault_root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
    {
        for (name, mut entry) in moved_servers.clone() {
            // Ensure vault copy is enabled so `mcpdiet run` can always execute it
            if let Some(obj) = entry.as_object_mut() {
                obj.remove("disabled");
                if obj.get("enabled") == Some(&Value::Bool(false)) {
                    obj.insert("enabled".into(), Value::Bool(true));
                }
            }
            vault_map.insert(name, entry);
        }
    }
    let vault_bytes = serde_json::to_vec_pretty(&vault_root)?;
    write_private_atomic(&servers_path, &vault_bytes)?;

    // 3. Mutate IDE config (remove or disable)
    for name in moved_servers.keys() {
        if disable_only {
            if let Some(obj) = server_obj.get_mut(name).and_then(Value::as_object_mut) {
                obj.insert("disabled".to_string(), Value::Bool(true));
            }
        } else {
            server_obj.remove(name);
        }
    }
    let updated_ide_bytes = serde_json::to_vec_pretty(&root)?;
    write_atomic_preserve_perms(ide_config_path, &updated_ide_bytes)?;

    // 4. Persist state.json so `mcpdiet restore` can revert cleanly
    let mut state = load_state()?;
    let canon_ide = fs::canonicalize(ide_config_path)
        .unwrap_or_else(|_| ide_config_path.to_path_buf())
        .display()
        .to_string();
    state.records.push(ApplyRecord {
        ide_config_path: canon_ide,
        backup_path: backup_path.display().to_string(),
        container_key,
        disable_only,
        moved_servers: moved_servers.clone(),
        applied_at_unix: ts,
        skill_dir: skill_dir.display().to_string(),
    });
    save_state(&state)?;

    Ok(ApplyResult {
        vault_servers_path: servers_path,
        backup_path,
        moved_names: moved_servers.into_keys().collect(),
    })
}

pub fn restore_diet(
    ide_config_filter: Option<&Path>,
    server_filter: &[String],
    from_backup: bool,
) -> Result<RestoreResult> {
    let mut state = load_state()?;
    if state.records.is_empty() {
        bail!("No previous `mcpdiet apply` records found to restore.");
    }

    let idx = if let Some(target) = ide_config_filter {
        let canon = fs::canonicalize(target)
            .unwrap_or_else(|_| target.to_path_buf())
            .display()
            .to_string();
        state
            .records
            .iter()
            .rposition(|r| r.ide_config_path == canon || Path::new(&r.ide_config_path) == target)
            .ok_or_else(|| anyhow!("No apply record found for {}", target.display()))?
    } else {
        state.records.len() - 1
    };

    let record = state.records[idx].clone();
    let ide_path = PathBuf::from(&record.ide_config_path);

    if from_backup {
        let backup_bytes = fs::read(&record.backup_path)
            .with_context(|| format!("Failed to read backup file {}", record.backup_path))?;
        write_atomic_preserve_perms(&ide_path, &backup_bytes)?;
        let restored_names: Vec<String> = record.moved_servers.keys().cloned().collect();
        remove_from_vault_servers(&restored_names)?;
        state.records.remove(idx);
        save_state(&state)?;
        return Ok(RestoreResult {
            ide_config_path: ide_path,
            restored_names,
        });
    }

    let raw_text = fs::read_to_string(&ide_path)
        .with_context(|| format!("Failed to read IDE config {}", ide_path.display()))?;
    let mut root: Value = serde_json::from_str(&raw_text)
        .with_context(|| format!("Failed to parse JSON in {}", ide_path.display()))?;

    if !root
        .get(&record.container_key)
        .map(Value::is_object)
        .unwrap_or(false)
    {
        root[&record.container_key] = Value::Object(Map::new());
    }

    let server_obj = root
        .get_mut(&record.container_key)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| anyhow!("Server map '{}' is not an object", record.container_key))?;

    let mut restored_names = Vec::new();
    let mut remaining = BTreeMap::new();
    for (name, original_entry) in &record.moved_servers {
        let should_restore = server_filter.is_empty() || server_filter.iter().any(|s| s == name);
        if should_restore {
            server_obj.insert(name.clone(), original_entry.clone());
            restored_names.push(name.clone());
        } else {
            remaining.insert(name.clone(), original_entry.clone());
        }
    }

    if restored_names.is_empty() {
        bail!("None of the requested --server names were found in the apply record.");
    }

    let updated = serde_json::to_vec_pretty(&root)?;
    write_atomic_preserve_perms(&ide_path, &updated)?;
    remove_from_vault_servers(&restored_names)?;

    if remaining.is_empty() {
        state.records.remove(idx);
    } else {
        state.records[idx].moved_servers = remaining;
    }
    save_state(&state)?;

    Ok(RestoreResult {
        ide_config_path: ide_path,
        restored_names,
    })
}

fn remove_from_vault_servers(names: &[String]) -> Result<()> {
    let servers_path = vault_servers_path()?;
    if !servers_path.is_file() {
        return Ok(());
    }
    let existing = fs::read_to_string(&servers_path)?;
    let mut vault_root: Value =
        serde_json::from_str(&existing).unwrap_or_else(|_| json!({ "mcpServers": {} }));
    if let Some(map) = vault_root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
    {
        for name in names {
            map.remove(name);
        }
    }
    let bytes = serde_json::to_vec_pretty(&vault_root)?;
    write_private_atomic(&servers_path, &bytes)
}

fn load_state() -> Result<VaultState> {
    let path = vault_state_path()?;
    if !path.is_file() {
        return Ok(VaultState::default());
    }
    let raw =
        fs::read_to_string(&path).with_context(|| format!("Failed to read {}", path.display()))?;
    serde_json::from_str(&raw).with_context(|| format!("Failed to parse {}", path.display()))
}

fn save_state(state: &VaultState) -> Result<()> {
    let path = vault_state_path()?;
    let bytes = serde_json::to_vec_pretty(state)?;
    write_private_atomic(&path, &bytes)
}
