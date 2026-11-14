//! Sources: imported documents indexed alongside notes. The original file
//! is kept under Bacon's data dir (the read-only tool scope); the extracted
//! text lives in chunks. `fingerprint` detects a changed file on re-import.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub id: String,
    pub folder_id: String,
    pub kind: String,
    pub title: String,
    pub origin: String,
    pub fingerprint: String,
    pub imported_at: String,
}

type Row = (String, String, String, String, String, String, String);

fn from_row(r: Row) -> Source {
    Source {
        id: r.0,
        folder_id: r.1,
        kind: r.2,
        title: r.3,
        origin: r.4,
        fingerprint: r.5,
        imported_at: r.6,
    }
}

const SELECT: &str =
    "SELECT id, folder_id, kind, title, origin, fingerprint, imported_at FROM sources";

pub async fn create(
    pool: &SqlitePool,
    folder_id: &str,
    kind: &str,
    title: &str,
    origin: &str,
    fingerprint: &str,
) -> Result<Source, String> {
    super::refuse_vault(Some(folder_id))?;
    let source = Source {
        id: new_id("src"),
        folder_id: folder_id.to_string(),
        kind: kind.to_string(),
        title: title.to_string(),
        origin: origin.to_string(),
        fingerprint: fingerprint.to_string(),
        imported_at: now(),
    };
    sqlx::query(
        "INSERT INTO sources (id, folder_id, kind, title, origin, fingerprint, imported_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&source.id)
    .bind(&source.folder_id)
    .bind(&source.kind)
    .bind(&source.title)
    .bind(&source.origin)
    .bind(&source.fingerprint)
    .bind(&source.imported_at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(source)
}

pub async fn list(pool: &SqlitePool, folder_id: Option<&str>) -> Result<Vec<Source>, String> {
    let sql = match folder_id {
        Some(_) => format!("{SELECT} WHERE folder_id = ? ORDER BY imported_at DESC"),
        None => format!("{SELECT} ORDER BY imported_at DESC"),
    };
    let mut query = sqlx::query_as::<_, Row>(&sql);
    if let Some(id) = folder_id {
        query = query.bind(id);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(from_row).collect())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Source, String> {
    let row = sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    row.map(from_row)
        .ok_or_else(|| "That source does not exist".to_string())
}

/// A source with the same origin and fingerprint already exists.
pub async fn find_by_origin(
    pool: &SqlitePool,
    origin: &str,
    fingerprint: &str,
) -> Result<Option<Source>, String> {
    let row = sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE origin = ? AND fingerprint = ?"))
        .bind(origin)
        .bind(fingerprint)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(row.map(from_row))
}

/// Any source with this origin, regardless of fingerprint (re-import of a
/// changed file replaces it).
pub async fn find_by_origin_path(
    pool: &SqlitePool,
    origin: &str,
) -> Result<Option<Source>, String> {
    let row = sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE origin = ?"))
        .bind(origin)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(row.map(from_row))
}

/// Re-home a source in another folder. The extracted text, chunks and kept
/// original are folder-independent, so only the row changes.
pub async fn move_to_folder(
    pool: &SqlitePool,
    id: &str,
    folder_id: &str,
) -> Result<Source, String> {
    super::refuse_vault(Some(folder_id))?;
    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM folders WHERE id = ?")
        .bind(folder_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Err("That folder does not exist".to_string());
    }
    let result = sqlx::query("UPDATE sources SET folder_id = ? WHERE id = ?")
        .bind(folder_id)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    if result.rows_affected() == 0 {
        return Err("That source does not exist".to_string());
    }
    get(pool, id).await
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM sources WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The extracted text, reassembled from chunks in order (page markers for
/// paginated sources).
pub async fn text(pool: &SqlitePool, id: &str) -> Result<String, String> {
    let rows = sqlx::query_as::<_, (Option<i64>, String)>(
        "SELECT page, text FROM chunks WHERE source_id = ? ORDER BY COALESCE(page, 0), ordinal",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out = String::new();
    let mut last_page: Option<i64> = None;
    for (page, text) in rows {
        if let Some(p) = page {
            if page != last_page {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                out.push_str(&format!("--- Page {p} ---\n"));
                last_page = page;
            }
        } else if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&text);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{chunks, folders, test_pool};

    #[tokio::test]
    async fn sources_crud_and_cascade() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "F", None).await.unwrap();
        let source = create(&pool, &folder.id, "pdf", "Paper", "/tmp/paper.pdf", "fp1")
            .await
            .unwrap();
        assert_eq!(list(&pool, Some(&folder.id)).await.unwrap().len(), 1);
        assert!(find_by_origin(&pool, "/tmp/paper.pdf", "fp1")
            .await
            .unwrap()
            .is_some());
        assert!(find_by_origin(&pool, "/tmp/paper.pdf", "fp2")
            .await
            .unwrap()
            .is_none());

        chunks::reindex_source(
            &pool,
            &source.id,
            &[
                (Some(1), "page one text".to_string()),
                (Some(2), "page two text".to_string()),
            ],
        )
        .await
        .unwrap();
        let text = text(&pool, &source.id).await.unwrap();
        assert!(text.contains("--- Page 1 ---"));
        assert!(text.contains("--- Page 2 ---"));

        let other = folders::create_folder(&pool, "G", None).await.unwrap();
        let moved = move_to_folder(&pool, &source.id, &other.id).await.unwrap();
        assert_eq!(moved.folder_id, other.id);
        assert!(list(&pool, Some(&folder.id)).await.unwrap().is_empty());
        assert!(move_to_folder(&pool, &source.id, "nope").await.is_err());
        assert!(move_to_folder(&pool, "nope", &other.id).await.is_err());

        delete(&pool, &source.id).await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM chunks WHERE source_id = ?")
            .bind(&source.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
}
