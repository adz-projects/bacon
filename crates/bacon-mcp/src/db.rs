//! Direct access to `bacon.db` (spec phase 10: a stdio executable that opens
//! the database directly). Read tools are read-only; write tools only create
//! or append — they never overwrite, move or delete. The database runs in WAL
//! with a busy timeout so this second process coexists with the running app.

use std::path::PathBuf;

use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

pub const TO_BE_FILED: &str = "to-be-filed";
/// The vault: notes no model may read. This server hands text to a model, so
/// it behaves as though the vault were not there — it never lists it, searches
/// it, reads from it, or writes to it, however the note ids come by.
pub const VAULT: &str = "vault";

/// `%APPDATA%/Bacon/bacon.db` on Windows; the app-private config dir elsewhere.
pub fn db_path() -> Result<PathBuf, String> {
    let base = dirs::config_dir().ok_or("no config directory available")?;
    Ok(base.join("Bacon").join("bacon.db"))
}

pub async fn open() -> Result<SqlitePool, String> {
    open_at(&db_path()?).await
}

pub async fn open_at(path: &std::path::Path) -> Result<SqlitePool, String> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(std::time::Duration::from_secs(5))
        .foreign_keys(true);
    SqlitePoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .map_err(|e| format!("could not open bacon.db: {e}"))
}

fn new_id(prefix: &str) -> String {
    use rand::Rng;
    let n: u64 = rand::thread_rng().gen();
    format!("{prefix}_{n:016x}")
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub chunk_id: String,
    pub note_id: Option<String>,
    pub source_id: Option<String>,
    pub title: String,
    pub text: String,
    pub page: Option<i64>,
    pub read_by: String,
    pub score: f64,
}

/// FTS5 keyword search over notes and sources, best first. The query is
/// sanitized to quoted tokens so user input cannot inject match syntax.
pub async fn search_keyword(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let match_query: String = query
        .split_whitespace()
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" ");
    if match_query.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as::<_, (String, Option<String>, Option<String>, String, String, Option<i64>, String, f64)>(
        "SELECT c.id, c.note_id, c.source_id, COALESCE(n.title, s.title, ''), c.text, c.page, c.read_by, bm25(chunks_fts)
         FROM chunks_fts
         JOIN chunks c ON c.rowid = chunks_fts.rowid
         LEFT JOIN notes n ON n.id = c.note_id
         LEFT JOIN sources s ON s.id = c.source_id
         WHERE chunks_fts MATCH ?
           AND COALESCE(n.folder_id, '') <> ?
         ORDER BY bm25(chunks_fts)
         LIMIT ?",
    )
    .bind(&match_query)
    .bind(VAULT)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("search failed: {e}"))?;
    Ok(rows
        .into_iter()
        .map(|r| SearchHit {
            chunk_id: r.0,
            note_id: r.1,
            source_id: r.2,
            title: r.3,
            text: r.4,
            page: r.5,
            read_by: r.6,
            score: r.7,
        })
        .collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteView {
    pub id: String,
    pub title: String,
    pub body_md: String,
    pub folder_id: String,
    pub folder_name: String,
    pub tags: Vec<String>,
    pub created_by: String,
    pub updated_at: String,
}

pub async fn read_note(pool: &SqlitePool, note_id: &str) -> Result<NoteView, String> {
    let row = sqlx::query_as::<_, (String, String, String, String, String, String, String)>(
        "SELECT n.id, n.title, n.body_md, n.folder_id, COALESCE(f.name, ''), n.created_by, n.updated_at
         FROM notes n LEFT JOIN folders f ON f.id = n.folder_id
         WHERE n.id = ? AND n.folder_id <> ?",
    )
    .bind(note_id)
    .bind(VAULT)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("note not found")?;
    let tags = sqlx::query_scalar::<_, String>(
        "SELECT t.name FROM tags t JOIN note_tags nt ON nt.tag_id = t.id WHERE nt.note_id = ? ORDER BY t.name",
    )
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(NoteView {
        id: row.0,
        title: row.1,
        body_md: row.2,
        folder_id: row.3,
        folder_name: row.4,
        tags,
        created_by: row.5,
        updated_at: row.6,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct PassageView {
    pub chunk_id: String,
    pub note_id: Option<String>,
    pub source_id: Option<String>,
    pub title: String,
    pub text: String,
    pub page: Option<i64>,
    pub read_by: String,
}

pub async fn read_passage(pool: &SqlitePool, chunk_id: &str) -> Result<PassageView, String> {
    let row = sqlx::query_as::<_, (String, Option<String>, Option<String>, String, String, Option<i64>, String)>(
        "SELECT c.id, c.note_id, c.source_id, COALESCE(n.title, s.title, ''), c.text, c.page, c.read_by
         FROM chunks c
         LEFT JOIN notes n ON n.id = c.note_id
         LEFT JOIN sources s ON s.id = c.source_id
         WHERE c.id = ? AND COALESCE(n.folder_id, '') <> ?",
    )
    .bind(chunk_id)
    .bind(VAULT)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("passage not found")?;
    Ok(PassageView {
        chunk_id: row.0,
        note_id: row.1,
        source_id: row.2,
        title: row.3,
        text: row.4,
        page: row.5,
        read_by: row.6,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderView {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub is_system: bool,
}

pub async fn list_folders(pool: &SqlitePool) -> Result<Vec<FolderView>, String> {
    let rows = sqlx::query_as::<_, (String, Option<String>, String, i64)>(
        "SELECT id, parent_id, name, is_system FROM folders WHERE id <> ?
         ORDER BY name COLLATE NOCASE",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| FolderView {
            id: r.0,
            parent_id: r.1,
            name: r.2,
            is_system: r.3 != 0,
        })
        .collect())
}

pub async fn list_tags(pool: &SqlitePool) -> Result<Vec<String>, String> {
    sqlx::query_scalar::<_, String>("SELECT name FROM tags ORDER BY name COLLATE NOCASE")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())
}

/// Create a note. Tool-created notes land in To Be Filed with
/// `created_by='tool'` and `placed_by='default'`, so they go through the
/// normal auto-filing. Never overwrites anything.
pub async fn create_note(pool: &SqlitePool, title: &str, body: &str) -> Result<String, String> {
    let id = new_id("note");
    let stamp = now();
    sqlx::query(
        "INSERT INTO notes (id, folder_id, title, body_md, created_at, updated_at, placed_by, created_by)
         VALUES (?, ?, ?, ?, ?, ?, 'default', 'tool')",
    )
    .bind(&id)
    .bind(TO_BE_FILED)
    .bind(title)
    .bind(body)
    .bind(&stamp)
    .bind(&stamp)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(id)
}

/// Append to a note. A version of the current state is saved FIRST (cause
/// 'tool', version rule 1), then the text is appended. Never overwrites,
/// moves or deletes.
pub async fn append_note(pool: &SqlitePool, note_id: &str, text: &str) -> Result<(), String> {
    // Read and write in one IMMEDIATE transaction: Bacon saves the same note
    // from another process, and a read outside the transaction would let this
    // append overwrite an edit that landed in between.
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT title, body_md FROM notes WHERE id = ? AND folder_id <> ?",
    )
    .bind(note_id)
    .bind(VAULT)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("note not found")?;
    let (title, body) = row;

    sqlx::query(
        "INSERT INTO note_versions (id, note_id, title, body_md, created_at, cause)
         VALUES (?, ?, ?, ?, ?, 'tool')",
    )
    .bind(new_id("ver"))
    .bind(note_id)
    .bind(&title)
    .bind(&body)
    .bind(now())
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    let new_body = if body.trim().is_empty() {
        text.to_string()
    } else {
        format!("{body}\n\n{text}")
    };
    sqlx::query("UPDATE notes SET body_md = ?, updated_at = ? WHERE id = ?")
        .bind(&new_body)
        .bind(now())
        .bind(note_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Vectors for one model, for the engine-assisted vector search.
pub async fn vectors_for_model(
    pool: &SqlitePool,
    model: &str,
) -> Result<Vec<(String, Vec<f32>)>, String> {
    let rows = sqlx::query_as::<_, (String, Vec<u8>)>(
        "SELECT chunk_id, vector FROM chunk_vectors WHERE model = ?
           AND chunk_id NOT IN (
               SELECT c.id FROM chunks c JOIN notes n ON n.id = c.note_id
               WHERE n.folder_id = ?)",
    )
    .bind(model)
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, blob)| {
            let v = blob
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            (id, v)
        })
        .collect())
}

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

    async fn test_pool() -> SqlitePool {
        let options = SqliteConnectOptions::new()
            .filename(":memory:")
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE folders (id TEXT PRIMARY KEY, parent_id TEXT, name TEXT NOT NULL, is_system INTEGER NOT NULL DEFAULT 0);
             INSERT INTO folders VALUES ('to-be-filed', NULL, 'To Be Filed', 1);
             CREATE TABLE notes (id TEXT PRIMARY KEY, folder_id TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', body_md TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, updated_at TEXT NOT NULL, placed_by TEXT NOT NULL DEFAULT 'default', created_by TEXT NOT NULL DEFAULT 'user');
             CREATE TABLE note_versions (id TEXT PRIMARY KEY, note_id TEXT NOT NULL, title TEXT NOT NULL, body_md TEXT NOT NULL, created_at TEXT NOT NULL, cause TEXT NOT NULL);
             CREATE TABLE tags (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE);
             CREATE TABLE note_tags (note_id TEXT NOT NULL, tag_id TEXT NOT NULL, added_by TEXT NOT NULL DEFAULT 'user', PRIMARY KEY (note_id, tag_id));
             CREATE TABLE sources (id TEXT PRIMARY KEY, folder_id TEXT NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, origin TEXT NOT NULL, fingerprint TEXT NOT NULL, imported_at TEXT NOT NULL);
             CREATE TABLE chunks (id TEXT PRIMARY KEY, note_id TEXT, source_id TEXT, ordinal INTEGER NOT NULL, text TEXT NOT NULL, page INTEGER, read_by TEXT NOT NULL DEFAULT 'text');
             CREATE TABLE chunk_vectors (chunk_id TEXT NOT NULL, model TEXT NOT NULL, dims INTEGER NOT NULL, vector BLOB NOT NULL, PRIMARY KEY (chunk_id, model));
             CREATE VIRTUAL TABLE chunks_fts USING fts5(text, content='chunks', content_rowid='rowid');
             CREATE TRIGGER chunks_ai AFTER INSERT ON chunks BEGIN INSERT INTO chunks_fts(rowid, text) VALUES (new.rowid, new.text); END;",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    #[tokio::test]
    async fn create_note_lands_in_tbf_as_tool_created() {
        let pool = test_pool().await;
        let id = create_note(&pool, "From Kitty", "hello").await.unwrap();
        let note = read_note(&pool, &id).await.unwrap();
        assert_eq!(note.folder_id, TO_BE_FILED);
        assert_eq!(note.created_by, "tool");
        assert_eq!(note.body_md, "hello");
    }

    #[tokio::test]
    async fn append_snapshots_a_tool_version_first() {
        let pool = test_pool().await;
        let id = create_note(&pool, "n", "original").await.unwrap();
        append_note(&pool, &id, "appended").await.unwrap();
        let note = read_note(&pool, &id).await.unwrap();
        assert_eq!(note.body_md, "original\n\nappended");
        let versions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM note_versions WHERE note_id = ? AND cause = 'tool'",
        )
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(versions, 1);
        let saved: String =
            sqlx::query_scalar("SELECT body_md FROM note_versions WHERE note_id = ?")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(saved, "original");
    }

    #[tokio::test]
    async fn keyword_search_finds_note_chunks() {
        let pool = test_pool().await;
        let id = create_note(&pool, "n", "").await.unwrap();
        sqlx::query("INSERT INTO chunks (id, note_id, ordinal, text) VALUES (?, ?, 0, 'the quick brown fox')")
            .bind(format!("note:{id}:0"))
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        let hits = search_keyword(&pool, "fox", 10).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].note_id.as_deref(), Some(id.as_str()));
    }

    /// Whatever else is true of the data, nothing in the vault is reachable
    /// through this server: not by search, by note id, by passage id, by vector,
    /// in the folder list, or as a place to append.
    #[tokio::test]
    async fn the_vault_is_invisible_to_every_tool() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO folders VALUES ('vault', NULL, 'Vault', 1)")
            .execute(&pool)
            .await
            .unwrap();
        let id = create_note(&pool, "Diary", "secret fox").await.unwrap();
        sqlx::query("UPDATE notes SET folder_id = 'vault' WHERE id = ?")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        // Even a chunk that should never exist (a bug, an old index) stays hidden.
        let chunk = format!("note:{id}:0");
        sqlx::query(
            "INSERT INTO chunks (id, note_id, ordinal, text) VALUES (?, ?, 0, 'secret fox')",
        )
        .bind(&chunk)
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO chunk_vectors VALUES (?, 'm', 2, x'0000803f00000000')")
            .bind(&chunk)
            .execute(&pool)
            .await
            .unwrap();

        assert!(search_keyword(&pool, "fox", 10).await.unwrap().is_empty());
        assert!(read_note(&pool, &id).await.is_err());
        assert!(read_passage(&pool, &chunk).await.is_err());
        assert!(vectors_for_model(&pool, "m").await.unwrap().is_empty());
        assert!(append_note(&pool, &id, "more").await.is_err());
        assert!(list_folders(&pool)
            .await
            .unwrap()
            .iter()
            .all(|f| f.id != VAULT));
    }

    #[test]
    fn cosine_ranks_identical_directions_first() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    }
}
