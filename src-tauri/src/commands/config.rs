//! Settings commands. Writes go through `patch_config` (only the fields that
//! changed); every save emits `config://changed` via the on-saved hook.

use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::config::{self, Config};
use crate::state::AppState;

#[tauri::command]
pub async fn get_config(app: AppHandle) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap().clone();
    Ok(cfg)
}

#[tauri::command]
pub async fn patch_config(app: AppHandle, patch: Value) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let next = {
        let current = state.config.lock().unwrap();
        config::patched(&current, &patch)?
    };
    config::save(&next)?;
    *state.config.lock().unwrap() = next.clone();
    Ok(next)
}

#[tauri::command]
pub async fn get_config_recovered(app: AppHandle) -> Result<bool, String> {
    Ok(app.state::<AppState>().config_recovered)
}

/// Settings → Advanced → Danger zone. `kind` is `database` (notes and sources)
/// or `everything` (also settings and stored keys). Carried out as the app
/// restarts, before the database is opened again.
#[tauri::command]
pub async fn reset_app(app: AppHandle, kind: String) -> Result<(), String> {
    let kind = crate::reset::ResetKind::parse(&kind).ok_or("Unknown reset")?;
    crate::reset::request(kind).map_err(|e| {
        tracing::warn!("could not request a reset: {e}");
        "Could not prepare the reset".to_string()
    })?;
    app.request_restart();
    Ok(())
}
