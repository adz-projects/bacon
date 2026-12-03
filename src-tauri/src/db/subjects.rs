//! Subjects vocabulary, aliases, promotion (threshold of 2 items or user
//! confirmation), embeddings, and atomic merge primitives.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::{new_id, now, vectors, VAULT};

/// A provisional subject becomes established once at least this many distinct
/// non-vault notes/sources carry it (or immediately on user creation/confirm).
pub const ESTABLISHED_THRESHOLD: i64 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Subject {
    pub id: String,
    pub name: String,
    pub description: String,
    pub status: String, // "provisional" | "established"
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubjectSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub created_by: String,
    pub aliases: Vec<String>,
    pub item_count: i64,
    pub updated_at: String,
}

type SubjectRow = (String, String, String, String, String, String, String);

fn from_row(r: SubjectRow) -> Subject {
    Subject {
        id: r.0,
        name: r.1,
        description: r.2,
        status: r.3,
        created_by: r.4,
        created_at: r.5,
        updated_at: r.6,
    }
}

const SELECT: &str =
    "SELECT id, name, description, status, created_by, created_at, updated_at FROM subjects";

pub async fn list(pool: &SqlitePool) -> Result<Vec<Subject>, String> {
    let rows = sqlx::query_as::<_, SubjectRow>(&format!("{SELECT} ORDER BY name COLLATE NOCASE"))
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(from_row).collect())
}

pub async fn list_summaries(pool: &SqlitePool) -> Result<Vec<SubjectSummary>, String> {
    let subjects = list(pool).await?;
    let alias_rows = sqlx::query_as::<_, (String, String)>(
        "SELECT subject_id, alias FROM subject_aliases ORDER BY alias COLLATE NOCASE",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut aliases_by_id: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for (sid, alias) in alias_rows {
        aliases_by_id.entry(sid).or_default().push(alias);
    }

    let count_rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT isub.subject_id, COUNT(*)
         FROM item_subjects isub
         LEFT JOIN notes n ON isub.item_kind = 'note' AND n.id = isub.item_id
         WHERE isub.item_kind <> 'note' OR (n.id IS NOT NULL AND n.folder_id <> ?)
         GROUP BY isub.subject_id",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let counts: std::collections::HashMap<String, i64> = count_rows.into_iter().collect();

    Ok(subjects
        .into_iter()
        .map(|s| SubjectSummary {
            aliases: aliases_by_id.remove(&s.id).unwrap_or_default(),
            item_count: counts.get(&s.id).copied().unwrap_or(0),
            id: s.id,
            name: s.name,
            description: s.description,
            status: s.status,
            created_by: s.created_by,
            updated_at: s.updated_at,
        })
        .collect())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Subject, String> {
    sqlx::query_as::<_, SubjectRow>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .map(from_row)
        .ok_or_else(|| "That subject does not exist".to_string())
}

/// Find an existing subject matching `name` either by canonical name or by alias
/// (case-insensitive).
pub async fn find_by_name_or_alias(
    pool: &SqlitePool,
    name: &str,
) -> Result<Option<Subject>, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Some(row) = sqlx::query_as::<_, SubjectRow>(&format!(
        "{SELECT} WHERE name = ? COLLATE NOCASE"
    ))
    .bind(trimmed)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    {
        return Ok(Some(from_row(row)));
    }
    let aliased_id: Option<String> = sqlx::query_scalar(
        "SELECT subject_id FROM subject_aliases WHERE alias = ? COLLATE NOCASE",
    )
    .bind(trimmed)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    match aliased_id {
        Some(id) => get(pool, &id).await.map(Some),
        None => Ok(None),
    }
}

pub async fn aliases_for(pool: &SqlitePool, subject_id: &str) -> Result<Vec<String>, String> {
    sqlx::query_scalar::<_, String>(
        "SELECT alias FROM subject_aliases WHERE subject_id = ? ORDER BY alias COLLATE NOCASE",
    )
    .bind(subject_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// Create a subject or return an existing one matching by name or alias.
pub async fn create_or_get(
    pool: &SqlitePool,
    name: &str,
    description: &str,
    status: &str,
    created_by: &str,
) -> Result<Subject, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("A subject needs a name".to_string());
    }
    if let Some(existing) = find_by_name_or_alias(pool, clean).await? {
        // User creation upgrades an existing provisional subject to established.
        if status == "established" && existing.status != "established" {
            set_established(pool, &existing.id).await?;
            return get(pool, &existing.id).await;
        }
        return Ok(existing);
    }
    let stamp = now();
    let id = new_id("subj");
    let status = if status == "established" {
        "established"
    } else {
        "provisional"
    };
    sqlx::query(
        "INSERT INTO subjects (id, name, description, status, created_by, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT DO NOTHING",
    )
    .bind(&id)
    .bind(clean)
    .bind(description.trim())
    .bind(status)
    .bind(created_by)
    .bind(&stamp)
    .bind(&stamp)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    find_by_name_or_alias(pool, clean)
        .await?
        .ok_or_else(|| "Could not create subject".to_string())
}

pub async fn update_description(
    pool: &SqlitePool,
    id: &str,
    description: &str,
) -> Result<Subject, String> {
    let stamp = now();
    let res = sqlx::query("UPDATE subjects SET description = ?, updated_at = ? WHERE id = ?")
        .bind(description.trim())
        .bind(&stamp)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    if res.rows_affected() == 0 {
        return Err("That subject does not exist".to_string());
    }
    get(pool, id).await
}

/// Rename a subject everywhere and keep the previous name as an alias (when the
/// name changed beyond case) so the sorter never recreates it.
pub async fn rename(pool: &SqlitePool, id: &str, new_name: &str) -> Result<Subject, String> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err("A subject needs a name".to_string());
    }
    let current = get(pool, id).await?;
    let taken: Option<String> =
        sqlx::query_scalar("SELECT id FROM subjects WHERE name = ? COLLATE NOCASE AND id <> ?")
            .bind(new_name)
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    if taken.is_some() {
        return Err(format!("There is already a subject called “{new_name}”"));
    }
    let alias_taken: Option<String> = sqlx::query_scalar(
        "SELECT subject_id FROM subject_aliases WHERE alias = ? COLLATE NOCASE AND subject_id <> ?",
    )
    .bind(new_name)
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    if alias_taken.is_some() {
        return Err(format!("“{new_name}” is already an alias of another subject"));
    }

    let stamp = now();
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    // Remove new_name from aliases if it was an alias of this subject.
    sqlx::query("DELETE FROM subject_aliases WHERE alias = ? COLLATE NOCASE AND subject_id = ?")
        .bind(new_name)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    sqlx::query("UPDATE subjects SET name = ?, updated_at = ? WHERE id = ?")
        .bind(new_name)
        .bind(&stamp)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    if !current.name.eq_ignore_ascii_case(new_name) {
        sqlx::query(
            "INSERT INTO subject_aliases (alias, subject_id, created_at) VALUES (?, ?, ?)
             ON CONFLICT(alias) DO NOTHING",
        )
        .bind(&current.name)
        .bind(id)
        .bind(&stamp)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    get(pool, id).await
}

pub async fn add_alias(pool: &SqlitePool, subject_id: &str, alias: &str) -> Result<(), String> {
    let alias = alias.trim();
    if alias.is_empty() {
        return Err("An alias cannot be empty".to_string());
    }
    let _ = get(pool, subject_id).await?;
    if let Some(existing) = find_by_name_or_alias(pool, alias).await? {
        if existing.id == subject_id {
            return Ok(());
        }
        return Err(format!("“{alias}” is already used by “{}”", existing.name));
    }
    sqlx::query("INSERT INTO subject_aliases (alias, subject_id, created_at) VALUES (?, ?, ?)")
        .bind(alias)
        .bind(subject_id)
        .bind(now())
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn remove_alias(pool: &SqlitePool, subject_id: &str, alias: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM subject_aliases WHERE subject_id = ? AND alias = ? COLLATE NOCASE")
        .bind(subject_id)
        .bind(alias.trim())
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM subjects WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn set_established(pool: &SqlitePool, subject_id: &str) -> Result<(), String> {
    sqlx::query(
        "UPDATE subjects SET status = 'established', updated_at = ?
         WHERE id = ? AND status <> 'established'",
    )
    .bind(now())
    .bind(subject_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Promote a provisional subject to established once it reaches the threshold
/// (2 distinct non-vault items).
pub async fn maybe_promote(pool: &SqlitePool, subject_id: &str) -> Result<bool, String> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM item_subjects isub
         LEFT JOIN notes n ON isub.item_kind = 'note' AND n.id = isub.item_id
         WHERE isub.subject_id = ?
           AND (isub.item_kind <> 'note' OR (n.id IS NOT NULL AND n.folder_id <> ?))",
    )
    .bind(subject_id)
    .bind(VAULT)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    if count >= ESTABLISHED_THRESHOLD {
        let res = sqlx::query(
            "UPDATE subjects SET status = 'established', updated_at = ?
             WHERE id = ? AND status = 'provisional'",
        )
        .bind(now())
        .bind(subject_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
        return Ok(res.rows_affected() > 0);
    }
    Ok(false)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeItemSnapshot {
    pub item_kind: String,
    pub item_id: String,
    pub is_primary: bool,
    pub set_by: String,
    pub confidence: f32,
    pub reason: String,
    pub confirmed_at: Option<String>,
    pub assigned_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeUndoPayload {
    pub absorbed: Subject,
    pub absorbed_aliases: Vec<String>,
    pub absorbed_memberships: Vec<MergeItemSnapshot>,
    pub survivor_id: String,
    pub survivor_prev_description: String,
    pub survivor_prev_status: String,
    /// Memberships on survivor that were overwritten/upgraded from absorbed.
    pub overwritten_survivor_memberships: Vec<MergeItemSnapshot>,
    /// Memberships newly inserted onto survivor (not previously present).
    pub inserted_on_survivor: Vec<(String, String)>,
}

/// Merge `source_id` into `target_id` atomically, keeping `source.name` and its
/// aliases on `target`, and returning a complete undo payload.
pub async fn merge(
    pool: &SqlitePool,
    source_id: &str,
    target_id: &str,
    new_description: Option<&str>,
) -> Result<MergeUndoPayload, String> {
    if source_id == target_id {
        return Err("Cannot merge a subject into itself".to_string());
    }
    let source = get(pool, source_id).await?;
    let target = get(pool, target_id).await?;
    let source_aliases = aliases_for(pool, source_id).await?;

    let member_rows = sqlx::query_as::<
        _,
        (String, String, i64, String, f64, String, Option<String>, String),
    >(
        "SELECT item_kind, item_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at
         FROM item_subjects WHERE subject_id = ?",
    )
    .bind(source_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let absorbed_memberships: Vec<MergeItemSnapshot> = member_rows
        .into_iter()
        .map(|r| MergeItemSnapshot {
            item_kind: r.0,
            item_id: r.1,
            is_primary: r.2 != 0,
            set_by: r.3,
            confidence: r.4 as f32,
            reason: r.5,
            confirmed_at: r.6,
            assigned_at: r.7,
        })
        .collect();

    let mut overwritten_survivor_memberships = Vec::new();
    let mut inserted_on_survivor = Vec::new();
    let stamp = now();

    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;

    for m in &absorbed_memberships {
        let existing_target = sqlx::query_as::<
            _,
            (String, String, i64, String, f64, String, Option<String>, String),
        >(
            "SELECT item_kind, item_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at
             FROM item_subjects WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
        )
        .bind(&m.item_kind)
        .bind(&m.item_id)
        .bind(target_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

        if let Some(ex) = existing_target {
            let ex_snap = MergeItemSnapshot {
                item_kind: ex.0,
                item_id: ex.1,
                is_primary: ex.2 != 0,
                set_by: ex.3,
                confidence: ex.4 as f32,
                reason: ex.5,
                confirmed_at: ex.6,
                assigned_at: ex.7,
            };
            let upgraded_primary = ex_snap.is_primary || m.is_primary;
            let upgraded_set_by = if ex_snap.set_by == "user" || m.set_by == "user" {
                "user".to_string()
            } else {
                ex_snap.set_by.clone()
            };
            let upgraded_confirmed = ex_snap
                .confirmed_at
                .clone()
                .or_else(|| m.confirmed_at.clone());
            if upgraded_primary != ex_snap.is_primary
                || upgraded_set_by != ex_snap.set_by
                || upgraded_confirmed != ex_snap.confirmed_at
            {
                overwritten_survivor_memberships.push(ex_snap);
                sqlx::query(
                    "UPDATE item_subjects SET is_primary = ?, set_by = ?, confirmed_at = ?
                     WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
                )
                .bind(i64::from(upgraded_primary))
                .bind(&upgraded_set_by)
                .bind(&upgraded_confirmed)
                .bind(&m.item_kind)
                .bind(&m.item_id)
                .bind(target_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            }
        } else {
            inserted_on_survivor.push((m.item_kind.clone(), m.item_id.clone()));
            sqlx::query(
                "INSERT INTO item_subjects
                 (item_kind, item_id, subject_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&m.item_kind)
            .bind(&m.item_id)
            .bind(target_id)
            .bind(i64::from(m.is_primary))
            .bind(&m.set_by)
            .bind(m.confidence as f64)
            .bind(&m.reason)
            .bind(&m.confirmed_at)
            .bind(&m.assigned_at)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
    }

    // Move aliases and old subject name onto target.
    sqlx::query("DELETE FROM subject_aliases WHERE subject_id = ?")
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    for alias in source_aliases
        .iter()
        .chain(std::iter::once(&source.name))
    {
        if !alias.eq_ignore_ascii_case(&target.name) {
            sqlx::query(
                "INSERT INTO subject_aliases (alias, subject_id, created_at) VALUES (?, ?, ?)
                 ON CONFLICT(alias) DO NOTHING",
            )
            .bind(alias)
            .bind(target_id)
            .bind(&stamp)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
    }

    // Delete absorbed subject (cascades its item_subjects and subject_vectors).
    sqlx::query("DELETE FROM subjects WHERE id = ?")
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    let desc = new_description
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .unwrap_or(&target.description);
    let next_status = if target.status == "established" || source.status == "established" {
        "established"
    } else {
        target.status.as_str()
    };
    sqlx::query("UPDATE subjects SET description = ?, status = ?, updated_at = ? WHERE id = ?")
        .bind(desc)
        .bind(next_status)
        .bind(&stamp)
        .bind(target_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    tx.commit().await.map_err(|e| e.to_string())?;
    maybe_promote(pool, target_id).await?;

    Ok(MergeUndoPayload {
        absorbed: source,
        absorbed_aliases: source_aliases,
        absorbed_memberships,
        survivor_id: target.id,
        survivor_prev_description: target.description,
        survivor_prev_status: target.status,
        overwritten_survivor_memberships,
        inserted_on_survivor,
    })
}

// ------------------------------------------------------------------ vectors

pub async fn store_vector(
    pool: &SqlitePool,
    subject_id: &str,
    model: &str,
    vector: &[f32],
) -> Result<(), String> {
    let blob: Vec<u8> = vector.iter().flat_map(|f| f.to_le_bytes()).collect();
    sqlx::query(
        "INSERT INTO subject_vectors (subject_id, model, dims, vector) VALUES (?, ?, ?, ?)
         ON CONFLICT(subject_id, model) DO UPDATE SET dims = excluded.dims, vector = excluded.vector",
    )
    .bind(subject_id)
    .bind(model)
    .bind(vector.len() as i64)
    .bind(&blob)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn vectors_for_model(
    pool: &SqlitePool,
    model: &str,
) -> Result<Vec<(String, Vec<f32>)>, String> {
    let rows = sqlx::query_as::<_, (String, Vec<u8>)>(
        "SELECT subject_id, vector FROM subject_vectors WHERE model = ?",
    )
    .bind(model)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, blob)| (id, vectors::bytes_to_vec(&blob)))
        .collect())
}

pub async fn subjects_missing_vectors(
    pool: &SqlitePool,
    model: &str,
    limit: usize,
) -> Result<Vec<(String, String)>, String> {
    let rows = sqlx::query_as::<_, (String, String, String)>(
        "SELECT s.id, s.name, s.description FROM subjects s
         WHERE NOT EXISTS (
             SELECT 1 FROM subject_vectors v WHERE v.subject_id = s.id AND v.model = ?
         )
         ORDER BY s.updated_at DESC LIMIT ?",
    )
    .bind(model)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, name, desc)| {
            let text = if desc.trim().is_empty() {
                name
            } else {
                format!("{name}: {desc}")
            };
            (id, text)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[tokio::test]
    async fn rename_leaves_alias_and_prevents_duplicate_recreation() {
        let pool = test_pool().await;
        let subj = create_or_get(&pool, "ML", "Machine learning", "established", "user")
            .await
            .unwrap();
        let renamed = rename(&pool, &subj.id, "Machine learning").await.unwrap();
        assert_eq!(renamed.name, "Machine learning");
        assert_eq!(aliases_for(&pool, &subj.id).await.unwrap(), vec!["ML"]);

        let found = find_by_name_or_alias(&pool, "ml").await.unwrap().unwrap();
        assert_eq!(found.id, subj.id);
    }

    #[tokio::test]
    async fn merge_moves_memberships_and_aliases_atomically() {
        let pool = test_pool().await;
        let a = create_or_get(&pool, "ML", "Machine learning", "provisional", "model")
            .await
            .unwrap();
        let b = create_or_get(&pool, "Machine learning", "", "established", "user")
            .await
            .unwrap();
        let note = crate::db::notes::create_note(&pool, None, "Test")
            .await
            .unwrap();
        crate::db::taxonomy::add_subject(
            &pool,
            "note",
            &note.id,
            &a.id,
            true,
            "user",
            1.0,
            "added",
        )
        .await
        .unwrap();

        let undo = merge(&pool, &a.id, &b.id, Some("ML and AI")).await.unwrap();
        assert_eq!(undo.absorbed.id, a.id);
        assert!(get(&pool, &a.id).await.is_err());
        let aliases = aliases_for(&pool, &b.id).await.unwrap();
        assert!(aliases.contains(&"ML".to_string()));
        let tax = crate::db::taxonomy::get_item_taxonomy(&pool, "note", &note.id)
            .await
            .unwrap();
        assert_eq!(tax.subjects.len(), 1);
        assert_eq!(tax.subjects[0].subject_id, b.id);
        assert_eq!(tax.subjects[0].set_by, "user");
        assert!(tax.subjects[0].is_primary);
    }
}
