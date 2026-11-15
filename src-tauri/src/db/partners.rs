//! Partner mode: one engine session per note. Bacon stores the session_id
//! and re-fetches history; the plan and the transcript are never copied into
//! this database (source of truth 2).

use serde::Serialize;
use sqlx::SqlitePool;

use super::now;

#[derive(Debug, Clone, Serialize)]
pub struct NotePartner {
    pub note_id: String,
    pub session_id: Option<String>,
    pub created_at: String,
}

type Row = (String, Option<String>, String);

fn from_row(r: Row) -> NotePartner {
    NotePartner {
        note_id: r.0,
        session_id: r.1,
        created_at: r.2,
    }
}

pub async fn get(pool: &SqlitePool, note_id: &str) -> Result<Option<NotePartner>, String> {
    let row = sqlx::query_as::<_, Row>(
        "SELECT note_id, session_id, created_at FROM note_partners WHERE note_id = ?",
    )
    .bind(note_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.map(from_row))
}

/// The note's partner row, created on first use.
pub async fn ensure(pool: &SqlitePool, note_id: &str) -> Result<NotePartner, String> {
    if let Some(partner) = get(pool, note_id).await? {
        return Ok(partner);
    }
    let created_at = now();
    sqlx::query(
        "INSERT INTO note_partners (note_id, session_id, created_at) VALUES (?, NULL, ?)
         ON CONFLICT(note_id) DO NOTHING",
    )
    .bind(note_id)
    .bind(&created_at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    get(pool, note_id)
        .await?
        .ok_or_else(|| "That note does not exist".to_string())
}

pub async fn set_session(pool: &SqlitePool, note_id: &str, session_id: &str) -> Result<(), String> {
    sqlx::query("UPDATE note_partners SET session_id = ? WHERE note_id = ?")
        .bind(session_id)
        .bind(note_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Drop the row, returning the engine session so the caller can delete it.
pub async fn delete(pool: &SqlitePool, note_id: &str) -> Result<Option<String>, String> {
    let partner = get(pool, note_id).await?;
    sqlx::query("DELETE FROM note_partners WHERE note_id = ?")
        .bind(note_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(partner.and_then(|p| p.session_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, notes, test_pool};

    #[tokio::test]
    async fn a_partner_row_is_created_once_and_keeps_its_session() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "A note").await.unwrap();
        assert!(get(&pool, &note.id).await.unwrap().is_none());

        let first = ensure(&pool, &note.id).await.unwrap();
        assert!(first.session_id.is_none());
        let again = ensure(&pool, &note.id).await.unwrap();
        assert_eq!(again.created_at, first.created_at);

        set_session(&pool, &note.id, "sess1").await.unwrap();
        assert_eq!(
            get(&pool, &note.id)
                .await
                .unwrap()
                .unwrap()
                .session_id
                .as_deref(),
            Some("sess1")
        );
        // ensure does not clear a stored session.
        assert_eq!(
            ensure(&pool, &note.id).await.unwrap().session_id.as_deref(),
            Some("sess1")
        );
    }

    #[tokio::test]
    async fn delete_returns_the_session_and_the_row_is_gone() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "A note").await.unwrap();
        ensure(&pool, &note.id).await.unwrap();
        set_session(&pool, &note.id, "sess1").await.unwrap();
        assert_eq!(
            delete(&pool, &note.id).await.unwrap().as_deref(),
            Some("sess1")
        );
        assert!(get(&pool, &note.id).await.unwrap().is_none());
        // Deleting again is harmless.
        assert!(delete(&pool, &note.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn deleting_the_note_takes_its_partner_with_it() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "F", None).await.unwrap();
        let note = notes::create_note(&pool, Some(&folder.id), "A note")
            .await
            .unwrap();
        ensure(&pool, &note.id).await.unwrap();
        notes::delete(&pool, &note.id).await.unwrap();
        assert!(get(&pool, &note.id).await.unwrap().is_none());
    }
}
