//! Optional vector search: reuse the shared engine's embedder. The server
//! discovers the running daemon, reads Bacon's app key from the OS secret
//! store, and calls `/api/embeddings`. Any failure (engine down, no key, no
//! embedding model) degrades to keyword-only — never an error to the caller.

use crate::db;

/// Embed a query via the engine, returning `(vector, model)`. `None` when
/// embeddings are unavailable for any reason.
pub async fn embed_query(query: &str) -> Option<(Vec<f32>, String)> {
    let base_url = daemon_base_url().await?;
    let key = app_key()?;
    let client = reqwest::Client::builder().no_proxy().build().ok()?;
    let resp = client
        .post(format!("{base_url}/api/embeddings"))
        .header("X-API-Key", key)
        .json(&serde_json::json!({ "input": [query] }))
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: serde_json::Value = resp.json().await.ok()?;
    let model = body.get("model")?.as_str()?.to_string();
    let row = body.get("embeddings")?.as_array()?.first()?;
    let vector: Vec<f32> = row
        .as_array()?
        .iter()
        .filter_map(|v| v.as_f64().map(|f| f as f32))
        .collect();
    if vector.is_empty() {
        return None;
    }
    Some((vector, model))
}

async fn daemon_base_url() -> Option<String> {
    let path = bigtiny2_client::paths::handshake_path();
    let handshake = bigtiny2_client::discovery::read_handshake(&path).await?;
    Some(format!("http://{}:{}", handshake.host, handshake.port))
}

#[cfg(windows)]
fn app_key() -> Option<String> {
    let entry = keyring::Entry::new("bacon", "bigtiny-v2-app-key").ok()?;
    entry.get_password().ok()
}

#[cfg(not(windows))]
fn app_key() -> Option<String> {
    None
}

/// Vector hits for a query, best first. Empty when embeddings are unavailable.
/// `scope` as in `db::search_keyword`.
pub async fn vector_search(query: &str, scope: Option<&str>, limit: usize) -> Vec<db::SearchHit> {
    let Some((vector, model)) = embed_query(query).await else {
        return Vec::new();
    };
    let Ok(pool) = db::open().await else {
        return Vec::new();
    };
    let Ok(vectors) = db::vectors_for_model(&pool, &model, scope).await else {
        return Vec::new();
    };
    let mut scored: Vec<(f32, String)> = vectors
        .iter()
        .map(|(id, v)| (db::cosine(&vector, v), id.clone()))
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut hits = Vec::new();
    for (score, chunk_id) in scored.into_iter().take(limit) {
        if let Ok(p) = db::read_passage(&pool, &chunk_id).await {
            hits.push(db::SearchHit {
                chunk_id: p.chunk_id,
                note_id: p.note_id,
                source_id: p.source_id,
                title: p.title,
                text: p.text,
                page: p.page,
                read_by: p.read_by,
                score: score as f64,
                genre: p.genre,
                schema_type: p.schema_type,
                subjects: p.subjects,
            });
        }
    }
    hits
}
