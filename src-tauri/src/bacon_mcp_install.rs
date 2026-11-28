//! Discover `bacon-mcp` on desktop and register it in Kitty's `config.json`
//! or Claude Desktop's `claude_desktop_config.json`.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppMcpState {
    NotInstalled,
    Installed,
    Outdated,
    InvalidConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BaconMcpStatus {
    pub supported: bool,
    pub binary_path: Option<String>,
    pub kitty_config_path: Option<String>,
    pub kitty_detected: bool,
    pub kitty_state: AppMcpState,
    pub kitty_installed_command: Option<String>,
    pub claude_config_path: Option<String>,
    pub claude_detected: bool,
    pub claude_state: AppMcpState,
    pub installed_command: Option<String>,
}

/// Strip Windows verbatim path prefixes (`\\?\` / `\\?\UNC\`) so paths saved
/// into external config files or shown in the UI remain normal paths.
pub fn strip_verbatim_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.to_string()
    }
}

fn clean_path(path: PathBuf) -> PathBuf {
    let resolved = std::fs::canonicalize(&path).unwrap_or(path);
    #[cfg(windows)]
    {
        PathBuf::from(strip_verbatim_prefix(&resolved.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        resolved
    }
}

/// Locate the `bacon-mcp` executable for the current build/host.
pub fn bacon_mcp_path() -> Option<PathBuf> {
    if cfg!(target_os = "android") {
        return None;
    }
    let exe_name = if cfg!(windows) {
        "bacon-mcp.exe"
    } else {
        "bacon-mcp"
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(exe_name));
        }
    }
    if cfg!(debug_assertions) {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let target_name = if cfg!(windows) {
            "bacon-mcp-x86_64-pc-windows-msvc.exe"
        } else {
            "bacon-mcp"
        };
        candidates.push(manifest_dir.join("binaries").join(target_name));
        candidates.push(
            manifest_dir
                .join("../crates/bacon-mcp/target/release")
                .join(exe_name),
        );
        candidates.push(
            manifest_dir
                .join("../crates/bacon-mcp/target/debug")
                .join(exe_name),
        );
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(clean_path)
}

/// Default location of Kitty's configuration file on desktop.
pub fn kitty_config_path() -> Option<PathBuf> {
    if cfg!(target_os = "android") {
        return None;
    }
    dirs::config_dir().map(|dir| dir.join("Kitty").join("config.json"))
}

fn kitty_detected(config_path: Option<&Path>) -> bool {
    if config_path.is_some_and(|p| p.exists() || p.parent().is_some_and(Path::exists)) {
        return true;
    }
    #[cfg(windows)]
    if dirs::data_local_dir().is_some_and(|d| d.join("Kitty").join("kitty.exe").is_file()) {
        return true;
    }
    false
}

/// Default location of Claude Desktop's configuration file on desktop.
pub fn claude_desktop_config_path() -> Option<PathBuf> {
    if cfg!(target_os = "android") {
        return None;
    }
    dirs::config_dir().map(|dir| dir.join("Claude").join("claude_desktop_config.json"))
}

fn paths_equal(a: &str, b: &Path) -> bool {
    let left = strip_verbatim_prefix(a.trim());
    let right = strip_verbatim_prefix(&b.to_string_lossy());
    if cfg!(windows) {
        left.replace('/', "\\")
            .eq_ignore_ascii_case(&right.replace('/', "\\"))
    } else {
        left == right
    }
}

pub fn inspect_kitty_config(
    config_path: &Path,
    binary_path: Option<&Path>,
) -> (AppMcpState, Option<String>) {
    let text = match std::fs::read_to_string(config_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (AppMcpState::NotInstalled, None);
        }
        Err(_) => return (AppMcpState::InvalidConfig, None),
    };
    if text.trim().is_empty() {
        return (AppMcpState::NotInstalled, None);
    }
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return (AppMcpState::InvalidConfig, None);
    };
    let Some(root_obj) = root.as_object() else {
        return (AppMcpState::InvalidConfig, None);
    };
    let enabled = root_obj
        .get("bacon_mcp_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cmd = root_obj.get("bacon_mcp_path").and_then(Value::as_str);
    if !enabled {
        return (AppMcpState::NotInstalled, cmd.map(str::to_string));
    }
    match (cmd, binary_path) {
        (Some(c), Some(bp)) if paths_equal(c, bp) => {
            (AppMcpState::Installed, Some(c.to_string()))
        }
        _ => (AppMcpState::Outdated, cmd.map(str::to_string)),
    }
}

pub fn inspect_claude_config(
    config_path: &Path,
    binary_path: Option<&Path>,
) -> (AppMcpState, Option<String>) {
    let text = match std::fs::read_to_string(config_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (AppMcpState::NotInstalled, None);
        }
        Err(_) => return (AppMcpState::InvalidConfig, None),
    };
    if text.trim().is_empty() {
        return (AppMcpState::NotInstalled, None);
    }
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return (AppMcpState::InvalidConfig, None);
    };
    let Some(root_obj) = root.as_object() else {
        return (AppMcpState::InvalidConfig, None);
    };
    let servers = match root_obj.get("mcpServers") {
        None | Some(Value::Null) => return (AppMcpState::NotInstalled, None),
        Some(Value::Object(map)) => map,
        Some(_) => return (AppMcpState::InvalidConfig, None),
    };
    let Some(entry) = servers.get("bacon") else {
        return (AppMcpState::NotInstalled, None);
    };
    let cmd = entry.get("command").and_then(Value::as_str);
    match (cmd, binary_path) {
        (Some(c), Some(bp)) if paths_equal(c, bp) => {
            (AppMcpState::Installed, Some(c.to_string()))
        }
        _ => (AppMcpState::Outdated, cmd.map(str::to_string)),
    }
}

fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    text.push('\n');
    let tmp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut file =
            std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

fn read_or_empty_object(path: &Path, label: &str) -> Result<Value, String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(json!({})),
        Ok(text) => serde_json::from_str::<Value>(&text)
            .map_err(|e| format!("{label} is not valid JSON ({e}). Fix it manually before installing.")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("Could not read {}: {e}", path.display())),
    }
}

pub fn install_to_kitty_config(config_path: &Path, binary_path: &Path) -> Result<(), String> {
    let mut root = read_or_empty_object(config_path, "Kitty config")?;
    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| "Kitty config must be a JSON object.".to_string())?;
    root_obj.insert("bacon_mcp_enabled".to_string(), json!(true));
    root_obj.insert(
        "bacon_mcp_path".to_string(),
        json!(binary_path.to_string_lossy()),
    );
    write_json_atomic(config_path, &root)
}

pub fn uninstall_from_kitty_config(config_path: &Path) -> Result<(), String> {
    let text = match std::fs::read_to_string(config_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Could not read {}: {e}", config_path.display())),
    };
    if text.trim().is_empty() {
        return Ok(());
    }
    let mut root: Value =
        serde_json::from_str(&text).map_err(|e| format!("Kitty config is not valid JSON ({e})."))?;
    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| "Kitty config must be a JSON object.".to_string())?;
    let changed_enabled = root_obj
        .get("bacon_mcp_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let had_path = root_obj.remove("bacon_mcp_path").is_some();
    if changed_enabled || root_obj.contains_key("bacon_mcp_enabled") {
        root_obj.insert("bacon_mcp_enabled".to_string(), json!(false));
    }
    if changed_enabled || had_path {
        return write_json_atomic(config_path, &root);
    }
    Ok(())
}

pub fn install_to_claude_config(config_path: &Path, binary_path: &Path) -> Result<(), String> {
    let mut root = read_or_empty_object(config_path, "Claude Desktop config")?;
    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| "Claude Desktop config must be a JSON object.".to_string())?;

    let needs_servers_init = match root_obj.get("mcpServers") {
        None | Some(Value::Null) => true,
        Some(Value::Object(_)) => false,
        Some(_) => {
            return Err(
                "Claude Desktop config has a non-object \"mcpServers\" field. Fix it manually before installing."
                    .to_string(),
            );
        }
    };
    if needs_servers_init {
        root_obj.insert("mcpServers".to_string(), json!({}));
    }
    let servers = root_obj
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "Claude Desktop config \"mcpServers\" must be a JSON object.".to_string())?;

    servers.insert(
        "bacon".to_string(),
        json!({ "command": binary_path.to_string_lossy() }),
    );
    write_json_atomic(config_path, &root)
}

pub fn uninstall_from_claude_config(config_path: &Path) -> Result<(), String> {
    let text = match std::fs::read_to_string(config_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Could not read {}: {e}", config_path.display())),
    };
    if text.trim().is_empty() {
        return Ok(());
    }
    let mut root: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Claude Desktop config is not valid JSON ({e})."))?;
    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| "Claude Desktop config must be a JSON object.".to_string())?;

    match root_obj.get_mut("mcpServers") {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Object(servers)) => {
            if servers.remove("bacon").is_some() {
                return write_json_atomic(config_path, &root);
            }
        }
        Some(_) => {
            return Err(
                "Claude Desktop config has a non-object \"mcpServers\" field.".to_string(),
            );
        }
    }
    Ok(())
}

pub fn status() -> BaconMcpStatus {
    if cfg!(target_os = "android") {
        return BaconMcpStatus {
            supported: false,
            binary_path: None,
            kitty_config_path: None,
            kitty_detected: false,
            kitty_state: AppMcpState::NotInstalled,
            kitty_installed_command: None,
            claude_config_path: None,
            claude_detected: false,
            claude_state: AppMcpState::NotInstalled,
            installed_command: None,
        };
    }
    let binary = bacon_mcp_path();
    let kitty_cfg = kitty_config_path();
    let (kitty_state, kitty_installed_command) = match kitty_cfg.as_deref() {
        Some(path) => inspect_kitty_config(path, binary.as_deref()),
        None => (AppMcpState::NotInstalled, None),
    };
    let kitty_is_detected = kitty_detected(kitty_cfg.as_deref());

    let claude_cfg = claude_desktop_config_path();
    let (claude_state, installed_command) = match claude_cfg.as_deref() {
        Some(path) => inspect_claude_config(path, binary.as_deref()),
        None => (AppMcpState::NotInstalled, None),
    };
    let claude_detected = claude_cfg
        .as_deref()
        .is_some_and(|p| p.exists() || p.parent().is_some_and(Path::exists));
    BaconMcpStatus {
        supported: true,
        binary_path: binary.map(|p| p.to_string_lossy().into_owned()),
        kitty_config_path: kitty_cfg.map(|p| p.to_string_lossy().into_owned()),
        kitty_detected: kitty_is_detected,
        kitty_state,
        kitty_installed_command,
        claude_config_path: claude_cfg.map(|p| p.to_string_lossy().into_owned()),
        claude_detected,
        claude_state,
        installed_command,
    }
}

pub fn install_kitty() -> Result<BaconMcpStatus, String> {
    if cfg!(target_os = "android") {
        return Err("Bacon MCP is only available on desktop.".to_string());
    }
    let binary = bacon_mcp_path().ok_or_else(|| {
        "bacon-mcp executable was not found. Build crates/bacon-mcp with cargo build --release first."
            .to_string()
    })?;
    let config = kitty_config_path()
        .ok_or_else(|| "Could not locate Kitty's config directory.".to_string())?;
    install_to_kitty_config(&config, &binary)?;
    Ok(status())
}

pub fn uninstall_kitty() -> Result<BaconMcpStatus, String> {
    if cfg!(target_os = "android") {
        return Err("Bacon MCP is only available on desktop.".to_string());
    }
    let config = kitty_config_path()
        .ok_or_else(|| "Could not locate Kitty's config directory.".to_string())?;
    uninstall_from_kitty_config(&config)?;
    Ok(status())
}

pub fn install_claude() -> Result<BaconMcpStatus, String> {
    if cfg!(target_os = "android") {
        return Err("Bacon MCP is only available on desktop.".to_string());
    }
    let binary = bacon_mcp_path().ok_or_else(|| {
        "bacon-mcp executable was not found. Build crates/bacon-mcp with cargo build --release first."
            .to_string()
    })?;
    let config = claude_desktop_config_path()
        .ok_or_else(|| "Could not locate Claude Desktop's config directory.".to_string())?;
    install_to_claude_config(&config, &binary)?;
    Ok(status())
}

pub fn uninstall_claude() -> Result<BaconMcpStatus, String> {
    if cfg!(target_os = "android") {
        return Err("Bacon MCP is only available on desktop.".to_string());
    }
    let config = claude_desktop_config_path()
        .ok_or_else(|| "Could not locate Claude Desktop's config directory.".to_string())?;
    uninstall_from_claude_config(&config)?;
    Ok(status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_reports_not_installed_and_install_creates_it() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("Claude").join("claude_desktop_config.json");
        let bin = dir.path().join("bacon-mcp.exe");

        assert_eq!(
            inspect_claude_config(&cfg, Some(&bin)),
            (AppMcpState::NotInstalled, None)
        );

        install_to_claude_config(&cfg, &bin).unwrap();
        assert_eq!(
            inspect_claude_config(&cfg, Some(&bin)),
            (
                AppMcpState::Installed,
                Some(bin.to_string_lossy().into_owned())
            )
        );
    }

    #[test]
    fn install_and_uninstall_preserve_other_servers_and_keys() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("claude_desktop_config.json");
        let bin = dir.path().join("bacon-mcp.exe");
        std::fs::write(
            &cfg,
            r#"{
  "globalShortcut": "Ctrl+Space",
  "mcpServers": {
    "filesystem": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem"]
    }
  }
}"#,
        )
        .unwrap();

        install_to_claude_config(&cfg, &bin).unwrap();
        let parsed: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parsed["globalShortcut"], "Ctrl+Space");
        assert_eq!(parsed["mcpServers"]["filesystem"]["command"], "npx");
        assert_eq!(
            parsed["mcpServers"]["bacon"]["command"],
            bin.to_string_lossy().as_ref()
        );

        uninstall_from_claude_config(&cfg).unwrap();
        let parsed_after: Value =
            serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parsed_after["globalShortcut"], "Ctrl+Space");
        assert_eq!(parsed_after["mcpServers"]["filesystem"]["command"], "npx");
        assert!(parsed_after["mcpServers"].get("bacon").is_none());
    }

    #[test]
    fn different_command_path_reports_outdated_until_updated() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("claude_desktop_config.json");
        let old_bin = dir.path().join("old").join("bacon-mcp.exe");
        let new_bin = dir.path().join("new").join("bacon-mcp.exe");

        install_to_claude_config(&cfg, &old_bin).unwrap();
        assert_eq!(
            inspect_claude_config(&cfg, Some(&new_bin)),
            (
                AppMcpState::Outdated,
                Some(old_bin.to_string_lossy().into_owned())
            )
        );

        install_to_claude_config(&cfg, &new_bin).unwrap();
        assert_eq!(
            inspect_claude_config(&cfg, Some(&new_bin)),
            (
                AppMcpState::Installed,
                Some(new_bin.to_string_lossy().into_owned())
            )
        );
    }

    #[test]
    fn corrupt_or_non_object_config_is_refused_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("claude_desktop_config.json");
        let bin = dir.path().join("bacon-mcp.exe");

        let raw_bad_json = "{ not valid json";
        std::fs::write(&cfg, raw_bad_json).unwrap();
        assert_eq!(
            inspect_claude_config(&cfg, Some(&bin)),
            (AppMcpState::InvalidConfig, None)
        );
        assert!(install_to_claude_config(&cfg, &bin).is_err());
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), raw_bad_json);

        let raw_bad_servers = r#"{"mcpServers": ["not", "an", "object"]}"#;
        std::fs::write(&cfg, raw_bad_servers).unwrap();
        assert_eq!(
            inspect_claude_config(&cfg, Some(&bin)),
            (AppMcpState::InvalidConfig, None)
        );
        assert!(install_to_claude_config(&cfg, &bin).is_err());
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), raw_bad_servers);
    }

    #[test]
    fn kitty_missing_install_preserves_keys_and_uninstalls() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("Kitty").join("config.json");
        let bin = dir.path().join("bacon-mcp.exe");

        assert_eq!(
            inspect_kitty_config(&cfg, Some(&bin)),
            (AppMcpState::NotInstalled, None)
        );

        std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        std::fs::write(&cfg, r#"{"theme": "dark", "kitty_tools_enabled": true}"#).unwrap();

        install_to_kitty_config(&cfg, &bin).unwrap();
        assert_eq!(
            inspect_kitty_config(&cfg, Some(&bin)),
            (
                AppMcpState::Installed,
                Some(bin.to_string_lossy().into_owned())
            )
        );

        let parsed: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parsed["theme"], "dark");
        assert_eq!(parsed["kitty_tools_enabled"], true);
        assert_eq!(parsed["bacon_mcp_enabled"], true);
        assert_eq!(parsed["bacon_mcp_path"], bin.to_string_lossy().as_ref());

        uninstall_from_kitty_config(&cfg).unwrap();
        assert_eq!(
            inspect_kitty_config(&cfg, Some(&bin)),
            (AppMcpState::NotInstalled, None)
        );
        let parsed_after: Value =
            serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parsed_after["theme"], "dark");
        assert_eq!(parsed_after["bacon_mcp_enabled"], false);
        assert!(parsed_after.get("bacon_mcp_path").is_none());
    }

    #[test]
    fn kitty_outdated_path_and_corrupt_config_are_handled_safely() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.json");
        let old_bin = dir.path().join("old").join("bacon-mcp.exe");
        let new_bin = dir.path().join("new").join("bacon-mcp.exe");

        install_to_kitty_config(&cfg, &old_bin).unwrap();
        assert_eq!(
            inspect_kitty_config(&cfg, Some(&new_bin)),
            (
                AppMcpState::Outdated,
                Some(old_bin.to_string_lossy().into_owned())
            )
        );

        install_to_kitty_config(&cfg, &new_bin).unwrap();
        assert_eq!(
            inspect_kitty_config(&cfg, Some(&new_bin)),
            (
                AppMcpState::Installed,
                Some(new_bin.to_string_lossy().into_owned())
            )
        );

        let bad = "{ broken json";
        std::fs::write(&cfg, bad).unwrap();
        assert_eq!(
            inspect_kitty_config(&cfg, Some(&new_bin)),
            (AppMcpState::InvalidConfig, None)
        );
        assert!(install_to_kitty_config(&cfg, &new_bin).is_err());
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), bad);
    }

    #[test]
    fn strip_verbatim_prefix_handles_drive_and_unc_paths() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\D:\Coding Projects\Bacon\bacon-mcp.exe"),
            r"D:\Coding Projects\Bacon\bacon-mcp.exe"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\bacon-mcp.exe"),
            r"\\server\share\bacon-mcp.exe"
        );
        assert_eq!(
            strip_verbatim_prefix("/usr/local/bin/bacon-mcp"),
            "/usr/local/bin/bacon-mcp"
        );
    }
}
