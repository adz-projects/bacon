//! Source import commands. Extraction is deterministic and runs on the
//! blocking pool; the original file is kept under Bacon's data dir so the
//! read-only tools can reach it.

use serde::Serialize;
use tauri::AppHandle;

use crate::db::{chunks, sources};
use crate::import;

use super::pool;

#[derive(Debug, Clone, Serialize)]
pub struct ImportResult {
    pub title: String,
    pub status: String, // imported | updated | already | error
    pub source_id: Option<String>,
    pub message: Option<String>,
}

#[tauri::command]
pub async fn import_files(
    app: AppHandle,
    folder_id: String,
    paths: Vec<String>,
) -> Result<Vec<ImportResult>, String> {
    let pool = pool(&app)?;
    // A dropped directory contributes the supported documents beneath it.
    let (files, truncated) =
        tokio::task::spawn_blocking(move || import::expand_dropped_paths(&paths))
            .await
            .map_err(|e| format!("could not read the dropped items: {e}"))?;
    let mut results = Vec::new();
    for path in files {
        results.push(import_one_file(&pool, &folder_id, &path.to_string_lossy()).await);
    }
    if truncated {
        results.push(ImportResult {
            title: "Dropped folder".to_string(),
            status: "error".to_string(),
            source_id: None,
            message: Some(format!(
                "only the first {} files were imported; drop the rest again",
                import::MAX_DROPPED_FILES
            )),
        });
    }
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    Ok(results)
}

async fn import_one_file(pool: &sqlx::SqlitePool, folder_id: &str, path: &str) -> ImportResult {
    let src = std::path::Path::new(path);
    let title = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    let fail = |msg: String| ImportResult {
        title: title.clone(),
        status: "error".to_string(),
        source_id: None,
        message: Some(msg),
    };

    let fingerprint = match import::file_fingerprint(src) {
        Ok(fp) => fp,
        Err(e) => return fail(e),
    };
    let origin = src.to_string_lossy().into_owned();

    match sources::find_by_origin(pool, &origin, &fingerprint).await {
        Ok(Some(existing)) => {
            return ImportResult {
                title: existing.title,
                status: "already".to_string(),
                source_id: Some(existing.id),
                message: None,
            };
        }
        Ok(None) => {}
        Err(e) => return fail(e),
    }

    // Extract off the async runtime; kitty-doc isolates malformed-file panics.
    let owned = src.to_path_buf();
    let extracted = match tokio::task::spawn_blocking(move || import::extract_file(&owned)).await {
        Ok(Ok(text)) => text,
        Ok(Err(e)) => return fail(e),
        Err(e) => return fail(format!("extraction task panicked: {e}")),
    };

    // A changed file replaces its earlier import.
    if let Ok(Some(old)) = sources::find_by_origin_path(pool, &origin).await {
        let _ = delete_source_inner(pool, &old.id).await;
    }

    let source = match sources::create(
        pool,
        folder_id,
        &extracted.kind,
        &extracted.title,
        &origin,
        &fingerprint,
    )
    .await
    {
        Ok(s) => s,
        Err(e) => return fail(e),
    };

    // Keep the original inside Bacon's data dir (the read-only tool scope).
    if let Ok(dir) = import::sources_dir() {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!("could not create the sources dir: {e}");
        } else {
            let file_name = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "original".to_string());
            let dest = dir.join(format!("{}_{}", source.id, file_name));
            if let Err(e) = std::fs::copy(src, &dest) {
                tracing::warn!("could not keep the original {}: {e}", src.display());
            }
        }
    }

    if let Err(e) = chunks::reindex_source(pool, &source.id, &extracted.pages).await {
        return fail(e);
    }
    ImportResult {
        title: source.title.clone(),
        status: "imported".to_string(),
        source_id: Some(source.id),
        message: None,
    }
}

#[tauri::command]
pub async fn import_web(
    app: AppHandle,
    folder_id: String,
    url: String,
) -> Result<ImportResult, String> {
    let pool = pool(&app)?;
    let url = url.trim().to_string();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("The URL must start with http:// or https://".to_string());
    }
    let resp = crate::util::http_client()
        .get(&url)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("could not fetch the page: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("the page answered {}", resp.status()));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| format!("could not read the page: {e}"))?;
    let fingerprint = import::sha256_hex(html.as_bytes());

    if let Some(existing) = sources::find_by_origin(&pool, &url, &fingerprint).await? {
        return Ok(ImportResult {
            title: existing.title,
            status: "already".to_string(),
            source_id: Some(existing.id),
            message: None,
        });
    }

    let (title, text) = import::extract_web(&html);
    if text.trim().is_empty() {
        return Err("no readable text found on the page".to_string());
    }
    if let Some(old) = sources::find_by_origin_path(&pool, &url).await? {
        delete_source_inner(&pool, &old.id).await?;
    }
    let source = sources::create(&pool, &folder_id, "web", &title, &url, &fingerprint).await?;
    chunks::reindex_source(&pool, &source.id, &[(None, text)]).await?;
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    Ok(ImportResult {
        title: source.title.clone(),
        status: "imported".to_string(),
        source_id: Some(source.id),
        message: None,
    })
}

#[tauri::command]
pub async fn import_text(
    app: AppHandle,
    folder_id: String,
    title: String,
    text: String,
) -> Result<ImportResult, String> {
    let pool = pool(&app)?;
    if text.trim().is_empty() {
        return Err("Nothing to import".to_string());
    }
    let title = if title.trim().is_empty() {
        "Pasted text".to_string()
    } else {
        title.trim().to_string()
    };
    let fingerprint = import::sha256_hex(text.as_bytes());
    let origin = format!("pasted:{}", &fingerprint[..16]);
    if let Some(existing) = sources::find_by_origin(&pool, &origin, &fingerprint).await? {
        return Ok(ImportResult {
            title: existing.title,
            status: "already".to_string(),
            source_id: Some(existing.id),
            message: None,
        });
    }
    let source = sources::create(&pool, &folder_id, "text", &title, &origin, &fingerprint).await?;
    chunks::reindex_source(&pool, &source.id, &[(None, text)]).await?;
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    Ok(ImportResult {
        title: source.title.clone(),
        status: "imported".to_string(),
        source_id: Some(source.id),
        message: None,
    })
}

#[tauri::command]
pub async fn list_sources(
    app: AppHandle,
    folder_id: Option<String>,
) -> Result<Vec<sources::Source>, String> {
    sources::list(&pool(&app)?, folder_id.as_deref()).await
}

#[tauri::command]
pub async fn get_source(app: AppHandle, id: String) -> Result<sources::Source, String> {
    sources::get(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn source_text(app: AppHandle, id: String) -> Result<String, String> {
    sources::text(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn move_source(
    app: AppHandle,
    id: String,
    folder_id: String,
) -> Result<sources::Source, String> {
    sources::move_to_folder(&pool(&app)?, &id, &folder_id).await
}

#[tauri::command]
pub async fn delete_source(app: AppHandle, id: String) -> Result<(), String> {
    delete_source_inner(&pool(&app)?, &id).await
}

async fn delete_source_inner(pool: &sqlx::SqlitePool, id: &str) -> Result<(), String> {
    sources::delete(pool, id).await?;
    // Remove kept originals belonging to this source (best-effort).
    if let Ok(dir) = import::sources_dir() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let prefix = format!("{id}_");
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with(&prefix) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
    Ok(())
}
