//! Conversations: one engine session per conversation (ask box, folder
//! chat). Bacon stores the session_id and re-fetches history; transcripts
//! are never copied into this database.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct Conversation {
    pub id: String,
    pub scope_folder_id: Option<String>,
    pub session_id: Option<String>,
    pub title: String,
    pub created_at: String,
}

type Row = (String, Option<String>, Option<String>, String, String);

fn from_row(r: Row) -> Conversation {
    Conversation {
        id: r.0,
        scope_folder_id: r.1,
        session_id: r.2,
        title: r.3,
        created_at: r.4,
    }
}

const SELECT: &str = "SELECT id, scope_folder_id, session_id, title, created_at FROM conversations";

pub async fn create(
    pool: &SqlitePool,
    scope_folder_id: Option<&str>,
    title: &str,
) -> Result<Conversation, String> {
    let conv = Conversation {
        id: new_id("conv"),
        scope_folder_id: scope_folder_id.map(str::to_string),
        session_id: None,
        title: title.to_string(),
        created_at: now(),
    };
    sqlx::query(
        "INSERT INTO conversations (id, scope_folder_id, session_id, title, created_at)
         VALUES (?, ?, NULL, ?, ?)",
    )
    .bind(&conv.id)
    .bind(&conv.scope_folder_id)
    .bind(&conv.title)
    .bind(&conv.created_at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(conv)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Conversation, String> {
    let row = sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    row.map(from_row)
        .ok_or_else(|| "That conversation does not exist".to_string())
}

pub async fn list(
    pool: &SqlitePool,
    scope_folder_id: Option<&str>,
) -> Result<Vec<Conversation>, String> {
    let sql = match scope_folder_id {
        Some(_) => format!("{SELECT} WHERE scope_folder_id = ? ORDER BY created_at DESC"),
        None => format!("{SELECT} WHERE scope_folder_id IS NULL ORDER BY created_at DESC"),
    };
    let mut query = sqlx::query_as::<_, Row>(&sql);
    if let Some(id) = scope_folder_id {
        query = query.bind(id);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(from_row).collect())
}

pub async fn set_session(pool: &SqlitePool, id: &str, session_id: &str) -> Result<(), String> {
    sqlx::query("UPDATE conversations SET session_id = ? WHERE id = ?")
        .bind(session_id)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Rename a conversation (Ask takes its title from the first question).
pub async fn set_title(pool: &SqlitePool, id: &str, title: &str) -> Result<(), String> {
    sqlx::query("UPDATE conversations SET title = ? WHERE id = ?")
        .bind(title)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Delete a conversation; returns its engine session, for the caller to drop.
pub async fn delete(pool: &SqlitePool, id: &str) -> Result<Option<String>, String> {
    let conv = get(pool, id).await?;
    sqlx::query("DELETE FROM conversations WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(conv.session_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, test_pool};

    #[tokio::test]
    async fn conversations_scope_to_a_folder_or_the_library() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "F", None).await.unwrap();
        let library = create(&pool, None, "ask").await.unwrap();
        let scoped = create(&pool, Some(&folder.id), "chat").await.unwrap();
        assert_eq!(list(&pool, None).await.unwrap().len(), 1);
        assert_eq!(list(&pool, Some(&folder.id)).await.unwrap().len(), 1);
        set_session(&pool, &scoped.id, "sess1").await.unwrap();
        assert_eq!(
            get(&pool, &scoped.id).await.unwrap().session_id.as_deref(),
            Some("sess1")
        );
        assert!(get(&pool, &library.id).await.unwrap().session_id.is_none());
    }
}
