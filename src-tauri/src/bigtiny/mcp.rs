//! MCP server registration in the engine. Bacon registers four builtin rows:
//! `kitty-tools`, offered read-only (the approval gate in `crate::approvals`
//! is what enforces read-only — the engine has no per-row tool filter);
//! `kitty-web` (web search and page reading) and `plan` (the engine's own task
//! plan), which only comment threads and partner mode may use; and
//! `bacon-library` (`bacon-mcp`, desktop only), whose read tools let Ask
//! everything, comments and the partner search the library themselves. Every
//! turn pins the session's `tool_allow` to its `crate::approvals::ToolScope`,
//! and the gate checks the scope again.
//! The user's own servers are offered to comment threads and partner mode
//! only, and only those switched on there (`partner_tools`).
//! Desktop: the bundled stdio executable. Android: `in_process`, because
//! Android 10+ will not exec() from app-writable storage.
//!
//! The upsert/self-heal machinery is Kitty's pattern: create when missing,
//! patch on drift, connect when enabled but disconnected, noop otherwise.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::bigtiny::client::{ensure_client, BigTinyClient};
use crate::state::AppState;

pub const KITTY_TOOLS: &str = "kitty-tools";
pub const KITTY_WEB: &str = "kitty-web";
/// Bacon's own library server, as Bacon's chats use it.
pub const BACON_LIBRARY: &str = "bacon-library";
/// The engine's in-process task plan.
pub const PLAN: &str = "plan";
/// The rows Bacon owns. They are never one of the user's servers.
const BUILTIN: [&str; 4] = [KITTY_TOOLS, KITTY_WEB, BACON_LIBRARY, PLAN];
/// Secret-store id of the optional Brave Search API key kitty-web prefers.
pub const BRAVE_KEY: &str = "brave-search";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub transport: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub timeout_s: Option<i64>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error_message: Option<String>,
}

/// The daemon stores args/env/headers as JSON-string columns and enabled as
/// an int; normalize on the way in.
fn parse_server(v: &Value) -> Option<McpServer> {
    let mut normalized = v.clone();
    if let Some(enabled) = normalized.get("enabled").and_then(Value::as_i64) {
        normalized["enabled"] = json!(enabled != 0);
    }
    for key in ["args", "env", "headers"] {
        match normalized.get(key) {
            Some(Value::String(raw)) => {
                if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
                    normalized[key] = parsed;
                }
            }
            Some(Value::Null) | None => {
                normalized[key] = if key == "args" { json!([]) } else { json!({}) };
            }
            _ => {}
        }
    }
    serde_json::from_value(normalized).ok()
}

pub async fn list_servers(client: &BigTinyClient) -> Result<Vec<McpServer>, String> {
    let listing = client.get_json("/api/mcp/servers").await?;
    Ok(listing
        .get("servers")
        .and_then(|s| s.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| match parse_server(v) {
                    Some(s) => Some(s),
                    None => {
                        tracing::warn!("unparseable MCP row: {v}");
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default())
}

/// A row as the webview may see it: env and header values (API keys, bearer
/// tokens) blanked, their names kept.
pub fn redact(mut row: McpServer) -> McpServer {
    row.env.values_mut().for_each(String::clear);
    row.headers.values_mut().for_each(String::clear);
    row
}

/// The tool names in a `GET /api/mcp/servers/{id}/tools` answer, minus any
/// a user's server may not contribute (`approvals::is_reserved`).
fn tool_names(listing: &Value) -> Vec<String> {
    listing
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .filter_map(|t| t.get("name").and_then(Value::as_str))
                .filter(|name| !crate::approvals::is_reserved(name))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Tools enabled for comments and the writing partner, together with the MCP
/// server name that provides each tool (for live progress reporting).
#[derive(Debug, Clone, Default)]
pub struct PartnerTools {
    pub names: Vec<String>,
    pub server_by_tool: HashMap<String, String>,
}

/// The tools of the user's servers switched on for comments and the writing
/// partner (`config.partner_mcp_servers`) that are enabled now, plus a map from
/// each tool name to its server's display name. Builtin rows never count.
/// Anything that cannot be read is left out — the scope only ever narrows on an
/// error.
pub async fn partner_tools(app: &AppHandle, client: &BigTinyClient) -> PartnerTools {
    let chosen = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .partner_mcp_servers
        .clone();
    if chosen.is_empty() {
        return PartnerTools::default();
    }
    let servers = match list_servers(client).await {
        Ok(servers) => servers,
        Err(e) => {
            tracing::warn!("could not list MCP servers for the partner scope: {e}");
            return PartnerTools::default();
        }
    };
    let mut out = PartnerTools::default();
    for server in servers
        .iter()
        .filter(|s| s.enabled && chosen.contains(&s.id) && !BUILTIN.contains(&s.name.as_str()))
    {
        match client
            .get_json(&format!("/api/mcp/servers/{}/tools", server.id))
            .await
        {
            Ok(listing) => {
                for name in tool_names(&listing) {
                    out.server_by_tool
                        .entry(name.clone())
                        .or_insert_with(|| server.name.clone());
                    if !out.names.contains(&name) {
                        out.names.push(name);
                    }
                }
            }
            Err(e) => tracing::warn!(
                "could not list the tools of MCP server {}: {e}",
                server.name
            ),
        }
    }
    out
}

pub async fn create_server(client: &BigTinyClient, spec: &Value) -> Result<String, String> {
    let created = client.post_json("/api/mcp/servers", spec).await?;
    Ok(created["id"].as_str().unwrap_or_default().to_string())
}

pub async fn update_server(client: &BigTinyClient, id: &str, patch: &Value) -> Result<(), String> {
    client
        .patch_json(&format!("/api/mcp/servers/{id}"), patch)
        .await
        .map(|_| ())
}

pub async fn delete_server(client: &BigTinyClient, id: &str) -> Result<(), String> {
    client
        .delete(&format!("/api/mcp/servers/{id}"))
        .await
        .map(|_| ())
}

pub async fn connect_server(client: &BigTinyClient, id: &str) -> Result<(), String> {
    client
        .post_json(&format!("/api/mcp/servers/{id}/connect"), &json!({}))
        .await
        .map(|_| ())
}

/// What one pass of the self-heal should do with a builtin row.
#[derive(Debug, PartialEq)]
enum SyncAction {
    Create,
    Patch(Value),
    Connect,
    Noop,
}

fn decide_sync_action(existing: Option<&McpServer>, spec: &Value, enabled: bool) -> SyncAction {
    let Some(row) = existing else {
        return SyncAction::Create;
    };
    let mut patch = serde_json::Map::new();
    let str_field = |key: &str, current: Option<&str>| {
        let wanted = spec.get(key).and_then(Value::as_str);
        if wanted != current {
            Some((key.to_string(), json!(wanted)))
        } else {
            None
        }
    };
    if let Some((k, v)) = str_field("command", row.command.as_deref()) {
        patch.insert(k, v);
    }
    if let Some((k, v)) = str_field("transport", Some(row.transport.as_str())) {
        patch.insert(k, v);
    }
    let wanted_env: HashMap<String, String> = spec
        .get("env")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    if wanted_env != row.env {
        patch.insert("env".to_string(), json!(wanted_env));
    }
    // The spec carries no args (an empty list); any on the row are drift.
    let wanted_args: Vec<String> = spec
        .get("args")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    if wanted_args != row.args {
        patch.insert("args".to_string(), json!(wanted_args));
    }
    if let Some(wanted) = spec.get("timeout_s").and_then(Value::as_i64) {
        if row.timeout_s != Some(wanted) {
            patch.insert("timeout_s".to_string(), json!(wanted));
        }
    }
    if row.enabled != enabled {
        patch.insert("enabled".to_string(), json!(enabled));
    }
    if !patch.is_empty() {
        return SyncAction::Patch(Value::Object(patch));
    }
    if enabled && row.status != "connected" {
        return SyncAction::Connect;
    }
    SyncAction::Noop
}

static ENSURE_MUTEX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Register (and keep registered) Bacon's builtin rows. Idempotent; safe to
/// call from startup, the health loop and settings at once.
pub async fn ensure_builtin_servers(app: &AppHandle) -> Result<(), String> {
    let _guard = ENSURE_MUTEX.lock().await;
    let client = ensure_client(app)?;
    let rows = list_servers_with_retry(&client).await?;

    let (tools_enabled, web_enabled, library_enabled) = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        (
            cfg.kitty_tools_enabled,
            cfg.web_tools_enabled,
            cfg.library_tools_enabled,
        )
    };
    let mut first_err = None;
    let mut wanted = vec![
        (KITTY_TOOLS, kitty_tools_spec(), tools_enabled),
        (PLAN, plan_spec(), true),
    ];
    // Android has no such server, and a desktop build without one still works:
    // the prompts name these tools only as ones the model may have.
    match crate::bacon_mcp_install::bacon_mcp_path() {
        Some(exe) => wanted.push((BACON_LIBRARY, bacon_library_spec(&exe), library_enabled)),
        None => tracing::debug!("no bacon-mcp here; chats cannot search the library themselves"),
    }
    // A secret store that cannot be read right now is not "no key": skip the
    // kitty-web row this pass rather than patch the key out of its env.
    match crate::config::providers::get_secret_checked(BRAVE_KEY).await {
        Ok(brave) => wanted.push((KITTY_WEB, kitty_web_spec(brave.as_deref()), web_enabled)),
        Err(e) => {
            tracing::warn!("could not read the Brave key; kitty-web not synced this pass: {e}");
            first_err = Some("Could not read the secret store.".to_string());
        }
    }
    for (name, spec, enabled) in wanted {
        if let Err(e) = sync_row(&client, &rows, name, &spec, enabled).await {
            tracing::warn!("could not sync the {name} MCP row: {e}");
            first_err.get_or_insert(e);
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// Create, patch or connect one builtin row as `decide_sync_action` says.
async fn sync_row(
    client: &BigTinyClient,
    rows: &[McpServer],
    name: &str,
    spec: &Value,
    enabled: bool,
) -> Result<(), String> {
    let existing = rows.iter().find(|r| r.name == name);
    match decide_sync_action(existing, spec, enabled) {
        SyncAction::Create => {
            let mut body = spec.clone();
            body["enabled"] = json!(enabled);
            let id = create_server(client, &body).await?;
            if enabled {
                if let Err(e) = connect_server(client, &id).await {
                    tracing::warn!("{name} registered but did not connect: {e}");
                }
            }
        }
        SyncAction::Patch(patch) => {
            if let Some(row) = existing {
                update_server(client, &row.id, &patch).await?;
                if enabled && row.status != "connected" {
                    let _ = connect_server(client, &row.id).await;
                }
            }
        }
        SyncAction::Connect => {
            if let Some(row) = existing {
                connect_server(client, &row.id).await?;
            }
        }
        SyncAction::Noop => {}
    }
    Ok(())
}

/// The kitty-tools row: stdio bundled exe on desktop, in_process on Android.
/// `KITTY_PLUGIN_HOME` scopes the extraction cache to Bacon's own data dir
/// so Bacon and Kitty do not evict each other's cached documents.
fn kitty_tools_spec() -> Value {
    let mut env = HashMap::new();
    if let Ok(dir) = crate::config::config_dir() {
        env.insert(
            "KITTY_PLUGIN_HOME".to_string(),
            dir.to_string_lossy().into_owned(),
        );
    }
    #[cfg(target_os = "android")]
    {
        json!({
            "name": KITTY_TOOLS,
            "transport": "in_process",
            "command": KITTY_TOOLS,
            "env": env,
            "timeout_s": 120,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let command = crate::config::bundled_kitty_tools_path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| KITTY_TOOLS.to_string());
        json!({
            "name": KITTY_TOOLS,
            "transport": "stdio",
            "command": command,
            "env": env,
            "timeout_s": 120,
        })
    }
}

/// The kitty-web row. Its plugin home is Bacon's data dir like kitty-tools'
/// so a document it downloads (`lean_web_scrape` on a PDF) lands where the
/// read-only gate lets kitty-tools read it, and Bacon's caches stay apart
/// from Kitty's. With a Brave key, `lean_web_search` prefers Brave; without
/// one it asks Firecrawl and Wikipedia, key-free, and reads other engines'
/// result pages only when those give nothing.
fn kitty_web_spec(brave_key: Option<&str>) -> Value {
    let mut env = HashMap::new();
    if let Some(key) = brave_key.map(str::trim).filter(|k| !k.is_empty()) {
        env.insert("BRAVE_API_KEY".to_string(), key.to_string());
    }
    if let Ok(dir) = crate::config::config_dir() {
        env.insert(
            "KITTY_PLUGIN_HOME".to_string(),
            dir.to_string_lossy().into_owned(),
        );
    }
    #[cfg(target_os = "android")]
    {
        json!({
            "name": KITTY_WEB,
            "transport": "in_process",
            "command": KITTY_WEB,
            "env": env,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let command = crate::config::bundled_kitty_web_path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| KITTY_WEB.to_string());
        json!({
            "name": KITTY_WEB,
            "transport": "stdio",
            "command": command,
            "env": env,
        })
    }
}

/// The library server: the `bacon-mcp` executable other apps use, reading this
/// app's database. Only its read tools are ever offered to Bacon's own chats
/// (`crate::approvals::LIBRARY_TOOLS`).
fn bacon_library_spec(exe: &std::path::Path) -> Value {
    json!({
        "name": BACON_LIBRARY,
        "transport": "stdio",
        "command": exe.to_string_lossy(),
        "timeout_s": 60,
    })
}

/// The task plan runs inside the engine and needs no approval: it writes only
/// the chat's own plan.
fn plan_spec() -> Value {
    json!({
        "name": PLAN,
        "transport": "in_process",
        "command": PLAN,
        "timeout_s": 30,
    })
}

async fn list_servers_with_retry(client: &BigTinyClient) -> Result<Vec<McpServer>, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        match list_servers(client).await {
            Ok(rows) => return Ok(rows),
            Err(e) => {
                last = e;
                if attempt < 2 {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
            }
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_users_server_contributes_its_tools_but_no_reserved_names() {
        let listing = json!({ "tools": [
            { "name": "jira_search", "server_id": "s9" },
            { "name": "lean_file_write", "server_id": "s9" },
            { "name": "call_specialist", "server_id": "s9" },
            { "server_id": "s9" }
        ]});
        assert_eq!(tool_names(&listing), vec!["jira_search".to_string()]);
        assert!(tool_names(&json!({})).is_empty());
    }

    fn row(status: &str, enabled: bool) -> McpServer {
        McpServer {
            id: "s1".into(),
            name: KITTY_TOOLS.into(),
            transport: "stdio".into(),
            command: Some("kitty-tools.exe".into()),
            args: vec![],
            url: None,
            env: HashMap::new(),
            headers: HashMap::new(),
            timeout_s: Some(120),
            enabled,
            status: status.into(),
            error_message: None,
        }
    }

    fn spec() -> Value {
        json!({
            "name": KITTY_TOOLS,
            "transport": "stdio",
            "command": "kitty-tools.exe",
            "env": {},
        })
    }

    #[test]
    fn a_missing_row_is_created() {
        assert_eq!(decide_sync_action(None, &spec(), true), SyncAction::Create);
    }

    #[test]
    fn a_matching_connected_row_is_left_alone() {
        assert_eq!(
            decide_sync_action(Some(&row("connected", true)), &spec(), true),
            SyncAction::Noop
        );
    }

    #[test]
    fn a_matching_disconnected_row_is_reconnected() {
        assert_eq!(
            decide_sync_action(Some(&row("error", true)), &spec(), true),
            SyncAction::Connect
        );
    }

    #[test]
    fn drift_in_timeout_or_args_is_patched() {
        let mut with_timeout = spec();
        with_timeout["timeout_s"] = json!(120);
        let mut short = row("connected", true);
        short.timeout_s = Some(10);
        match decide_sync_action(Some(&short), &with_timeout, true) {
            SyncAction::Patch(patch) => assert_eq!(patch["timeout_s"], 120),
            other => panic!("expected patch, got {other:?}"),
        }
        let mut extra = row("connected", true);
        extra.args = vec!["--stray".into()];
        match decide_sync_action(Some(&extra), &spec(), true) {
            SyncAction::Patch(patch) => assert_eq!(patch["args"], json!([])),
            other => panic!("expected patch, got {other:?}"),
        }
    }

    #[test]
    fn drift_in_command_or_enabled_is_patched() {
        let mut changed = spec();
        changed["command"] = json!("elsewhere.exe");
        match decide_sync_action(Some(&row("connected", true)), &changed, true) {
            SyncAction::Patch(patch) => assert_eq!(patch["command"], "elsewhere.exe"),
            other => panic!("expected patch, got {other:?}"),
        }
        match decide_sync_action(Some(&row("connected", true)), &spec(), false) {
            SyncAction::Patch(patch) => assert_eq!(patch["enabled"], false),
            other => panic!("expected patch, got {other:?}"),
        }
    }

    #[test]
    fn json_string_columns_are_normalized() {
        let raw = json!({
            "id": "s1", "name": "x", "transport": "stdio",
            "args": "[\"--flag\"]",
            "env": "{\"A\":\"1\"}",
            "headers": "{}",
            "enabled": 1,
            "status": "connected",
        });
        let parsed = parse_server(&raw).unwrap();
        assert_eq!(parsed.args, vec!["--flag"]);
        assert_eq!(parsed.env.get("A").map(String::as_str), Some("1"));
        assert!(parsed.enabled);
    }

    #[test]
    fn null_columns_are_normalized() {
        let raw = json!({
            "id": "s1", "name": "x", "transport": "stdio",
            "args": null, "env": null, "headers": null,
            "enabled": 1, "status": "connected",
        });
        let parsed = parse_server(&raw).unwrap();
        assert!(parsed.args.is_empty());
        assert!(parsed.env.is_empty());
        assert!(parsed.headers.is_empty());
    }

    #[test]
    fn the_brave_key_goes_into_kitty_webs_env_only_when_set() {
        assert_eq!(
            kitty_web_spec(Some(" bk ")).pointer("/env/BRAVE_API_KEY"),
            Some(&json!("bk"))
        );
        assert!(kitty_web_spec(None).pointer("/env/BRAVE_API_KEY").is_none());
        assert!(kitty_web_spec(Some("  "))
            .pointer("/env/BRAVE_API_KEY")
            .is_none());
    }

    #[test]
    fn listed_rows_never_carry_secret_values() {
        let mut row = row("connected", true);
        row.env.insert("BRAVE_API_KEY".into(), "secret".into());
        row.headers
            .insert("Authorization".into(), "Bearer secret".into());
        let redacted = redact(row);
        assert_eq!(redacted.env["BRAVE_API_KEY"], "");
        assert_eq!(redacted.headers["Authorization"], "");
    }
}
