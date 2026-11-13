//! Vector storage and brute-force cosine scan (spec: no vector extension
//! until a measured corpus makes the scan too slow). Every vector carries
//! its model and dims; vectors from different models are never compared.

use sqlx::SqlitePool;

/// Store one batch of embeddings against their chunks.
pub async fn store_batch(
    pool: &SqlitePool,
    chunk_ids: &[String],
    embeddings: &[Vec<f32>],
    model: &str,
    dims: usize,
) -> Result<(), String> {
    if chunk_ids.len() != embeddings.len() {
        return Err("embedding count does not match chunk count".to_string());
    }
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for (chunk_id, vector) in chunk_ids.iter().zip(embeddings) {
        if vector.len() != dims {
            return Err(format!("vector dims {} != {dims}", vector.len()));
        }
        let blob: Vec<u8> = vector.iter().flat_map(|f| f.to_le_bytes()).collect();
        sqlx::query(
            "INSERT INTO chunk_vectors (chunk_id, model, dims, vector) VALUES (?, ?, ?, ?)
             ON CONFLICT(chunk_id, model) DO UPDATE SET dims = excluded.dims, vector = excluded.vector",
        )
        .bind(chunk_id)
        .bind(model)
        .bind(dims as i64)
        .bind(&blob)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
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
        let ids: Vec<String> = missing.iter().map(|(id, _)| id.clone()).collect();
        store_batch(&pool, &ids, &[vec![0.1, 0.2, 0.3]], "test-model", 3)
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
    }
}
