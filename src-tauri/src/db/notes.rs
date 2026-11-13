//! Notes. `title` is its own field; in the body `#` is Heading 1. A note
//! lives in exactly one folder; `placed_by` records who put it there, which
//! is what the filing rules key on.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now, TO_BE_FILED};

#[derive(Debug, Clone, Serialize)]
pub struct Note {
    pub id: String,
    pub folder_id: String,
    pub title: String,
    pub body_md: String,
    pub created_at: String,
    pub updated_at: String,
    pub placed_by: String,
    pub created_by: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteSummary {
    pub id: String,
    pub folder_id: String,
    pub title: String,
    pub updated_at: String,
    pub placed_by: String,
    pub created_by: String,
}

type NoteRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);

fn from_row(row: NoteRow) -> Note {
    Note {
        id: row.0,
        folder_id: row.1,
        title: row.2,
        body_md: row.3,
        created_at: row.4,
        updated_at: row.5,
        placed_by: row.6,
        created_by: row.7,
    }
}

const SELECT: &str = "SELECT id, folder_id, title, body_md, created_at, updated_at, placed_by, created_by FROM notes";

pub async fn list(
    pool: &SqlitePool,
    folder_id: Option<&str>,
    tag_id: Option<&str>,
) -> Result<Vec<NoteSummary>, String> {
    let mut sql = String::from(
        "SELECT n.id, n.folder_id, n.title, n.updated_at, n.placed_by, n.created_by FROM notes n",
    );
    if tag_id.is_some() {
        sql.push_str(" JOIN note_tags nt ON nt.note_id = n.id");
    }
    sql.push_str(" WHERE 1=1");
    if folder_id.is_some() {
        sql.push_str(" AND n.folder_id = ?");
    }
    if tag_id.is_some() {
        sql.push_str(" AND nt.tag_id = ?");
    }
    sql.push_str(" ORDER BY n.updated_at DESC");

    let mut query = sqlx::query_as::<_, (String, String, String, String, String, String)>(&sql);
    if let Some(folder) = folder_id {
        query = query.bind(folder);
    }
    if let Some(tag) = tag_id {
        query = query.bind(tag);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| NoteSummary {
            id: r.0,
            folder_id: r.1,
            title: r.2,
            updated_at: r.3,
            placed_by: r.4,
            created_by: r.5,
        })
        .collect())
}

/// A new note lands in `To Be Filed` with `placed_by = 'default'` unless the
/// user creates it inside a specific folder.
pub async fn create_note(
    pool: &SqlitePool,
    folder_id: Option<&str>,
    title: &str,
) -> Result<Note, String> {
    let (folder, placed_by) = match folder_id {
        Some(id) => {
            let exists: Option<String> = sqlx::query_scalar("SELECT id FROM folders WHERE id = ?")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(|e| e.to_string())?;
            if exists.is_none() {
                return Err("That folder does not exist".to_string());
            }
            (id.to_string(), "user")
        }
        None => (TO_BE_FILED.to_string(), "default"),
    };
    let stamp = now();
    let note = Note {
        id: new_id("note"),
        folder_id: folder,
        title: title.to_string(),
        body_md: String::new(),
        created_at: stamp.clone(),
        updated_at: stamp,
        placed_by: placed_by.to_string(),
        created_by: "user".to_string(),
    };
    sqlx::query(
        "INSERT INTO notes (id, folder_id, title, body_md, created_at, updated_at, placed_by, created_by)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&note.id)
    .bind(&note.folder_id)
    .bind(&note.title)
    .bind(&note.body_md)
    .bind(&note.created_at)
    .bind(&note.updated_at)
    .bind(&note.placed_by)
    .bind(&note.created_by)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(note)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Note, String> {
    let row = sqlx::query_as::<_, NoteRow>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    row.map(from_row)
        .ok_or_else(|| "That note does not exist".to_string())
}

/// Save the user's typing. Deliberately does NOT create a version — versions
/// are snapshotted on close/idle (version rule 2), never per keystroke.
pub async fn update(
    pool: &SqlitePool,
    id: &str,
    title: Option<&str>,
    body_md: Option<&str>,
) -> Result<Note, String> {
    let current = get(pool, id).await?;
    let title = title.unwrap_or(&current.title);
    let body = body_md.unwrap_or(&current.body_md);
    sqlx::query("UPDATE notes SET title = ?, body_md = ?, updated_at = ? WHERE id = ?")
        .bind(title)
        .bind(body)
        .bind(now())
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    get(pool, id).await
}

/// A hand move is the user's placement: the model may never move it again
/// (filing rule 1).
pub async fn move_note(pool: &SqlitePool, id: &str, folder_id: &str) -> Result<Note, String> {
    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM folders WHERE id = ?")
        .bind(folder_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Err("That folder does not exist".to_string());
    }
    sqlx::query("UPDATE notes SET folder_id = ?, placed_by = 'user', updated_at = ? WHERE id = ?")
        .bind(folder_id)
        .bind(now())
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    get(pool, id).await
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM notes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    // Deleting a note can orphan its tags; tags exist only to label notes.
    super::tags::prune_orphans(pool).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, test_pool, versions};

    #[tokio::test]
    async fn a_new_note_defaults_to_to_be_filed() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "Untitled").await.unwrap();
        assert_eq!(note.folder_id, TO_BE_FILED);
        assert_eq!(note.placed_by, "default");
        assert_eq!(note.created_by, "user");
    }

    #[tokio::test]
    async fn a_note_created_in_a_folder_is_the_users_placement() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = create_note(&pool, Some(&folder.id), "n").await.unwrap();
        assert_eq!(note.placed_by, "user");
    }

    #[tokio::test]
    async fn a_hand_move_marks_the_note_user_placed() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = create_note(&pool, None, "n").await.unwrap();
        let moved = move_note(&pool, &note.id, &folder.id).await.unwrap();
        assert_eq!(moved.placed_by, "user");
        assert_eq!(moved.folder_id, folder.id);
    }

    #[tokio::test]
    async fn typing_does_not_create_versions() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "n").await.unwrap();
        for i in 0..10 {
            update(&pool, &note.id, None, Some(&format!("body {i}")))
                .await
                .unwrap();
        }
        assert!(versions::list(&pool, &note.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn deleting_a_note_cascades_versions_and_tags() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "n").await.unwrap();
        update(&pool, &note.id, None, Some("body")).await.unwrap();
        versions::snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap();
        let tag = crate::db::tags::create_tag(&pool, "t").await.unwrap();
        crate::db::tags::set_note_tags(&pool, &note.id, &[tag.id], "user")
            .await
            .unwrap();
        delete(&pool, &note.id).await.unwrap();
        assert!(versions::list(&pool, &note.id).await.unwrap().is_empty());
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM note_tags WHERE note_id = ?")
            .bind(&note.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
}
