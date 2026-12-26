//! Settings commands. Writes go through `patch_config` (only the fields that
//! changed); every save emits `config://changed` via the on-saved hook.

use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::config::{self, Config};
use crate::state::AppState;

#[tauri::command]
pub async fn get_config(app: AppHandle) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let cfg = state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    Ok(cfg)
}

#[tauri::command]
pub async fn patch_config(app: AppHandle, patch: Value) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let catalog = crate::ai_models::cached_catalog(&app);
    let (next, models_changed) = {
        let current = state.config.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = config::patched(&current, &patch)?;
        // Tagging and organizing also reads images: only such a model.
        for m in [
            next.ai_defaults.organize.model.as_ref(),
            next.ai_defaults
                .organize
                .fallback
                .as_ref()
                .map(|f| &f.model),
        ]
        .into_iter()
        .flatten()
        {
            if !crate::ai_models::is_vision(&next, m, &catalog) {
                return Err(format!(
                    "{} cannot read images, so it cannot tag and organize",
                    m.model
                ));
            }
        }
        next.drop_missing_models();
        next.refresh_app_default();
        let changed =
            next.ai_defaults != current.ai_defaults || next.summary_model != current.summary_model;
        (next, changed)
    };
    let prev = state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    *state.config.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
    if let Err(e) = config::save(&next) {
        *state.config.lock().unwrap_or_else(|e| e.into_inner()) = prev;
        return Err(e);
    }
    if models_changed {
        // The engine's app default, row models and the filer's pin follow
        // the choices; new models get their reasoning levels looked up.
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = crate::bigtiny::providers::sync_all_providers(&app).await {
                tracing::warn!("provider sync after an AI model change: {e}");
            }
        });
    }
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
