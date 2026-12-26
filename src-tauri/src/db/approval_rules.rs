//! Persistent "Always allow" read rules created from HITL approval cards, plus
//! a small session-origin lookup so each card can explain which chat is asking.

use std::path::PathBuf;

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::approvals::{normalize_key, FolderReach, ToolScope};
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

/// What a chat's tools may reach, from what the chat is: comment threads and
/// the partner the web, Ask everything the whole library, a folder chat its own
/// folder, and anything else (filing, vision, a session Bacon does not know)
/// only the files. When the database cannot say, the scope that opens nothing
/// without a folder.
pub async fn session_scope(pool: &SqlitePool, session_id: &str) -> ToolScope {
    match super::partners::is_web_session(pool, session_id).await {
        Ok(true) => return ToolScope::LibraryAndWeb,
        Ok(false) => {}
        Err(_) => return ToolScope::Folder,
    }
    let folder: Result<Option<Option<String>>, _> = sqlx::query_scalar(
        "SELECT scope_folder_id FROM conversations WHERE session_id = ? LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await;
    match folder {
        Ok(Some(None)) => ToolScope::LibrarySearch,
        Ok(Some(Some(_))) | Err(_) => ToolScope::Folder,
        Ok(None) => ToolScope::Library,
    }
}

/// What a folder chat covers right now: its folder and subfolders, and the
/// notes and sources in them. Never the vault. `None` for any other chat.
pub async fn folder_reach(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<Option<FolderReach>, String> {
    let id: Option<Option<String>> = sqlx::query_scalar(
        "SELECT scope_folder_id FROM conversations WHERE session_id = ? LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some(id) = id.flatten() else {
        return Ok(None);
    };
    let mut folders = super::search::folder_subtree(pool, &id).await?;
    folders.retain(|f| f != super::VAULT);
    let list = serde_json::to_string(&folders).map_err(|e| e.to_string())?;
    let items: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM notes WHERE folder_id IN (SELECT value FROM json_each(?1))
         UNION ALL
         SELECT id FROM sources WHERE folder_id IN (SELECT value FROM json_each(?1))",
    )
    .bind(&list)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(Some(FolderReach {
        id,
        folders: folders.into_iter().collect(),
        items: items.into_iter().collect(),
    }))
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
    async fn what_a_session_may_reach_follows_from_what_it_is() {
        let pool = crate::db::test_pool().await;
        let folder = crate::db::folders::create_folder(&pool, "Research", None)
            .await
            .unwrap();
        let note = crate::db::notes::create_note(&pool, None, "A note")
            .await
            .unwrap();
        for (session, folder) in [("ask", None), ("folder", Some(folder.id.as_str()))] {
            let conv = crate::db::conversations::create(&pool, folder, "Chat")
                .await
                .unwrap();
            crate::db::conversations::set_session(&pool, &conv.id, session)
                .await
                .unwrap();
        }
        crate::db::partners::ensure(&pool, &note.id).await.unwrap();
        crate::db::partners::set_session(&pool, &note.id, "partner")
            .await
            .unwrap();
        for (session, scope) in [
            ("ask", ToolScope::LibrarySearch),
            ("folder", ToolScope::Folder),
            ("partner", ToolScope::LibraryAndWeb),
            ("unknown", ToolScope::Library),
        ] {
            assert_eq!(session_scope(&pool, session).await, scope, "{session}");
        }
        // A database that cannot say opens nothing.
        pool.close().await;
        assert_eq!(session_scope(&pool, "ask").await, ToolScope::Folder);
        assert!(folder_reach(&pool, "folder").await.is_err());
    }

    #[tokio::test]
    async fn a_folder_chat_covers_its_folder_and_what_is_below_it() {
        use crate::db::{conversations, folders, notes};
        let pool = crate::db::test_pool().await;
        let top = folders::create_folder(&pool, "Top", None).await.unwrap();
        let sub = folders::create_folder(&pool, "Sub", Some(&top.id))
            .await
            .unwrap();
        let other = folders::create_folder(&pool, "Other", None).await.unwrap();
        let mut made = Vec::new();
        for folder in [&top.id, &sub.id, &other.id] {
            made.push(
                notes::create_note(&pool, Some(folder), "N")
                    .await
                    .unwrap()
                    .id,
            );
        }
        let conv = conversations::create(&pool, Some(&top.id), "Top")
            .await
            .unwrap();
        conversations::set_session(&pool, &conv.id, "s")
            .await
            .unwrap();
        let reach = folder_reach(&pool, "s").await.unwrap().unwrap();
        assert_eq!(reach.id, top.id);
        assert_eq!(reach.folders, [top.id.clone(), sub.id.clone()].into());
        assert_eq!(reach.items, [made[0].clone(), made[1].clone()].into());
        // A note that leaves, for the vault or anywhere else, is out at once.
        notes::move_note(&pool, &made[0], crate::db::VAULT)
            .await
            .unwrap();
        let reach = folder_reach(&pool, "s").await.unwrap().unwrap();
        assert_eq!(reach.items, [made[1].clone()].into());
        // Chats on the vault cannot be opened; one would cover nothing.
        let vault = conversations::create(&pool, Some(crate::db::VAULT), "V")
            .await
            .unwrap();
        conversations::set_session(&pool, &vault.id, "v")
            .await
            .unwrap();
        let reach = folder_reach(&pool, "v").await.unwrap().unwrap();
        assert!(reach.folders.is_empty() && reach.items.is_empty());
        assert_eq!(folder_reach(&pool, "unknown").await.unwrap(), None);
    }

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
