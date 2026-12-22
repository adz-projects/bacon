//! Tauri commands and background triggers for 4-step Genre & Subject sorting,
//! re-sorting, unified sorting log undo, and sorting health metrics.

use std::collections::{HashMap, HashSet};
use std::sync::{atomic::Ordering, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::pool;
use crate::db::{new_id, notes, sorting_log, sources, taxonomy, VAULT};
use crate::pending;
use crate::sorting::{sort_item, SortError, SortOutcome};
use crate::state::AppState;

static IN_FLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

struct InFlightGuard(String);

impl InFlightGuard {
    fn acquire(key: &str) -> Option<Self> {
        let map = IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()));
        let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
        if guard.insert(key.to_string()) {
            Some(Self(key.to_string()))
        } else {
            None
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Some(map) = IN_FLIGHT.get() {
            map.lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.0);
        }
    }
}

fn auto_sort_enabled(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
    cfg.filing.auto_sort
        && cfg
            .ai_defaults
            .organize
            .model
            .as_ref()
            .is_some_and(|m| cfg.model_available(m))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offline;

/// Triggered on note close / switch / idle. Skips silently for Vault notes,
/// < 50-word notes, when auto-sort is off, when no organize model is configured,
/// or when already sorted. Queues `pending::SORT` when offline.
#[tauri::command]
pub async fn maybe_sort_note(app: AppHandle, note_id: String) -> Result<String, String> {
    if !auto_sort_enabled(&app) {
        return Ok("skipped".to_string());
    }
    let pool = pool(&app)?;
    if notes::in_vault(&pool, &note_id).await? || notes::is_style_sheet(&pool, &note_id).await? {
        return Ok("skipped".to_string());
    }
    let existing = taxonomy::get_classification(&pool, "note", &note_id).await?;
    let mut kind_label = "auto_sort";
    if let Some(cls) = existing {
        if !cls.sorted_fingerprint.is_empty() {
            let note = notes::get(&pool, &note_id).await?;
            if !crate::sorting::drift::has_drifted(
                cls.sorted_word_count,
                &cls.sorted_fingerprint,
                &note.title,
                &note.body_md,
            ) {
                return Ok("skipped".to_string());
            }
            kind_label = "drift_resort";
        }
    }
    let key = format!("note:{note_id}");
    let Some(_guard) = InFlightGuard::acquire(&key) else {
        return Ok("skipped".to_string());
    };
    match sort_item(&app, &pool, "note", &note_id, None, kind_label, false).await {
        Ok(SortOutcome::Sorted { .. }) => Ok("sorted".to_string()),
        Ok(_) => Ok("skipped".to_string()),
        Err(SortError::Offline(_)) => {
            pending::queue(&pool, pending::SORT, &key, "").await?;
            Ok("queued".to_string())
        }
        Err(SortError::Failed(e)) => Err(e),
    }
}

/// Spawn non-blocking background sorting right after a source is imported.
pub fn spawn_sort_source(app: AppHandle, source_id: String) {
    tauri::async_runtime::spawn(async move {
        if !auto_sort_enabled(&app) {
            return;
        }
        let Ok(pool) = pool(&app) else {
            return;
        };
        if sources::in_vault(&pool, &source_id).await.unwrap_or(true) {
            return;
        }
        if taxonomy::get_classification(&pool, "source", &source_id)
            .await
            .ok()
            .flatten()
            .is_some_and(|c| !c.sorted_fingerprint.is_empty())
        {
            return;
        }
        let key = format!("source:{source_id}");
        let Some(_guard) = InFlightGuard::acquire(&key) else {
            return;
        };
        match sort_item(&app, &pool, "source", &source_id, None, "auto_sort", false).await {
            Ok(_) => {}
            Err(SortError::Offline(_)) => {
                let _ = pending::queue(&pool, pending::SORT, &key, "").await;
            }
            Err(SortError::Failed(e)) => tracing::debug!("auto-sort source {source_id}: {e}"),
        }
    });
}

/// Retry one queued `pending::SORT` target (`"note:{id}"` or `"source:{id}"`).
pub async fn sort_item_now(app: &AppHandle, target: &str) -> Result<(), Offline> {
    let Some((kind, id)) = target.split_once(':') else {
        return Ok(());
    };
    if !auto_sort_enabled(app) {
        return Ok(());
    }
    let Ok(pool) = pool(app) else {
        return Ok(());
    };
    let Some(_guard) = InFlightGuard::acquire(target) else {
        return Ok(());
    };
    match sort_item(app, &pool, kind, id, None, "auto_sort", false).await {
        Err(SortError::Offline(_)) => Err(Offline),
        Err(SortError::Failed(e)) => {
            tracing::warn!("queued sort failed for {target}: {e}");
            Ok(())
        }
        Ok(_) => Ok(()),
    }
}

/// Explicitly re-sort one item (runs regardless of 50-word floor; preserves `'user'` locks).
#[tauri::command]
pub async fn resort_item(
    app: AppHandle,
    item_kind: String,
    item_id: String,
) -> Result<taxonomy::ItemTaxonomy, String> {
    let pool = pool(&app)?;
    let key = format!("{item_kind}:{item_id}");
    let _guard = InFlightGuard::acquire(&key)
        .ok_or_else(|| "Sorting is already running on this item".to_string())?;
    match sort_item(
        &app,
        &pool,
        &item_kind,
        &item_id,
        None,
        "manual_resort",
        true,
    )
    .await
    {
        Ok(SortOutcome::SkippedVault) => Err("Vault items cannot be sorted".to_string()),
        Ok(SortOutcome::SkippedShort) => Err("Item has no text to sort".to_string()),
        Ok(SortOutcome::Sorted { .. }) => {
            taxonomy::get_item_taxonomy(&pool, &item_kind, &item_id).await
        }
        Err(SortError::Offline(e)) | Err(SortError::Failed(e)) => Err(e),
    }
}

#[derive(Debug, Deserialize)]
pub struct ResortTarget {
    pub item_kind: String,
    pub item_id: String,
}

/// Explicitly re-sort multiple selected items under one shared undoable batch.
#[tauri::command]
pub async fn resort_items(app: AppHandle, items: Vec<ResortTarget>) -> Result<usize, String> {
    let pool = pool(&app)?;
    let batch_id = new_id("batch");
    let mut sorted = 0usize;
    for (idx, target) in items.iter().enumerate() {
        let key = format!("{}:{}", target.item_kind, target.item_id);
        let Some(_guard) = InFlightGuard::acquire(&key) else {
            continue;
        };
        match sort_item(
            &app,
            &pool,
            &target.item_kind,
            &target.item_id,
            Some(&batch_id),
            "manual_resort",
            true,
        )
        .await
        {
            Ok(SortOutcome::Sorted { .. }) => sorted += 1,
            Ok(_) => {}
            Err(SortError::Offline(_)) => {
                // Queue this item and all remaining items for when the engine returns.
                for rem in &items[idx..] {
                    let rem_key = format!("{}:{}", rem.item_kind, rem.item_id);
                    let _ = pending::queue(&pool, pending::SORT, &rem_key, "").await;
                }
                if sorted > 0 {
                    let _ = app.emit("db://changed", ());
                }
                return Ok(sorted);
            }
            Err(SortError::Failed(e)) => tracing::warn!("re-sort {key}: {e}"),
        }
    }
    if sorted > 0 {
        let _ = app.emit("db://changed", ());
    }
    Ok(sorted)
}

#[tauri::command]
pub async fn list_sorting_log(
    app: AppHandle,
    limit: Option<i64>,
) -> Result<Vec<sorting_log::SortingLogEntry>, String> {
    sorting_log::list(&pool(&app)?, limit.unwrap_or(100)).await
}

#[tauri::command]
pub async fn undo_sorting_entry(app: AppHandle, entry_id: String) -> Result<(), String> {
    let pool = pool(&app)?;
    sorting_log::undo_entry(&pool, &entry_id).await?;
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn undo_sorting_batch(app: AppHandle, batch_id: String) -> Result<usize, String> {
    let pool = pool(&app)?;
    let n = sorting_log::undo_batch(&pool, &batch_id).await?;
    let _ = app.emit("db://changed", ());
    Ok(n)
}

#[tauri::command]
pub async fn undo_sorting_today(app: AppHandle) -> Result<usize, String> {
    let pool = pool(&app)?;
    let n = sorting_log::undo_today(&pool).await?;
    let _ = app.emit("db://changed", ());
    Ok(n)
}

#[tauri::command]
pub async fn get_sorting_metrics(
    app: AppHandle,
) -> Result<sorting_log::SortingMetricsSummary, String> {
    sorting_log::metrics_summary(&pool(&app)?).await
}

#[tauri::command]
pub async fn migration_preview(
    app: AppHandle,
) -> Result<crate::sorting::migrate::MigrationPreview, String> {
    let pool = pool(&app)?;
    let author_tag = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .author_context_tag
        .clone();
    crate::sorting::migrate::migration_preview(&pool, &author_tag).await
}

#[tauri::command]
pub async fn start_library_migration(
    app: AppHandle,
    options: crate::sorting::migrate::MigrationOptions,
) -> Result<crate::sorting::migrate::MigrationSummary, String> {
    let pool = pool(&app)?;
    let author_tag = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .author_context_tag
        .clone();
    crate::sorting::migrate::run_migration(&app, &pool, &options, &author_tag).await
}

#[tauri::command]
pub async fn cancel_library_migration() -> Result<(), String> {
    crate::sorting::migrate::cancel_migration();
    Ok(())
}

#[tauri::command]
pub async fn run_subject_upkeep(
    app: AppHandle,
) -> Result<crate::sorting::upkeep::UpkeepSummary, String> {
    let pool = pool(&app)?;
    crate::sorting::upkeep::run_subject_upkeep(Some(&app), &pool).await
}

static TOOL_SWEEP_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static SKIPPED_SHORT_TOOL_NOTES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
static FAILED_TOOL_SORTS: OnceLock<Mutex<HashMap<String, (u32, Instant)>>> = OnceLock::new();

const MAX_TOOL_SORT_ATTEMPTS: u32 = 3;
const TOOL_SORT_BACKOFF: Duration = Duration::from_secs(300);

/// Sort notes created by external processes (`bacon-mcp`, `created_by = 'tool'`)
/// outside the Vault that do not yet have a full classification.
pub async fn sort_pending_tool_notes(app: &AppHandle) {
    if TOOL_SWEEP_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let result = sweep_tool_notes(app).await;
    TOOL_SWEEP_RUNNING.store(false, Ordering::SeqCst);
    if let Err(e) = result {
        tracing::debug!("tool-note sorting sweep: {e}");
    }
}

async fn sweep_tool_notes(app: &AppHandle) -> Result<(), String> {
    if !auto_sort_enabled(app) {
        return Ok(());
    }
    let pool = pool(app)?;
    let rows = sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT id, updated_at, title, body_md FROM notes
         WHERE created_by = 'tool'
           AND folder_id <> ?
           AND id NOT IN (
               SELECT item_id FROM item_classifications
               WHERE item_kind = 'note' AND sorted_fingerprint <> ''
           )
         ORDER BY updated_at DESC LIMIT 50",
    )
    .bind(VAULT)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    let skipped_map = SKIPPED_SHORT_TOOL_NOTES.get_or_init(|| Mutex::new(HashMap::new()));
    let failed_map = FAILED_TOOL_SORTS.get_or_init(|| Mutex::new(HashMap::new()));

    for (id, updated_at, title, body_md) in rows {
        // Skip short notes until their content actually changes.
        if skipped_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .is_some_and(|ts| ts == &updated_at)
        {
            continue;
        }
        let wc = crate::sorting::count_words(&format!("{title} {body_md}"));
        if wc < 50 {
            skipped_map
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, updated_at);
            continue;
        }

        // Respect per-note failure attempt cap and backoff so failing sorts
        // never spin-loop creating engine sessions.
        if let Some((attempts, last_at)) = failed_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .copied()
        {
            if attempts >= MAX_TOOL_SORT_ATTEMPTS || last_at.elapsed() < TOOL_SORT_BACKOFF {
                continue;
            }
        }

        match maybe_sort_note(app.clone(), id.clone()).await {
            Ok(ref s) if s == "sorted" || s == "queued" => {
                failed_map
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                skipped_map
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            }
            Ok(_) => {}
            Err(_) => {
                let mut guard = failed_map.lock().unwrap_or_else(|e| e.into_inner());
                let entry = guard.entry(id).or_insert((0, Instant::now()));
                entry.0 = entry.0.saturating_add(1);
                entry.1 = Instant::now();
            }
        }
    }
    Ok(())
}
