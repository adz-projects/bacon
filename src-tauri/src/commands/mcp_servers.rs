//! MCP server commands: generic proxies over the engine's rows, plus the
//! read-only kitty-tools builtin toggle.

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::bacon_mcp_install::{self, BaconMcpStatus};
use crate::bigtiny::client::ensure_client;
use crate::bigtiny::mcp::{self, McpServer};
use crate::config;
use crate::config::providers::{delete_secret_async, get_secret_checked, set_secret_async};
use crate::state::AppState;

#[tauri::command]
pub async fn list_mcp_servers(app: AppHandle) -> Result<Vec<McpServer>, String> {
    let client = ensure_client(&app)?;
    // Env and headers hold keys and tokens; the webview never sees them.
    Ok(mcp::list_servers(&client)
        .await?
        .into_iter()
        .map(mcp::redact)
        .collect())
}

#[tauri::command]
pub async fn add_mcp_server(app: AppHandle, spec: Value) -> Result<String, String> {
    let client = ensure_client(&app)?;
    let id = mcp::create_server(&client, &spec).await?;
    if spec.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
        if let Err(e) = mcp::connect_server(&client, &id).await {
            let _ = mcp::delete_server(&client, &id).await;
            return Err(format!("The server was saved but did not connect: {e}"));
        }
    }
    Ok(id)
}

#[tauri::command]
pub async fn update_mcp_server(app: AppHandle, id: String, patch: Value) -> Result<(), String> {
    let client = ensure_client(&app)?;
    mcp::update_server(&client, &id, &patch).await
}

#[tauri::command]
pub async fn delete_mcp_server(app: AppHandle, id: String) -> Result<(), String> {
    let client = ensure_client(&app)?;
    mcp::delete_server(&client, &id).await?;
    let state = app.state::<AppState>();
    let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
    if cfg.partner_mcp_servers.contains(&id) {
        cfg.partner_mcp_servers.retain(|s| s != &id);
        config::save(&cfg)?;
    }
    Ok(())
}

/// Ids of the user's servers that comment threads and the writing partner
/// may use (nothing else ever may).
#[tauri::command]
pub async fn get_partner_mcp_servers(app: AppHandle) -> Result<Vec<String>, String> {
    Ok(app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .partner_mcp_servers
        .clone())
}

/// Switch one of the user's servers on or off for comments and the partner.
/// Takes effect on the next turn: every turn re-pins the session's tools.
#[tauri::command]
pub async fn set_mcp_server_partner(app: AppHandle, id: String, on: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
    cfg.partner_mcp_servers.retain(|s| s != &id);
    if on {
        cfg.partner_mcp_servers.push(id);
    }
    config::save(&cfg)
}

#[tauri::command]
pub async fn set_mcp_server_enabled(
    app: AppHandle,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let client = ensure_client(&app)?;
    mcp::update_server(&client, &id, &json!({ "enabled": enabled })).await?;
    if enabled {
        mcp::connect_server(&client, &id).await?;
    }
    Ok(())
}

#[tauri::command]
pub async fn connect_mcp_server(app: AppHandle, id: String) -> Result<(), String> {
    let client = ensure_client(&app)?;
    mcp::connect_server(&client, &id).await
}

#[tauri::command]
pub async fn get_kitty_tools_enabled(app: AppHandle) -> Result<bool, String> {
    Ok(app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .kitty_tools_enabled)
}

#[tauri::command]
pub async fn get_web_tools_enabled(app: AppHandle) -> Result<bool, String> {
    Ok(app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .web_tools_enabled)
}

/// The kitty-web row. Even when on, only comment threads and partner mode
/// are offered its tools (see `crate::approvals::ToolScope`).
#[tauri::command]
pub async fn set_web_tools_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.web_tools_enabled = enabled;
        config::save(&cfg)?;
    }
    mcp::ensure_builtin_servers(&app).await
}

#[tauri::command]
pub async fn get_library_tools_enabled(app: AppHandle) -> Result<bool, String> {
    Ok(app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .library_tools_enabled)
}

/// The bacon-library row: Ask everything, folder chat, comments and the partner
/// searching the library while they answer. A folder chat searches only its own
/// folder, and no chat the vault.
#[tauri::command]
pub async fn set_library_tools_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.library_tools_enabled = enabled;
        config::save(&cfg)?;
    }
    mcp::ensure_builtin_servers(&app).await
}

/// Whether a Brave Search key is stored (never the key itself).
#[tauri::command]
pub async fn get_brave_key_set() -> Result<bool, String> {
    get_secret_checked(mcp::BRAVE_KEY)
        .await
        .map(|k| k.is_some())
        .map_err(|e| {
            tracing::warn!("could not read the Brave key: {e}");
            "Could not read the secret store.".to_string()
        })
}

/// `Some(key)` stores it, `Some("")` clears it; then kitty-web's row is
/// re-synced so the next search uses (or stops using) Brave.
#[tauri::command]
pub async fn set_brave_key(app: AppHandle, api_key: Option<String>) -> Result<(), String> {
    match api_key {
        Some(k) if !k.trim().is_empty() => set_secret_async(mcp::BRAVE_KEY, k.trim())
            .await
            .map_err(|e| {
                tracing::warn!("could not store the Brave key: {e}");
                "Could not store the key securely.".to_string()
            })?,
        Some(_) => delete_secret_async(mcp::BRAVE_KEY).await,
        None => return Ok(()),
    }
    mcp::ensure_builtin_servers(&app).await
}

#[tauri::command]
pub async fn set_kitty_tools_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.kitty_tools_enabled = enabled;
        config::save(&cfg)?;
    }
    mcp::ensure_builtin_servers(&app).await
}

#[tauri::command]
pub async fn bacon_mcp_status() -> Result<BaconMcpStatus, String> {
    tokio::task::spawn_blocking(bacon_mcp_install::status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_bacon_mcp_kitty() -> Result<BaconMcpStatus, String> {
    tokio::task::spawn_blocking(bacon_mcp_install::install_kitty)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn uninstall_bacon_mcp_kitty() -> Result<BaconMcpStatus, String> {
    tokio::task::spawn_blocking(bacon_mcp_install::uninstall_kitty)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn install_bacon_mcp_claude() -> Result<BaconMcpStatus, String> {
    tokio::task::spawn_blocking(bacon_mcp_install::install_claude)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn uninstall_bacon_mcp_claude() -> Result<BaconMcpStatus, String> {
    tokio::task::spawn_blocking(bacon_mcp_install::uninstall_claude)
        .await
        .map_err(|e| e.to_string())?
}
