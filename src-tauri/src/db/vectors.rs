//! Vector storage and brute-force cosine scan (spec: no vector extension
//! until a measured corpus makes the scan too slow). Every vector carries
//! its model and dims; vectors from different models are never compared.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::SqlitePool;

/// Bumped whenever this process writes chunk vectors: a cached matrix read
/// before it is out of date.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn changed() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Every chunk vector of one model, each scaled to length 1, back to back.
#[derive(Debug)]
pub struct Matrix {
    ids: Vec<String>,
    dims: usize,
    values: Vec<f32>,
}

impl Matrix {
    fn new(rows: Vec<(String, Vec<f32>)>, dims: usize) -> Self {
        let mut ids = Vec::with_capacity(rows.len());
        let mut values = Vec::with_capacity(rows.len() * dims);
        for (id, vector) in rows {
            if vector.len() != dims {
                continue;
            }
            ids.push(id);
            let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
            let scale = if norm > 0.0 { 1.0 / norm } else { 0.0 };
            values.extend(vector.iter().map(|x| x * scale));
        }
        Matrix { ids, dims, values }
    }

    /// Chunks by cosine similarity to `query`, closest first.
    pub fn ranked(&self, query: &[f32]) -> Vec<(f32, String)> {
        if query.len() != self.dims || self.dims == 0 {
            return Vec::new();
        }
        let norm = query.iter().map(|x| x * x).sum::<f32>().sqrt();
        let scale = if norm > 0.0 { 1.0 / norm } else { 0.0 };
        let mut scored: Vec<(f32, usize)> = self
            .values
            .chunks_exact(self.dims)
            .enumerate()
            .map(|(i, v)| {
                (
                    v.iter().zip(query).map(|(a, b)| a * b).sum::<f32>() * scale,
                    i,
                )
            })
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored
            .into_iter()
            .map(|(score, i)| (score, self.ids[i].clone()))
            .collect()
    }
}

/// What the table looked like when a matrix was read: this process's writes,
/// plus the row count and last row for deletions and other processes.
type Stamp = (u64, i64, Option<i64>);

struct Cached {
    model: String,
    dims: usize,
    stamp: Stamp,
    used: Instant,
    matrix: Arc<Matrix>,
}

/// The vectors of the model in use, kept between searches: one question asks
/// several times in a row, and reading them all from disk is most of the cost.
#[derive(Default)]
pub struct VectorCache(Mutex<Option<Cached>>);

/// A matrix no search has used for this long gives its memory back.
const KEEP: Duration = Duration::from_secs(300);

static CACHE: VectorCache = VectorCache(Mutex::new(None));

/// Let go of the cached vectors when nobody has searched for a while.
pub fn release_idle() {
    let mut slot = CACHE.0.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|c| c.used.elapsed() > KEEP) {
        *slot = None;
    }
}

impl VectorCache {
    pub async fn get(
        &self,
        pool: &SqlitePool,
        model: &str,
        dims: usize,
    ) -> Result<Arc<Matrix>, String> {
        let (count, last): (i64, Option<i64>) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM chunk_vectors), (SELECT MAX(rowid) FROM chunk_vectors)",
        )
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
        let stamp = (GENERATION.load(Ordering::SeqCst), count, last);
        {
            let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = slot.as_mut() {
                if c.model == model && c.dims == dims && c.stamp == stamp {
                    c.used = Instant::now();
                    return Ok(c.matrix.clone());
                }
            }
        }
        let matrix = Arc::new(Matrix::new(vectors_for_model(pool, model).await?, dims));
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Cached {
            model: model.to_string(),
            dims,
            stamp,
            used: Instant::now(),
            matrix: matrix.clone(),
        });
        Ok(matrix)
    }
}

/// Every chunk by similarity to `query`, closest first. The sums run off the
/// async threads.
pub async fn ranked(
    pool: &SqlitePool,
    query: &[f32],
    model: &str,
) -> Result<Vec<(f32, String)>, String> {
    // Each test has its own database; the running app has one.
    #[cfg(test)]
    let matrix = VectorCache::default().get(pool, model, query.len()).await?;
    #[cfg(not(test))]
    let matrix = CACHE.get(pool, model, query.len()).await?;
    let query = query.to_vec();
    tokio::task::spawn_blocking(move || matrix.ranked(&query))
        .await
        .map_err(|e| e.to_string())
}

/// Store one batch of embeddings against their chunks (`(id, text)`, as they
/// were when they were embedded). A chunk rewritten meanwhile gets none: the
/// vector would describe the old text and never be made again.
pub async fn store_batch(
    pool: &SqlitePool,
    chunks: &[(String, String)],
    embeddings: &[Vec<f32>],
    model: &str,
    dims: usize,
) -> Result<(), String> {
    if chunks.len() != embeddings.len() {
        return Err("embedding count does not match chunk count".to_string());
    }
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for ((chunk_id, text), vector) in chunks.iter().zip(embeddings) {
        if vector.len() != dims {
            return Err(format!("vector dims {} != {dims}", vector.len()));
        }
        let blob: Vec<u8> = vector.iter().flat_map(|f| f.to_le_bytes()).collect();
        sqlx::query(
            "INSERT INTO chunk_vectors (chunk_id, model, dims, vector)
             SELECT ?1, ?2, ?3, ?4
             WHERE EXISTS (SELECT 1 FROM chunks WHERE id = ?1 AND text = ?5)
             ON CONFLICT(chunk_id, model) DO UPDATE SET dims = excluded.dims, vector = excluded.vector",
        )
        .bind(chunk_id)
        .bind(model)
        .bind(dims as i64)
        .bind(&blob)
        .bind(text)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    changed();
    Ok(())
}

/// Chunks that have no vector for `model`, oldest first, up to `limit`.
pub async fn chunks_missing_vectors(
    pool: &SqlitePool,
    model: &str,
    limit: usize,
) -> Result<Vec<(String, String)>, String> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT c.id, c.text FROM chunks c
         WHERE NOT EXISTS (
             SELECT 1 FROM chunk_vectors v WHERE v.chunk_id = c.id AND v.model = ?
         )
         ORDER BY c.rowid LIMIT ?",
    )
    .bind(model)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows)
}

/// All vectors for `model` as (chunk_id, vector).
pub async fn vectors_for_model(
    pool: &SqlitePool,
    model: &str,
) -> Result<Vec<(String, Vec<f32>)>, String> {
    let rows = sqlx::query_as::<_, (String, Vec<u8>)>(
        "SELECT chunk_id, vector FROM chunk_vectors WHERE model = ?",
    )
    .bind(model)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, blob)| (id, bytes_to_vec(&blob)))
        .collect())
}

pub fn bytes_to_vec(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

/// Cosine similarity; 0.0 for a zero vector or mismatched dims (never
/// compare across models — callers filter by model first).
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{chunks, notes, test_pool};

    #[test]
    fn cosine_of_identical_directions_is_one() {
        assert!((cosine(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
        assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
    }

    #[tokio::test]
    async fn vectors_round_trip_and_missing_detection_works() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        chunks::reindex_note(&pool, &note.id).await.unwrap();

        let missing = chunks_missing_vectors(&pool, "test-model", 10)
            .await
            .unwrap();
        assert_eq!(missing.len(), 1);
        // A vector made from text the chunk no longer has is not kept.
        let stale = [(missing[0].0.clone(), "older text".to_string())];
        store_batch(&pool, &stale, &[vec![0.1, 0.2, 0.3]], "test-model", 3)
            .await
            .unwrap();
        assert_eq!(
            chunks_missing_vectors(&pool, "test-model", 10)
                .await
                .unwrap()
                .len(),
            1
        );
        store_batch(&pool, &missing, &[vec![0.1, 0.2, 0.3]], "test-model", 3)
            .await
            .unwrap();
        assert!(chunks_missing_vectors(&pool, "test-model", 10)
            .await
            .unwrap()
            .is_empty());
        // A different model still sees the chunk as unembedded.
        assert_eq!(
            chunks_missing_vectors(&pool, "other-model", 10)
                .await
                .unwrap()
                .len(),
            1
        );

        let stored = vectors_for_model(&pool, "test-model").await.unwrap();
        assert_eq!(stored.len(), 1);
        assert!((stored[0].1[0] - 0.1).abs() < 1e-6);

        // Searches reuse the matrix until the vectors change.
        let cache = VectorCache::default();
        let first = cache.get(&pool, "test-model", 3).await.unwrap();
        let ranked = first.ranked(&[0.1, 0.2, 0.3]);
        assert_eq!(ranked.len(), 1);
        assert!((ranked[0].0 - 1.0).abs() < 1e-5);
        assert!(first.ranked(&[1.0]).is_empty());
        store_batch(&pool, &missing, &[vec![0.3, 0.2, 0.1]], "test-model", 3)
            .await
            .unwrap();
        let second = cache.get(&pool, "test-model", 3).await.unwrap();
        assert!(second.ranked(&[0.1, 0.2, 0.3])[0].0 < 0.99);
    }
}
