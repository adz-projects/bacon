//! Persistent "Always allow" read rules created from HITL approval cards, plus
//! a small session-origin lookup so each card can explain which chat is asking.

use std::path::PathBuf;

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::approvals::normalize_key;
use crate::db::{new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct ApprovalRule {
    pub id: String,
    pub root_path: String,
    pub label: String,
    pub created_at: String,
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<ApprovalRule>, String> {
    let rows = sqlx::query(
        "SELECT id, root_path, label, created_at
         FROM approval_rules
         ORDER BY created_at DESC, label COLLATE NOCASE ASC",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("could not load approval rules: {e}"))?;

    Ok(rows
        .into_iter()
        .map(|r| ApprovalRule {
            id: r.get("id"),
            root_path: r.get("root_path"),
            label: r.get("label"),
            created_at: r.get("created_at"),
        })
        .collect())
}

pub async fn add(pool: &SqlitePool, root_path: &str, label: &str) -> Result<ApprovalRule, String> {
    let key = normalize_key(root_path)
        .ok_or_else(|| "That path cannot be saved as a rule.".to_string())?;
    let id = new_id("rule");
    let created_at = now();
    let row = sqlx::query(
        "INSERT INTO approval_rules (id, root_key, root_path, label, created_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(root_key) DO UPDATE SET
             root_path = excluded.root_path,
             label = excluded.label
         RETURNING id, root_path, label, created_at",
    )
    .bind(&id)
    .bind(&key)
    .bind(root_path)
    .bind(label)
    .bind(&created_at)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("could not save approval rule: {e}"))?;

    Ok(ApprovalRule {
        id: row.get("id"),
        root_path: row.get("root_path"),
        label: row.get("label"),
        created_at: row.get("created_at"),
    })
}

pub async fn remove(pool: &SqlitePool, id: &str) -> Result<bool, String> {
    let res = sqlx::query("DELETE FROM approval_rules WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| format!("could not remove approval rule: {e}"))?;
    Ok(res.rows_affected() > 0)
}

pub async fn root_paths(pool: &SqlitePool) -> Result<Vec<PathBuf>, String> {
    let rows: Vec<String> = sqlx::query_scalar("SELECT root_path FROM approval_rules")
        .fetch_all(pool)
        .await
        .map_err(|e| format!("could not load approval rule paths: {e}"))?;
    Ok(rows.into_iter().map(PathBuf::from).collect())
}

/// Human-friendly label describing where an engine session lives inside Bacon.
pub async fn session_origin(pool: &SqlitePool, session_id: &str) -> String {
    if let Ok(Some(title)) = sqlx::query_scalar::<_, String>(
        "SELECT n.title
         FROM note_partners p
         JOIN notes n ON n.id = p.note_id
         WHERE p.session_id = ?
         LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    {
        let title = title.trim();
        return if title.is_empty() {
            "From Writing partner".to_string()
        } else {
            format!("From Writing partner on “{title}”")
        };
    }

    if let Ok(Some(title)) = sqlx::query_scalar::<_, String>(
        "SELECT n.title
         FROM comment_threads t
         JOIN notes n ON n.id = t.note_id
         WHERE t.session_id = ?
         LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    {
        let title = title.trim();
        return if title.is_empty() {
            "From a comment thread".to_string()
        } else {
            format!("From a comment thread on “{title}”")
        };
    }

    if let Ok(Some(row)) = sqlx::query(
        "SELECT c.scope_folder_id, f.name AS folder_name
         FROM conversations c
         LEFT JOIN folders f ON f.id = c.scope_folder_id
         WHERE c.session_id = ?
         LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    {
        let scope: Option<String> = row.get("scope_folder_id");
        let folder: Option<String> = row.get("folder_name");
        return match (scope, folder) {
            (Some(_), Some(name)) if !name.trim().is_empty() => {
                format!("From folder chat in “{}”", name.trim())
            }
            (Some(_), _) => "From a folder chat".to_string(),
            _ => "From Ask everything".to_string(),
        };
    }

    "From an active AI turn".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rules_crud_and_case_insensitive_dedup() {
        let pool = crate::db::test_pool().await;
        let path_a = if cfg!(windows) {
            "C:\\Users\\me\\Zotero\\storage"
        } else {
            "/home/me/Zotero/storage"
        };
        let path_b = if cfg!(windows) {
            "c:\\users\\me\\zotero\\storage"
        } else {
            "/home/me/Zotero/storage"
        };

        let first = add(&pool, path_a, "Zotero storage").await.unwrap();
        let second = add(&pool, path_b, "Zotero storage").await.unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(list(&pool).await.unwrap().len(), 1);
        assert_eq!(root_paths(&pool).await.unwrap().len(), 1);

        assert!(remove(&pool, &first.id).await.unwrap());
        assert!(!remove(&pool, &first.id).await.unwrap());
        assert!(list(&pool).await.unwrap().is_empty());
    }
}
