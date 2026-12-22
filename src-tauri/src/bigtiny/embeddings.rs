//! Embeddings through the engine (`POST /api/embeddings`) and the background
//! indexing sweep. A 503 means no embedding model is installed — a normal
//! state: vectors stay absent and search runs keyword-only.

use std::sync::atomic::Ordering;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::bigtiny::client::BigTinyClient;
use crate::db::vectors;
use crate::state::AppState;

/// The engine's per-call batch cap.
pub const MAX_BATCH: usize = 256;

#[derive(Debug, Clone)]
pub struct EmbeddingBatch {
    pub embeddings: Vec<Vec<f32>>,
    pub model: String,
    pub dims: usize,
}

/// Embed up to `MAX_BATCH` texts. `Ok(None)` on 503 (no model installed).
pub async fn embed_texts(
    client: &BigTinyClient,
    texts: &[String],
) -> Result<Option<EmbeddingBatch>, String> {
    if texts.is_empty() {
        return Ok(Some(EmbeddingBatch {
            embeddings: Vec::new(),
            model: String::new(),
            dims: 0,
        }));
    }
    if texts.len() > MAX_BATCH {
        return Err(format!(
            "batch of {} exceeds the cap of {MAX_BATCH}",
            texts.len()
        ));
    }
    let resp = client
        .request_long(reqwest::Method::POST, "/api/embeddings")
        .json(&json!({ "input": texts }))
        .send()
        .await
        .map_err(|e| format!("could not reach the engine: {e}"))?;
    if resp.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE {
        return Ok(None);
    }
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("embeddings failed: {body}"));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("unreadable embeddings answer: {e}"))?;
    let embeddings = body["embeddings"]
        .as_array()
        .ok_or("embeddings answer had no embeddings array")?
        .iter()
        .map(|row| {
            row.as_array()
                .map(|vals| {
                    vals.iter()
                        .filter_map(Value::as_f64)
                        .map(|v| v as f32)
                        .collect::<Vec<f32>>()
                })
                .unwrap_or_default()
        })
        .collect::<Vec<Vec<f32>>>();
    let model = body["model"].as_str().unwrap_or("unknown").to_string();
    let dims = body["dims"].as_u64().unwrap_or(0) as usize;
    Ok(Some(EmbeddingBatch {
        embeddings,
        model,
        dims,
    }))
}

/// Embed everything that lacks a vector for the engine's current model.
/// One sweep at a time; safe to trigger from saves, imports and attach.
///
/// A trigger that arrives while a sweep runs is not dropped: it asks for one
/// more pass, so chunks written near the end of a sweep are still embedded.
/// A sweep that fails is retried once after a pause.
pub fn spawn_index_sweep(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.indexing.swap(true, Ordering::SeqCst) {
        SWEEP_REQUESTED.store(true, Ordering::SeqCst);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let failed = loop {
            SWEEP_REQUESTED.store(false, Ordering::SeqCst);
            // Coalesce back-to-back saves into a single sweep.
            tokio::time::sleep(SWEEP_DEBOUNCE).await;
            SWEEP_REQUESTED.store(false, Ordering::SeqCst);
            crate::crash_log::crumb!("embedding sweep started");
            let result = run_sweep(&app).await;
            crate::crash_log::crumb!(
                "embedding sweep finished ({})",
                if result.is_ok() { "ok" } else { "failed" }
            );
            let failed = result.is_err();
            emit_done(&app, result);
            if failed || !SWEEP_REQUESTED.load(Ordering::SeqCst) {
                break failed;
            }
        };
        app.state::<AppState>()
            .indexing
            .store(false, Ordering::SeqCst);
        if SWEEP_REQUESTED.swap(false, Ordering::SeqCst) {
            // Asked for between the last pass and the flag clearing.
            spawn_index_sweep(&app);
        } else if failed && !RETRIED.swap(true, Ordering::SeqCst) {
            tokio::time::sleep(RETRY_AFTER).await;
            spawn_index_sweep(&app);
        } else if !failed {
            RETRIED.store(false, Ordering::SeqCst);
        }
    });
}

/// A trigger arrived while a sweep was running.
static SWEEP_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The last failure has already been retried once.
static RETRIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const SWEEP_DEBOUNCE: std::time::Duration = std::time::Duration::from_secs(2);
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

fn emit_done(app: &AppHandle, result: Result<Option<Value>, String>) {
    {
        match result {
            Ok(Some(summary)) => {
                let _ = app.emit("index://done", summary);
            }
            Ok(None) => {
                let _ = app.emit(
                    "index://done",
                    json!({ "embedded": 0, "model": Value::Null, "available": false }),
                );
            }
            Err(e) => {
                tracing::warn!("index sweep: {e}");
                let _ = app.emit(
                    "index://done",
                    json!({ "embedded": 0, "model": Value::Null, "available": false, "error": e }),
                );
            }
        }
    }
}

/// When the engine last said which embedding model it runs.
static LAST_PROBE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
/// How long that answer is trusted.
const PROBE_TRUST: std::time::Duration = std::time::Duration::from_secs(600);

fn probed_recently() -> bool {
    LAST_PROBE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|t| t.elapsed() < PROBE_TRUST)
}

/// Returns the embedded count + model, or `None` when embeddings are
/// unavailable (engine down or no model).
async fn run_sweep(app: &AppHandle) -> Result<Option<Value>, String> {
    let client = crate::bigtiny::client::ensure_client(app)?;
    let pool = crate::commands::pool(app)?;

    // The model answered not long ago: when every text already has its vector
    // there is nothing to ask it (each save in a typing session ends here).
    let known = {
        let state = app.state::<AppState>();
        let model = state
            .embedding_model
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        model.clone().filter(|_| probed_recently())
    };
    if let Some(model) = known {
        let chunks = vectors::chunks_missing_vectors(&pool, &model, 1).await?;
        let subjects = crate::db::subjects::subjects_missing_vectors(&pool, &model, 1).await?;
        if chunks.is_empty() && subjects.is_empty() {
            return Ok(Some(
                json!({ "embedded": 0, "model": model, "available": true }),
            ));
        }
    }

    // Probe with one short text to learn the current model (and whether
    // embeddings exist at all) before scanning for missing vectors.
    let Some(probe) = embed_texts(&client, &["probe".to_string()]).await? else {
        *app.state::<AppState>()
            .embedding_model
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        return Ok(None);
    };
    let model = probe.model.clone();
    *LAST_PROBE.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    *app.state::<AppState>()
        .embedding_model
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(model.clone());

    let mut embedded = 0usize;
    loop {
        let missing = vectors::chunks_missing_vectors(&pool, &model, MAX_BATCH).await?;
        if missing.is_empty() {
            break;
        }
        let texts: Vec<String> = missing.iter().map(|(_, text)| text.clone()).collect();
        let Some(batch) = embed_texts(&client, &texts).await? else {
            return Ok(None);
        };
        if batch.model != model {
            // The model changed mid-sweep: stop; the next sweep re-embeds
            // against the new one. Never mix models in one pass.
            break;
        }
        vectors::store_batch(&pool, &missing, &batch.embeddings, &batch.model, batch.dims).await?;
        embedded += missing.len();
        let _ = app.emit(
            "index://progress",
            json!({ "embedded": embedded, "model": model }),
        );
    }

    // Also embed any subject descriptions missing vectors for this model.
    loop {
        let missing =
            crate::db::subjects::subjects_missing_vectors(&pool, &model, MAX_BATCH).await?;
        if missing.is_empty() {
            break;
        }
        let ids: Vec<String> = missing.iter().map(|(id, _)| id.clone()).collect();
        let texts: Vec<String> = missing.iter().map(|(_, text)| text.clone()).collect();
        let Some(batch) = embed_texts(&client, &texts).await? else {
            return Ok(None);
        };
        if batch.model != model {
            break;
        }
        if batch.embeddings.len() != ids.len() {
            tracing::warn!(
                expected = ids.len(),
                got = batch.embeddings.len(),
                "subject embedding batch size mismatch; stopping sweep"
            );
            break;
        }
        if batch.dims == 0 || batch.embeddings.iter().any(|v| v.len() != batch.dims) {
            tracing::warn!(
                dims = batch.dims,
                "subject embedding dimension mismatch; stopping sweep"
            );
            break;
        }
        for (id, vec) in ids.iter().zip(batch.embeddings.iter()) {
            crate::db::subjects::store_vector(&pool, id, &batch.model, vec).await?;
        }
        embedded += ids.len();
    }
    Ok(Some(
        json!({ "embedded": embedded, "model": model, "available": true }),
    ))
}
