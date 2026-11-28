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
    pub status: String, // open | detached | resolved
    /// Set when a partner critique opened the thread: what it found here
    /// (markdown). `None` for the user's own comments.
    pub finding: Option<String>,
    /// A personal margin note saved without asking the model.
    pub user_note: Option<String>,
    /// Set on the threads of one partner Revise (its changes, each a pending
    /// suggestion): `None` for every other thread.
    pub revision_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub id: String,
    pub thread_id: String,
    pub range_start: i64,
    pub range_end: i64,
    pub replacement: String,
    pub status: String, // pending | accepted | rejected
    /// A critique sketch's label ("Structural - ..."); `None` = a proposed edit.
    pub label: Option<String>,
}

type ThreadRow = (
    String,
    String,
    i64,
    i64,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);
type SuggestionRow = (String, String, i64, i64, String, String, Option<String>);

#[cfg(test)]
pub async fn create_thread(
    pool: &SqlitePool,
    note_id: &str,
    start: i64,
    end: i64,
    quote: &str,
) -> Result<CommentThread, String> {
    create_thread_full(pool, note_id, start, end, quote, None, None).await
}

/// A thread a partner critique opens: `finding` is what it said about the
/// passage, shown as the thread's first card.
pub async fn create_thread_with(
    pool: &SqlitePool,
    note_id: &str,
    start: i64,
    end: i64,
    quote: &str,
    finding: Option<&str>,
) -> Result<CommentThread, String> {
    create_thread_full(pool, note_id, start, end, quote, finding, None).await
}

/// Create a comment thread with an optional critique `finding` and/or an
/// opening personal `user_note`.
pub async fn create_thread_full(
    pool: &SqlitePool,
    note_id: &str,
    start: i64,
    end: i64,
    quote: &str,
    finding: Option<&str>,
    user_note: Option<&str>,
) -> Result<CommentThread, String> {
    if quote.is_empty() || start < 0 || end <= start {
        return Err("Select some text to comment on".to_string());
    }
    if end - start != quote.len() as i64 {
        return Err("The selection and its text do not match".to_string());
    }
    let user_note = user_note
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string);
    let thread = CommentThread {
        id: new_id("thread"),
        note_id: note_id.to_string(),
        anchor_start: start,
        anchor_end: end,
        anchor_quote: quote.to_string(),
        session_id: None,
        status: "open".to_string(),
        finding: finding.map(str::to_string),
        user_note,
        revision_id: None,
    };
    sqlx::query(
        "INSERT INTO comment_threads (id, note_id, anchor_start, anchor_end, anchor_quote, session_id, status, finding, user_note)
         VALUES (?, ?, ?, ?, ?, NULL, 'open', ?, ?)",
    )
    .bind(&thread.id)
    .bind(&thread.note_id)
    .bind(thread.anchor_start)
    .bind(thread.anchor_end)
    .bind(&thread.anchor_quote)
    .bind(&thread.finding)
    .bind(&thread.user_note)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(thread)
}

pub async fn list_threads(pool: &SqlitePool, note_id: &str) -> Result<Vec<CommentThread>, String> {
    let rows = sqlx::query_as::<_, ThreadRow>(
        "SELECT id, note_id, anchor_start, anchor_end, anchor_quote, session_id, status, finding, user_note, revision_id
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
            finding: r.7,
            user_note: r.8,
            revision_id: r.9,
        })
        .collect())
}

pub async fn get_thread(pool: &SqlitePool, id: &str) -> Result<CommentThread, String> {
    let row = sqlx::query_as::<_, ThreadRow>(
        "SELECT id, note_id, anchor_start, anchor_end, anchor_quote, session_id, status, finding, user_note, revision_id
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
        finding: r.7,
        user_note: r.8,
        revision_id: r.9,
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
    let rows = sqlx::query_as::<_, SuggestionRow>(
        "SELECT id, thread_id, range_start, range_end, replacement, status, label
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
            label: r.6,
        })
        .collect())
}

/// Every suggestion on a note's threads, grouped by thread (in creation
/// order within each).
pub async fn suggestions_for_note(
    pool: &SqlitePool,
    note_id: &str,
) -> Result<std::collections::HashMap<String, Vec<Suggestion>>, String> {
    let rows = sqlx::query_as::<_, SuggestionRow>(
        "SELECT s.id, s.thread_id, s.range_start, s.range_end, s.replacement, s.status, s.label
         FROM suggestions s JOIN comment_threads t ON t.id = s.thread_id
         WHERE t.note_id = ? ORDER BY s.rowid",
    )
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out: std::collections::HashMap<String, Vec<Suggestion>> =
        std::collections::HashMap::new();
    for r in rows {
        out.entry(r.1.clone()).or_default().push(Suggestion {
            id: r.0,
            thread_id: r.1,
            range_start: r.2,
            range_end: r.3,
            replacement: r.4,
            status: r.5,
            label: r.6,
        });
    }
    Ok(out)
}

#[cfg(test)]
pub async fn add_suggestion(
    pool: &SqlitePool,
    thread_id: &str,
    start: i64,
    end: i64,
    replacement: &str,
) -> Result<Suggestion, String> {
    add_labelled_suggestion(pool, thread_id, start, end, replacement, None).await
}

/// A suggestion with a label (a critique's sketch).
pub async fn add_labelled_suggestion(
    pool: &SqlitePool,
    thread_id: &str,
    start: i64,
    end: i64,
    replacement: &str,
    label: Option<&str>,
) -> Result<Suggestion, String> {
    let suggestion = Suggestion {
        id: new_id("sugg"),
        thread_id: thread_id.to_string(),
        range_start: start,
        range_end: end,
        replacement: replacement.to_string(),
        status: "pending".to_string(),
        label: label.map(str::to_string),
    };
    sqlx::query(
        "INSERT INTO suggestions (id, thread_id, range_start, range_end, replacement, status, label)
         VALUES (?, ?, ?, ?, ?, 'pending', ?)",
    )
    .bind(&suggestion.id)
    .bind(&suggestion.thread_id)
    .bind(suggestion.range_start)
    .bind(suggestion.range_end)
    .bind(&suggestion.replacement)
    .bind(&suggestion.label)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(suggestion)
}

pub async fn get_suggestion(pool: &SqlitePool, id: &str) -> Result<Suggestion, String> {
    let row = sqlx::query_as::<_, SuggestionRow>(
        "SELECT id, thread_id, range_start, range_end, replacement, status, label FROM suggestions WHERE id = ?",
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
        label: r.6,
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
    // A bad stored hint (huge, or from a negative offset) degrades to the
    // nearest-match search instead of overflowing.
    if let Some(end) = hint.checked_add(quote.len()) {
        if body.get(hint..end) == Some(quote) {
            return Some((hint, end));
        }
    }
    let mut best: Option<(usize, usize)> = None;
    let mut best_dist = usize::MAX;
    for (at, _) in body.match_indices(quote) {
        let dist = at.abs_diff(hint);
        if best.is_none() || dist < best_dist {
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
        // A resolved comment is archived: it keeps its stored text and stays so.
        if thread.status == "resolved" {
            continue;
        }
        let found = refind_anchor(
            body,
            &thread.anchor_quote,
            thread.anchor_start.max(0) as usize,
        );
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

/// Resolve a comment: archive it. It stops being highlighted in the note and
/// moves to the resolved list; its conversation is kept, and it can be reopened.
pub async fn resolve_thread(pool: &SqlitePool, id: &str) -> Result<(), String> {
    get_thread(pool, id).await?;
    sqlx::query("UPDATE comment_threads SET status = 'resolved' WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Bring a resolved comment back. Its text is looked up again in the note as it
/// is now: found, it is open and highlighted; gone, it comes back detached.
pub async fn reopen_thread(pool: &SqlitePool, id: &str) -> Result<(), String> {
    let thread = get_thread(pool, id).await?;
    if thread.status != "resolved" {
        return Ok(());
    }
    let note = super::notes::get(pool, &thread.note_id).await?;
    match refind_anchor(
        &note.body_md,
        &thread.anchor_quote,
        thread.anchor_start.max(0) as usize,
    ) {
        Some((start, end)) => {
            sqlx::query(
                "UPDATE comment_threads SET anchor_start = ?, anchor_end = ?, status = 'open' WHERE id = ?",
            )
            .bind(start as i64)
            .bind(end as i64)
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
        None => {
            sqlx::query("UPDATE comment_threads SET status = 'detached' WHERE id = ?")
                .bind(id)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Before a new critique marks the note: resolve (archive, never delete) the
/// previous critique's threads the user has not taken up - no reply, no
/// accepted sketch. Returns how many were put away.
pub async fn retire_critique_threads(pool: &SqlitePool, note_id: &str) -> Result<u64, String> {
    let done = sqlx::query(
        "UPDATE comment_threads SET status = 'resolved'
         WHERE note_id = ? AND finding IS NOT NULL AND status != 'resolved'
           AND session_id IS NULL
           AND user_note IS NULL
           AND NOT EXISTS (SELECT 1 FROM suggestions s
                           WHERE s.thread_id = comment_threads.id AND s.status = 'accepted')",
    )
    .bind(note_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(done.rows_affected())
}

/// Mark any still-pending suggestions on a thread as rejected when a newer
/// reply proposes replacements.
#[cfg(test)]
pub async fn supersede_pending_suggestions(
    pool: &SqlitePool,
    thread_id: &str,
) -> Result<(), String> {
    sqlx::query(
        "UPDATE suggestions SET status = 'rejected' WHERE thread_id = ? AND status = 'pending'",
    )
    .bind(thread_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Atomically reject any previously pending suggestions on a thread and insert
/// the new ones in a single transaction, so an insert failure never discards
/// the user's earlier proposals.
pub async fn replace_pending_suggestions(
    pool: &SqlitePool,
    thread_id: &str,
    start: i64,
    end: i64,
    blocks: &[(Option<String>, String)],
) -> Result<Vec<Suggestion>, String> {
    if blocks.is_empty() {
        return Ok(Vec::new());
    }
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE suggestions SET status = 'rejected' WHERE thread_id = ? AND status = 'pending'",
    )
    .bind(thread_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    let mut inserted = Vec::with_capacity(blocks.len());
    for (label, replacement) in blocks {
        let suggestion = Suggestion {
            id: new_id("sugg"),
            thread_id: thread_id.to_string(),
            range_start: start,
            range_end: end,
            replacement: replacement.clone(),
            status: "pending".to_string(),
            label: label.clone(),
        };
        sqlx::query(
            "INSERT INTO suggestions (id, thread_id, range_start, range_end, replacement, status, label)
             VALUES (?, ?, ?, ?, ?, 'pending', ?)",
        )
        .bind(&suggestion.id)
        .bind(&suggestion.thread_id)
        .bind(suggestion.range_start)
        .bind(suggestion.range_end)
        .bind(&suggestion.replacement)
        .bind(&suggestion.label)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        inserted.push(suggestion);
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(inserted)
}

/// Delete a comment and its proposed edits (they cascade). Returns the engine
/// session that held its conversation, so the caller can drop that too. The
/// note's text is never touched.
pub async fn delete_thread(pool: &SqlitePool, id: &str) -> Result<Option<String>, String> {
    let thread = get_thread(pool, id).await?;
    sqlx::query("DELETE FROM comment_threads WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(thread.session_id)
}

/// An anchor as the editor sees it after the user's typing: CodeMirror maps
/// each highlighted range through every edit, so these are the live positions
/// (UTF-8 byte offsets) and the text currently under them.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AnchorSync {
    pub id: String,
    pub start: i64,
    pub end: i64,
    pub quote: String,
}

/// Persist live anchor positions so a comment keeps sticking to its text as
/// the note is edited. Each reported range is checked against the saved body:
/// where it matches it is stored as-is (the quote follows edits made inside
/// the commented text); where the saved body has not caught up it falls back
/// to re-finding the quote; a collapsed range or vanished text detaches the
/// thread (kept, never deleted). Threads not reported are left alone.
pub async fn sync_anchors(
    pool: &SqlitePool,
    note_id: &str,
    body: &str,
    anchors: &[AnchorSync],
) -> Result<(), String> {
    let existing = list_threads(pool, note_id).await?;
    for anchor in anchors {
        let Some(thread) = existing
            .iter()
            .find(|t| t.id == anchor.id && t.status != "resolved")
        else {
            continue;
        };
        let (start, end) = (anchor.start.max(0) as usize, anchor.end.max(0) as usize);
        let located = if anchor.quote.is_empty() || end <= start {
            None
        } else if body.get(start..end) == Some(anchor.quote.as_str()) {
            Some((start, end, anchor.quote.clone()))
        } else {
            refind_anchor(body, &anchor.quote, start).map(|(s, e)| (s, e, anchor.quote.clone()))
        };
        match located {
            Some((s, e, quote)) => {
                if thread.anchor_start != s as i64
                    || thread.anchor_end != e as i64
                    || thread.anchor_quote != quote
                    || thread.status != "open"
                {
                    sqlx::query(
                        "UPDATE comment_threads
                         SET anchor_start = ?, anchor_end = ?, anchor_quote = ?, status = 'open'
                         WHERE id = ?",
                    )
                    .bind(s as i64)
                    .bind(e as i64)
                    .bind(&quote)
                    .bind(&thread.id)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
                }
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
#[cfg(test)]
pub async fn accept_suggestion(
    pool: &SqlitePool,
    suggestion_id: &str,
) -> Result<super::notes::Note, String> {
    accept_suggestion_with(pool, suggestion_id, None).await
}

/// Accept a suggestion, optionally substituting the user's edited
/// `custom_replacement` before applying.
pub async fn accept_suggestion_with(
    pool: &SqlitePool,
    suggestion_id: &str,
    custom_replacement: Option<&str>,
) -> Result<super::notes::Note, String> {
    let custom = match custom_replacement {
        Some(text) => {
            if text.trim().is_empty() {
                return Err("The replacement cannot be empty".to_string());
            }
            Some(text.to_string())
        }
        None => None,
    };
    let mut suggestion = get_suggestion(pool, suggestion_id).await?;
    let thread = get_thread(pool, &suggestion.thread_id).await?;
    // One multi-step write to this note at a time: a second accept builds on
    // the body this one writes, never on the same stale read.
    let _guard = super::note_lock(&thread.note_id).await;
    // Claimed atomically, so a double click (or two accepts racing) applies
    // the edit once.
    let claimed = sqlx::query(
        "UPDATE suggestions SET status = 'accepted' WHERE id = ? AND status = 'pending'",
    )
    .bind(suggestion_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    if claimed.rows_affected() == 0 {
        return Err("That suggestion was already handled".to_string());
    }
    // What the model proposed, kept for the style evidence before an edit
    // replaces it.
    let proposed = suggestion.replacement.clone();
    // Apply custom text in memory first; only persist it once the note edit
    // succeeds so a rolled-back failure preserves the model's original proposal.
    if let Some(ref edited) = custom {
        suggestion.replacement = edited.clone();
    }
    let applied = apply_suggestion(pool, &suggestion, &thread).await;
    if applied.is_err() {
        // Nothing reached the note: the suggestion is still there to accept.
        let _ = set_suggestion_status(pool, suggestion_id, "pending").await;
    }
    let (updated, start, new_body) = applied?;
    let edited_text = custom.as_deref().filter(|c| *c != proposed);
    super::style_evidence::record(
        pool,
        &thread.note_id,
        if edited_text.is_some() {
            super::style_evidence::Kind::Edited
        } else {
            super::style_evidence::Kind::Accepted
        },
        evidence_source(&thread),
        suggestion.label.as_deref(),
        &thread.anchor_quote,
        &proposed,
        edited_text,
    )
    .await;
    if let Some(edited) = custom {
        let _ = sqlx::query("UPDATE suggestions SET replacement = ? WHERE id = ?")
            .bind(&edited)
            .bind(suggestion_id)
            .execute(pool)
            .await;
    }
    let note_id = updated.id.clone();

    for sibling in suggestions_for(pool, &thread.id).await? {
        if sibling.status == "pending" {
            set_suggestion_status(pool, &sibling.id, "rejected").await?;
        }
    }
    // The comment stays on the text it was about: it now covers the
    // replacement, like an accepted suggestion in a word processor.
    sqlx::query(
        "UPDATE comment_threads
         SET anchor_start = ?, anchor_end = ?, anchor_quote = ?,
             status = CASE WHEN status = 'resolved' THEN 'resolved' ELSE 'open' END
         WHERE id = ?",
    )
    .bind(start as i64)
    .bind((start + suggestion.replacement.len()) as i64)
    .bind(&suggestion.replacement)
    .bind(&thread.id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    refind_all(pool, &note_id, &new_body).await?;
    Ok(updated)
}

/// Insert a `HUMAN_SLOT` sketch from a critique finding into the thread's
/// anchored range, taking a version snapshot first and re-anchoring all
/// threads onto the updated note.
pub async fn apply_thread_slot(
    pool: &SqlitePool,
    thread_id: &str,
    replacement: &str,
) -> Result<super::notes::Note, String> {
    if replacement.trim().is_empty() {
        return Err("The slot text cannot be empty".to_string());
    }
    let thread = get_thread(pool, thread_id).await?;
    if super::notes::in_vault(pool, &thread.note_id).await? {
        return Err("Notes in the vault cannot be modified this way".to_string());
    }
    let _guard = super::note_lock(&thread.note_id).await;
    let note = super::notes::get(pool, &thread.note_id).await?;
    let (start, end) = refind_anchor(
        &note.body_md,
        &thread.anchor_quote,
        thread.anchor_start.max(0) as usize,
    )
    .ok_or("The anchored text no longer exists; the thread is detached")?;

    super::versions::snapshot_if_changed(pool, &note.id, "suggestion").await?;
    let mut new_body = String::with_capacity(note.body_md.len());
    new_body.push_str(&note.body_md[..start]);
    new_body.push_str(replacement);
    new_body.push_str(&note.body_md[end..]);
    let updated = super::notes::update(pool, &note.id, None, Some(&new_body)).await?;

    sqlx::query(
        "UPDATE comment_threads
         SET anchor_start = ?, anchor_end = ?, anchor_quote = ?,
             status = CASE WHEN status = 'resolved' THEN 'resolved' ELSE 'open' END
         WHERE id = ?",
    )
    .bind(start as i64)
    .bind((start + replacement.len()) as i64)
    .bind(replacement)
    .bind(&thread.id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    refind_all(pool, &updated.id, &new_body).await?;
    Ok(updated)
}

/// The note half of accepting: snapshot, then the replacement at the
/// re-found anchor. Returns the updated note, where the replacement starts,
/// and the new body.
async fn apply_suggestion(
    pool: &SqlitePool,
    suggestion: &Suggestion,
    thread: &CommentThread,
) -> Result<(super::notes::Note, usize, String), String> {
    let note = super::notes::get(pool, &thread.note_id).await?;
    let (start, end) = refind_anchor(
        &note.body_md,
        &thread.anchor_quote,
        thread.anchor_start.max(0) as usize,
    )
    .ok_or("The anchored text no longer exists; the thread is detached")?;

    super::versions::snapshot_if_changed(pool, &note.id, "suggestion").await?;
    let mut new_body = String::with_capacity(note.body_md.len());
    new_body.push_str(&note.body_md[..start]);
    new_body.push_str(&suggestion.replacement);
    new_body.push_str(&note.body_md[end..]);
    let updated = super::notes::update(pool, &note.id, None, Some(&new_body)).await?;
    Ok((updated, start, new_body))
}

pub async fn reject_suggestion(pool: &SqlitePool, suggestion_id: &str) -> Result<(), String> {
    let suggestion = get_suggestion(pool, suggestion_id).await?;
    if suggestion.status != "pending" {
        return Err("That suggestion was already handled".to_string());
    }
    set_suggestion_status(pool, suggestion_id, "rejected").await?;
    if let Ok(thread) = get_thread(pool, &suggestion.thread_id).await {
        super::style_evidence::record(
            pool,
            &thread.note_id,
            super::style_evidence::Kind::Rejected,
            evidence_source(&thread),
            suggestion.label.as_deref(),
            &thread.anchor_quote,
            &suggestion.replacement,
            None,
        )
        .await;
    }
    Ok(())
}

/// Where a proposed edit came from, for the style evidence.
fn evidence_source(thread: &CommentThread) -> &'static str {
    if thread.revision_id.is_some() {
        "revision"
    } else if thread.finding.is_some() {
        "critique"
    } else {
        "comment"
    }
}

/// A partner Revise waiting for review: its id and how many of its changes
/// are still pending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingRevision {
    pub id: String,
    pub pending: i64,
}

/// One change of a Revise, placed on the note as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionChange {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// The label a Revise change carries in the comment margin.
pub const REVISION_LABEL: &str = "Partner revision";

/// Mark a Revise's changes on the note: the previous Revise's untaken changes
/// are set aside first, then each change becomes a thread on its passage with
/// the change as a pending suggestion. `body` is the note the ranges were
/// placed in. Returns the new revision, `None` when no change remained.
pub async fn propose_revision(
    pool: &SqlitePool,
    note_id: &str,
    body: &str,
    changes: &[RevisionChange],
) -> Result<Option<PendingRevision>, String> {
    retire_revision(pool, note_id).await?;
    let revision_id = new_id("rev");
    let mut made = 0i64;
    for change in changes {
        let quote = &body[change.start..change.end];
        if quote == change.replacement {
            continue;
        }
        let thread_id = new_id("thread");
        sqlx::query(
            "INSERT INTO comment_threads (id, note_id, anchor_start, anchor_end, anchor_quote,
                                          session_id, status, finding, user_note, revision_id)
             VALUES (?, ?, ?, ?, ?, NULL, 'open', NULL, NULL, ?)",
        )
        .bind(&thread_id)
        .bind(note_id)
        .bind(change.start as i64)
        .bind(change.end as i64)
        .bind(quote)
        .bind(&revision_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        add_labelled_suggestion(
            pool,
            &thread_id,
            change.start as i64,
            change.end as i64,
            &change.replacement,
            Some(REVISION_LABEL),
        )
        .await?;
        made += 1;
    }
    Ok((made > 0).then_some(PendingRevision {
        id: revision_id,
        pending: made,
    }))
}

/// The Revise on this note still waiting for review, if any.
pub async fn pending_revision(
    pool: &SqlitePool,
    note_id: &str,
) -> Result<Option<PendingRevision>, String> {
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT t.revision_id, count(*) FROM comment_threads t
         JOIN suggestions s ON s.thread_id = t.id
         WHERE t.note_id = ? AND t.revision_id IS NOT NULL
           AND t.status <> 'resolved' AND s.status = 'pending'
         GROUP BY t.revision_id ORDER BY max(t.rowid) DESC LIMIT 1",
    )
    .bind(note_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.map(|(id, pending)| PendingRevision { id, pending }))
}

/// Set aside every untaken Revise change on the note: pending ones are
/// rejected and their threads resolved (archived, never deleted).
pub async fn retire_revision(pool: &SqlitePool, note_id: &str) -> Result<u64, String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE suggestions SET status = 'rejected'
         WHERE status = 'pending' AND thread_id IN
           (SELECT id FROM comment_threads WHERE note_id = ? AND revision_id IS NOT NULL)",
    )
    .bind(note_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    let done = sqlx::query(
        "UPDATE comment_threads SET status = 'resolved'
         WHERE note_id = ? AND revision_id IS NOT NULL AND status <> 'resolved'",
    )
    .bind(note_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(done.rows_affected())
}

/// Reject every pending change of one Revise and put its threads away.
pub async fn reject_revision(
    pool: &SqlitePool,
    note_id: &str,
    revision_id: &str,
) -> Result<(), String> {
    let declined = sqlx::query_as::<_, (String, String, Option<String>)>(
        "SELECT t.anchor_quote, s.replacement, s.label
         FROM comment_threads t JOIN suggestions s ON s.thread_id = t.id
         WHERE t.note_id = ? AND t.revision_id = ? AND s.status = 'pending'",
    )
    .bind(note_id)
    .bind(revision_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE suggestions SET status = 'rejected'
         WHERE status = 'pending' AND thread_id IN
           (SELECT id FROM comment_threads WHERE note_id = ? AND revision_id = ?)",
    )
    .bind(note_id)
    .bind(revision_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE comment_threads SET status = 'resolved'
         WHERE note_id = ? AND revision_id = ? AND status <> 'resolved'",
    )
    .bind(note_id)
    .bind(revision_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    for (quote, replacement, label) in &declined {
        super::style_evidence::record(
            pool,
            note_id,
            super::style_evidence::Kind::Rejected,
            "revision",
            label.as_deref(),
            quote,
            replacement,
            None,
        )
        .await;
    }
    Ok(())
}

/// What accepting a whole Revise did.
#[derive(Debug, Clone, Serialize)]
pub struct AcceptedRevision {
    pub note: super::notes::Note,
    /// Changes applied.
    pub applied: usize,
    /// Changes whose passage is gone from the note (left pending, detached).
    pub skipped: usize,
}

/// Accept every pending change of one Revise in a single edit: one version
/// snapshot first, every change placed by its quote on the note as it is
/// now, applied together, the threads put away and every anchor re-found.
/// A change whose passage is gone is skipped (its thread detaches); two
/// changes whose passages now overlap fail the whole accept.
pub async fn accept_revision(
    pool: &SqlitePool,
    note_id: &str,
    revision_id: &str,
) -> Result<AcceptedRevision, String> {
    let _guard = super::note_lock(note_id).await;
    let note = super::notes::get(pool, note_id).await?;
    let rows = sqlx::query_as::<_, (String, String, String, i64, String)>(
        "SELECT s.id, t.id, t.anchor_quote, t.anchor_start, s.replacement
         FROM comment_threads t JOIN suggestions s ON s.thread_id = t.id
         WHERE t.note_id = ? AND t.revision_id = ? AND s.status = 'pending'
           AND t.status <> 'resolved'",
    )
    .bind(note_id)
    .bind(revision_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    if rows.is_empty() {
        return Err("Those changes were already handled".to_string());
    }
    let mut placed: Vec<(usize, usize, &str, &str, &str)> = Vec::new();
    let mut skipped = 0usize;
    for (sugg_id, thread_id, quote, hint, replacement) in &rows {
        match refind_anchor(&note.body_md, quote, (*hint).max(0) as usize) {
            Some((start, end)) => placed.push((start, end, replacement, sugg_id, thread_id)),
            None => skipped += 1,
        }
    }
    placed.sort_by_key(|p| p.0);
    if placed.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err(
            "Two of these changes now overlap in the note, so none was applied. Accept them one \
             at a time instead."
                .to_string(),
        );
    }
    if placed.is_empty() {
        return Err("The passages these changes were for are no longer in the note".to_string());
    }
    let mut body = note.body_md.clone();
    for (start, end, replacement, _, _) in placed.iter().rev() {
        body.replace_range(*start..*end, replacement);
    }
    super::versions::snapshot_if_changed(pool, note_id, "suggestion").await?;
    let updated = super::notes::update(pool, note_id, None, Some(&body)).await?;
    for (start, end, replacement, _, _) in &placed {
        super::style_evidence::record(
            pool,
            note_id,
            super::style_evidence::Kind::Accepted,
            "revision",
            Some(REVISION_LABEL),
            &note.body_md[*start..*end],
            replacement,
            None,
        )
        .await;
    }
    for (_, _, _, sugg_id, thread_id) in &placed {
        set_suggestion_status(pool, sugg_id, "accepted").await?;
        sqlx::query("UPDATE comment_threads SET status = 'resolved' WHERE id = ?")
            .bind(thread_id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    }
    refind_all(pool, note_id, &updated.body_md).await?;
    Ok(AcceptedRevision {
        note: updated,
        applied: placed.len(),
        skipped,
    })
}

/// After one Revise change is accepted or rejected on its own, its thread is
/// done: put it away so the margin keeps only what still needs a decision.
pub async fn settle_revision_thread(pool: &SqlitePool, thread_id: &str) -> Result<(), String> {
    sqlx::query(
        "UPDATE comment_threads SET status = 'resolved'
         WHERE id = ? AND revision_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM suggestions s
                           WHERE s.thread_id = comment_threads.id AND s.status = 'pending')",
    )
    .bind(thread_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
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

        // The comment follows the text: it now covers the replacement.
        let threads = list_threads(&pool, &note.id).await.unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].status, "open");
        assert_eq!(threads[0].anchor_quote, "a slow red dog");
        assert_eq!(threads[0].anchor_start as usize, start);
        assert_eq!(
            &updated.body_md[threads[0].anchor_start as usize..threads[0].anchor_end as usize],
            "a slow red dog"
        );
    }

    #[tokio::test]
    async fn a_thread_whose_text_was_deleted_is_detached_not_deleted() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha gamma"))
            .await
            .unwrap();
        refind_all(&pool, &note.id, "alpha gamma").await.unwrap();
        let threads = list_threads(&pool, &note.id).await.unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].status, "detached");
    }

    #[tokio::test]
    async fn resolving_archives_a_thread_and_it_stays_resolved_through_edits() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        let suggestion = add_suggestion(&pool, &thread.id, 6, 10, "BETA")
            .await
            .unwrap();

        resolve_thread(&pool, &thread.id).await.unwrap();
        assert_eq!(
            get_thread(&pool, &thread.id).await.unwrap().status,
            "resolved"
        );

        // Refinding and live syncing never revive or detach an archived comment.
        refind_all(&pool, &note.id, "alpha beta gamma")
            .await
            .unwrap();
        refind_all(&pool, &note.id, "nothing here").await.unwrap();
        sync_anchors(
            &pool,
            &note.id,
            "alpha beta gamma",
            &[AnchorSync {
                id: thread.id.clone(),
                start: 0,
                end: 0,
                quote: String::new(),
            }],
        )
        .await
        .unwrap();
        assert_eq!(
            get_thread(&pool, &thread.id).await.unwrap().status,
            "resolved"
        );

        // Accepting its proposed edit does not reopen it either.
        accept_suggestion(&pool, &suggestion.id).await.unwrap();
        let t = get_thread(&pool, &thread.id).await.unwrap();
        assert_eq!(t.status, "resolved");
        assert_eq!(t.anchor_quote, "BETA");

        // Reopening finds the text again.
        reopen_thread(&pool, &thread.id).await.unwrap();
        assert_eq!(get_thread(&pool, &thread.id).await.unwrap().status, "open");
        assert!(resolve_thread(&pool, "nope").await.is_err());
    }

    #[tokio::test]
    async fn reopening_a_thread_whose_text_is_gone_detaches_it() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        resolve_thread(&pool, &thread.id).await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha gamma"))
            .await
            .unwrap();
        reopen_thread(&pool, &thread.id).await.unwrap();
        assert_eq!(
            get_thread(&pool, &thread.id).await.unwrap().status,
            "detached"
        );
    }

    #[tokio::test]
    async fn deleting_a_thread_removes_it_and_its_edits_but_not_the_note_text() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        set_session(&pool, &thread.id, "sess-1").await.unwrap();
        let suggestion = add_suggestion(&pool, &thread.id, 6, 10, "BETA")
            .await
            .unwrap();

        let session = delete_thread(&pool, &thread.id).await.unwrap();
        assert_eq!(session.as_deref(), Some("sess-1"));
        assert!(list_threads(&pool, &note.id).await.unwrap().is_empty());
        assert!(get_suggestion(&pool, &suggestion.id).await.is_err());
        assert_eq!(
            notes::get(&pool, &note.id).await.unwrap().body_md,
            "alpha beta gamma"
        );
        assert!(delete_thread(&pool, &thread.id).await.is_err());
    }

    #[tokio::test]
    async fn restoring_a_version_refinds_comments_in_the_restored_text() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        let old = versions::snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap()
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        notes::update(&pool, &note.id, None, Some("something else entirely"))
            .await
            .unwrap();
        refind_all(&pool, &note.id, "something else entirely")
            .await
            .unwrap();
        assert_eq!(
            get_thread(&pool, &thread.id).await.unwrap().status,
            "detached"
        );

        // Rule 6: restoring brings the text back, and the comment with it.
        versions::restore(&pool, &note.id, &old.id).await.unwrap();
        let t = get_thread(&pool, &thread.id).await.unwrap();
        assert_eq!(t.status, "open");
        assert_eq!(t.anchor_start, 6);
    }

    #[tokio::test]
    async fn live_anchor_positions_are_stored_and_follow_edits_inside_the_text() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();

        // Text typed before the comment shifts it; typing inside changes the quote.
        let body = "XX alpha beta! gamma";
        let sync = |start: i64, end: i64, quote: &str| AnchorSync {
            id: thread.id.clone(),
            start,
            end,
            quote: quote.to_string(),
        };
        sync_anchors(&pool, &note.id, body, &[sync(9, 14, "beta!")])
            .await
            .unwrap();
        let t = get_thread(&pool, &thread.id).await.unwrap();
        assert_eq!((t.anchor_start, t.anchor_end), (9, 14));
        assert_eq!(t.anchor_quote, "beta!");
        assert_eq!(t.status, "open");

        // A saved body that lags the editor falls back to re-finding the quote.
        sync_anchors(&pool, &note.id, body, &[sync(0, 5, "beta!")])
            .await
            .unwrap();
        assert_eq!(get_thread(&pool, &thread.id).await.unwrap().anchor_start, 9);

        // A collapsed range (the text was deleted) detaches without deleting.
        sync_anchors(&pool, &note.id, body, &[sync(9, 9, "")])
            .await
            .unwrap();
        assert_eq!(
            get_thread(&pool, &thread.id).await.unwrap().status,
            "detached"
        );

        // Unknown ids are ignored.
        sync_anchors(
            &pool,
            &note.id,
            body,
            &[AnchorSync {
                id: "nope".into(),
                start: 0,
                end: 1,
                quote: "x".into(),
            }],
        )
        .await
        .unwrap();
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

    #[tokio::test]
    async fn a_thread_with_a_negative_or_mismatched_range_is_refused() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        assert!(create_thread(&pool, &note.id, -4, 0, "beta").await.is_err());
        assert!(create_thread(&pool, &note.id, 0, 9, "beta").await.is_err());
        assert_eq!(refind_anchor("beta", "beta", usize::MAX), Some((0, 4)));
    }

    #[tokio::test]
    async fn a_suggestion_is_applied_once() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        let thread = create_thread(&pool, &note.id, 6, 10, "beta").await.unwrap();
        let s = add_suggestion(&pool, &thread.id, 6, 10, "BETA")
            .await
            .unwrap();
        accept_suggestion(&pool, &s.id).await.unwrap();
        assert!(accept_suggestion(&pool, &s.id).await.is_err());
        let body = notes::get(&pool, &note.id).await.unwrap().body_md;
        assert_eq!(body, "alpha BETA gamma");
    }

    #[tokio::test]
    async fn personal_note_custom_edit_supersede_and_slot_apply_work() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("alpha beta gamma"))
            .await
            .unwrap();
        let thread = create_thread_full(&pool, &note.id, 6, 10, "beta", None, Some("  My note  "))
            .await
            .unwrap();
        assert_eq!(thread.user_note.as_deref(), Some("My note"));

        let s1 = add_suggestion(&pool, &thread.id, 6, 10, "BETA")
            .await
            .unwrap();
        supersede_pending_suggestions(&pool, &thread.id)
            .await
            .unwrap();
        assert_eq!(
            get_suggestion(&pool, &s1.id).await.unwrap().status,
            "rejected"
        );

        let s2 = add_suggestion(&pool, &thread.id, 6, 10, "Beta")
            .await
            .unwrap();
        let updated = accept_suggestion_with(&pool, &s2.id, Some("Beta edited"))
            .await
            .unwrap();
        assert_eq!(updated.body_md, "alpha Beta edited gamma");
        assert_eq!(
            get_suggestion(&pool, &s2.id).await.unwrap().replacement,
            "Beta edited"
        );

        let after_slot = apply_thread_slot(&pool, &thread.id, "[YOUR TURN: detail]")
            .await
            .unwrap();
        assert_eq!(after_slot.body_md, "alpha [YOUR TURN: detail] gamma");
        assert_eq!(
            get_thread(&pool, &thread.id).await.unwrap().anchor_quote,
            "[YOUR TURN: detail]"
        );
    }

    async fn revised_note(pool: &SqlitePool) -> notes::Note {
        let note = notes::create_note(pool, None, "Draft").await.unwrap();
        notes::update(pool, &note.id, None, Some("One fish. Two fish. Red fish."))
            .await
            .unwrap()
    }

    fn change(body: &str, quote: &str, replacement: &str) -> RevisionChange {
        let start = body.find(quote).unwrap();
        RevisionChange {
            start,
            end: start + quote.len(),
            replacement: replacement.to_string(),
        }
    }

    #[tokio::test]
    async fn a_revise_becomes_pending_suggestions_and_accept_all_applies_them_once() {
        let pool = test_pool().await;
        let note = revised_note(&pool).await;
        let body = note.body_md.clone();
        let rev = propose_revision(
            &pool,
            &note.id,
            &body,
            &[
                change(&body, "One fish.", "1 fish."),
                change(&body, "Red fish.", "Blue fish."),
            ],
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(rev.pending, 2);
        assert_eq!(
            pending_revision(&pool, &note.id).await.unwrap(),
            Some(rev.clone())
        );
        // Nothing changed in the note yet.
        assert_eq!(notes::get(&pool, &note.id).await.unwrap().body_md, body);

        let versions_before = versions::list(&pool, &note.id).await.unwrap().len();
        let done = accept_revision(&pool, &note.id, &rev.id).await.unwrap();
        assert_eq!(done.note.body_md, "1 fish. Two fish. Blue fish.");
        assert_eq!((done.applied, done.skipped), (2, 0));
        assert_eq!(
            versions::list(&pool, &note.id).await.unwrap().len(),
            versions_before + 1,
            "one snapshot for the whole revision"
        );
        assert_eq!(pending_revision(&pool, &note.id).await.unwrap(), None);
        assert!(list_threads(&pool, &note.id)
            .await
            .unwrap()
            .iter()
            .all(|t| t.status == "resolved"));
    }

    #[tokio::test]
    async fn accept_all_places_changes_on_the_note_as_it_is_now() {
        let pool = test_pool().await;
        let note = revised_note(&pool).await;
        let body = note.body_md.clone();
        let rev = propose_revision(
            &pool,
            &note.id,
            &body,
            &[change(&body, "Red fish.", "Blue fish.")],
        )
        .await
        .unwrap()
        .unwrap();
        notes::update(
            &pool,
            &note.id,
            None,
            Some("Intro. One fish. Two fish. Red fish."),
        )
        .await
        .unwrap();
        let done = accept_revision(&pool, &note.id, &rev.id).await.unwrap();
        assert_eq!(done.note.body_md, "Intro. One fish. Two fish. Blue fish.");
    }

    #[tokio::test]
    async fn reject_all_and_a_newer_revise_set_the_changes_aside() {
        let pool = test_pool().await;
        let note = revised_note(&pool).await;
        let body = note.body_md.clone();
        let first = propose_revision(
            &pool,
            &note.id,
            &body,
            &[change(&body, "Two fish.", "2 fish.")],
        )
        .await
        .unwrap()
        .unwrap();
        let second = propose_revision(
            &pool,
            &note.id,
            &body,
            &[change(&body, "One fish.", "1 fish.")],
        )
        .await
        .unwrap()
        .unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(
            pending_revision(&pool, &note.id).await.unwrap(),
            Some(second.clone())
        );
        reject_revision(&pool, &note.id, &second.id).await.unwrap();
        assert_eq!(pending_revision(&pool, &note.id).await.unwrap(), None);
        assert_eq!(notes::get(&pool, &note.id).await.unwrap().body_md, body);
    }

    #[tokio::test]
    async fn one_change_taken_on_its_own_puts_its_thread_away() {
        let pool = test_pool().await;
        let note = revised_note(&pool).await;
        let body = note.body_md.clone();
        propose_revision(
            &pool,
            &note.id,
            &body,
            &[change(&body, "Two fish.", "2 fish.")],
        )
        .await
        .unwrap();
        let thread = list_threads(&pool, &note.id).await.unwrap().remove(0);
        assert!(thread.revision_id.is_some());
        let sugg = suggestions_for(&pool, &thread.id).await.unwrap().remove(0);
        assert_eq!(sugg.label.as_deref(), Some(REVISION_LABEL));
        accept_suggestion(&pool, &sugg.id).await.unwrap();
        settle_revision_thread(&pool, &thread.id).await.unwrap();
        assert_eq!(
            get_thread(&pool, &thread.id).await.unwrap().status,
            "resolved"
        );
    }

    #[tokio::test]
    async fn answers_to_proposed_edits_become_style_evidence() {
        let pool = test_pool().await;
        let note = revised_note(&pool).await;
        let body = note.body_md.clone();
        propose_revision(
            &pool,
            &note.id,
            &body,
            &[
                change(&body, "One fish.", "1 fish."),
                change(&body, "Red fish.", "Blue fish."),
            ],
        )
        .await
        .unwrap();
        let threads = list_threads(&pool, &note.id).await.unwrap();
        let first = suggestions_for(&pool, &threads[0].id)
            .await
            .unwrap()
            .remove(0);
        let second = suggestions_for(&pool, &threads[1].id)
            .await
            .unwrap()
            .remove(0);
        // Edited before accepting: the model's wording is kept beside the user's.
        accept_suggestion_with(&pool, &first.id, Some("A single fish."))
            .await
            .unwrap();
        reject_suggestion(&pool, &second.id).await.unwrap();

        let got = super::super::style_evidence::recent(&pool, 10)
            .await
            .unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].kind, "edited");
        assert_eq!(got[0].source, "revision");
        assert_eq!(got[0].original, "One fish.");
        assert_eq!(got[0].proposed, "1 fish.");
        assert_eq!(got[0].final_text.as_deref(), Some("A single fish."));
        assert_eq!(got[1].kind, "rejected");
        assert_eq!(got[1].proposed, "Blue fish.");
    }
}
