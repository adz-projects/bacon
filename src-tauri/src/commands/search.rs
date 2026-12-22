//! Search commands: keyword + vector retrieval, combined ranking, and the
//! index rebuild trigger.

use tauri::{AppHandle, Manager};

use crate::bigtiny::embeddings;
use crate::db::search::{self, SearchResponse};
use crate::state::AppState;

use super::pool;

const DEFAULT_LIMIT: usize = 20;

#[tauri::command]
pub async fn search(
    app: AppHandle,
    query: String,
    folder_id: Option<String>,
    limit: Option<usize>,
    filters: Option<search::SearchFilters>,
) -> Result<SearchResponse, String> {
    let pool = pool(&app)?;
    let limit = limit.unwrap_or(DEFAULT_LIMIT).min(100);
    let fetch_limit = if filters.as_ref().is_some_and(|f| !f.is_empty()) {
        (limit * 4).min(200)
    } else {
        limit
    };
    let scope = match &folder_id {
        Some(id) => Some(search::folder_subtree(&pool, id).await?),
        None => None,
    };
    let scope_ref = scope.as_deref();

    let keyword_hits = search::keyword(&pool, &query, scope_ref, fetch_limit).await?;

    // Vector half: one embedding call for the query. Engine down or no
    // model (503) degrades to keyword-only — a normal state, not an error.
    let mut embedding_available = false;
    let mut embedding_model = None;
    let mut fused = keyword_hits.clone();
    if let Ok(client) = crate::bigtiny::client::ensure_client(&app) {
        match embeddings::embed_texts(&client, std::slice::from_ref(&query)).await {
            Ok(Some(batch)) if !batch.embeddings.is_empty() => {
                embedding_available = true;
                embedding_model = Some(batch.model.clone());
                {
                    let state = app.state::<AppState>();
                    let mut current = state
                        .embedding_model
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    *current = Some(batch.model.clone());
                }
                let vector_hits = search::vector(
                    &pool,
                    &batch.embeddings[0],
                    &batch.model,
                    scope_ref,
                    fetch_limit,
                )
                .await?;
                fused = search::fuse(keyword_hits, vector_hits, fetch_limit);
            }
            Ok(_) => {}
            Err(e) => tracing::debug!("vector search unavailable: {e}"),
        }
    }

    let hits = search::enrich_and_filter_hits(&pool, fused, filters.as_ref(), limit).await?;

    Ok(SearchResponse {
        hits,
        embedding_available,
        embedding_model,
    })
}

/// What the chat composers' `@` list offers for what was typed after `@`:
/// notes and sources by title, never the vault.
#[tauri::command]
pub async fn mention_candidates(
    app: AppHandle,
    query: String,
) -> Result<Vec<crate::library::MentionCandidate>, String> {
    crate::library::mention_candidates(&pool(&app)?, &query).await
}

#[tauri::command]
pub async fn rebuild_index(app: AppHandle) -> Result<(), String> {
    embeddings::spawn_index_sweep(&app);
    Ok(())
}

#[derive(serde::Serialize)]
pub struct IndexStatus {
    pub indexing: bool,
    pub model: Option<String>,
}

#[tauri::command]
pub async fn index_status(app: AppHandle) -> Result<IndexStatus, String> {
    let state = app.state::<AppState>();
    let model = state
        .embedding_model
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    Ok(IndexStatus {
        indexing: state.indexing.load(std::sync::atomic::Ordering::SeqCst),
        model,
    })
}

/// One chunk's text, for passage navigation from a citation.
#[tauri::command]
pub async fn chunk_text(app: AppHandle, chunk_id: String) -> Result<String, String> {
    let pool = pool(&app)?;
    let text: Option<String> = sqlx::query_scalar("SELECT text FROM chunks WHERE id = ?")
        .bind(&chunk_id)
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?;
    text.ok_or_else(|| "That passage no longer exists".to_string())
}
