//! Bacon's one listener on the daemon's per-app event stream
//! (`GET /api/apps/me/events`). Approvals that pause while nobody is
//! listening are collected after every (re)connect. SSE framing comes from
//! `bigtiny2-client` — never hand-rolled.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use bigtiny2_client::sse::{drain_complete_frames, parse_frame};
use bigtiny2_protocol::{SSEEvent, SSEEventType};
use futures_util::StreamExt;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::approvals::{self, PauseContext, PauseOutcome};
use crate::state::AppState;

/// Three missed keepalives (the engine sends one every 15s).
const SILENCE_LIMIT: Duration = Duration::from_secs(45);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// How long the event stream's response headers may take.
const CONNECT_LIMIT: Duration = Duration::from_secs(15);

/// Start the listener, once per process. Safe to call on every attach.
pub fn ensure_running(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.app_events_started.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut backoff = Duration::from_secs(1);
        loop {
            match listen_once(&app).await {
                Ok(()) => backoff = Duration::from_secs(1),
                Err(e) => tracing::debug!("app event stream: {e}"),
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    });
}

async fn listen_once(app: &AppHandle) -> Result<(), String> {
    let client = crate::bigtiny::client::ensure_client(app)?;
    // Bounded: a daemon that accepts the connection but never sends headers
    // would otherwise park this task forever, and the reconnect loop (and
    // with it every approval) would never run again.
    let resp = tokio::time::timeout(
        CONNECT_LIMIT,
        client
            .request_stream(reqwest::Method::GET, "/api/apps/me/events")
            .send(),
    )
    .await
    .map_err(|_| "the engine did not answer the event stream request".to_string())?
    .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("the engine answered {}", resp.status()));
    }
    recover_pending(app).await;

    let mut bytes = resp.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    let mut scan_from = 0usize;
    loop {
        let chunk = match tokio::time::timeout(SILENCE_LIMIT, bytes.next()).await {
            Err(_) => return Err("no keepalive; reconnecting".into()),
            Ok(None) => return Ok(()),
            Ok(Some(Err(e))) => return Err(e.to_string()),
            Ok(Some(Ok(chunk))) => chunk,
        };
        buffer.extend_from_slice(&chunk);
        for frame in drain_complete_frames(&mut buffer, &mut scan_from) {
            if frame.trim_start().starts_with(": lagged") {
                tracing::warn!("app event stream lagged; re-syncing approvals");
                let app = app.clone();
                tauri::async_runtime::spawn(async move { recover_pending(&app).await });
                continue;
            }
            if let Some(frame) = parse_frame(&frame) {
                handle(app, frame.event);
            }
        }
    }
}

fn handle(app: &AppHandle, event: SSEEvent) {
    match event.event_type {
        SSEEventType::HitlPause => {
            let (Some(action_id), Some(session_id)) = (event.action_id, event.session_id) else {
                return;
            };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                on_pause(
                    &app,
                    action_id,
                    session_id,
                    event.tool_name.unwrap_or_default(),
                    event.tool_args.unwrap_or(Value::Null),
                    event.escalated,
                    event.content,
                )
                .await;
            });
        }
        SSEEventType::HitlResolved => {
            if let Some(action_id) = event.action_id {
                let state = app.state::<AppState>();
                state
                    .pending_approvals
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&action_id);
                state
                    .awaiting_approvals
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&action_id);
                let _ = app.emit(
                    "approval://resolved",
                    json!({
                        "action_id": action_id,
                        "session_id": event.session_id,
                        "timed_out": event.error_type.as_deref() == Some("approval_timeout"),
                    }),
                );
            }
        }
        SSEEventType::CartridgeProgress => {
            if let (Some(run_id), Some(run)) = (event.run_id, event.run) {
                let tx = app
                    .state::<AppState>()
                    .cartridge_watchers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&run_id)
                    .cloned();
                if let Some(tx) = tx {
                    let _ = tx.send(run);
                }
            }
        }
        _ => {}
    }
}

/// Evaluate a paused tool call: auto-allow safe reads inside Bacon's data,
/// session grants, or saved rules; hard-deny writes/shell/private files; and
/// ask the user with a friendly HITL card for external reads or escalated calls.
async fn on_pause(
    app: &AppHandle,
    action_id: String,
    session_id: String,
    tool_name: String,
    tool_args: Value,
    escalated: bool,
    engine_reason: Option<String>,
) {
    {
        let state = app.state::<AppState>();
        if state
            .pending_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&action_id)
            || state
                .awaiting_approvals
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&action_id)
        {
            return;
        }
    }
    let Some(_handling) = Handling::claim(&action_id) else {
        return;
    };

    let data_dir = crate::config::config_dir().unwrap_or_default();
    // What a chat may do follows from what it is; a session Bacon cannot
    // place gets the narrowest scope.
    let (scope, folder, granted, saved_rules, origin) = match crate::commands::pool(app) {
        Ok(pool) => {
            let scope = crate::db::approval_rules::session_scope(&pool, &session_id).await;
            let folder = if scope == approvals::ToolScope::Folder {
                crate::db::approval_rules::folder_reach(&pool, &session_id)
                    .await
                    .unwrap_or_else(|e| {
                        tracing::warn!("could not read what a folder chat covers: {e}");
                        None
                    })
            } else {
                None
            };
            // Paths the user named in this chat are readable too, while the
            // setting is on (switching it off withdraws every grant).
            let on = app
                .state::<AppState>()
                .config
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .grant_mentioned_paths;
            let granted = if on {
                crate::grants::for_session(&pool, &session_id)
                    .await
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let saved_rules = crate::db::approval_rules::root_paths(&pool)
                .await
                .unwrap_or_default();
            let origin = crate::db::approval_rules::session_origin(&pool, &session_id).await;
            (scope, folder, granted, saved_rules, origin)
        }
        Err(_) => (
            approvals::ToolScope::Folder,
            None,
            Vec::new(),
            Vec::new(),
            "From an active AI turn".to_string(),
        ),
    };
    // The user's servers switched on for comments and the partner.
    let partner_tools = match (scope, crate::bigtiny::client::ensure_client(app)) {
        (approvals::ToolScope::LibraryAndWeb, Ok(client)) => {
            crate::bigtiny::mcp::partner_tools(app, &client).await
        }
        _ => crate::bigtiny::mcp::PartnerTools::default(),
    };

    let outcome = approvals::evaluate_pause(&PauseContext {
        action_id: &action_id,
        session_id: &session_id,
        scope,
        tool_name: &tool_name,
        tool_args: &tool_args,
        data_dir: &data_dir,
        folder: folder.as_ref(),
        granted: &granted,
        saved_rules: &saved_rules,
        extra: &partner_tools.names,
        server_by_tool: &partner_tools.server_by_tool,
        origin: &origin,
        escalated,
        engine_reason: engine_reason.as_deref(),
    });

    match outcome {
        PauseOutcome::AutoAllow => {
            answer_and_record(
                app,
                &action_id,
                &session_id,
                &tool_name,
                &tool_args,
                "allow",
                None,
                true,
            )
            .await
            .ok();
        }
        PauseOutcome::AutoDeny(reason) => {
            answer_and_record(
                app,
                &action_id,
                &session_id,
                &tool_name,
                &tool_args,
                "reject",
                Some(reason),
                true,
            )
            .await
            .ok();
        }
        PauseOutcome::AskUser(prompt) => {
            let prompt = *prompt;
            app.state::<AppState>()
                .awaiting_approvals
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(action_id.clone(), prompt.clone());
            let _ = app.emit("approval://requested", prompt);
        }
    }
}

/// Send an approval decision to the engine, record it so redeliveries are
/// skipped, and notify open windows.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn answer_and_record(
    app: &AppHandle,
    action_id: &str,
    session_id: &str,
    tool_name: &str,
    tool_args: &Value,
    wire: &str,
    reason: Option<String>,
    auto: bool,
) -> Result<(), String> {
    let outcome = approve(app, session_id, action_id, wire, reason.as_deref()).await;
    if outcome.is_ok() {
        // Remembered until the engine reports it resolved, so a redelivered
        // pause (a lagged resync, a reconnect) is not answered twice.
        app.state::<AppState>()
            .pending_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                action_id.to_string(),
                crate::state::PendingApproval {
                    action_id: action_id.to_string(),
                    session_id: session_id.to_string(),
                    tool_name: tool_name.to_string(),
                    tool_args: tool_args.clone(),
                },
            );
    }
    let _ = app.emit(
        "approval://decided",
        json!({
            "action_id": action_id,
            "session_id": session_id,
            "tool_name": tool_name,
            "decision": wire,
            "reason": reason,
            "answered": outcome.is_ok(),
            "auto": auto,
        }),
    );
    if let Err(ref e) = outcome {
        tracing::warn!("could not answer approval {action_id}: {e}");
    }
    outcome
}

/// Hand the engine Bacon's policy: it must not auto-approve anything itself
/// (its own auto-allow would permit writes inside a session's working dir).
pub(crate) async fn apply_approval_policy(app: &AppHandle) {
    let Ok(client) = crate::bigtiny::client::ensure_client(app) else {
        return;
    };
    if let Err(e) = client
        .put_json(
            "/api/apps/me/approval-policy",
            &json!({ "auto_allow": false }),
        )
        .await
    {
        tracing::debug!("approval policy not applied (older engine?): {e}");
    }
}

/// Every tool call the engine is holding for a decision. `None` when it could
/// not say.
async fn engine_pending(app: &AppHandle) -> Option<Vec<Value>> {
    let client = crate::bigtiny::client::ensure_client(app).ok()?;
    let listing = client.get_json("/api/apps/me/pending").await.ok()?;
    listing.get("pending")?.as_array().cloned()
}

fn holds(items: &[Value], action_id: &str) -> bool {
    items
        .iter()
        .any(|i| i.get("action_id").and_then(Value::as_str) == Some(action_id))
}

/// Whether the engine still waits for this decision (`None`: could not ask).
pub(crate) async fn still_waiting(app: &AppHandle, action_id: &str) -> Option<bool> {
    Some(holds(&engine_pending(app).await?, action_id))
}

/// A request that no longer waits for anyone: every window drops its card.
pub(crate) fn drop_request(app: &AppHandle, action_id: &str, session_id: &str) {
    let state = app.state::<AppState>();
    state
        .pending_approvals
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(action_id);
    state
        .awaiting_approvals
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(action_id);
    let _ = app.emit(
        "approval://resolved",
        json!({ "action_id": action_id, "session_id": session_id, "timed_out": true }),
    );
}

pub(crate) async fn recover_pending(app: &AppHandle) {
    // Taken before asking: a request that arrives meanwhile is not in the
    // answer, and must not be taken for a finished one.
    let known: Vec<(String, String)> = {
        let state = app.state::<AppState>();
        let asked = state
            .awaiting_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let answered = state
            .pending_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        asked
            .iter()
            .map(|(id, p)| (id.clone(), p.session_id.clone()))
            .chain(
                answered
                    .iter()
                    .map(|(id, p)| (id.clone(), p.session_id.clone())),
            )
            .collect()
    };
    let Some(items) = engine_pending(app).await else {
        return;
    };
    // Resolved while the stream was down (or the engine restarted): the
    // event that would have closed the card never came.
    for (action_id, session_id) in known {
        if !holds(&items, &action_id) {
            drop_request(app, &action_id, &session_id);
        }
    }
    for item in items {
        let text = |key: &str| item.get(key).and_then(|v| v.as_str()).map(str::to_string);
        if let (Some(action_id), Some(session_id)) = (text("action_id"), text("session_id")) {
            let escalated = item
                .get("escalated")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let reason = text("content").or_else(|| text("reason"));
            on_pause(
                app,
                action_id,
                session_id,
                text("tool_name").unwrap_or_default(),
                item.get("tool_args").cloned().unwrap_or(Value::Null),
                escalated,
                reason,
            )
            .await;
        }
    }
}

/// `POST /api/chat/{id}/approve`.
pub(crate) async fn approve(
    app: &AppHandle,
    session_id: &str,
    action_id: &str,
    decision: &str,
    message: Option<&str>,
) -> Result<(), String> {
    let client = crate::bigtiny::client::ensure_client(app)?;
    let mut body = json!({ "action_id": action_id, "decision": decision });
    if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty()) {
        body["message"] = json!(msg);
    }
    client
        .post_json(&format!("/api/chat/{session_id}/approve"), &body)
        .await
        .map(|_| ())
}

fn handling_set() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

struct Handling(String);

impl Handling {
    fn claim(action_id: &str) -> Option<Self> {
        handling_set()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(action_id.to_string())
            .then(|| Self(action_id.to_string()))
    }
}

impl Drop for Handling {
    fn drop(&mut self) {
        handling_set()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}
