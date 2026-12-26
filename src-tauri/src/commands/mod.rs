pub mod approvals;
pub mod ask;
pub mod comments;
pub mod config;
pub mod decision_model;
pub mod diagnostics;
pub mod export;
pub mod filing;
pub mod images;
pub mod links;
pub mod mcp_servers;
pub mod models;
pub mod notes;
pub mod partner;
pub mod pdf;
pub mod provider;
pub mod quoting;
pub mod reference;
pub mod search;
pub mod sorting;
pub mod sources;
pub mod stack;
pub mod style;
pub mod taxonomy;
pub mod titles;
pub mod turns;
pub mod vault;
pub mod vision;

use tauri::{AppHandle, Manager};

use crate::state::AppState;

pub(crate) fn pool(app: &AppHandle) -> Result<sqlx::SqlitePool, String> {
    app.state::<AppState>()
        .db
        .get()
        .cloned()
        .ok_or_else(|| "The notes database is not ready yet".to_string())
}
