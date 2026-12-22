//! The status loop: probe the engine every 5s, debounce degradation, emit
//! `stack://status`, re-attach when the shared daemon moved (desktop), and
//! self-heal the MCP registration about every two minutes.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use crate::state::{AppState, StackStatus, StartupPhase};

const TICK: Duration = Duration::from_secs(5);
const REATTACH_INTERVAL: Duration = Duration::from_secs(30);
const SELF_HEAL_EVERY_TICKS: u32 = 24;

pub fn spawn_health_loop(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut consecutive_failures: u32 = 0;
        let mut last_reattach = Instant::now();
        let mut tick: u32 = 0;
        loop {
            interval.tick().await;
            tick = tick.wrapping_add(1);
            let state = app.state::<AppState>();
            if *state
                .startup_phase
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                != StartupPhase::Ready
            {
                continue;
            }

            let port = state.bigtiny.lock().unwrap_or_else(|e| e.into_inner()).port;
            let up = match port {
                Some(port) => {
                    crate::lifecycle::bigtiny_proc::probe_health(
                        &crate::util::engine_http_client(),
                        port,
                    )
                    .await
                }
                None => false,
            };

            let current = state.status();
            let next = if up {
                consecutive_failures = 0;
                StackStatus::Ok
            } else {
                consecutive_failures += 1;
                // Two missed probes before declaring the engine down, so a
                // single slow answer does not flap the UI.
                if consecutive_failures >= 2 || current == StackStatus::BackendDown {
                    StackStatus::BackendDown
                } else {
                    current
                }
            };
            if next != current {
                state.set_status(next);
                let _ = app.emit("stack://status", next);
            }

            #[cfg(not(target_os = "android"))]
            if next == StackStatus::BackendDown
                && !state.restart_in_progress.load(Ordering::SeqCst)
                && last_reattach.elapsed() >= REATTACH_INTERVAL
            {
                last_reattach = Instant::now();
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::lifecycle::reattach(&app2).await {
                        tracing::debug!("re-attach failed: {e}");
                    }
                });
            }

            if up && tick % SELF_HEAL_EVERY_TICKS == 0 {
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::bigtiny::mcp::ensure_builtin_servers(&app2).await {
                        tracing::debug!("MCP self-heal: {e}");
                    }
                });
            }
        }
    });
}
