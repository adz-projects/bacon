//! Work waiting for a provider. When no provider answers (offline, engine
//! unreachable), a comment's reply and a note's filing are queued here rather
//! than lost; a background sweep retries them, oldest first, once a minute.
//! A queued comment shows a placeholder reply until it is answered.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

pub const COMMENT: &str = "comment";
pub const FILING: &str = "filing";
pub const SORT: &str = "sort";

/// What a queued comment shows in its thread until it is answered.
pub const WAITING_REPLY: &str = "No model could be reached, so this comment is saved and waiting. \
It will be answered automatically once one can be reached - you can keep writing, or close the \
note or Bacon, in the meantime.";

/// A filing that keeps failing (not just offline) is given up after this many
/// tries; the note is tried again the next time it is closed.
const MAX_FILING_ATTEMPTS: i64 = 5;
const SWEEP_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub id: String,
    pub kind: String,
    pub target_id: String,
    pub message: String,
}

/// Queue a task. A note is queued for filing once, however often it fails.
pub async fn queue(
    pool: &SqlitePool,
    kind: &str,
    target_id: &str,
    message: &str,
) -> Result<(), String> {
    if (kind == FILING || kind == SORT) && is_queued(pool, kind, target_id).await? {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO pending_tasks (id, kind, target_id, message, attempts, created_at)
         VALUES (?, ?, ?, ?, 0, ?)",
    )
    .bind(crate::db::new_id("pend"))
    .bind(kind)
    .bind(target_id)
    .bind(message)
    .bind(crate::db::now())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn is_queued(pool: &SqlitePool, kind: &str, target_id: &str) -> Result<bool, String> {
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pending_tasks WHERE kind = ? AND target_id = ?")
            .bind(kind)
            .bind(target_id)
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

/// Everything waiting, oldest first.
pub async fn list(pool: &SqlitePool) -> Result<Vec<Pending>, String> {
    let rows = sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT id, kind, target_id, message FROM pending_tasks ORDER BY created_at, rowid",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, target_id, message)| Pending {
            id,
            kind,
            target_id,
            message,
        })
        .collect())
}

/// The comments still waiting on a thread, oldest first.
pub async fn waiting_comments(pool: &SqlitePool, thread_id: &str) -> Result<Vec<String>, String> {
    sqlx::query_scalar(
        "SELECT message FROM pending_tasks WHERE kind = ? AND target_id = ?
         ORDER BY created_at, rowid",
    )
    .bind(COMMENT)
    .bind(thread_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

pub async fn remove(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM pending_tasks WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// How many comments wait on each thread of a note.
pub async fn waiting_counts(
    pool: &SqlitePool,
    note_id: &str,
) -> Result<std::collections::HashMap<String, i64>, String> {
    let rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT p.target_id, count(*) FROM pending_tasks p
         JOIN comment_threads t ON t.id = p.target_id
         WHERE p.kind = ? AND t.note_id = ? GROUP BY p.target_id",
    )
    .bind(COMMENT)
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().collect())
}

/// Forget everything queued for a thread or note (it was deleted).
pub async fn forget(pool: &SqlitePool, target_id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM pending_tasks WHERE target_id = ?")
        .bind(target_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn bump_attempts(pool: &SqlitePool, id: &str) -> Result<i64, String> {
    sqlx::query_scalar(
        "UPDATE pending_tasks SET attempts = attempts + 1 WHERE id = ? RETURNING attempts",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())
}

/// Retry the queue every minute for as long as the app runs.
pub fn spawn_retry(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(SWEEP_EVERY).await;
            sweep(&app).await;
        }
    });
}

static SWEEPING: AtomicBool = AtomicBool::new(false);

/// One pass over the queue, oldest first. Stops at the first task that is
/// still offline: the rest would fail the same way.
pub async fn sweep(app: &AppHandle) {
    if SWEEPING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Err(e) = sweep_once(app).await {
        tracing::debug!("pending sweep: {e}");
    }
    SWEEPING.store(false, Ordering::SeqCst);
}

async fn sweep_once(app: &AppHandle) -> Result<(), String> {
    let pool = crate::commands::pool(app)?;
    let tasks = list(&pool).await?;
    if tasks.is_empty() {
        return Ok(());
    }
    // Not even the engine: nothing will go through.
    crate::bigtiny::client::ensure_client(app)?;
    for task in tasks {
        match task.kind.as_str() {
            COMMENT => {
                match crate::commands::comments::run_comment(app, &task.target_id, &task.message)
                    .await
                {
                    Ok(Some(done)) => {
                        remove(&pool, &task.id).await?;
                        done.emit(app, &task.target_id);
                    }
                    // Still offline.
                    Ok(None) => {
                        crate::commands::comments::emit_comment_status(
                            app,
                            &task.target_id,
                            "",
                            crate::progress::StatusPhase::Clear,
                        );
                        break;
                    }
                    Err(e) => {
                        // The thread is gone, resolved or detached.
                        tracing::info!("dropping a queued comment: {e}");
                        remove(&pool, &task.id).await?;
                        let _ = app.emit(
                            "comment://done",
                            serde_json::json!({
                                "thread_id": task.target_id, "text": "", "error": null,
                                "suggestion_id": null, "citations": []
                            }),
                        );
                    }
                }
            }
            FILING => {
                if bump_attempts(&pool, &task.id).await? > MAX_FILING_ATTEMPTS {
                    remove(&pool, &task.id).await?;
                    continue;
                }
                let note_id = task.target_id.clone();
                let offline = matches!(
                    crate::commands::filing::file_note_now(app, &note_id).await,
                    Err(crate::commands::filing::Offline)
                );
                if offline {
                    break;
                }
                remove(&pool, &task.id).await?;
            }
            SORT => {
                if bump_attempts(&pool, &task.id).await? > MAX_FILING_ATTEMPTS {
                    remove(&pool, &task.id).await?;
                    continue;
                }
                let target = task.target_id.clone();
                let offline = matches!(
                    crate::commands::sorting::sort_item_now(app, &target).await,
                    Err(crate::commands::sorting::Offline)
                );
                if offline {
                    break;
                }
                remove(&pool, &task.id).await?;
            }
            _ => remove(&pool, &task.id).await?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn comments_queue_in_order_and_a_note_is_queued_for_filing_once() {
        let pool = crate::db::test_pool().await;
        queue(&pool, COMMENT, "t1", "first").await.unwrap();
        queue(&pool, COMMENT, "t1", "second").await.unwrap();
        queue(&pool, FILING, "n1", "").await.unwrap();
        queue(&pool, FILING, "n1", "").await.unwrap();
        assert_eq!(
            waiting_comments(&pool, "t1").await.unwrap(),
            vec!["first", "second"]
        );
        let all = list(&pool).await.unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].message, "first");
        assert!(is_queued(&pool, FILING, "n1").await.unwrap());
        assert_eq!(bump_attempts(&pool, &all[2].id).await.unwrap(), 1);
        forget(&pool, "t1").await.unwrap();
        assert_eq!(list(&pool).await.unwrap().len(), 1);
    }
}
