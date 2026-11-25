//! Auto-tag and auto-file. After a note is closed or idle a decision is made
//! — by the decision model when one is set up (a yes/no question per folder,
//! the most confident yes wins), otherwise by the provider model — the filing
//! rules in `crate::filing` are enforced, and the decision is recorded. Nobody
//! is asked: a note is simply filed, and Settings shows the decisions so a
//! wrong one can be changed.

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::bigtiny::{chat, specialists};
use crate::db::{notes, tags};
use crate::decider::Decider;
use crate::filing::{self, FilingOutcome};
use crate::state::AppState;

use super::decision_model::DECISION_MODEL_KEY;
use super::pool;

const NOTE_CHAR_CAP: usize = 4000;

/// The decision model, if one is switched on and set up.
async fn decision_model(app: &AppHandle) -> Option<Decider> {
    let settings = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap()
        .decision_model
        .clone();
    if !settings.configured() {
        return None;
    }
    let key = crate::config::providers::get_secret_async(DECISION_MODEL_KEY).await;
    Decider::from_settings(&settings, key)
}

/// Whether a tagging and organizing model is chosen.
fn has_provider(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap();
    cfg.ai_defaults
        .organize
        .model
        .as_ref()
        .is_some_and(|m| cfg.model_available(m))
}

/// Whether a provider is set and the engine can be reached.
fn provider_client(app: &AppHandle) -> Option<crate::bigtiny::client::BigTinyClient> {
    if !has_provider(app) {
        return None;
    }
    crate::bigtiny::client::ensure_client(app).ok()
}

/// No provider answered: the note waits in the queue (`crate::pending`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offline;

/// Run a queued filing now (the pending sweep). `Err(Offline)` = still no
/// provider; any other result means the task is done with.
pub async fn file_note_now(app: &AppHandle, note_id: &str) -> Result<(), Offline> {
    match decide_and_file(app, note_id).await {
        Err(Failure::Offline) => Err(Offline),
        Err(Failure::Other(e)) => {
            tracing::warn!("queued filing failed: {e}");
            Ok(())
        }
        Ok(_) => Ok(()),
    }
}

enum Failure {
    Offline,
    Other(String),
}

impl From<String> for Failure {
    fn from(e: String) -> Self {
        Failure::Other(e)
    }
}

/// Triggered on note close/idle. Two behaviours:
/// - A note in To Be Filed (`placed_by='default'`) is filed (moved + tagged),
///   decided once: a note that already has a recorded decision is left alone
///   (use "Try again" in Settings).
/// - Every other note is auto-tagged (tags only, never moved), once — a note
///   that already carries model-added tags is skipped.
///
/// Skips silently when there is neither a decision model nor a provider to ask
/// — filing is a background nicety, never an error state.
#[tauri::command]
pub async fn maybe_file_note(app: AppHandle, note_id: String) -> Result<FilingOutcome, String> {
    match decide_and_file(&app, &note_id).await {
        Ok(outcome) => Ok(outcome),
        Err(Failure::Other(e)) => Err(e),
        Err(Failure::Offline) => {
            // Filed later, when a provider answers again.
            tracing::info!("no provider answered; filing of {note_id} is queued");
            crate::pending::queue(&pool(&app)?, crate::pending::FILING, &note_id, "").await?;
            Ok(FilingOutcome::Skipped)
        }
    }
}

async fn decide_and_file(app: &AppHandle, note_id: &str) -> Result<FilingOutcome, Failure> {
    let app = app.clone();
    let note_id = note_id.to_string();
    let pool = pool(&app)?;
    // The vault is never shown to any model, so nothing is filed or tagged
    // from it — checked before the note is even read.
    if notes::in_vault(&pool, &note_id).await? {
        return Ok(FilingOutcome::Skipped);
    }
    // One decision run per note at a time: close/idle, "Try again" and the
    // tool-note sweep can all fire for the same note, and each would pass the
    // decided-once check before either recorded anything.
    let Some(_claim) = InFlight::claim(&note_id) else {
        return Ok(FilingOutcome::Skipped);
    };
    let note = notes::get(&pool, &note_id).await?;
    let decider = decision_model(&app).await;
    let client = provider_client(&app);
    // A provider is set up but the engine cannot be reached: offline.
    let offline = client.is_none() && has_provider(&app);
    if decider.is_none() && client.is_none() {
        return if offline {
            Err(Failure::Offline)
        } else {
            Ok(FilingOutcome::Skipped)
        };
    }
    let (threshold, max_new_tags, reserved_tag) = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        (
            cfg.filing.confidence_threshold,
            cfg.filing.max_new_tags,
            cfg.effective_author_tag().map(str::to_string),
        )
    };

    // Rule 6 re-check at run time: the trigger is close/idle, so the note is
    // not being edited; should_run also re-checks placement (rule 1).
    let fileable = filing::should_run(&note, false);
    if fileable {
        if filing::has_prior_decision(&pool, &note_id).await? {
            return Ok(FilingOutcome::Skipped);
        }
    } else if tags::has_model_tags(&pool, &note_id).await? {
        return Ok(FilingOutcome::Skipped);
    }

    // The decision model first; if it cannot be asked, the provider model.
    let mut decision = None;
    if let Some(d) = &decider {
        match filing::decide_with_decider(
            &pool,
            d,
            &note,
            fileable,
            threshold,
            reserved_tag.as_deref(),
        )
        .await
        {
            Ok(found) => decision = found,
            Err(e) => tracing::warn!("decision-model filing failed: {e}"),
        }
        // No folder it is sure of: the provider model decides instead, and
        // may propose a new folder for the topic (rule 2's exception).
        if fileable
            && has_provider(&app)
            && decision
                .as_ref()
                .is_some_and(|d| d.folder_id.is_empty() || d.confidence < threshold)
        {
            tracing::info!("the decision model could not place the note; asking the provider");
            decision = None;
        }
        if decision.is_none() {
            tracing::info!("the decision model had no answer; using the provider model");
        }
    }
    let decision = match decision {
        // The decision model only answers yes/no about tags that already
        // exist, so it can never start a tag vocabulary (or add a topic the
        // library has no tag for yet). When it found none, the provider
        // proposes the tags; its folder is not used. A provider failure
        // just leaves the decision model's answer.
        Some(mut d) if d.tags.is_empty() && client.is_some() => {
            let client = client.as_ref().expect("checked above");
            match run_filer(
                &app,
                &pool,
                &note,
                client,
                max_new_tags,
                reserved_tag.as_deref(),
            )
            .await
            {
                Ok(provider) => d.tags = provider.tags,
                Err(e) => tracing::info!("no tags from the provider model: {}", e.message()),
            }
            d
        }
        Some(d) => d,
        None => match &client {
            Some(client) => match run_filer(
                &app,
                &pool,
                &note,
                client,
                max_new_tags,
                reserved_tag.as_deref(),
            )
            .await
            {
                Ok(d) => d,
                Err(e) => {
                    tracing::warn!("provider filing failed: {}", e.message());
                    return Err(e.into());
                }
            },
            None if offline => return Err(Failure::Offline),
            None => return Ok(FilingOutcome::Skipped),
        },
    };

    // Re-read: the note may have been moved or edited while the model ran —
    // including into the vault, which no model output may touch.
    if notes::in_vault(&pool, &note_id).await? {
        return Ok(FilingOutcome::Skipped);
    }
    let current = notes::get(&pool, &note_id).await?;

    if !filing::can_file(&current) {
        // Tag-only path (the note is not a default-placed TBF note).
        let added = filing::apply_tags_only(
            &pool,
            &current,
            &decision,
            max_new_tags,
            reserved_tag.as_deref(),
        )
        .await?;
        if !added.is_empty() {
            let _ = app.emit("filing://changed", ());
        }
        return Ok(FilingOutcome::Skipped);
    }

    let outcome = filing::apply_decision(
        &pool,
        &current,
        &decision,
        threshold,
        max_new_tags,
        reserved_tag.as_deref(),
    )
    .await?;
    match &outcome {
        FilingOutcome::Filed {
            entry_id,
            folder_name,
            tags_added,
            ..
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
        FilingOutcome::Stayed { .. } => {
            let _ = app.emit("filing://changed", ());
        }
        FilingOutcome::Skipped => {}
    }
    Ok(outcome)
}

/// Notes with a decision run in progress.
static IN_FLIGHT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A note's claim on the decision run; released on drop.
struct InFlight(String);

impl InFlight {
    fn claim(note_id: &str) -> Option<Self> {
        let mut running = IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        if running.iter().any(|id| id == note_id) {
            return None;
        }
        running.push(note_id.to_string());
        Some(Self(note_id.to_string()))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut running = IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        running.retain(|id| id != &self.0);
    }
}

/// Why the provider filer gave no decision. Only `Offline` (the engine or
/// every provider unreachable) queues the note for the offline sweep: a
/// reply that would not parse is not cured by waiting, and a queued task
/// that never succeeds would hold up everything queued behind it.
#[derive(Debug)]
enum FilerError {
    Offline(String),
    Failed(String),
}

impl FilerError {
    fn message(&self) -> &str {
        match self {
            FilerError::Offline(e) | FilerError::Failed(e) => e,
        }
    }
}

impl From<FilerError> for Failure {
    fn from(e: FilerError) -> Self {
        match e {
            FilerError::Offline(_) => Failure::Offline,
            FilerError::Failed(e) => Failure::Other(e),
        }
    }
}

/// Run the filer specialist (with the plain-turn JSON fallback) and parse its
/// decision. Shared by the filing and auto-tag paths.
async fn run_filer(
    app: &AppHandle,
    pool: &sqlx::SqlitePool,
    note: &notes::Note,
    client: &crate::bigtiny::client::BigTinyClient,
    max_new_tags: u32,
    reserved_tag: Option<&str>,
) -> Result<filing::FilerDecision, FilerError> {
    let request = build_request(pool, note, max_new_tags, reserved_tag)
        .await
        .map_err(FilerError::Failed)?;
    let organize = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap()
        .ai_defaults
        .organize
        .model
        .clone();
    specialists::ensure_filer(client, organize.as_ref())
        .await
        .map_err(FilerError::Offline)?;
    let session_id = chat::create_session(client, "bacon-filing")
        .await
        .map_err(FilerError::Offline)?;
    let decision = filer_decision(app, client, &session_id, &request).await;
    chat::delete_session(client, &session_id).await;
    decision
}

async fn filer_decision(
    app: &AppHandle,
    client: &crate::bigtiny::client::BigTinyClient,
    session_id: &str,
    request: &str,
) -> Result<filing::FilerDecision, FilerError> {
    let result = match specialists::run_filer(client, session_id, request).await {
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
            let fallback = fallback_turn(app, client, session_id, request).await?;
            filing::parse_decision(&fallback).map_err(FilerError::Failed)
        }
    }
}

async fn build_request(
    pool: &sqlx::SqlitePool,
    note: &notes::Note,
    max_new_tags: u32,
    reserved_tag: Option<&str>,
) -> Result<String, String> {
    let folders = crate::db::folders::list(pool).await?;
    let mut tree = String::new();
    // The vault is not a place a model may file into, nor know about.
    for folder in folders.iter().filter(|f| f.id != crate::db::VAULT) {
        let path = filing::folder_path(&folders, folder);
        tree.push_str(&format!("- id: {} | path: {}\n", folder.id, path));
    }
    let tag_list: Vec<String> = tags::list(pool)
        .await?
        .into_iter()
        .map(|t| t.name)
        .filter(|name| !filing::is_reserved_tag(name, reserved_tag))
        .collect();
    let body: String = note.body_md.chars().take(NOTE_CHAR_CAP).collect();
    let reserved_note = reserved_tag
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| format!("\nReserved tag (never propose or attach): {r}"))
        .unwrap_or_default();
    Ok(format!(
        "Note title: {}\n\n<note>\n{body}\n</note>\n\nFolder tree:\n{tree}\nExisting tags: {}\n\
         Max new tags: {max_new_tags}{reserved_note}",
        note.title,
        tag_list.join(", ")
    ))
}

/// Plain-turn fallback: ask for JSON only, validate, one retry.
async fn fallback_turn(
    app: &AppHandle,
    client: &crate::bigtiny::client::BigTinyClient,
    session_id: &str,
    request: &str,
) -> Result<Value, FilerError> {
    let prompt = format!(
        "{request}\n\nRespond with ONLY a JSON object: \
         {{\"folder_id\": \"<existing folder id, or empty if none fits>\", \
         \"new_folder\": {{\"name\": \"<only when no folder fits: a new folder for the topic>\", \
         \"parent_id\": \"<existing folder id to nest it under, or empty>\"}}, \
         \"confidence\": <0..1>, \"tags\": [\"...\"]}}. Leave out new_folder when an \
         existing folder fits. No prose, no code fence."
    );
    let mut last_err = String::new();
    // Whether any attempt got an answer at all (then a failure is the
    // answer's fault, not the network's).
    let mut answered = false;
    for _ in 0..2 {
        let outcome = crate::bigtiny::failover::send_turn(
            app,
            client,
            session_id,
            json!({ "message": prompt }),
            crate::config::ModelUse::Organize,
            crate::approvals::ToolScope::Library,
            |_| {},
        )
        .await
        .map_err(FilerError::Offline)?;
        if !outcome.text.trim().is_empty() {
            answered = true;
        }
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
    let message = format!("auto-filing failed: {last_err}");
    Err(if answered {
        FilerError::Failed(message)
    } else {
        FilerError::Offline(message)
    })
}

/// Recent filing decisions for Settings, newest first.
#[tauri::command]
pub async fn list_filing_decisions(
    app: AppHandle,
    limit: Option<i64>,
) -> Result<Vec<filing::DecisionView>, String> {
    filing::list_decisions(&pool(&app)?, limit.unwrap_or(100).clamp(1, 500)).await
}

/// The user changes a wrong decision: the note goes to the folder they choose.
#[tauri::command]
pub async fn correct_filing_decision(
    app: AppHandle,
    decision_id: String,
    folder_id: String,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let note_id = filing::decision_note(&pool, &decision_id).await?;
    let was_in_vault = notes::in_vault(&pool, &note_id).await?;
    filing::correct_decision(&pool, &decision_id, &folder_id).await?;
    // A correction is a move like any other: into the vault it must leave
    // nothing a model could reach (comment threads and their sessions).
    super::notes::after_move(&app, &note_id, was_in_vault, &folder_id).await;
    let _ = app.emit("filing://changed", ());
    Ok(())
}

/// Decide again about a note that is back in (or never left) To Be Filed.
#[tauri::command]
pub async fn refile_note(app: AppHandle, note_id: String) -> Result<FilingOutcome, String> {
    let pool = pool(&app)?;
    let note = notes::get(&pool, &note_id).await?;
    if !filing::can_file(&note) {
        return Err("That note is not waiting in To Be Filed".to_string());
    }
    filing::clear_decisions(&pool, &note_id).await?;
    let outcome = maybe_file_note(app.clone(), note_id).await?;
    let _ = app.emit("filing://changed", ());
    Ok(outcome)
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
    // Nothing to ask (no decision model, no provider): not an error.
    if decision_model(app).await.is_none() && provider_client(app).is_none() {
        return Ok(());
    }
    let ids = sqlx::query_scalar::<_, String>(
        "SELECT id FROM notes WHERE created_by = 'tool' AND placed_by = 'default' AND folder_id = ?
           AND id NOT IN (SELECT note_id FROM filing_decisions)
         ORDER BY created_at LIMIT 20",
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
