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
pub fn spawn_index_sweep(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.indexing.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = run_sweep(&app).await;
        let state = app.state::<AppState>();
        state.indexing.store(false, Ordering::SeqCst);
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
                tracing::debug!("index sweep: {e}");
                let _ = app.emit(
                    "index://done",
                    json!({ "embedded": 0, "model": Value::Null, "available": false, "error": e }),
                );
            }
        }
    });
}

/// Returns the embedded count + model, or `None` when embeddings are
/// unavailable (engine down or no model).
async fn run_sweep(app: &AppHandle) -> Result<Option<Value>, String> {
    let client = crate::bigtiny::client::ensure_client(app)?;
    let pool = crate::commands::pool(app)?;

    // Probe with one short text to learn the current model (and whether
    // embeddings exist at all) before scanning for missing vectors.
    let Some(probe) = embed_texts(&client, &["probe".to_string()]).await? else {
        *app.state::<AppState>().embedding_model.lock().unwrap() = None;
        return Ok(None);
    };
    let model = probe.model.clone();
    *app.state::<AppState>().embedding_model.lock().unwrap() = Some(model.clone());

    let mut embedded = 0usize;
    loop {
        let missing = vectors::chunks_missing_vectors(&pool, &model, MAX_BATCH).await?;
        if missing.is_empty() {
            break;
        }
        let ids: Vec<String> = missing.iter().map(|(id, _)| id.clone()).collect();
        let texts: Vec<String> = missing.iter().map(|(_, text)| text.clone()).collect();
        let Some(batch) = embed_texts(&client, &texts).await? else {
            return Ok(None);
        };
        if batch.model != model {
            // The model changed mid-sweep: stop; the next sweep re-embeds
            // against the new one. Never mix models in one pass.
            break;
        }
        vectors::store_batch(&pool, &ids, &batch.embeddings, &batch.model, batch.dims).await?;
        embedded += ids.len();
        let _ = app.emit(
            "index://progress",
            json!({ "embedded": embedded, "model": model }),
        );
    }
    Ok(Some(
        json!({ "embedded": embedded, "model": model, "available": true }),
    ))
}
