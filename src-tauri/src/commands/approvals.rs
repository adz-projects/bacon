//! IPC commands for Bacon's HITL approval cards and saved Always-allow rules.

use std::path::Path;

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::approvals::ApprovalPrompt;
use crate::db::approval_rules::{self, ApprovalRule};
use crate::lifecycle::app_events;
use crate::state::AppState;

/// Every approval prompt currently waiting for a human decision.
#[tauri::command]
pub fn list_pending_approvals(app: AppHandle) -> Result<Vec<ApprovalPrompt>, String> {
    let mut prompts: Vec<ApprovalPrompt> = app
        .state::<AppState>()
        .awaiting_approvals
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    prompts.sort_by(|a, b| a.action_id.cmp(&b.action_id));
    Ok(prompts)
}

/// Answer one paused tool call (`"allow"`, `"always_allow"`, or `"reject"`).
///
/// When `"always_allow"` is chosen, the generalized read rule(s) (for example
/// all of `Zotero\storage`) are saved in Bacon's `approval_rules` table, the
/// engine receives `"allow"` (so Bacon stays the single source of truth when a
/// rule is removed later), and any other non-escalated queued requests now
/// covered by the new rule are approved automatically.
#[tauri::command]
pub async fn answer_approval(
    app: AppHandle,
    action_id: String,
    decision: String,
    message: Option<String>,
) -> Result<(), String> {
    if !matches!(decision.as_str(), "allow" | "always_allow" | "reject") {
        return Err("Unknown approval decision.".to_string());
    }

    let waiting = app
        .state::<AppState>()
        .awaiting_approvals
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&action_id);
    let Some(prompt) = waiting else {
        // Answered in another window, or timed out: take the card away.
        app_events::drop_request(&app, &action_id, "");
        return Ok(());
    };

    if decision == "always_allow" && (prompt.escalated || prompt.always_allow.is_empty()) {
        app.state::<AppState>()
            .awaiting_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(action_id, prompt);
        return Err("This request cannot be saved as Always allow.".to_string());
    }

    let wire = if decision == "reject" {
        "reject"
    } else {
        "allow"
    };
    let reject_note = if decision == "reject" {
        let trimmed = message
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Some(trimmed.unwrap_or_else(|| "The user declined this request.".to_string()))
    } else {
        None
    };

    // Save the generalized rules before telling the engine to proceed so a
    // fast follow-up read immediately sees them.
    let mut newly_saved_roots = Vec::new();
    if decision == "always_allow" {
        let pool = crate::commands::pool(&app)?;
        for proposal in &prompt.always_allow {
            if let Err(e) = approval_rules::add(&pool, &proposal.root_path, &proposal.label).await {
                app.state::<AppState>()
                    .awaiting_approvals
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(action_id, prompt);
                return Err(e);
            }
            newly_saved_roots.push(proposal.root_path.clone());
        }
        let _ = app.emit("approval://rules-changed", ());
    }

    let args = json!({ "paths": prompt.paths });
    if let Err(e) = app_events::answer_and_record(
        &app,
        &prompt.action_id,
        &prompt.session_id,
        &prompt.tool_name,
        &args,
        wire,
        reject_note,
        false,
    )
    .await
    {
        if app_events::still_waiting(&app, &action_id).await == Some(false) {
            app_events::drop_request(&app, &action_id, &prompt.session_id);
            return Ok(());
        }
        app.state::<AppState>()
            .awaiting_approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(action_id, prompt);
        return Err(e);
    }

    let _ = app.emit(
        "approval://resolved",
        json!({
            "action_id": prompt.action_id,
            "session_id": prompt.session_id,
            "timed_out": false,
        }),
    );

    // If the user just saved an expansive read rule (e.g. Zotero storage),
    // also clear any other waiting non-escalated reads covered by it.
    if !newly_saved_roots.is_empty() {
        let covered: Vec<ApprovalPrompt> = {
            let state = app.state::<AppState>();
            let mut awaiting = state
                .awaiting_approvals
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = awaiting
                .iter()
                .filter(|(_, p)| {
                    !p.escalated
                        && !p.paths.is_empty()
                        && p.paths.iter().all(|path| {
                            newly_saved_roots
                                .iter()
                                .any(|root| crate::approvals::within(path, Path::new(root)))
                        })
                })
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| awaiting.remove(&id))
                .collect()
        };
        for other in covered {
            let other_args = json!({ "paths": other.paths });
            match app_events::answer_and_record(
                &app,
                &other.action_id,
                &other.session_id,
                &other.tool_name,
                &other_args,
                "allow",
                None,
                true,
            )
            .await
            {
                Ok(()) => {
                    let _ = app.emit(
                        "approval://resolved",
                        json!({
                            "action_id": other.action_id,
                            "session_id": other.session_id,
                            "timed_out": false,
                        }),
                    );
                }
                Err(_) => {
                    app.state::<AppState>()
                        .awaiting_approvals
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(other.action_id.clone(), other.clone());
                    let _ = app.emit("approval://requested", other);
                }
            }
        }
    }

    Ok(())
}

#[tauri::command]
pub async fn list_approval_rules(app: AppHandle) -> Result<Vec<ApprovalRule>, String> {
    let pool = crate::commands::pool(&app)?;
    approval_rules::list(&pool).await
}

#[tauri::command]
pub async fn delete_approval_rule(app: AppHandle, id: String) -> Result<(), String> {
    let pool = crate::commands::pool(&app)?;
    approval_rules::remove(&pool, &id).await?;
    let _ = app.emit("approval://rules-changed", ());
    Ok(())
}
