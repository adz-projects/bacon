//! Comment threads and edit suggestions. Anchors store byte offsets AND the
//! quoted text, so an anchor can be re-found after the note is edited; a
//! thread whose text no longer exists is kept and marked detached.
//!
//! Offsets are UTF-8 bytes end to end; the frontend converts CodeMirror's
//! UTF-16 positions at the boundary.

use serde::Serialize;
use sqlx::SqlitePool;

use super::new_id;

#[derive(Debug, Clone, Serialize)]
pub struct CommentThread {
    pub id: String,
    pub note_id: String,
    pub anchor_start: i64,
    pub anchor_end: i64,
    pub anchor_quote: String,
    pub session_id: Option<String>,
    pub status: String, // open | detached
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub id: String,
    pub thread_id: String,
    pub range_start: i64,
    pub range_end: i64,
    pub replacement: String,
    pub status: String, // pending | accepted | rejected
}

pub async fn create_thread(
    pool: &SqlitePool,
    note_id: &str,
    start: i64,
    end: i64,
    quote: &str,
) -> Result<CommentThread, String> {
    if quote.is_empty() || end <= start {
        return Err("Select some text to comment on".to_string());
    }
    let thread = CommentThread {
        id: new_id("thread"),
        note_id: note_id.to_string(),
        anchor_start: start,
        anchor_end: end,
        anchor_quote: quote.to_string(),
        session_id: None,
        status: "open".to_string(),
    };
    sqlx::query(
        "INSERT INTO comment_threads (id, note_id, anchor_start, anchor_end, anchor_quote, session_id, status)
         VALUES (?, ?, ?, ?, ?, NULL, 'open')",
    )
    .bind(&thread.id)
    .bind(&thread.note_id)
    .bind(thread.anchor_start)
    .bind(thread.anchor_end)
    .bind(&thread.anchor_quote)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(thread)
}

pub async fn list_threads(pool: &SqlitePool, note_id: &str) -> Result<Vec<CommentThread>, String> {
    let rows = sqlx::query_as::<_, (String, String, i64, i64, String, Option<String>, String)>(
        "SELECT id, note_id, anchor_start, anchor_end, anchor_quote, session_id, status
         FROM comment_threads WHERE note_id = ? ORDER BY anchor_start",
    )
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| CommentThread {
            id: r.0,
            note_id: r.1,
            anchor_start: r.2,
            anchor_end: r.3,
            anchor_quote: r.4,
            session_id: r.5,
            status: r.6,
        })
        .collect())
}

pub async fn get_thread(pool: &SqlitePool, id: &str) -> Result<CommentThread, String> {
    let row = sqlx::query_as::<_, (String, String, i64, i64, String, Option<String>, String)>(
        "SELECT id, note_id, anchor_start, anchor_end, anchor_quote, session_id, status
         FROM comment_threads WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    row.map(|r| CommentThread {
        id: r.0,
        note_id: r.1,
        anchor_start: r.2,
        anchor_end: r.3,
        anchor_quote: r.4,
        session_id: r.5,
        status: r.6,
    })
    .ok_or_else(|| "That thread does not exist".to_string())
}

pub async fn set_session(
    pool: &SqlitePool,
    thread_id: &str,
    session_id: &str,
) -> Result<(), String> {
    sqlx::query("UPDATE comment_threads SET session_id = ? WHERE id = ?")
        .bind(session_id)
        .bind(thread_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn suggestions_for(
    pool: &SqlitePool,
    thread_id: &str,
) -> Result<Vec<Suggestion>, String> {
    let rows = sqlx::query_as::<_, (String, String, i64, i64, String, String)>(
        "SELECT id, thread_id, range_start, range_end, replacement, status
         FROM suggestions WHERE thread_id = ? ORDER BY rowid",
    )
    .bind(thread_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| Suggestion {
            id: r.0,
            thread_id: r.1,
            range_start: r.2,
            range_end: r.3,
            replacement: r.4,
            status: r.5,
        })
        .collect())
}

pub async fn add_suggestion(
    pool: &SqlitePool,
    thread_id: &str,
    start: i64,
    end: i64,
    replacement: &str,
) -> Result<Suggestion, String> {
    let suggestion = Suggestion {
        id: new_id("sugg"),
        thread_id: thread_id.to_string(),
        range_start: start,
        range_end: end,
        replacement: replacement.to_string(),
        status: "pending".to_string(),
    };
    sqlx::query(
        "INSERT INTO suggestions (id, thread_id, range_start, range_end, replacement, status)
         VALUES (?, ?, ?, ?, ?, 'pending')",
    )
    .bind(&suggestion.id)
    .bind(&suggestion.thread_id)
    .bind(suggestion.range_start)
    .bind(suggestion.range_end)
    .bind(&suggestion.replacement)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(suggestion)
}

pub async fn get_suggestion(pool: &SqlitePool, id: &str) -> Result<Suggestion, String> {
    let row = sqlx::query_as::<_, (String, String, i64, i64, String, String)>(
        "SELECT id, thread_id, range_start, range_end, replacement, status FROM suggestions WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    row.map(|r| Suggestion {
        id: r.0,
        thread_id: r.1,
        range_start: r.2,
        range_end: r.3,
        replacement: r.4,
        status: r.5,
    })
    .ok_or_else(|| "That suggestion does not exist".to_string())
}

async fn set_suggestion_status(pool: &SqlitePool, id: &str, status: &str) -> Result<(), String> {
    sqlx::query("UPDATE suggestions SET status = ? WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Re-find an anchor by its quoted text: the stored offset when it still
/// matches, else the occurrence nearest to it. `None` when the text is gone.
pub fn refind_anchor(body: &str, quote: &str, hint: usize) -> Option<(usize, usize)> {
    if quote.is_empty() {
        return None;
    }
    if body.len() >= hint + quote.len() && body.get(hint..hint + quote.len()) == Some(quote) {
        return Some((hint, hint + quote.len()));
    }
    let mut best: Option<(usize, usize)> = None;
    let mut best_dist = usize::MAX;
    for (at, _) in body.match_indices(quote) {
        let dist = at.abs_diff(hint);
        if dist < best_dist {
            best_dist = dist;
            best = Some((at, at + quote.len()));
        }
    }
    best
}

/// Re-find every thread's anchor against the current body; threads whose
/// text is gone are kept and marked detached (spec rule 6).
pub async fn refind_all(pool: &SqlitePool, note_id: &str, body: &str) -> Result<(), String> {
    let threads = list_threads(pool, note_id).await?;
    for thread in threads {
        let found = refind_anchor(body, &thread.anchor_quote, thread.anchor_start as usize);
        match found {
            Some((start, end)) => {
                sqlx::query(
                    "UPDATE comment_threads SET anchor_start = ?, anchor_end = ?, status = 'open' WHERE id = ?",
                )
                .bind(start as i64)
                .bind(end as i64)
                .bind(&thread.id)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            }
            None => {
                sqlx::query("UPDATE comment_threads SET status = 'detached' WHERE id = ?")
                    .bind(&thread.id)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// Accept a suggestion: version saved BEFORE the note changes (rule 1,
/// cause 'suggestion'), the replacement applied at the re-found anchor,
/// every anchor re-found against the new body, sibling suggestions rejected
/// as stale. The model never writes to a note — this user action does.
pub async fn accept_suggestion(
    pool: &SqlitePool,
    suggestion_id: &str,
) -> Result<super::notes::Note, String> {
    let suggestion = get_suggestion(pool, suggestion_id).await?;
    if suggestion.status != "pending" {
        return Err("That suggestion was already handled".to_string());
    }
    let thread = get_thread(pool, &suggestion.thread_id).await?;
    let note = super::notes::get(pool, &thread.note_id).await?;

    let (start, end) = refind_anchor(
        &note.body_md,
        &thread.anchor_quote,
        thread.anchor_start as usize,
    )
    .ok_or("The anchored text no longer exists; the thread is detached")?;

    super::versions::snapshot_if_changed(pool, &note.id, "suggestion").await?;
    let mut new_body = String::with_capacity(note.body_md.len());
    new_body.push_str(&note.body_md[..start]);
    new_body.push_str(&suggestion.replacement);
    new_body.push_str(&note.body_md[end..]);
    let updated = super::notes::update(pool, &note.id, None, Some(&new_body)).await?;

    set_suggestion_status(pool, suggestion_id, "accepted").await?;
    for sibling in suggestions_for(pool, &thread.id).await? {
        if sibling.status == "pending" {
            set_suggestion_status(pool, &sibling.id, "rejected").await?;
        }
    }
    refind_all(pool, &note.id, &new_body).await?;
    Ok(updated)
}

pub async fn reject_suggestion(pool: &SqlitePool, suggestion_id: &str) -> Result<(), String> {
    let suggestion = get_suggestion(pool, suggestion_id).await?;
    if suggestion.status != "pending" {
        return Err("That suggestion was already handled".to_string());
    }
    set_suggestion_status(pool, suggestion_id, "rejected").await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool, versions};

    #[test]
    fn anchor_refinds_at_the_hint_when_unchanged() {
        let body = "alpha beta gamma";
        assert_eq!(refind_anchor(body, "beta", 6), Some((6, 10)));
    }

    #[test]
    fn anchor_refinds_the_nearest_occurrence_after_edits() {
        let body = "xx beta yy beta zz";
        // Hint points at the first occurrence's old home; text shifted.
        assert_eq!(refind_anchor(body, "beta", 0), Some((3, 7)));
        assert_eq!(refind_anchor(body, "beta", 12), Some((11, 15)));
    }

    #[test]
    fn a_vanished_anchor_returns_none() {
        assert_eq!(refind_anchor("completely different", "beta", 0), None);
        assert_eq!(refind_anchor("anything", "", 0), None);
    }

    #[tokio::test]
    async fn accept_snapshots_first_applies_and_refinds() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let body = "intro\n\nthe quick brown fox\n\noutro";
        notes::update(&pool, &note.id, None, Some(body))
            .await
            .unwrap();
        let start = body.find("the quick").unwrap();
        let thread = create_thread(
            &pool,
            &note.id,
            start as i64,
            (start + "the quick brown fox".len()) as i64,
            "the quick brown fox",
        )
        .await
        .unwrap();
        let suggestion = add_suggestion(
            &pool,
            &thread.id,
            start as i64,
            (start + "the quick brown fox".len()) as i64,
            "a slow red dog",
        )
        .await
        .unwrap();

        let updated = accept_suggestion(&pool, &suggestion.id).await.unwrap();
        assert!(updated.body_md.contains("a slow red dog"));
        assert!(!updated.body_md.contains("the quick brown fox"));

        // Rule 1: the pre-accept state is preserved as a 'suggestion' version.
        let history = versions::list(&pool, &note.id).await.unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].cause, "suggestion");
        let saved = versions::get(&pool, &history[0].id).await.unwrap();
        assert_eq!(saved.body_md, body);

        // The thread's quoted text was replaced, so it is kept but detached.
        let threads = list_threads(&pool, &note.id).await.unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].status, "detached");
    }

    #[tokio::test]
    async fn a_thread_whose_text_was_replaced_is_detached_not_deleted() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let body = "alpha beta gamma";
        notes::update(&pool, &note.id, None, Some(body))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        let suggestion = add_suggestion(&pool, &thread.id, 6, 10, "BETA")
            .await
            .unwrap();
        accept_suggestion(&pool, &suggestion.id).await.unwrap();
        let threads = list_threads(&pool, &note.id).await.unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].status, "detached");
    }

    #[tokio::test]
    async fn reject_keeps_the_note_untouched_and_blocks_double_handling() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta"))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        let suggestion = add_suggestion(&pool, &thread.id, 6, 10, "x").await.unwrap();
        reject_suggestion(&pool, &suggestion.id).await.unwrap();
        assert!(reject_suggestion(&pool, &suggestion.id).await.is_err());
        assert!(accept_suggestion(&pool, &suggestion.id).await.is_err());
        let unchanged = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(unchanged.body_md, "alpha beta");
        assert!(versions::list(&pool, &note.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn editing_elsewhere_shifts_the_anchor() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("beta gamma"))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 0, 4, "beta").await.unwrap();
        notes::update(&pool, &note.id, None, Some("prefix beta gamma"))
            .await
            .unwrap();
        refind_all(&pool, &note.id, "prefix beta gamma")
            .await
            .unwrap();
        let threads = list_threads(&pool, &note.id).await.unwrap();
        assert_eq!(threads[0].id, thread.id);
        assert_eq!(threads[0].anchor_start, 7);
        assert_eq!(threads[0].status, "open");
    }
}
