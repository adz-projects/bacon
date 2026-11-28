//! Style evidence: how the user answered the model's proposed edits. Each
//! accept, edit-before-accept and reject of a suggestion (comment, critique
//! sketch, partner Revise) is kept here, so the next style sheet build
//! (`commands/style.rs`) can fold the patterns into the sheet. Nothing reads
//! it turn by turn, and nobody is asked about single rules: the user sees
//! the conclusions in the sheet and edits it as they like.
//!
//! Never for a vault note (`purge_note` on the way in; suggestions cannot
//! exist there anyway), and gone with the note (`ON DELETE CASCADE`).
//! Recording is best effort: it never fails the accept or reject it follows.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now};

/// Most rows kept; older evidence goes first.
const MAX_ROWS: i64 = 1_000;
/// Most of each passage kept (characters).
const MAX_TEXT: usize = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Taken as the model proposed it.
    Accepted,
    /// Changed by the user, then taken.
    Edited,
    /// Turned down.
    Rejected,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Accepted => "accepted",
            Kind::Edited => "edited",
            Kind::Rejected => "rejected",
        }
    }
}

/// One answer to a proposed edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub kind: String,
    pub source: String,
    pub label: Option<String>,
    pub original: String,
    pub proposed: String,
    pub final_text: Option<String>,
    pub created_at: String,
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Record an answer. `final_text` is what the user kept when they edited.
#[allow(clippy::too_many_arguments)]
pub async fn record(
    pool: &SqlitePool,
    note_id: &str,
    kind: Kind,
    source: &str,
    label: Option<&str>,
    original: &str,
    proposed: &str,
    final_text: Option<&str>,
) {
    if original.trim().is_empty() && proposed.trim().is_empty() {
        return;
    }
    let result = async {
        if super::notes::in_vault(pool, note_id).await? {
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO style_evidence (id, note_id, kind, source, label, original, proposed, final, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(new_id("ev"))
        .bind(note_id)
        .bind(kind.as_str())
        .bind(source)
        .bind(label)
        .bind(clip(original))
        .bind(clip(proposed))
        .bind(final_text.map(clip))
        .bind(now())
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        sqlx::query(
            "DELETE FROM style_evidence WHERE id NOT IN
               (SELECT id FROM style_evidence ORDER BY created_at DESC, rowid DESC LIMIT ?)",
        )
        .bind(MAX_ROWS)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    }
    .await;
    if let Err(e) = result {
        tracing::warn!("could not record style evidence: {e}");
    }
}

/// The newest `limit` answers, oldest first, never from the vault.
pub async fn recent(pool: &SqlitePool, limit: usize) -> Result<Vec<Evidence>, String> {
    let rows = sqlx::query_as::<
        _,
        (
            String,
            String,
            Option<String>,
            String,
            String,
            Option<String>,
            String,
        ),
    >(
        "SELECT e.kind, e.source, e.label, e.original, e.proposed, e.final, e.created_at
         FROM style_evidence e
         LEFT JOIN notes n ON n.id = e.note_id
         WHERE n.id IS NULL OR n.folder_id <> ?
         ORDER BY e.created_at DESC, e.rowid DESC LIMIT ?",
    )
    .bind(super::VAULT)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out: Vec<Evidence> = rows
        .into_iter()
        .map(|r| Evidence {
            kind: r.0,
            source: r.1,
            label: r.2,
            original: r.3,
            proposed: r.4,
            final_text: r.5,
            created_at: r.6,
        })
        .collect();
    out.reverse();
    Ok(out)
}

/// How many answers were recorded after `since` (all of them for `None`).
pub async fn count_since(pool: &SqlitePool, since: Option<&str>) -> Result<i64, String> {
    sqlx::query_scalar("SELECT count(*) FROM style_evidence WHERE created_at > COALESCE(?, '')")
        .bind(since)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())
}

/// Forget a note's evidence (it moved into the vault).
pub async fn purge_note(pool: &SqlitePool, note_id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM style_evidence WHERE note_id = ?")
        .bind(note_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool, VAULT};

    #[tokio::test]
    async fn answers_are_kept_clipped_and_never_from_the_vault() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Draft").await.unwrap();
        record(
            &pool,
            &note.id,
            Kind::Edited,
            "comment",
            None,
            "We utilize it.",
            "We use it.",
            Some("We use it daily."),
        )
        .await;
        record(
            &pool,
            &note.id,
            Kind::Rejected,
            "revision",
            Some("Tighter"),
            &"x".repeat(2_000),
            "y",
            None,
        )
        .await;
        let got = recent(&pool, 10).await.unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].kind, "edited");
        assert_eq!(got[0].final_text.as_deref(), Some("We use it daily."));
        assert_eq!(got[1].label.as_deref(), Some("Tighter"));
        assert!(got[1].original.chars().count() <= MAX_TEXT + 1);
        assert_eq!(count_since(&pool, None).await.unwrap(), 2);
        assert_eq!(
            count_since(&pool, Some(&got[1].created_at)).await.unwrap(),
            0
        );

        // Into the vault: the evidence goes, and a vault note records nothing.
        notes::move_note(&pool, &note.id, VAULT).await.unwrap();
        purge_note(&pool, &note.id).await.unwrap();
        record(
            &pool,
            &note.id,
            Kind::Accepted,
            "comment",
            None,
            "a",
            "b",
            None,
        )
        .await;
        assert!(recent(&pool, 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn evidence_goes_with_its_note() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Draft").await.unwrap();
        record(
            &pool,
            &note.id,
            Kind::Accepted,
            "comment",
            None,
            "a",
            "b",
            None,
        )
        .await;
        notes::delete(&pool, &note.id).await.unwrap();
        assert!(recent(&pool, 10).await.unwrap().is_empty());
    }
}
