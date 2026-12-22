//! Finding and keeping the engine. Nothing above this module knows whether
//! the daemon is a shared process (desktop) or hosted in-process (Android).

pub mod app_events;
pub mod bigtiny_app_key;
#[cfg(target_os = "android")]
pub mod bigtiny_embedded;
pub mod bigtiny_env;
pub mod bigtiny_proc;
#[cfg(not(target_os = "android"))]
pub mod bigtiny_v2;
pub mod engine_restart;
pub mod health;

use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager};

use crate::state::{AppState, DaemonHandle, StackStatus, StartupPhase};

/// Start the stack: health loop first, then the attach/spawn task. Every exit
/// path (including panic) publishes `Ready` so the UI never waits forever.
pub fn start_stack(app: &AppHandle) {
    health::spawn_health_loop(app);

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = start_stack_inner(&app).await;
        let state = app.state::<AppState>();
        *state
            .startup_phase
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = StartupPhase::Ready;
        let _ = app.emit("stack://startup-phase", StartupPhase::Ready);
        if let Err(e) = result {
            tracing::error!("stack startup failed: {e}");
            *state
                .startup_error
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(e);
            state.set_status(StackStatus::BackendDown);
            let _ = app.emit("stack://status", StackStatus::BackendDown);
        }
    });
}

async fn start_stack_inner(app: &AppHandle) -> Result<(), String> {
    let snap = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        bigtiny_env::SpawnSnapshot::from_config(&cfg)
    };

    #[cfg(target_os = "android")]
    let handle = bigtiny_embedded::start(&snap).await?;
    #[cfg(not(target_os = "android"))]
    let handle = bigtiny_v2::locate(&snap).await?;

    install_handle(app, handle).await;
    Ok(())
}

/// The one path every attach goes through: first start, restart, re-attach.
pub async fn install_handle(app: &AppHandle, handle: DaemonHandle) {
    {
        let state = app.state::<AppState>();
        let snap = {
            let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
            bigtiny_env::SpawnSnapshot::from_config(&cfg)
        };
        *state
            .spawn_snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(snap);
        *state.bigtiny.lock().unwrap_or_else(|e| e.into_inner()) = handle;
        *state
            .startup_error
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        state.set_status(StackStatus::Ok);
    }
    let _ = app.emit("stack://status", StackStatus::Ok);

    if let Err(e) = crate::bigtiny::providers::sync_all_providers(app).await {
        tracing::warn!("provider sync at attach: {e}");
    }
    if let Err(e) = crate::bigtiny::mcp::ensure_builtin_servers(app).await {
        tracing::warn!("MCP registration at attach: {e}");
    }
    disable_memory_plugins(app).await;
    app_events::apply_approval_policy(app).await;
    app_events::ensure_running(app);
    crate::bigtiny::embeddings::spawn_index_sweep(app);
    if let Ok(client) = crate::bigtiny::client::ensure_client(app) {
        let organize = app
            .state::<AppState>()
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ai_defaults
            .organize
            .model
            .clone();
        if let Err(e) = crate::bigtiny::specialists::ensure_filer(&client, organize.as_ref()).await
        {
            tracing::warn!("could not register the filing specialist: {e}");
        }
        if let Err(e) =
            crate::bigtiny::specialists::ensure_genre_classifier(&client, organize.as_ref()).await
        {
            tracing::warn!("could not register the genre classifier specialist: {e}");
        }
    }
}

/// Bacon is the memory: the engine's two memory plugins would build a
/// parallel, hidden memory of the same material, so they are explicitly off
/// for app `bacon`. Per-app via the route, never via spawn env (which would
/// set the daemon-wide default another app inherits).
async fn disable_memory_plugins(app: &AppHandle) {
    let Ok(client) = crate::bigtiny::client::ensure_client(app) else {
        return;
    };
    for plugin in ["pathway", "memorabilia"] {
        if let Err(e) = client
            .put_json(
                &format!("/api/apps/me/plugins/{plugin}"),
                &serde_json::json!({ "enabled": false }),
            )
            .await
        {
            tracing::warn!("could not disable {plugin} for bacon: {e}");
        }
    }
}

/// Re-attach to the shared daemon (desktop). Guarded so a restart and the
/// health loop cannot race two attaches.
#[cfg(not(target_os = "android"))]
pub async fn reattach(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    if state
        .restart_in_progress
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(());
    }
    let result = async {
        let snap = {
            let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
            bigtiny_env::SpawnSnapshot::from_config(&cfg)
        };
        let handle = bigtiny_v2::locate(&snap).await?;
        install_handle(app, handle).await;
        Ok::<(), String>(())
    }
    .await;
    state.restart_in_progress.store(false, Ordering::SeqCst);
    result
}

/// Teardown. Deliberately a no-op: the shared daemon must survive Bacon
/// exiting (another app may be mid-turn), and the Android engine lives and
/// dies with this process.
pub fn shutdown(_app: &AppHandle) {}
