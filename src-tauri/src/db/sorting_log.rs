//! Unified sorting & upkeep log with 7-day (plus single-most-recent) undo,
//! and local sorting health metrics.

use std::collections::HashSet;

use chrono::{DateTime, Duration, Local, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::{new_id, notes, now, subjects, GENERAL, VAULT};

#[derive(Debug, Clone, Serialize)]
pub struct SortingLogEntry {
    pub id: String,
    pub batch_id: Option<String>,
    pub kind: String,
    pub item_kind: Option<String>,
    pub item_id: Option<String>,
    pub summary: String,
    pub created_at: String,
    pub undone_at: Option<String>,
    pub is_undoable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubjectAssignmentSnapshot {
    pub subject_id: String,
    pub subject_name: String,
    pub is_primary: bool,
    pub set_by: String,
    pub confidence: f32,
    pub reason: String,
    pub confirmed_at: Option<String>,
    pub assigned_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassificationSnapshot {
    pub genre_id: String,
    pub schema_type: String,
    pub main_entity_type: Option<String>,
    pub set_by: String,
    pub confidence: f32,
    pub reason: String,
    pub confirmed_at: Option<String>,
    pub needs_look: bool,
    pub needs_look_reason: Option<String>,
    pub sorted_word_count: i64,
    pub sorted_fingerprint: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemUndoPayload {
    pub item_kind: String,
    pub item_id: String,
    pub prev_classification: Option<ClassificationSnapshot>,
    pub prev_subjects: Vec<SubjectAssignmentSnapshot>,
    pub created_subject_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderMoveSnapshot {
    pub item_kind: String,
    pub item_id: String,
    pub from_folder_id: String,
    pub from_placed_by: Option<String>,
    pub to_folder_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderOpUndoPayload {
    pub created_folder_ids: Vec<String>,
    pub moves: Vec<FolderMoveSnapshot>,
    pub renames: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_rule_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UndoPayload {
    ItemSort(ItemUndoPayload),
    MergeSubject(subjects::MergeUndoPayload),
    SplitSubject {
        parent_subject_id: String,
        created_subject_ids: Vec<String>,
        restored_memberships: Vec<subjects::MergeItemSnapshot>,
    },
    FolderOp(FolderOpUndoPayload),
}

pub async fn record(
    pool: &SqlitePool,
    batch_id: Option<&str>,
    kind: &str,
    item_kind: Option<&str>,
    item_id: Option<&str>,
    summary: &str,
    payload: &UndoPayload,
) -> Result<String, String> {
    let id = new_id("slog");
    let json = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO sorting_log
         (id, batch_id, kind, item_kind, item_id, summary, undo_payload, created_at, undone_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, NULL)",
    )
    .bind(&id)
    .bind(batch_id)
    .bind(kind)
    .bind(item_kind)
    .bind(item_id)
    .bind(summary)
    .bind(json)
    .bind(now())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(id)
}

/// Undo covers everything from the past 7 days; if nothing happened in that
/// time, only the single most recent un-undone entry can be undone.
fn compute_is_undoable(
    id: &str,
    created_at: &str,
    undone_at: Option<&str>,
    newest_active_id: Option<&str>,
    reference_now: DateTime<Utc>,
) -> bool {
    if undone_at.is_some() {
        return false;
    }
    if newest_active_id == Some(id) {
        return true;
    }
    let Ok(parsed) = DateTime::parse_from_rfc3339(created_at) else {
        return false;
    };
    reference_now.signed_duration_since(parsed.with_timezone(&Utc)) <= Duration::days(7)
}

pub async fn list(pool: &SqlitePool, limit: i64) -> Result<Vec<SortingLogEntry>, String> {
    list_at(pool, limit, Utc::now()).await
}

pub async fn list_at(
    pool: &SqlitePool,
    limit: i64,
    reference_now: DateTime<Utc>,
) -> Result<Vec<SortingLogEntry>, String> {
    let rows = sqlx::query_as::<
        _,
        (
            String,
            Option<String>,
            String,
            Option<String>,
            Option<String>,
            String,
            String,
            Option<String>,
        ),
    >(
        "SELECT id, batch_id, kind, item_kind, item_id, summary, created_at, undone_at
         FROM sorting_log
         ORDER BY created_at DESC, rowid DESC
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let newest_active: Option<String> = sqlx::query_scalar(
        "SELECT id FROM sorting_log WHERE undone_at IS NULL
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let is_undoable = compute_is_undoable(
                &r.0,
                &r.6,
                r.7.as_deref(),
                newest_active.as_deref(),
                reference_now,
            );
            SortingLogEntry {
                id: r.0,
                batch_id: r.1,
                kind: r.2,
                item_kind: r.3,
                item_id: r.4,
                summary: r.5,
                created_at: r.6,
                undone_at: r.7,
                is_undoable,
            }
        })
        .collect())
}

pub async fn undo_entry(pool: &SqlitePool, entry_id: &str) -> Result<(), String> {
    undo_entry_at(pool, entry_id, Utc::now()).await
}

pub async fn undo_entry_at(
    pool: &SqlitePool,
    entry_id: &str,
    reference_now: DateTime<Utc>,
) -> Result<(), String> {
    let row = sqlx::query_as::<_, (String, String, String, Option<String>)>(
        "SELECT kind, undo_payload, created_at, undone_at FROM sorting_log WHERE id = ?",
    )
    .bind(entry_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "That log entry does not exist".to_string())?;

    let newest_active: Option<String> = sqlx::query_scalar(
        "SELECT id FROM sorting_log WHERE undone_at IS NULL
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;

    if !compute_is_undoable(
        entry_id,
        &row.2,
        row.3.as_deref(),
        newest_active.as_deref(),
        reference_now,
    ) {
        return Err("This entry can no longer be undone".to_string());
    }

    let payload: UndoPayload =
        serde_json::from_str(&row.1).map_err(|e| format!("Corrupt undo data: {e}"))?;
    apply_undo_payload(pool, &payload, &row.2).await?;

    sqlx::query("UPDATE sorting_log SET undone_at = ? WHERE id = ?")
        .bind(now())
        .bind(entry_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

    if matches!(payload, UndoPayload::MergeSubject(_)) {
        let _ = record_metric(pool, "merge_undone", None, "{}").await;
    } else if matches!(payload, UndoPayload::SplitSubject { .. }) {
        let _ = record_metric(pool, "split_undone", None, "{}").await;
    }
    Ok(())
}

pub async fn undo_batch(pool: &SqlitePool, batch_id: &str) -> Result<usize, String> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM sorting_log WHERE batch_id = ? AND undone_at IS NULL
         ORDER BY created_at DESC, rowid DESC",
    )
    .bind(batch_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut count = 0usize;
    for id in ids {
        if undo_entry(pool, &id).await.is_ok() {
            count += 1;
        }
    }
    Ok(count)
}

pub async fn undo_today(pool: &SqlitePool) -> Result<usize, String> {
    let local_midnight = Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .expect("00:00:00 is always valid");
    let start_utc = match Local.from_local_datetime(&local_midnight) {
        chrono::LocalResult::Single(dt) => dt.with_timezone(&Utc),
        chrono::LocalResult::Ambiguous(dt, _) => dt.with_timezone(&Utc),
        chrono::LocalResult::None => Utc::now() - Duration::hours(24),
    }
    .to_rfc3339();
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM sorting_log
         WHERE undone_at IS NULL AND created_at >= ?
           AND kind IN (
               'sort', 'auto_sort', 'resort', 'manual_resort', 'migration',
               'folder_gather', 'merge_subject', 'split_subject', 'folder_rule'
           )
         ORDER BY created_at DESC, rowid DESC",
    )
    .bind(start_utc)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut count = 0usize;
    for id in ids {
        if undo_entry(pool, &id).await.is_ok() {
            count += 1;
        }
    }
    Ok(count)
}

async fn apply_undo_payload(
    pool: &SqlitePool,
    payload: &UndoPayload,
    entry_created_at: &str,
) -> Result<(), String> {
    match payload {
        UndoPayload::ItemSort(p) => {
            let mut tx = pool
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(|e| e.to_string())?;
            // Verify the item still exists and is not in the vault.
            let folder_id: Option<String> = if p.item_kind == "note" {
                sqlx::query_scalar("SELECT folder_id FROM notes WHERE id = ?")
                    .bind(&p.item_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?
            } else {
                sqlx::query_scalar("SELECT folder_id FROM sources WHERE id = ?")
                    .bind(&p.item_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?
            };
            let Some(fid) = folder_id else {
                // Item was deleted; never recreate orphan taxonomy rows.
                tx.commit().await.map_err(|e| e.to_string())?;
                return Ok(());
            };
            if fid == VAULT {
                return Err("That item is in the vault now".to_string());
            }

            // Preserve a newer user-locked genre classification.
            let current_cls = sqlx::query_as::<_, (String, String)>(
                "SELECT set_by, updated_at FROM item_classifications
                 WHERE item_kind = ? AND item_id = ?",
            )
            .bind(&p.item_kind)
            .bind(&p.item_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            let preserve_user_cls = current_cls
                .as_ref()
                .is_some_and(|(by, ts)| by == "user" && ts.as_str() > entry_created_at);

            if !preserve_user_cls {
                sqlx::query("DELETE FROM item_classifications WHERE item_kind = ? AND item_id = ?")
                    .bind(&p.item_kind)
                    .bind(&p.item_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(prev) = &p.prev_classification {
                    sqlx::query(
                        "INSERT INTO item_classifications
                         (item_kind, item_id, genre_id, schema_type, main_entity_type, set_by, confidence,
                          reason, confirmed_at, needs_look, needs_look_reason, sorted_word_count,
                          sorted_fingerprint, updated_at)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(&p.item_kind)
                    .bind(&p.item_id)
                    .bind(&prev.genre_id)
                    .bind(&prev.schema_type)
                    .bind(&prev.main_entity_type)
                    .bind(&prev.set_by)
                    .bind(prev.confidence as f64)
                    .bind(&prev.reason)
                    .bind(&prev.confirmed_at)
                    .bind(i64::from(prev.needs_look))
                    .bind(&prev.needs_look_reason)
                    .bind(prev.sorted_word_count)
                    .bind(&prev.sorted_fingerprint)
                    .bind(&prev.updated_at)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
                }
            }

            // Preserve user-locked subject assignments made after this log entry.
            let preserved_rows = sqlx::query_as::<_, (String, i64)>(
                "SELECT subject_id, is_primary FROM item_subjects
                 WHERE item_kind = ? AND item_id = ? AND set_by = 'user' AND assigned_at > ?",
            )
            .bind(&p.item_kind)
            .bind(&p.item_id)
            .bind(entry_created_at)
            .fetch_all(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            let preserved_has_primary = preserved_rows.iter().any(|(_, pri)| *pri != 0);
            let preserved_ids: HashSet<String> =
                preserved_rows.into_iter().map(|(sid, _)| sid).collect();

            sqlx::query(
                "DELETE FROM item_subjects
                 WHERE item_kind = ? AND item_id = ?
                   AND NOT (set_by = 'user' AND assigned_at > ?)",
            )
            .bind(&p.item_kind)
            .bind(&p.item_id)
            .bind(entry_created_at)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            for s in &p.prev_subjects {
                if preserved_ids.contains(&s.subject_id) {
                    continue;
                }
                // Only re-insert if the subject still exists.
                let exists: Option<String> =
                    sqlx::query_scalar("SELECT id FROM subjects WHERE id = ?")
                        .bind(&s.subject_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                if exists.is_some() {
                    let is_pri = s.is_primary && !preserved_has_primary;
                    sqlx::query(
                        "INSERT INTO item_subjects
                         (item_kind, item_id, subject_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
                         ON CONFLICT DO NOTHING",
                    )
                    .bind(&p.item_kind)
                    .bind(&p.item_id)
                    .bind(&s.subject_id)
                    .bind(i64::from(is_pri))
                    .bind(&s.set_by)
                    .bind(s.confidence as f64)
                    .bind(&s.reason)
                    .bind(&s.confirmed_at)
                    .bind(&s.assigned_at)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
                }
            }
            for sid in &p.created_subject_ids {
                let in_use: i64 =
                    sqlx::query_scalar("SELECT COUNT(*) FROM item_subjects WHERE subject_id = ?")
                        .bind(sid)
                        .fetch_one(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                if in_use == 0 {
                    sqlx::query("DELETE FROM subjects WHERE id = ?")
                        .bind(sid)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
            tx.commit().await.map_err(|e| e.to_string())?;
        }
        UndoPayload::MergeSubject(m) => {
            let mut tx = pool
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(|e| e.to_string())?;
            // Recreate absorbed subject.
            sqlx::query(
                "INSERT INTO subjects (id, name, description, status, created_by, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO NOTHING",
            )
            .bind(&m.absorbed.id)
            .bind(&m.absorbed.name)
            .bind(&m.absorbed.description)
            .bind(&m.absorbed.status)
            .bind(&m.absorbed.created_by)
            .bind(&m.absorbed.created_at)
            .bind(&m.absorbed.updated_at)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;

            // Remove absorbed name & aliases from survivor, restore to absorbed.
            sqlx::query(
                "DELETE FROM subject_aliases WHERE subject_id = ? AND alias = ? COLLATE NOCASE",
            )
            .bind(&m.survivor_id)
            .bind(&m.absorbed.name)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            for alias in &m.absorbed_aliases {
                sqlx::query(
                    "DELETE FROM subject_aliases WHERE subject_id = ? AND alias = ? COLLATE NOCASE",
                )
                .bind(&m.survivor_id)
                .bind(alias)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                sqlx::query(
                    "INSERT INTO subject_aliases (alias, subject_id, created_at) VALUES (?, ?, ?)
                     ON CONFLICT(alias) DO NOTHING",
                )
                .bind(alias)
                .bind(&m.absorbed.id)
                .bind(now())
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            }

            for (kind, id) in &m.inserted_on_survivor {
                sqlx::query(
                    "DELETE FROM item_subjects WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
                )
                .bind(kind)
                .bind(id)
                .bind(&m.survivor_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            }
            for ov in &m.overwritten_survivor_memberships {
                sqlx::query(
                    "UPDATE item_subjects SET is_primary = ?, set_by = ?, confirmed_at = ?
                     WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
                )
                .bind(i64::from(ov.is_primary))
                .bind(&ov.set_by)
                .bind(&ov.confirmed_at)
                .bind(&ov.item_kind)
                .bind(&ov.item_id)
                .bind(&m.survivor_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            }
            for mem in &m.absorbed_memberships {
                let in_vault = if mem.item_kind == "note" {
                    sqlx::query_scalar::<_, String>("SELECT folder_id FROM notes WHERE id = ?")
                        .bind(&mem.item_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?
                        .as_deref()
                        == Some(VAULT)
                } else {
                    false
                };
                if in_vault {
                    continue;
                }
                sqlx::query(
                    "INSERT INTO item_subjects
                     (item_kind, item_id, subject_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT DO NOTHING",
                )
                .bind(&mem.item_kind)
                .bind(&mem.item_id)
                .bind(&m.absorbed.id)
                .bind(i64::from(mem.is_primary))
                .bind(&mem.set_by)
                .bind(mem.confidence as f64)
                .bind(&mem.reason)
                .bind(&mem.confirmed_at)
                .bind(&mem.assigned_at)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            }

            sqlx::query("UPDATE subjects SET description = ?, status = ? WHERE id = ?")
                .bind(&m.survivor_prev_description)
                .bind(&m.survivor_prev_status)
                .bind(&m.survivor_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;

            let (a, b) = if m.absorbed.id < m.survivor_id {
                (&m.absorbed.id, &m.survivor_id)
            } else {
                (&m.survivor_id, &m.absorbed.id)
            };
            sqlx::query(
                "INSERT INTO rejected_merges (subject_a, subject_b, at) VALUES (?, ?, ?)
                 ON CONFLICT DO UPDATE SET at = excluded.at",
            )
            .bind(a)
            .bind(b)
            .bind(now())
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;

            tx.commit().await.map_err(|e| e.to_string())?;
        }
        UndoPayload::SplitSubject {
            parent_subject_id,
            created_subject_ids,
            restored_memberships,
        } => {
            let mut tx = pool
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(|e| e.to_string())?;
            for sid in created_subject_ids {
                sqlx::query("DELETE FROM subjects WHERE id = ?")
                    .bind(sid)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            for mem in restored_memberships {
                let folder_id: Option<String> = if mem.item_kind == "note" {
                    sqlx::query_scalar("SELECT folder_id FROM notes WHERE id = ?")
                        .bind(&mem.item_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?
                } else {
                    sqlx::query_scalar("SELECT folder_id FROM sources WHERE id = ?")
                        .bind(&mem.item_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?
                };
                if folder_id.is_none() || folder_id.as_deref() == Some(VAULT) {
                    continue;
                }
                sqlx::query(
                    "INSERT INTO item_subjects
                     (item_kind, item_id, subject_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT DO NOTHING",
                )
                .bind(&mem.item_kind)
                .bind(&mem.item_id)
                .bind(parent_subject_id)
                .bind(i64::from(mem.is_primary))
                .bind(&mem.set_by)
                .bind(mem.confidence as f64)
                .bind(&mem.reason)
                .bind(&mem.confirmed_at)
                .bind(&mem.assigned_at)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            }
            // Record a split rejection so upkeep does not re-split this subject.
            sqlx::query(
                "INSERT INTO rejected_merges (subject_a, subject_b, at) VALUES (?, ?, ?)
                 ON CONFLICT DO UPDATE SET at = excluded.at",
            )
            .bind(parent_subject_id)
            .bind(crate::sorting::upkeep::SPLIT_REJECT_SENTINEL)
            .bind(now())
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            tx.commit().await.map_err(|e| e.to_string())?;
        }
        UndoPayload::FolderOp(op) => {
            if let Some(ref rule_id) = op.created_rule_id {
                sqlx::query("DELETE FROM folder_rules WHERE id = ?")
                    .bind(rule_id)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            for (fid, old_name) in op.renames.iter().rev() {
                let _ = super::folders::rename(pool, fid, old_name).await;
            }
            for mv in op.moves.iter().rev() {
                if mv.item_kind == "note" {
                    if notes::in_vault(pool, &mv.item_id).await.unwrap_or(true) {
                        continue;
                    }
                    let placed = mv.from_placed_by.as_deref().unwrap_or("user");
                    sqlx::query("UPDATE notes SET folder_id = ?, placed_by = ? WHERE id = ? AND folder_id <> ?")
                        .bind(&mv.from_folder_id)
                        .bind(placed)
                        .bind(&mv.item_id)
                        .bind(VAULT)
                        .execute(pool)
                        .await
                        .map_err(|e| e.to_string())?;
                } else {
                    sqlx::query("UPDATE sources SET folder_id = ? WHERE id = ?")
                        .bind(&mv.from_folder_id)
                        .bind(&mv.item_id)
                        .execute(pool)
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
            for fid in op.created_folder_ids.iter().rev() {
                // Only delete if empty (or move leftovers to General via folders::delete).
                if fid != GENERAL && fid != VAULT {
                    let _ = super::folders::delete(pool, fid).await;
                }
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ metrics

#[derive(Debug, Clone, Serialize)]
pub struct SortingMetricsSummary {
    pub total_sorted: i64,
    pub needs_look_count: i64,
    pub total_subjects: i64,
    pub provisional_subjects: i64,
    pub corrections_30d: i64,
    pub sorts_30d: i64,
    pub merges_applied: i64,
    pub merges_undone: i64,
    pub splits_applied: i64,
    pub splits_undone: i64,
}

pub async fn record_metric(
    pool: &SqlitePool,
    event_kind: &str,
    item_id: Option<&str>,
    detail: &str,
) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO sorting_metrics (id, event_kind, item_id, detail, at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(new_id("smet"))
    .bind(event_kind)
    .bind(item_id)
    .bind(detail)
    .bind(now())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn metrics_summary(pool: &SqlitePool) -> Result<SortingMetricsSummary, String> {
    let total_sorted: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM item_classifications ic
         LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
         WHERE ic.item_kind <> 'note' OR (n.id IS NOT NULL AND n.folder_id <> ?)",
    )
    .bind(VAULT)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;

    let needs_look_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM item_classifications ic
         LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
         WHERE ic.needs_look = 1
           AND (ic.item_kind <> 'note' OR (n.id IS NOT NULL AND n.folder_id <> ?))",
    )
    .bind(VAULT)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;

    let total_subjects: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subjects")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    let provisional_subjects: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM subjects WHERE status = 'provisional'")
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())?;

    let cutoff = (Utc::now() - Duration::days(30)).to_rfc3339();
    let count_since = |kinds: &[&str]| {
        let pool = pool.clone();
        let cutoff = cutoff.clone();
        let kinds: Vec<String> = kinds.iter().map(|s| s.to_string()).collect();
        async move {
            let mut total = 0i64;
            for k in kinds {
                let n: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM sorting_metrics WHERE event_kind = ? AND at >= ?",
                )
                .bind(&k)
                .bind(&cutoff)
                .fetch_one(&pool)
                .await
                .map_err(|e| e.to_string())?;
                total += n;
            }
            Ok::<i64, String>(total)
        }
    };

    let corrections_30d = count_since(&["genre_corrected", "subject_removed"]).await?;
    let sorts_30d = count_since(&["sorted"]).await?;
    let count_all = |k: &'static str| async move {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM sorting_metrics WHERE event_kind = ?")
            .bind(k)
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())
    };

    Ok(SortingMetricsSummary {
        total_sorted,
        needs_look_count,
        total_subjects,
        provisional_subjects,
        corrections_30d,
        sorts_30d,
        merges_applied: count_all("merge_applied").await?,
        merges_undone: count_all("merge_undone").await?,
        splits_applied: count_all("split_applied").await?,
        splits_undone: count_all("split_undone").await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool};

    #[tokio::test]
    async fn seven_day_undo_policy_allows_recent_or_single_newest_entry() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "N").await.unwrap();
        let old_ts_1 = (Utc::now() - Duration::days(20)).to_rfc3339();
        let old_ts_2 = (Utc::now() - Duration::days(10)).to_rfc3339();
        let payload = serde_json::to_string(&UndoPayload::ItemSort(ItemUndoPayload {
            item_kind: "note".into(),
            item_id: note.id.clone(),
            prev_classification: None,
            prev_subjects: vec![],
            created_subject_ids: vec![],
        }))
        .unwrap();

        for (id, ts) in [("slog_old1", &old_ts_1), ("slog_old2", &old_ts_2)] {
            sqlx::query(
                "INSERT INTO sorting_log (id, kind, item_kind, item_id, summary, undo_payload, created_at)
                 VALUES (?, 'sort', 'note', ?, 'Sorted', ?, ?)",
            )
            .bind(id)
            .bind(&note.id)
            .bind(&payload)
            .bind(ts)
            .execute(&pool)
            .await
            .unwrap();
        }

        let entries = list(&pool, 10).await.unwrap();
        assert_eq!(entries.len(), 2);
        // Newest (>7d) IS undoable; older (>7d) is NOT.
        assert_eq!(entries[0].id, "slog_old2");
        assert!(entries[0].is_undoable);
        assert_eq!(entries[1].id, "slog_old1");
        assert!(!entries[1].is_undoable);
        assert!(undo_entry(&pool, "slog_old1").await.is_err());

        // Add a fresh entry within 7 days: both recent ones would be undoable,
        // and the >7d one is no longer newest so it is not undoable.
        record(
            &pool,
            None,
            "sort",
            Some("note"),
            Some(&note.id),
            "Fresh",
            &UndoPayload::ItemSort(ItemUndoPayload {
                item_kind: "note".into(),
                item_id: note.id.clone(),
                prev_classification: None,
                prev_subjects: vec![],
                created_subject_ids: vec![],
            }),
        )
        .await
        .unwrap();
        let entries = list(&pool, 10).await.unwrap();
        assert!(entries[0].is_undoable);
        assert!(!entries[1].is_undoable);
    }

    #[tokio::test]
    async fn item_sort_undo_skips_deleted_note_and_preserves_newer_user_lock() {
        let pool = test_pool().await;
        let n_del = notes::create_note(&pool, Some(GENERAL), "Gone")
            .await
            .unwrap();
        let del_entry = record(
            &pool,
            None,
            "auto_sort",
            Some("note"),
            Some(&n_del.id),
            "Sorted",
            &UndoPayload::ItemSort(ItemUndoPayload {
                item_kind: "note".into(),
                item_id: n_del.id.clone(),
                prev_classification: Some(ClassificationSnapshot {
                    genre_id: "note".into(),
                    schema_type: "NoteDigitalDocument".into(),
                    main_entity_type: None,
                    set_by: "model:test".into(),
                    confidence: 0.8,
                    reason: "old".into(),
                    confirmed_at: None,
                    needs_look: false,
                    needs_look_reason: None,
                    sorted_word_count: 60,
                    sorted_fingerprint: "fp".into(),
                    updated_at: now(),
                }),
                prev_subjects: vec![],
                created_subject_ids: vec![],
            }),
        )
        .await
        .unwrap();
        notes::delete(&pool, &n_del.id).await.unwrap();
        undo_entry(&pool, &del_entry).await.unwrap();
        assert!(
            crate::db::taxonomy::get_classification(&pool, "note", &n_del.id)
                .await
                .unwrap()
                .is_none()
        );

        // Newer user classification must not be clobbered by undoing an older auto-sort.
        let n_user = notes::create_note(&pool, Some(GENERAL), "Locked")
            .await
            .unwrap();
        let old_ts = (Utc::now() - Duration::minutes(10)).to_rfc3339();
        let payload = serde_json::to_string(&UndoPayload::ItemSort(ItemUndoPayload {
            item_kind: "note".into(),
            item_id: n_user.id.clone(),
            prev_classification: None,
            prev_subjects: vec![],
            created_subject_ids: vec![],
        }))
        .unwrap();
        sqlx::query(
            "INSERT INTO sorting_log (id, kind, item_kind, item_id, summary, undo_payload, created_at)
             VALUES ('slog_older', 'auto_sort', 'note', ?, 'Sorted', ?, ?)",
        )
        .bind(&n_user.id)
        .bind(&payload)
        .bind(&old_ts)
        .execute(&pool)
        .await
        .unwrap();

        crate::db::taxonomy::set_genre(
            &pool,
            "note",
            &n_user.id,
            "essay-or-article",
            None,
            None,
            "user",
            1.0,
            "user set",
            false,
            Some(80),
            Some("fp2"),
        )
        .await
        .unwrap();
        undo_entry(&pool, "slog_older").await.unwrap();
        let cls = crate::db::taxonomy::get_classification(&pool, "note", &n_user.id)
            .await
            .unwrap()
            .expect("user classification should be preserved");
        assert_eq!(cls.genre_id, "essay-or-article");
        assert_eq!(cls.set_by, "user");
    }

    #[tokio::test]
    async fn split_undo_skips_vault_notes_and_records_split_rejection() {
        let pool = test_pool().await;
        let parent = subjects::create_or_get(&pool, "Broad", "", "established", "user")
            .await
            .unwrap();
        let child = subjects::create_or_get(&pool, "Broad — Sub", "", "provisional", "model")
            .await
            .unwrap();
        let note = notes::create_note(&pool, Some(GENERAL), "SecretLater")
            .await
            .unwrap();
        notes::move_note(&pool, &note.id, VAULT).await.unwrap();

        let entry = record(
            &pool,
            None,
            "split_subject",
            None,
            None,
            "Split",
            &UndoPayload::SplitSubject {
                parent_subject_id: parent.id.clone(),
                created_subject_ids: vec![child.id.clone()],
                restored_memberships: vec![subjects::MergeItemSnapshot {
                    item_kind: "note".into(),
                    item_id: note.id.clone(),
                    is_primary: true,
                    set_by: "model:test".into(),
                    confidence: 0.8,
                    reason: "auto".into(),
                    confirmed_at: None,
                    assigned_at: now(),
                }],
            },
        )
        .await
        .unwrap();

        undo_entry(&pool, &entry).await.unwrap();
        assert!(
            crate::db::taxonomy::get_item_subjects(&pool, "note", &note.id)
                .await
                .unwrap()
                .is_empty()
        );
        let rej: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM rejected_merges WHERE subject_a = ? AND subject_b = ?",
        )
        .bind(&parent.id)
        .bind(crate::sorting::upkeep::SPLIT_REJECT_SENTINEL)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(rej, 1);
    }
}
