//! MCP server commands: generic proxies over the engine's rows, plus the
//! read-only kitty-tools builtin toggle.

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::bigtiny::client::ensure_client;
use crate::bigtiny::mcp::{self, McpServer};
use crate::config;
use crate::state::AppState;

#[tauri::command]
pub async fn list_mcp_servers(app: AppHandle) -> Result<Vec<McpServer>, String> {
    let client = ensure_client(&app)?;
    mcp::list_servers(&client).await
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
    mcp::delete_server(&client, &id).await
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
        .unwrap()
        .kitty_tools_enabled)
}

#[tauri::command]
pub async fn get_web_tools_enabled(app: AppHandle) -> Result<bool, String> {
    Ok(app
        .state::<AppState>()
        .config
        .lock()
        .unwrap()
        .web_tools_enabled)
}

/// The kitty-web row. Even when on, only comment threads and partner mode
/// are offered its tools (see `crate::approvals::ToolScope`).
#[tauri::command]
pub async fn set_web_tools_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap();
        cfg.web_tools_enabled = enabled;
        config::save(&cfg)?;
    }
    mcp::ensure_builtin_servers(&app).await
}

#[tauri::command]
pub async fn set_kitty_tools_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap();
        cfg.kitty_tools_enabled = enabled;
        config::save(&cfg)?;
    }
    mcp::ensure_builtin_servers(&app).await
}
