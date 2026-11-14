//! The filing log: every model move and every model-added tag is recorded
//! and can be undone in one action (filing rule 5). The model itself arrives
//! in phase 7; the log and its undo are data-layer facts and live here now.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct FilingEntry {
    pub id: String,
    pub note_id: String,
    pub from_folder: String,
    pub to_folder: String,
    pub tags_added: Vec<String>,
    pub at: String,
    pub undone: bool,
}

/// Recorded by the auto-filer.
pub async fn log_move(
    pool: &SqlitePool,
    note_id: &str,
    from_folder: &str,
    to_folder: &str,
    tags_added: &[String],
) -> Result<FilingEntry, String> {
    let entry = FilingEntry {
        id: new_id("filing"),
        note_id: note_id.to_string(),
        from_folder: from_folder.to_string(),
        to_folder: to_folder.to_string(),
        tags_added: tags_added.to_vec(),
        at: now(),
        undone: false,
    };
    sqlx::query(
        "INSERT INTO filing_log (id, note_id, from_folder, to_folder, tags_added, at, undone)
         VALUES (?, ?, ?, ?, ?, ?, 0)",
    )
    .bind(&entry.id)
    .bind(&entry.note_id)
    .bind(&entry.from_folder)
    .bind(&entry.to_folder)
    .bind(serde_json::to_string(&entry.tags_added).map_err(|e| e.to_string())?)
    .bind(&entry.at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(entry)
}

type EntryRow = (String, String, String, String, String, String, i64);

const ENTRY_COLUMNS: &str =
    "SELECT id, note_id, from_folder, to_folder, tags_added, at, undone FROM filing_log";

fn entry_from_row(r: EntryRow) -> FilingEntry {
    FilingEntry {
        id: r.0,
        note_id: r.1,
        from_folder: r.2,
        to_folder: r.3,
        tags_added: serde_json::from_str(&r.4).unwrap_or_default(),
        at: r.5,
        undone: r.6 != 0,
    }
}

pub async fn list(pool: &SqlitePool, note_id: Option<&str>) -> Result<Vec<FilingEntry>, String> {
    let sql = match note_id {
        Some(_) => format!("{ENTRY_COLUMNS} WHERE note_id = ? ORDER BY at DESC"),
        None => format!("{ENTRY_COLUMNS} ORDER BY at DESC"),
    };
    let mut query = sqlx::query_as::<_, EntryRow>(&sql);
    if let Some(id) = note_id {
        query = query.bind(id);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(entry_from_row).collect())
}

/// One entry by id.
pub async fn get(pool: &SqlitePool, entry_id: &str) -> Result<Option<FilingEntry>, String> {
    Ok(
        sqlx::query_as::<_, EntryRow>(&format!("{ENTRY_COLUMNS} WHERE id = ?"))
            .bind(entry_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?
            .map(entry_from_row),
    )
}

/// Undo one filing action: the note returns to its previous folder with its
/// previous placement state, and the tags the model added are removed (only
/// those still attached). One action, one transaction.
pub async fn undo(pool: &SqlitePool, entry_id: &str) -> Result<(), String> {
    let entry = get(pool, entry_id)
        .await?
        .ok_or_else(|| "That filing entry does not exist".to_string())?;
    if entry.undone {
        return Err("That filing action was already undone".to_string());
    }
    // A note in the vault is out of the model's reach: undo must not pull it
    // out with raw SQL (it may be sealed) nor touch its tags.
    if super::notes::in_vault(pool, &entry.note_id).await? {
        return Err("That note is in the vault now".to_string());
    }

    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    // A tag-only entry (from == to) moved nothing, so it restores nothing.
    // A move is reverted only while it is still in effect: if the user has
    // since put the note somewhere themselves, that placement stands (rule 1).
    if entry.from_folder != entry.to_folder {
        sqlx::query(
            "UPDATE notes SET folder_id = ?, placed_by = 'default'
             WHERE id = ? AND folder_id = ? AND placed_by = 'model'",
        )
        .bind(&entry.from_folder)
        .bind(&entry.note_id)
        .bind(&entry.to_folder)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    for tag_id in &entry.tags_added {
        sqlx::query(
            "DELETE FROM note_tags WHERE note_id = ? AND tag_id = ? AND added_by = 'model'",
        )
        .bind(&entry.note_id)
        .bind(tag_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    let claimed = sqlx::query("UPDATE filing_log SET undone = 1 WHERE id = ? AND undone = 0")
        .bind(entry_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    if claimed.rows_affected() == 0 {
        return Err("That filing action was already undone".to_string());
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    // Undoing removes model tags, which can orphan them.
    super::tags::prune_orphans(pool).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, notes, tags, test_pool, TO_BE_FILED};

    #[tokio::test]
    async fn undo_restores_the_folder_and_removes_model_tags() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let tag = tags::create_tag(&pool, "auto").await.unwrap();
        tags::set_note_tags(&pool, &note.id, std::slice::from_ref(&tag.id), "model")
            .await
            .unwrap();
        sqlx::query("UPDATE notes SET folder_id = ?, placed_by = 'model' WHERE id = ?")
            .bind(&folder.id)
            .bind(&note.id)
            .execute(&pool)
            .await
            .unwrap();
        let entry = log_move(
            &pool,
            &note.id,
            TO_BE_FILED,
            &folder.id,
            std::slice::from_ref(&tag.id),
        )
        .await
        .unwrap();

        undo(&pool, &entry.id).await.unwrap();

        let restored = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(restored.folder_id, TO_BE_FILED);
        assert_eq!(restored.placed_by, "default");
        assert!(tags::for_note(&pool, &note.id).await.unwrap().is_empty());
        let logged = list(&pool, Some(&note.id)).await.unwrap();
        assert!(logged[0].undone);
    }

    #[tokio::test]
    async fn undo_keeps_tags_the_user_reattached() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let tag = tags::create_tag(&pool, "auto").await.unwrap();
        tags::set_note_tags(&pool, &note.id, std::slice::from_ref(&tag.id), "user")
            .await
            .unwrap();
        let entry = log_move(
            &pool,
            &note.id,
            TO_BE_FILED,
            &folder.id,
            std::slice::from_ref(&tag.id),
        )
        .await
        .unwrap();
        undo(&pool, &entry.id).await.unwrap();
        assert_eq!(tags::for_note(&pool, &note.id).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_second_undo_is_refused() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let entry = log_move(&pool, &note.id, TO_BE_FILED, TO_BE_FILED, &[])
            .await
            .unwrap();
        undo(&pool, &entry.id).await.unwrap();
        assert!(undo(&pool, &entry.id).await.is_err());
    }

    #[tokio::test]
    async fn undo_leaves_a_note_the_user_has_moved_since() {
        let pool = test_pool().await;
        let filed = folders::create_folder(&pool, "Work", None).await.unwrap();
        let mine = folders::create_folder(&pool, "Mine", None).await.unwrap();
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        sqlx::query("UPDATE notes SET folder_id = ?, placed_by = 'model' WHERE id = ?")
            .bind(&filed.id)
            .bind(&note.id)
            .execute(&pool)
            .await
            .unwrap();
        let entry = log_move(&pool, &note.id, TO_BE_FILED, &filed.id, &[])
            .await
            .unwrap();
        notes::move_note(&pool, &note.id, &mine.id).await.unwrap();
        undo(&pool, &entry.id).await.unwrap();
        let after = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(after.folder_id, mine.id);
        assert_eq!(after.placed_by, "user");
    }

    #[tokio::test]
    async fn undoing_tags_only_keeps_the_placement() {
        let pool = test_pool().await;
        let mine = folders::create_folder(&pool, "Mine", None).await.unwrap();
        let note = notes::create_note(&pool, Some(&mine.id), "n")
            .await
            .unwrap();
        let tag = tags::create_tag(&pool, "auto").await.unwrap();
        tags::add_note_tags(&pool, &note.id, std::slice::from_ref(&tag.id), "model")
            .await
            .unwrap();
        let entry = log_move(
            &pool,
            &note.id,
            &mine.id,
            &mine.id,
            std::slice::from_ref(&tag.id),
        )
        .await
        .unwrap();
        undo(&pool, &entry.id).await.unwrap();
        let after = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(after.placed_by, "user");
        assert!(tags::for_note(&pool, &note.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn undo_refuses_a_note_now_in_the_vault() {
        let pool = test_pool().await;
        let filed = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let entry = log_move(&pool, &note.id, TO_BE_FILED, &filed.id, &[])
            .await
            .unwrap();
        notes::move_note(&pool, &note.id, crate::db::VAULT)
            .await
            .unwrap();
        assert!(undo(&pool, &entry.id).await.is_err());
        assert!(notes::in_vault(&pool, &note.id).await.unwrap());
    }
}
