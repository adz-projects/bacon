//! Engine status and the cooperative restart.

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::lifecycle::engine_restart;
use crate::state::{AppState, StackStatus, StartupPhase};

#[derive(Debug, Clone, Serialize)]
pub struct EngineInfo {
    pub status: StackStatus,
    pub port: Option<u16>,
    pub instance_id: Option<String>,
    pub daemon_version: Option<String>,
    pub spawned_by_us: bool,
    pub restart_needed: bool,
    pub startup_error: Option<String>,
}

#[tauri::command]
pub async fn get_stack_status(app: AppHandle) -> Result<StackStatus, String> {
    Ok(app.state::<AppState>().status())
}

#[tauri::command]
pub async fn get_startup_phase(app: AppHandle) -> Result<StartupPhase, String> {
    Ok(*app
        .state::<AppState>()
        .startup_phase
        .lock()
        .unwrap_or_else(|e| e.into_inner()))
}

#[tauri::command]
pub async fn get_engine_info(app: AppHandle) -> Result<EngineInfo, String> {
    let state = app.state::<AppState>();
    let handle = state
        .bigtiny
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let startup_error = state
        .startup_error
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    Ok(EngineInfo {
        status: state.status(),
        port: handle.port,
        instance_id: handle.instance_id,
        daemon_version: handle.daemon_version,
        spawned_by_us: handle.spawned_by_us,
        restart_needed: engine_restart::needs_restart(&app),
        startup_error,
    })
}

#[tauri::command]
pub async fn restart_backend(app: AppHandle, force: bool) -> Result<Value, String> {
    engine_restart::restart_now(&app, force).await
}
