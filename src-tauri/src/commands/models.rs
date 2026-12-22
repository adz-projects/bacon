//! The embedding model: status, download (resumable, sha256-verified),
//! cancel. The engine loads the model at spawn, so a fresh download needs
//! an engine restart when Bacon was the spawner — surfaced, not automatic.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::models::{self, download};
use crate::state::{ActiveDownload, AppState, DownloadProgress};

#[derive(Debug, Clone, Serialize)]
pub struct EmbeddingStatus {
    pub model_on_disk: bool,
    pub path: Option<String>,
    /// True when the file is Kitty's copy, used read-only.
    pub using_kitty_copy: bool,
    /// What the running engine actually loaded (may lag a fresh download).
    pub engine_has_model: bool,
    pub downloading: bool,
    pub download_id: Option<String>,
    pub received: u64,
    pub total: Option<u64>,
    pub partial: bool,
    pub restart_needed: bool,
}

#[tauri::command]
pub async fn embedding_status(app: AppHandle) -> Result<EmbeddingStatus, String> {
    let found = models::embedding_model();
    let using_kitty_copy = found.as_ref().is_some_and(|m| !m.own);
    let path = found.map(|m| m.path);
    let model_on_disk = path.is_some();

    let engine_has_model = match crate::bigtiny::client::ensure_client(&app) {
        Ok(client) => client
            .get_json("/api/apps/me/plugins")
            .await
            .ok()
            .and_then(|v| v.get("semantic_embeddings").and_then(|b| b.as_bool()))
            .unwrap_or(false),
        Err(_) => false,
    };

    let state = app.state::<AppState>();
    let active = state
        .downloads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .find(|d| d.progress.model == models::EMBEDDING_FILE)
        .map(|d| d.progress.clone());
    let spawned_by_us = state
        .bigtiny
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .spawned_by_us;

    Ok(EmbeddingStatus {
        model_on_disk,
        path: path.map(|p| p.to_string_lossy().into_owned()),
        using_kitty_copy,
        engine_has_model,
        downloading: active.is_some(),
        download_id: active.as_ref().map(|p| p.download_id.clone()),
        received: active.as_ref().map(|p| p.received).unwrap_or(0),
        total: active.as_ref().and_then(|p| p.total),
        partial: models::partial_embedding().is_some(),
        restart_needed: model_on_disk && !engine_has_model && spawned_by_us,
    })
}

/// Remove Bacon's own copy of the embedding model (another app's copy is never
/// touched). A model the engine Bacon started has loaded cannot be deleted
/// until the engine restarts.
#[tauri::command]
pub async fn remove_embedding_model() -> Result<(), String> {
    let Some(model) = models::embedding_model().filter(|m| m.own) else {
        return Err("Bacon has no copy of its own to remove".to_string());
    };
    tokio::task::spawn_blocking(move || std::fs::remove_file(&model.path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| {
            tracing::warn!("could not remove the embedding model: {e}");
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "The engine has the model open. Restart the engine, then remove it.".to_string()
            } else {
                "Could not remove the model file".to_string()
            }
        })
}

#[tauri::command]
pub async fn download_embedding_model(app: AppHandle) -> Result<String, String> {
    // Bacon's own copy already there? (Using Kitty's copy, Bacon may still
    // download one of its own.)
    if models::embedding_model().is_some_and(|m| m.own) {
        return Err("The embedding model is already installed".to_string());
    }
    let id = {
        let state = app.state::<AppState>();
        let mut downloads = state.downloads.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((id, _)) = downloads
            .iter()
            .find(|(_, d)| d.progress.model == models::EMBEDDING_FILE)
        {
            return Ok(id.clone());
        }
        let id = format!("dl_{}", chrono::Utc::now().timestamp_millis());
        downloads.insert(
            id.clone(),
            ActiveDownload {
                progress: DownloadProgress {
                    download_id: id.clone(),
                    model: models::EMBEDDING_FILE.to_string(),
                    received: 0,
                    total: None,
                    done: false,
                    error: None,
                },
                cancel: Arc::new(AtomicBool::new(false)),
            },
        );
        id
    };
    let spec = download::DownloadSpec {
        repo: models::EMBEDDING_REPO.to_string(),
        file: models::EMBEDDING_FILE.to_string(),
        rev: "main".to_string(),
        sha256: None,
        expected_size: None,
    };
    let app2 = app.clone();
    let id2 = id.clone();
    tauri::async_runtime::spawn(async move {
        run_download(app2, spec, id2).await;
    });
    Ok(id)
}

#[tauri::command]
pub async fn cancel_download(app: AppHandle, id: String) -> Result<(), String> {
    let state = app.state::<AppState>();
    let downloads = state.downloads.lock().unwrap_or_else(|e| e.into_inner());
    let d = downloads
        .get(&id)
        .ok_or("That download is no longer running")?;
    d.cancel.store(true, Ordering::SeqCst);
    Ok(())
}

fn emit_progress(app: &AppHandle, id: &str, mutate: impl FnOnce(&mut DownloadProgress)) {
    let progress = {
        let state = app.state::<AppState>();
        let mut downloads = state.downloads.lock().unwrap_or_else(|e| e.into_inner());
        let Some(d) = downloads.get_mut(id) else {
            return;
        };
        mutate(&mut d.progress);
        d.progress.clone()
    };
    let _ = app.emit("models://progress", progress);
}

async fn run_download(app: AppHandle, spec: download::DownloadSpec, id: String) {
    let result = run_download_inner(&app, &spec, &id).await;
    let finished = {
        let state = app.state::<AppState>();
        let mut downloads = state.downloads.lock().unwrap_or_else(|e| e.into_inner());
        downloads.remove(&id)
    };
    // The entry is gone from the map, so the final progress is emitted from
    // the removed entry itself (emit_progress would find nothing to update).
    let Some(mut finished) = finished else {
        return;
    };
    match result {
        Ok(path) => {
            finished.progress.done = true;
            finished.progress.error = None;
            let _ = app.emit("models://progress", finished.progress.clone());
            let _ = app.emit(
                "models://ready",
                serde_json::json!({ "path": path.to_string_lossy() }),
            );
        }
        Err(e) => {
            let message = if finished.cancel.load(Ordering::SeqCst) {
                "The download was cancelled; its fragment is kept for resuming".to_string()
            } else {
                e.to_string()
            };
            finished.progress.done = true;
            finished.progress.error = Some(message);
            let _ = app.emit("models://progress", finished.progress.clone());
        }
    }
}

async fn run_download_inner(
    app: &AppHandle,
    spec: &download::DownloadSpec,
    id: &str,
) -> Result<std::path::PathBuf, download::DownloadError> {
    let dir = models::models_dir().map_err(download::DownloadError::Transport)?;
    std::fs::create_dir_all(&dir)?;

    let http = crate::util::http_client();
    let (size, sha) = download::head_metadata(&http, spec, None).await;
    let spec = download::DownloadSpec {
        sha256: sha,
        expected_size: size,
        ..spec.clone()
    };
    download::check_space(&dir, spec.expected_size)?;
    emit_progress(app, id, |p| p.total = spec.expected_size);

    let cancel = {
        let state = app.state::<AppState>();
        let downloads = state.downloads.lock().unwrap_or_else(|e| e.into_inner());
        downloads
            .get(id)
            .map(|d| d.cancel.clone())
            .ok_or_else(|| download::DownloadError::Transport("download vanished".into()))?
    };

    download::write_meta(&dir, &spec.file, &spec)?;
    let mut offset = download::resume_offset(&dir, &spec.file, &spec);

    let mut req = http.get(spec.url());
    if offset > 0 {
        req = req.header("Range", format!("bytes={offset}-"));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| download::DownloadError::Transport(e.to_string()))?;
    match download::plan_resume(&spec.url(), resp.status(), offset)? {
        download::ResumePlan::Append => {}
        download::ResumePlan::DiscardFragment => {
            let _ = std::fs::remove_file(download::part_path(&dir, &spec.file));
            offset = 0;
            let resp = http
                .get(spec.url())
                .send()
                .await
                .map_err(|e| download::DownloadError::Transport(e.to_string()))?;
            if !resp.status().is_success() {
                return Err(download::DownloadError::Transport(format!(
                    "{} returned {}",
                    spec.url(),
                    resp.status()
                )));
            }
            return stream_to_file(app, id, &dir, &spec, offset, resp, &cancel).await;
        }
    }
    stream_to_file(app, id, &dir, &spec, offset, resp, &cancel).await
}

async fn stream_to_file(
    app: &AppHandle,
    id: &str,
    dir: &std::path::Path,
    spec: &download::DownloadSpec,
    offset: u64,
    resp: reqwest::Response,
    cancel: &AtomicBool,
) -> Result<std::path::PathBuf, download::DownloadError> {
    let part = download::part_path(dir, &spec.file);
    let mut last_emit = offset;
    let app_for_progress = app.clone();
    let id_for_progress = id.to_string();
    let total = spec.expected_size;
    let mut on_progress = move |received: u64| {
        // Throttle events to ~1 MB steps; the final state is emitted by the
        // caller regardless.
        if received - last_emit >= 1_000_000 || Some(received) == total {
            last_emit = received;
            emit_progress(&app_for_progress, &id_for_progress, |p| {
                p.received = received
            });
        }
    };
    download::append_stream(&part, offset, resp.bytes_stream(), &mut on_progress, cancel).await?;
    // Hashing the whole model file is seconds of CPU and disk: off the async
    // runtime.
    let (owned_dir, file, sha) = (dir.to_path_buf(), spec.file.clone(), spec.sha256.clone());
    let path = tokio::task::spawn_blocking(move || {
        download::verify_and_finalize(&owned_dir, &file, sha.as_deref())
    })
    .await
    .map_err(|e| download::DownloadError::Transport(format!("verify task panicked: {e}")))??;
    emit_progress(app, id, |p| {
        p.received = std::fs::metadata(&path)
            .map(|m| m.len())
            .unwrap_or(p.received);
    });
    Ok(path)
}
