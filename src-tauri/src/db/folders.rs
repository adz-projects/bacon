//! Folders: a Zotero-style tree. A note lives in exactly one folder. The
//! system folder `To Be Filed` cannot be renamed, moved or deleted.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, GENERAL, TO_BE_FILED, VAULT};

#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub is_system: bool,
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Folder>, String> {
    let rows = sqlx::query_as::<_, (String, Option<String>, String, i64)>(
        "SELECT id, parent_id, name, is_system FROM folders ORDER BY name COLLATE NOCASE",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, parent_id, name, is_system)| Folder {
            id,
            parent_id,
            name,
            is_system: is_system != 0,
        })
        .collect())
}

pub async fn create_folder(
    pool: &SqlitePool,
    name: &str,
    parent_id: Option<&str>,
) -> Result<Folder, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A folder needs a name".to_string());
    }
    super::refuse_vault(parent_id)?;
    super::refuse_inbox_parent(parent_id)?;
    if let Some(parent) = parent_id {
        let exists: Option<String> = sqlx::query_scalar("SELECT id FROM folders WHERE id = ?")
            .bind(parent)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
        if exists.is_none() {
            return Err("The parent folder does not exist".to_string());
        }
    }
    let folder = Folder {
        id: new_id("folder"),
        parent_id: parent_id.map(str::to_string),
        name: name.to_string(),
        is_system: false,
    };
    sqlx::query("INSERT INTO folders (id, parent_id, name, is_system) VALUES (?, ?, ?, 0)")
        .bind(&folder.id)
        .bind(&folder.parent_id)
        .bind(&folder.name)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(folder)
}

pub async fn rename(pool: &SqlitePool, id: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A folder needs a name".to_string());
    }
    if id == TO_BE_FILED || id == VAULT {
        return Err("The system folder cannot be renamed".to_string());
    }
    if id == GENERAL {
        return Err("The General folder cannot be renamed".to_string());
    }
    sqlx::query("UPDATE folders SET name = ? WHERE id = ? AND is_system = 0")
        .bind(name)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn move_folder(
    pool: &SqlitePool,
    id: &str,
    new_parent: Option<&str>,
) -> Result<(), String> {
    if id == TO_BE_FILED || id == VAULT {
        return Err("The system folder cannot be moved".to_string());
    }
    super::refuse_vault(new_parent)?;
    super::refuse_inbox_parent(new_parent)?;
    // Check and move in one IMMEDIATE transaction: two moves at once (A under
    // B, B under A) must not both pass the check and make a cycle.
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    if let Some(parent) = new_parent {
        if parent == id || is_descendant(&mut tx, parent, id).await? {
            return Err("A folder cannot be moved inside itself".to_string());
        }
    }
    sqlx::query("UPDATE folders SET parent_id = ? WHERE id = ? AND is_system = 0")
        .bind(new_parent)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Whether `candidate` sits below `ancestor` in the tree. Stops on a cycle
/// (which should not exist) instead of walking it forever.
async fn is_descendant(
    conn: &mut sqlx::SqliteConnection,
    candidate: &str,
    ancestor: &str,
) -> Result<bool, String> {
    let mut seen = std::collections::HashSet::new();
    let mut current = Some(candidate.to_string());
    while let Some(id) = current {
        if id == ancestor {
            return Ok(true);
        }
        if !seen.insert(id.clone()) {
            return Ok(false);
        }
        current = sqlx::query_scalar("SELECT parent_id FROM folders WHERE id = ?")
            .bind(&id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|e| e.to_string())?
            .flatten();
    }
    Ok(false)
}

/// Delete a folder: its subfolders move up to its parent, its notes move to
/// `To Be Filed` (nothing is ever deleted with a folder).
pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    if id == TO_BE_FILED || id == VAULT {
        return Err("The system folder cannot be deleted".to_string());
    }
    if id == GENERAL {
        return Err("The General folder cannot be deleted".to_string());
    }
    let parent: Option<String> = sqlx::query_scalar("SELECT parent_id FROM folders WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .flatten();

    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE folders SET parent_id = ? WHERE parent_id = ?")
        .bind(&parent)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("UPDATE notes SET folder_id = ?, placed_by = 'default' WHERE folder_id = ?")
        .bind(TO_BE_FILED)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM folders WHERE id = ? AND is_system = 0")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool};

    #[tokio::test]
    async fn the_system_folder_is_protected() {
        let pool = test_pool().await;
        assert!(rename(&pool, TO_BE_FILED, "x").await.is_err());
        assert!(move_folder(&pool, TO_BE_FILED, None).await.is_err());
        assert!(delete(&pool, TO_BE_FILED).await.is_err());
    }

    #[tokio::test]
    async fn the_vault_is_a_protected_folder_that_holds_notes_only() {
        let pool = test_pool().await;
        assert!(rename(&pool, VAULT, "x").await.is_err());
        assert!(move_folder(&pool, VAULT, None).await.is_err());
        assert!(delete(&pool, VAULT).await.is_err());
        // No subfolders in it, and no folder moved into it.
        assert!(create_folder(&pool, "Inside", Some(VAULT)).await.is_err());
        let a = create_folder(&pool, "A", None).await.unwrap();
        assert!(move_folder(&pool, &a.id, Some(VAULT)).await.is_err());
        // It is there from the start, as a system folder.
        let vault = list(&pool)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.id == VAULT);
        assert!(vault.is_some_and(|f| f.is_system && f.parent_id.is_none()));
    }

    #[tokio::test]
    async fn a_folder_cannot_move_inside_itself() {
        let pool = test_pool().await;
        let a = create_folder(&pool, "A", None).await.unwrap();
        let b = create_folder(&pool, "B", Some(&a.id)).await.unwrap();
        assert!(move_folder(&pool, &a.id, Some(&b.id)).await.is_err());
        assert!(move_folder(&pool, &a.id, Some(&a.id)).await.is_err());
        move_folder(&pool, &b.id, None).await.unwrap();
    }

    #[tokio::test]
    async fn deleting_a_folder_refiles_its_notes_and_lifts_children() {
        let pool = test_pool().await;
        let parent = create_folder(&pool, "Parent", None).await.unwrap();
        let doomed = create_folder(&pool, "Doomed", Some(&parent.id))
            .await
            .unwrap();
        let child = create_folder(&pool, "Child", Some(&doomed.id))
            .await
            .unwrap();
        let note = notes::create_note(&pool, Some(&doomed.id), "n")
            .await
            .unwrap();

        delete(&pool, &doomed.id).await.unwrap();

        let folders = list(&pool).await.unwrap();
        let child = folders.iter().find(|f| f.id == child.id).unwrap();
        assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
        let moved = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(moved.folder_id, TO_BE_FILED);
        assert_eq!(moved.placed_by, "default");
    }

    #[tokio::test]
    async fn a_folder_cannot_be_moved_under_its_own_descendant() {
        let pool = test_pool().await;
        let a = create_folder(&pool, "A", None).await.unwrap();
        let b = create_folder(&pool, "B", Some(&a.id)).await.unwrap();
        assert!(move_folder(&pool, &a.id, Some(&b.id)).await.is_err());
        // A cycle that somehow exists does not hang the subtree query.
        sqlx::query("UPDATE folders SET parent_id = ? WHERE id = ?")
            .bind(&b.id)
            .bind(&a.id)
            .execute(&pool)
            .await
            .unwrap();
        let subtree = crate::db::search::folder_subtree(&pool, &a.id)
            .await
            .unwrap();
        assert_eq!(subtree.len(), 2);
    }

    #[tokio::test]
    async fn to_be_filed_takes_no_subfolders() {
        let pool = test_pool().await;
        assert!(create_folder(&pool, "x", Some(TO_BE_FILED)).await.is_err());
        let f = create_folder(&pool, "f", None).await.unwrap();
        assert!(move_folder(&pool, &f.id, Some(TO_BE_FILED)).await.is_err());
    }

    #[tokio::test]
    async fn the_general_folder_cannot_be_renamed_or_deleted() {
        let pool = test_pool().await;
        assert!(rename(&pool, GENERAL, "Other").await.is_err());
        assert!(delete(&pool, GENERAL).await.is_err());
        let general = list(&pool)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.id == GENERAL)
            .unwrap();
        assert_eq!(general.name, "General");
        // Still ordinary (not system) so auto-filing and retrieval can use it.
        assert!(!general.is_system);
    }
}
