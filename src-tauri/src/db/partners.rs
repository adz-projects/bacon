//! Partner mode: one engine session per note. Bacon stores the session_id
//! and re-fetches history; the plan and the transcript are never copied into
//! this database (source of truth 2).

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::now;

/// A passage the critique marked under "What's strong (protect these)".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectedSpan {
    pub title: String,
    pub quote: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotePartner {
    pub note_id: String,
    pub session_id: Option<String>,
    pub created_at: String,
    /// The provider and model chosen for this chat; `None` = the Writing
    /// partner model from Settings → AI models.
    pub provider_id: Option<String>,
    pub model: Option<String>,
    /// The reasoning effort chosen for this chat; `None` = the model's own.
    pub effort: Option<String>,
    /// A critique brief is waiting for Run critique.
    pub critique_brief: bool,
}

type Row = (
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);

fn from_row(r: Row) -> NotePartner {
    NotePartner {
        note_id: r.0,
        session_id: r.1,
        created_at: r.2,
        provider_id: r.3,
        effort: r.4,
        model: r.5,
        critique_brief: r.6 != 0,
    }
}

pub async fn get(pool: &SqlitePool, note_id: &str) -> Result<Option<NotePartner>, String> {
    let row = sqlx::query_as::<_, Row>(
        "SELECT note_id, session_id, created_at, provider_id, effort, model, critique_brief
         FROM note_partners WHERE note_id = ?",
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

/// Store the critique's protected passages for this note (empty clears).
pub async fn set_protected(
    pool: &SqlitePool,
    note_id: &str,
    spans: &[ProtectedSpan],
) -> Result<(), String> {
    ensure(pool, note_id).await?;
    let json = if spans.is_empty() {
        None
    } else {
        Some(serde_json::to_string(spans).map_err(|e| e.to_string())?)
    };
    sqlx::query("UPDATE note_partners SET protected_json = ? WHERE note_id = ?")
        .bind(json)
        .bind(note_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Protected passages stored from the last critique on this note.
pub async fn get_protected(pool: &SqlitePool, note_id: &str) -> Result<Vec<ProtectedSpan>, String> {
    let raw: Option<Option<String>> =
        sqlx::query_scalar("SELECT protected_json FROM note_partners WHERE note_id = ?")
            .bind(note_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    let Some(Some(json)) = raw else {
        return Ok(Vec::new());
    };
    Ok(serde_json::from_str(&json).unwrap_or_default())
}

/// Mark whether a critique brief waits for Run critique (set by the brief
/// turn, cleared by the run).
pub async fn set_critique_brief(pool: &SqlitePool, note_id: &str, on: bool) -> Result<(), String> {
    sqlx::query("UPDATE note_partners SET critique_brief = ? WHERE note_id = ?")
        .bind(on as i64)
        .bind(note_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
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

/// Choose this chat's model and effort (`None` = the default). Kept until
/// the chat is reset, which deletes the row. A provider without a model (or
/// the reverse) is no choice.
pub async fn set_choice(
    pool: &SqlitePool,
    note_id: &str,
    model: Option<&crate::config::ModelRef>,
    effort: Option<&str>,
) -> Result<(), String> {
    ensure(pool, note_id).await?;
    fn clean(v: Option<&str>) -> Option<&str> {
        v.map(str::trim)
            .filter(|v| !v.is_empty() && *v != "default")
    }
    let model = model.filter(|m| !m.provider_id.trim().is_empty() && !m.model.trim().is_empty());
    sqlx::query(
        "UPDATE note_partners SET provider_id = ?, model = ?, effort = ? WHERE note_id = ?",
    )
    .bind(model.map(|m| m.provider_id.as_str()))
    .bind(model.map(|m| m.model.as_str()))
    .bind(clean(effort))
    .bind(note_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Settings migration: chats that chose an old one-model card now name the
/// provider and model that card became.
pub async fn remap_provider(
    pool: &SqlitePool,
    old_card: &str,
    to: &crate::config::ModelRef,
) -> Result<(), String> {
    sqlx::query(
        "UPDATE note_partners SET provider_id = ?, model = ?
         WHERE provider_id = ? AND model IS NULL",
    )
    .bind(&to.provider_id)
    .bind(&to.model)
    .bind(old_card)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

impl NotePartner {
    /// This chat's own model choice, when it made one.
    pub fn chosen_model(&self) -> Option<crate::config::ModelRef> {
        match (&self.provider_id, &self.model) {
            (Some(p), Some(m)) => Some(crate::config::ModelRef::new(p, m)),
            _ => None,
        }
    }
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

/// Whether an engine session belongs to a comment thread or a partner
/// conversation: the only sessions allowed the web
/// (`crate::approvals::ToolScope::LibraryAndWeb`).
pub async fn is_web_session(pool: &SqlitePool, session_id: &str) -> Result<bool, String> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM note_partners WHERE session_id = ?1
         UNION ALL
         SELECT 1 FROM comment_threads WHERE session_id = ?1
         LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(found.is_some())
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
    async fn only_comment_and_partner_sessions_are_web_sessions() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "A note").await.unwrap();
        ensure(&pool, &note.id).await.unwrap();
        set_session(&pool, &note.id, "partner-sess").await.unwrap();
        let thread = crate::db::comments::create_thread(&pool, &note.id, 0, 4, "text")
            .await
            .unwrap();
        crate::db::comments::set_session(&pool, &thread.id, "comment-sess")
            .await
            .unwrap();
        assert!(is_web_session(&pool, "partner-sess").await.unwrap());
        assert!(is_web_session(&pool, "comment-sess").await.unwrap());
        assert!(!is_web_session(&pool, "ask-sess").await.unwrap());
    }

    #[tokio::test]
    async fn the_model_choice_is_kept_until_the_chat_is_reset() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "A note").await.unwrap();
        let chosen = crate::config::ModelRef::new("prof_b", "m");
        set_choice(&pool, &note.id, Some(&chosen), Some("high"))
            .await
            .unwrap();
        set_session(&pool, &note.id, "s1").await.unwrap();
        let p = get(&pool, &note.id).await.unwrap().unwrap();
        assert_eq!(p.chosen_model(), Some(chosen.clone()));
        assert_eq!(p.effort.as_deref(), Some("high"));
        // "Default" stores nothing.
        set_choice(&pool, &note.id, None, Some("default"))
            .await
            .unwrap();
        let p = get(&pool, &note.id).await.unwrap().unwrap();
        assert_eq!((p.provider_id, p.effort), (None, None));
        // A new chat reverts to the defaults.
        set_choice(&pool, &note.id, Some(&chosen), Some("low"))
            .await
            .unwrap();
        delete(&pool, &note.id).await.unwrap();
        let p = ensure(&pool, &note.id).await.unwrap();
        assert_eq!((p.provider_id, p.effort), (None, None));
    }

    #[tokio::test]
    async fn chats_on_an_old_card_move_to_its_provider_and_model() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "A note").await.unwrap();
        ensure(&pool, &note.id).await.unwrap();
        sqlx::query("UPDATE note_partners SET provider_id = 'old' WHERE note_id = ?")
            .bind(&note.id)
            .execute(&pool)
            .await
            .unwrap();
        let to = crate::config::ModelRef::new("prov", "model-x");
        remap_provider(&pool, "old", &to).await.unwrap();
        let p = get(&pool, &note.id).await.unwrap().unwrap();
        assert_eq!(p.chosen_model(), Some(to));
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

    #[tokio::test]
    async fn protected_spans_round_trip_and_clear_on_reset() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "A note").await.unwrap();
        let spans = vec![ProtectedSpan {
            title: "Sharp kicker".into(),
            quote: "Final line.".into(),
            reason: "Carries the turn.".into(),
        }];
        set_protected(&pool, &note.id, &spans).await.unwrap();
        assert_eq!(get_protected(&pool, &note.id).await.unwrap(), spans);
        set_protected(&pool, &note.id, &[]).await.unwrap();
        assert!(get_protected(&pool, &note.id).await.unwrap().is_empty());
        set_protected(&pool, &note.id, &spans).await.unwrap();
        delete(&pool, &note.id).await.unwrap();
        assert!(get_protected(&pool, &note.id).await.unwrap().is_empty());
    }
}
