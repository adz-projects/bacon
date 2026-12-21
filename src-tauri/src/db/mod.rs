//! The notes database: SQLite through sqlx, WAL + busy timeout from day one
//! (a later phase opens it from a second process), numbered append-only
//! migrations, and a `PRAGMA data_version` watcher so writes Bacon did not
//! make are noticed and the UI refreshes.

pub mod approval_rules;
pub mod chunks;
pub mod comments;
pub mod conversations;
pub mod filing;
pub mod folders;
pub mod notes;
pub mod partners;
pub mod search;
pub mod sorting_log;
pub mod source_notes;
pub mod sources;
pub mod style_evidence;
pub mod subjects;
pub mod tags;
pub mod taxonomy;
pub mod vectors;
pub mod versions;

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

/// The starting ordinary folder: not a system folder (retrieval and sorting
/// still use it), but never renamed or deleted. New notes land here by default.
pub const GENERAL: &str = "general";
/// The vault folder: notes only, never read by a model, optionally encrypted
/// (see `crate::vault`).
pub const VAULT: &str = "vault";

/// The vault holds notes and nothing else: no subfolders, no sources.
pub fn refuse_vault(folder_id: Option<&str>) -> Result<(), String> {
    if folder_id == Some(VAULT) {
        return Err("The vault holds notes only".to_string());
    }
    Ok(())
}

pub async fn init(path: &Path) -> Result<SqlitePool, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5))
        .foreign_keys(true);
    init_with_options(options).await
}

pub async fn init_with_options(options: SqliteConnectOptions) -> Result<SqlitePool, String> {
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .map_err(|e| format!("could not open the notes database: {e}"))?;
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .map_err(|e| format!("could not migrate the notes database: {e}"))?;
    Ok(pool)
}

/// In-memory pool for tests. One connection: each extra connection to
/// `sqlite::memory:` would be a different, empty database.
#[cfg(test)]
pub async fn test_pool() -> SqlitePool {
    let options = SqliteConnectOptions::new()
        .filename(":memory:")
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("test pool");
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("test migrations");
    pool
}

/// `PRAGMA quick_check`: an empty list when the database is sound, else the
/// problems SQLite found (at most `limit`).
pub async fn quick_check(pool: &SqlitePool, limit: u32) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<String> = sqlx::query_scalar(&format!("PRAGMA quick_check({limit})"))
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().filter(|r| r != "ok").collect())
}

/// After a run that crashed, hung or was killed: check the database in the
/// background and log the result (a kill mid-write can leave it damaged).
pub fn spawn_quick_check(pool: SqlitePool) {
    tauri::async_runtime::spawn(async move {
        match quick_check(&pool, 20).await {
            Ok(problems) if problems.is_empty() => {
                tracing::warn!("database check after an unclean exit: ok")
            }
            Ok(problems) => tracing::error!(
                "database check after an unclean exit found {} problem(s): {}",
                problems.len(),
                problems.join(" | ")
            ),
            Err(e) => tracing::error!("database check after an unclean exit failed: {e}"),
        }
    });
}

/// Open a single dedicated read-only connection for `PRAGMA data_version`.
/// `PRAGMA data_version` is per-connection in SQLite and stays unchanged for a
/// connection's own writes; polling it through a multi-connection `SqlitePool`
/// bounces between connections with different values and fires `db://changed`
/// every tick forever after the first write.
async fn open_watcher_connection(path: &Path) -> Result<sqlx::SqliteConnection, sqlx::Error> {
    use sqlx::ConnectOptions;
    SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .busy_timeout(Duration::from_secs(5))
        .connect()
        .await
}

/// Poll `PRAGMA data_version` on one dedicated read-only connection and emit
/// `db://changed` whenever it moves. Own writes move it too; the frontend only
/// refetches what it is not actively editing.
pub fn spawn_data_version_watcher(app: &AppHandle, db_path: std::path::PathBuf) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut conn: Option<sqlx::SqliteConnection> = None;
        let mut last: Option<i64> = None;
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            if conn.is_none() {
                match open_watcher_connection(&db_path).await {
                    Ok(c) => {
                        conn = Some(c);
                        // Fresh connections start their own data_version counter.
                        last = None;
                    }
                    Err(e) => {
                        tracing::debug!("data_version watcher connect: {e}");
                        continue;
                    }
                }
            }
            let version = match sqlx::query_scalar::<_, i64>("PRAGMA data_version")
                .fetch_one(conn.as_mut().expect("watcher connection open"))
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    tracing::debug!("data_version watcher poll: {e}");
                    conn = None;
                    last = None;
                    continue;
                }
            };
            if let Some(prev) = last {
                if prev != version {
                    let _ = app.emit("db://changed", ());
                    // A write Bacon did not make may be a tool-created note
                    // (bacon-mcp). Sort any unclassified tool-created notes.
                    let app2 = app.clone();
                    tauri::async_runtime::spawn(async move {
                        crate::commands::sorting::sort_pending_tool_notes(&app2).await;
                    });
                }
            }
            last = Some(version);
        }
    });
}

/// Per-note lock for Bacon's multi-step writes to one note (accepting a
/// suggestion, restoring a version): each reads the body, writes a version,
/// rewrites the body and re-anchors comments, and two of them interleaving
/// would build on the same stale body. Held across awaits.
pub async fn note_lock(note_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    type Locks = Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>;
    static LOCKS: OnceLock<Locks> = OnceLock::new();
    let lock = {
        let mut locks = LOCKS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Drop locks nobody holds or waits on, so the map stays small.
        locks.retain(|_, l| Arc::strong_count(l) > 1);
        locks.entry(note_id.to_string()).or_default().clone()
    };
    lock.lock_owned().await
}

/// Timestamped random id, e.g. `note_18f3a2b1c4d5e6f7`.
pub fn new_id(prefix: &str) -> String {
    use rand::Rng;
    let n: u64 = rand::thread_rng().gen();
    format!("{prefix}_{n:016x}")
}

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migrations_create_general_and_vault_folders() {
        let pool = test_pool().await;
        let general: String = sqlx::query_scalar("SELECT name FROM folders WHERE id = ?")
            .bind(GENERAL)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(general, "General");
        let tbf: Option<String> =
            sqlx::query_scalar("SELECT id FROM folders WHERE id = 'to-be-filed'")
                .fetch_optional(&pool)
                .await
                .unwrap();
        assert!(tbf.is_none());
    }

    /// Verifies the bundled SQLite actually has FTS5 compiled in, and that
    /// the chunk triggers keep the index in step.
    #[tokio::test]
    async fn fts5_indexes_chunks_through_the_triggers() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Research", None)
            .await
            .unwrap();
        let note = notes::create_note(&pool, Some(&folder.id), "A note")
            .await
            .unwrap();
        sqlx::query("INSERT INTO chunks (id, note_id, ordinal, text) VALUES (?, ?, 0, ?)")
            .bind(new_id("chunk"))
            .bind(&note.id)
            .bind("the quick brown fox jumps over the lazy dog")
            .execute(&pool)
            .await
            .unwrap();
        let hits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'fox'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(hits, 1);

        sqlx::query("UPDATE chunks SET text = 'completely different words'")
            .execute(&pool)
            .await
            .unwrap();
        let hits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'fox'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(hits, 0);
    }

    #[tokio::test]
    async fn wal_mode_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let pool = init(&dir.path().join("bacon.db")).await.unwrap();
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
    }

    #[tokio::test]
    async fn dedicated_watcher_connection_does_not_ping_pong() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("bacon.db");
        let pool = init(&db_path).await.unwrap();
        let mut watcher = open_watcher_connection(&db_path).await.unwrap();

        let v0: i64 = sqlx::query_scalar("PRAGMA data_version")
            .fetch_one(&mut watcher)
            .await
            .unwrap();

        // Write through the multi-connection pool.
        notes::set_position(&pool, "n1", 42).await.unwrap();
        let v1: i64 = sqlx::query_scalar("PRAGMA data_version")
            .fetch_one(&mut watcher)
            .await
            .unwrap();
        assert_ne!(v1, v0, "watcher must notice writes from the pool");

        // Repeated polls with no new writes must stay completely flat.
        for _ in 0..8 {
            let v: i64 = sqlx::query_scalar("PRAGMA data_version")
                .fetch_one(&mut watcher)
                .await
                .unwrap();
            assert_eq!(v, v1, "watcher must not oscillate without new writes");
        }

        // A second write must advance data_version again.
        notes::set_position(&pool, "n1", 84).await.unwrap();
        let v2: i64 = sqlx::query_scalar("PRAGMA data_version")
            .fetch_one(&mut watcher)
            .await
            .unwrap();
        assert_ne!(v2, v1, "watcher must notice subsequent writes");
    }
}
