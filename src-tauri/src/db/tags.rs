//! Tags: flat, many per note or source (the WordPress category/tag split).

use serde::Serialize;
use sqlx::SqlitePool;

use super::new_id;

#[derive(Debug, Clone, Serialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Tag>, String> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT id, name FROM tags ORDER BY name COLLATE NOCASE",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| Tag { id, name })
        .collect())
}

pub async fn create_tag(pool: &SqlitePool, name: &str) -> Result<Tag, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A tag needs a name".to_string());
    }
    let existing = sqlx::query_as::<_, (String, String)>(
        "SELECT id, name FROM tags WHERE name = ? COLLATE NOCASE",
    )
    .bind(name)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    if let Some((id, name)) = existing {
        return Ok(Tag { id, name });
    }
    // Two creates of "Research" / "research" at once: the NOCASE unique index
    // keeps one, and both callers get it back.
    sqlx::query("INSERT INTO tags (id, name) VALUES (?, ?) ON CONFLICT DO NOTHING")
        .bind(new_id("tag"))
        .bind(name)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    let (id, name) = sqlx::query_as::<_, (String, String)>(
        "SELECT id, name FROM tags WHERE name = ? COLLATE NOCASE",
    )
    .bind(name)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(Tag { id, name })
}

pub async fn rename(pool: &SqlitePool, id: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A tag needs a name".to_string());
    }
    let taken: Option<String> =
        sqlx::query_scalar("SELECT id FROM tags WHERE name = ? COLLATE NOCASE AND id <> ?")
            .bind(name)
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    if taken.is_some() {
        return Err(format!("There is already a tag called “{name}”"));
    }
    sqlx::query("UPDATE tags SET name = ? WHERE id = ?")
        .bind(name)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM tags WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn for_note(pool: &SqlitePool, note_id: &str) -> Result<Vec<Tag>, String> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT t.id, t.name FROM tags t JOIN note_tags nt ON nt.tag_id = t.id
         WHERE nt.note_id = ? ORDER BY t.name COLLATE NOCASE",
    )
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| Tag { id, name })
        .collect())
}

/// Replace the note's tags with the given set (the user's explicit edit is
/// authoritative). `added_by` records who attached them.
pub async fn set_note_tags(
    pool: &SqlitePool,
    note_id: &str,
    tag_ids: &[String],
    added_by: &str,
) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM note_tags WHERE note_id = ?")
        .bind(note_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    for tag_id in tag_ids {
        sqlx::query("INSERT INTO note_tags (note_id, tag_id, added_by) VALUES (?, ?, ?)")
            .bind(note_id)
            .bind(tag_id)
            .bind(added_by)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    // A user edit can detach the last note from a tag; tags exist only to
    // label notes, so prune any that are now orphaned.
    prune_orphans(pool).await?;
    Ok(())
}

/// Merge tags onto a note without touching the ones already there (the
/// model's additions must never replace the user's). `added_by` records who
/// attached them, which is what filing-undo keys on.
/// The tag names of every note in a folder, by note id (A–Z within a note).
pub async fn names_by_note_in_folder(
    pool: &SqlitePool,
    folder_id: &str,
) -> Result<std::collections::HashMap<String, Vec<String>>, String> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT nt.note_id, t.name FROM note_tags nt
         JOIN tags t ON t.id = nt.tag_id
         JOIN notes n ON n.id = nt.note_id
         WHERE n.folder_id = ? ORDER BY t.name COLLATE NOCASE",
    )
    .bind(folder_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for (note_id, name) in rows {
        out.entry(note_id).or_default().push(name);
    }
    Ok(out)
}

pub async fn add_note_tags(
    pool: &SqlitePool,
    note_id: &str,
    tag_ids: &[String],
    added_by: &str,
) -> Result<(), String> {
    for tag_id in tag_ids {
        sqlx::query(
            "INSERT INTO note_tags (note_id, tag_id, added_by) VALUES (?, ?, ?)
             ON CONFLICT(note_id, tag_id) DO NOTHING",
        )
        .bind(note_id)
        .bind(tag_id)
        .bind(added_by)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Whether the note already carries at least one model-added tag. Auto-tagging
/// uses this to run once per note rather than on every idle tick.
pub async fn has_model_tags(pool: &SqlitePool, note_id: &str) -> Result<bool, String> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM note_tags WHERE note_id = ? AND added_by = 'model'",
    )
    .bind(note_id)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(count > 0)
}

/// A note or a source, for tagging several at once from the notes list.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TagTarget {
    pub kind: TargetKind,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Note,
    Source,
}

impl TargetKind {
    fn table(self) -> (&'static str, &'static str) {
        match self {
            TargetKind::Note => ("note_tags", "note_id"),
            TargetKind::Source => ("source_tags", "source_id"),
        }
    }
}

/// The tag ids each target carries, keyed `note:{id}` / `source:{id}`.
pub async fn for_targets(
    pool: &SqlitePool,
    targets: &[TagTarget],
) -> Result<std::collections::HashMap<String, Vec<String>>, String> {
    let mut out = std::collections::HashMap::new();
    for t in targets {
        let (table, col) = t.kind.table();
        let ids: Vec<String> =
            sqlx::query_scalar(&format!("SELECT tag_id FROM {table} WHERE {col} = ?"))
                .bind(&t.id)
                .fetch_all(pool)
                .await
                .map_err(|e| e.to_string())?;
        let key = match t.kind {
            TargetKind::Note => format!("note:{}", t.id),
            TargetKind::Source => format!("source:{}", t.id),
        };
        out.insert(key, ids);
    }
    Ok(out)
}

/// Add and remove tags on several notes and sources in one transaction;
/// tags in neither list are left as they are on each target. The caller has
/// already refused vault notes.
pub async fn edit_targets(
    pool: &SqlitePool,
    targets: &[TagTarget],
    add: &[String],
    remove: &[String],
) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for t in targets {
        let (table, col) = t.kind.table();
        for tag_id in remove {
            sqlx::query(&format!(
                "DELETE FROM {table} WHERE {col} = ? AND tag_id = ?"
            ))
            .bind(&t.id)
            .bind(tag_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
        for tag_id in add {
            sqlx::query(&format!(
                "INSERT INTO {table} ({col}, tag_id, added_by) VALUES (?, ?, 'user')
                 ON CONFLICT({col}, tag_id) DO NOTHING"
            ))
            .bind(&t.id)
            .bind(tag_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    prune_orphans(pool).await?;
    Ok(())
}

/// Delete tags that are not attached to any note or source. Tags exist only to label
/// notes — an orphan tag (created then detached, or left by a deleted note)
/// is noise, so it is pruned. Returns how many were removed.
pub async fn prune_orphans(pool: &SqlitePool) -> Result<u64, String> {
    let removed = sqlx::query(
        "DELETE FROM tags WHERE id NOT IN (SELECT tag_id FROM note_tags)
               AND id NOT IN (SELECT tag_id FROM source_tags)",
    )
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?
    .rows_affected();
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool};

    #[tokio::test]
    async fn tag_names_are_unique_case_insensitively() {
        let pool = test_pool().await;
        let a = create_tag(&pool, "Research").await.unwrap();
        let b = create_tag(&pool, "research").await.unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(list(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn setting_tags_replaces_the_previous_set() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let a = create_tag(&pool, "a").await.unwrap();
        let b = create_tag(&pool, "b").await.unwrap();
        set_note_tags(&pool, &note.id, &[a.id.clone(), b.id.clone()], "user")
            .await
            .unwrap();
        set_note_tags(&pool, &note.id, std::slice::from_ref(&b.id), "user")
            .await
            .unwrap();
        let tags = for_note(&pool, &note.id).await.unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].id, b.id);
    }

    #[tokio::test]
    async fn deleting_a_tag_removes_it_from_notes() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let tag = create_tag(&pool, "t").await.unwrap();
        set_note_tags(&pool, &note.id, std::slice::from_ref(&tag.id), "user")
            .await
            .unwrap();
        delete(&pool, &tag.id).await.unwrap();
        assert!(for_note(&pool, &note.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn sources_take_tags_and_keep_them_alive() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let src = crate::db::sources::create(&pool, crate::db::TO_BE_FILED, "md", "s", "", "fp")
            .await
            .unwrap();
        let a = create_tag(&pool, "a").await.unwrap();
        let b = create_tag(&pool, "b").await.unwrap();
        let both = [
            TagTarget {
                kind: TargetKind::Note,
                id: note.id.clone(),
            },
            TagTarget {
                kind: TargetKind::Source,
                id: src.id.clone(),
            },
        ];
        edit_targets(&pool, &both, &[a.id.clone(), b.id.clone()], &[])
            .await
            .unwrap();
        let held = for_targets(&pool, &both).await.unwrap();
        assert_eq!(held[&format!("source:{}", src.id)].len(), 2);
        assert_eq!(for_note(&pool, &note.id).await.unwrap().len(), 2);
        // Removing `b` from the note only: the source still carries it.
        edit_targets(&pool, &both[..1], &[], std::slice::from_ref(&b.id))
            .await
            .unwrap();
        assert_eq!(list(&pool).await.unwrap().len(), 2);
        let held = for_targets(&pool, &both).await.unwrap();
        assert_eq!(held[&format!("note:{}", note.id)], vec![a.id.clone()]);
        // Gone from the source too: `b` is pruned.
        edit_targets(&pool, &both[1..], &[], std::slice::from_ref(&b.id))
            .await
            .unwrap();
        assert_eq!(list(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn tag_names_are_one_tag_whatever_the_case() {
        let pool = test_pool().await;
        let a = create_tag(&pool, "Research").await.unwrap();
        let b = create_tag(&pool, "research").await.unwrap();
        assert_eq!(a.id, b.id);
        let other = create_tag(&pool, "Other").await.unwrap();
        assert!(rename(&pool, &other.id, "RESEARCH").await.is_err());
        // A case-only rename of the tag itself is fine.
        rename(&pool, &a.id, "RESEARCH").await.unwrap();
        assert_eq!(list(&pool).await.unwrap().len(), 2);
    }
}
