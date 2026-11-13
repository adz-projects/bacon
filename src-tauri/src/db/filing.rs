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

/// Recorded by the auto-filer (phase 7); exercised by the tests below now.
#[allow(dead_code)]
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

pub async fn list(pool: &SqlitePool, note_id: Option<&str>) -> Result<Vec<FilingEntry>, String> {
    let sql = match note_id {
        Some(_) => "SELECT id, note_id, from_folder, to_folder, tags_added, at, undone FROM filing_log WHERE note_id = ? ORDER BY at DESC",
        None => "SELECT id, note_id, from_folder, to_folder, tags_added, at, undone FROM filing_log ORDER BY at DESC",
    };
    let mut query = sqlx::query_as::<_, (String, String, String, String, String, String, i64)>(sql);
    if let Some(id) = note_id {
        query = query.bind(id);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| FilingEntry {
            id: r.0,
            note_id: r.1,
            from_folder: r.2,
            to_folder: r.3,
            tags_added: serde_json::from_str(&r.4).unwrap_or_default(),
            at: r.5,
            undone: r.6 != 0,
        })
        .collect())
}

/// Undo one filing action: the note returns to its previous folder with its
/// previous placement state, and the tags the model added are removed (only
/// those still attached). One action, one transaction.
pub async fn undo(pool: &SqlitePool, entry_id: &str) -> Result<(), String> {
    let entry = list(pool, None)
        .await?
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| "That filing entry does not exist".to_string())?;
    if entry.undone {
        return Err("That filing action was already undone".to_string());
    }

    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE notes SET folder_id = ?, placed_by = 'default' WHERE id = ?")
        .bind(&entry.from_folder)
        .bind(&entry.note_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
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
    sqlx::query("UPDATE filing_log SET undone = 1 WHERE id = ?")
        .bind(entry_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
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
}
