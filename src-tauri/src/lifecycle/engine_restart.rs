//! Cooperative restart of the shared daemon. Bacon never kills it: it asks
//! (`POST /api/admin/restart`), the engine refuses while another app is
//! attached or any app is mid-turn, and Bacon reports who is in the way.

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::lifecycle::bigtiny_env::SpawnSnapshot;
use crate::state::AppState;

/// Whether the configured launch differs from what the running daemon was
/// started with (only meaningful when Bacon spawned it).
pub fn needs_restart(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let handle = state.bigtiny.lock().unwrap_or_else(|e| e.into_inner());
    if !handle.spawned_by_us || handle.port.is_none() {
        return false;
    }
    let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
    let configured = SpawnSnapshot::from_config(&cfg);
    let running = state
        .spawn_snapshot
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    running.as_ref() != Some(&configured)
}

/// Ask the engine to restart, then re-attach. `force` overrides only the
/// attached-apps check, never a running turn.
pub async fn restart_now(app: &AppHandle, force: bool) -> Result<Value, String> {
    let client = crate::bigtiny::client::ensure_client(app)?;
    let answer = client
        .post_json("/api/admin/restart", &json!({ "force": force }))
        .await?;
    let accepted = answer
        .get("accepted")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !accepted {
        let _ = app.emit(
            "engine://restart-state",
            json!({ "state": "blocked", "blocked_by": answer["blocked_by"] }),
        );
        return Ok(answer);
    }

    let _ = app.emit("engine://restart-state", json!({ "state": "restarting" }));
    let old_instance = app
        .state::<AppState>()
        .bigtiny
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .instance_id
        .clone();
    wait_for_exit(app, old_instance.as_deref()).await;

    #[cfg(not(target_os = "android"))]
    {
        crate::lifecycle::reattach(app).await?;
    }
    #[cfg(target_os = "android")]
    {
        // In-process: start-up settings apply the next time Bacon starts.
        let _ = app.emit("engine://restart-state", json!({ "state": "next-launch" }));
    }
    Ok(answer)
}

async fn wait_for_exit(app: &AppHandle, old_instance: Option<&str>) {
    let client = crate::util::engine_http_client();
    let port = app
        .state::<AppState>()
        .bigtiny
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .port;
    let Some(port) = port else { return };
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let resp = client
            .get(format!("http://127.0.0.1:{port}/api/health"))
            .timeout(std::time::Duration::from_secs(2))
            .send()
            .await;
        match resp {
            Err(_) => return,
            Ok(resp) => {
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let instance = body.get("instance_id").and_then(Value::as_str);
                if instance != old_instance {
                    return;
                }
            }
        }
    }
}
