//! Auto-tag and auto-file: run the Bacon-owned specialist after a note is
//! closed or idle, enforce the filing rules in Rust, log everything. The
//! model proposes; `crate::filing` decides.

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::bigtiny::{chat, specialists};
use crate::db::{notes, tags};
use crate::filing::{self, FilingOutcome};
use crate::state::AppState;

use super::pool;

const NOTE_CHAR_CAP: usize = 4000;

/// Triggered on note close/idle. Two behaviours:
/// - Notes in To Be Filed (`placed_by='default'`) are auto-filed (moved +
///   tagged), but only ever proposed ONCE: a note with any prior filing
///   suggestion (pending, dismissed or approved) is never re-proposed.
/// - Every other note is auto-tagged (tags only, never moved), once — a note
///   that already carries model-added tags is skipped.
/// Skips silently when no provider is set or the engine is down — filing is a
/// background nicety, never an error state.
#[tauri::command]
pub async fn maybe_file_note(app: AppHandle, note_id: String) -> Result<FilingOutcome, String> {
    let pool = pool(&app)?;
    let note = notes::get(&pool, &note_id).await?;
    {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        if cfg.active_provider_id.is_none() {
            return Ok(FilingOutcome::Skipped);
        }
    }
    let Ok(client) = crate::bigtiny::client::ensure_client(&app) else {
        return Ok(FilingOutcome::Skipped);
    };
    let (threshold, max_new_tags) = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        (cfg.filing.confidence_threshold, cfg.filing.max_new_tags)
    };

    // Rule 6 re-check at run time: the trigger is close/idle, so the note is
    // not being edited; should_run also re-checks placement (rule 1).
    let fileable = filing::should_run(&note, false);
    if fileable {
        // Ask once: any earlier suggestion (even a dismissed one) means we
        // never propose filing for this note again.
        if filing::has_prior_suggestion(&pool, &note_id).await? {
            return Ok(FilingOutcome::Skipped);
        }
    } else {
        // Auto-tag only, and only until the note has model tags.
        if tags::has_model_tags(&pool, &note_id).await? {
            return Ok(FilingOutcome::Skipped);
        }
    }

    let decision = run_filer(&pool, &note, &client, max_new_tags).await?;
    // Re-read: the note may have been moved or edited while the model ran.
    let current = notes::get(&pool, &note_id).await?;

    if !filing::can_file(&current) {
        // Tag-only path (the note is not a default-placed TBF note).
        let added = filing::apply_tags_only(&pool, &current, &decision, max_new_tags).await?;
        if !added.is_empty() {
            let _ = app.emit("filing://changed", ());
        }
        return Ok(FilingOutcome::Skipped);
    }

    let outcome =
        filing::apply_decision(&pool, &current, &decision, threshold, max_new_tags).await?;
    match &outcome {
        FilingOutcome::Filed {
            entry_id,
            folder_name,
            tags_added,
        } => {
            let _ = app.emit(
                "filing://filed",
                json!({
                    "note_id": note_id,
                    "entry_id": entry_id,
                    "title": current.title,
                    "folder_name": folder_name,
                    "tags_added": tags_added,
                }),
            );
        }
        FilingOutcome::Stayed { suggestion_id } => {
            let _ = app.emit(
                "filing://suggested",
                json!({ "note_id": note_id, "suggestion_id": suggestion_id }),
            );
        }
        FilingOutcome::Skipped => {}
    }
    Ok(outcome)
}

/// Run the filer specialist (with the plain-turn JSON fallback) and parse its
/// decision. Shared by the filing and auto-tag paths.
async fn run_filer(
    pool: &sqlx::SqlitePool,
    note: &notes::Note,
    client: &crate::bigtiny::client::BigTinyClient,
    max_new_tags: u32,
) -> Result<filing::FilerDecision, String> {
    let request = build_request(pool, note, max_new_tags).await?;
    specialists::ensure_filer(client).await?;
    let session_id = chat::create_session(client, "bacon-filing").await?;
    let result = match specialists::run_filer(client, &session_id, &request).await {
        Ok(result) => Some(result),
        Err(e) => {
            tracing::warn!("filer specialist run failed ({e}); trying a plain turn");
            None
        }
    };
    let decision = match result {
        Some(result) => filing::parse_decision(&result).ok(),
        None => None,
    };
    match decision {
        Some(d) => Ok(d),
        None => {
            let fallback = fallback_turn(client, &session_id, &request).await?;
            filing::parse_decision(&fallback)
        }
    }
}

async fn build_request(
    pool: &sqlx::SqlitePool,
    note: &notes::Note,
    max_new_tags: u32,
) -> Result<String, String> {
    let folders = crate::db::folders::list(pool).await?;
    let mut tree = String::new();
    for folder in &folders {
        let path = folder_path(&folders, folder);
        tree.push_str(&format!("- id: {} | path: {}\n", folder.id, path));
    }
    let tag_list: Vec<String> = tags::list(pool)
        .await?
        .into_iter()
        .map(|t| t.name)
        .collect();
    let body: String = note.body_md.chars().take(NOTE_CHAR_CAP).collect();
    Ok(format!(
        "Note title: {}\n\n<note>\n{body}\n</note>\n\nFolder tree:\n{tree}\nExisting tags: {}\n\
         Max new tags: {max_new_tags}",
        note.title,
        tag_list.join(", ")
    ))
}

fn folder_path(
    folders: &[crate::db::folders::Folder],
    folder: &crate::db::folders::Folder,
) -> String {
    let mut parts = vec![folder.name.clone()];
    let mut parent = folder.parent_id.clone();
    while let Some(pid) = parent {
        match folders.iter().find(|f| f.id == pid) {
            Some(p) => {
                parts.push(p.name.clone());
                parent = p.parent_id.clone();
            }
            None => break,
        }
    }
    parts.reverse();
    parts.join(" / ")
}

/// Plain-turn fallback: ask for JSON only, validate, one retry.
async fn fallback_turn(
    client: &crate::bigtiny::client::BigTinyClient,
    session_id: &str,
    request: &str,
) -> Result<Value, String> {
    let prompt = format!(
        "{request}\n\nRespond with ONLY a JSON object: \
         {{\"folder_id\": \"<existing folder id or empty>\", \"confidence\": <0..1>, \
         \"tags\": [\"...\"], \"new_folder\": <name or null>}}. No prose, no code fence."
    );
    let mut last_err = String::new();
    for _ in 0..2 {
        let outcome = chat::stream_turn(client, session_id, &prompt, |_| {}).await?;
        if let Some(err) = outcome.error {
            last_err = err;
            continue;
        }
        let trimmed = outcome.text.trim();
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            return Ok(value);
        }
        last_err = "the fallback reply was not JSON".to_string();
    }
    Err(format!("auto-filing failed: {last_err}"))
}

#[tauri::command]
pub async fn list_filing_suggestions(
    app: AppHandle,
    note_id: Option<String>,
) -> Result<Vec<filing::FilingSuggestion>, String> {
    filing::list_suggestions(&pool(&app)?, note_id.as_deref()).await
}

#[tauri::command]
pub async fn approve_filing_suggestion(
    app: AppHandle,
    id: String,
) -> Result<FilingOutcome, String> {
    let outcome = filing::approve_suggestion(&pool(&app)?, &id).await?;
    let _ = app.emit("filing://changed", ());
    Ok(outcome)
}

#[tauri::command]
pub async fn dismiss_filing_suggestion(app: AppHandle, id: String) -> Result<(), String> {
    filing::dismiss_suggestion(&pool(&app)?, &id).await?;
    let _ = app.emit("filing://changed", ());
    Ok(())
}

/// One sweep at a time: the data_version watcher can fire rapidly, and a
/// filing move itself bumps data_version, so overlapping sweeps must not
/// stack up engine calls.
static SWEEP_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// File notes that another process (the bacon-mcp server) created. Triggered
/// when the data_version watcher sees a write Bacon did not make. Tool-created
/// notes land in To Be Filed with `placed_by='default'`, so they go through
/// the exact same rules as any other note; once filed (`placed_by='model'`)
/// they drop out of this query, so the sweep terminates.
pub async fn file_pending_tool_notes(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    if SWEEP_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let result = sweep_tool_notes(app).await;
    SWEEP_RUNNING.store(false, Ordering::SeqCst);
    if let Err(e) = result {
        tracing::debug!("tool-note filing sweep: {e}");
    }
}

async fn sweep_tool_notes(app: &AppHandle) -> Result<(), String> {
    let pool = pool(app)?;
    // No provider / engine down: nothing to do, and not an error.
    {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        if cfg.active_provider_id.is_none() {
            return Ok(());
        }
    }
    if crate::bigtiny::client::ensure_client(app).is_err() {
        return Ok(());
    }
    let ids = sqlx::query_scalar::<_, String>(
        "SELECT id FROM notes WHERE created_by = 'tool' AND placed_by = 'default' AND folder_id = ? ORDER BY created_at LIMIT 20",
    )
    .bind(crate::db::TO_BE_FILED)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    for id in ids {
        let _ = maybe_file_note(app.clone(), id).await;
    }
    Ok(())
}
