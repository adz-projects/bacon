//! Library migration: preview + background pass converting legacy user tags
//! (excluding `author_context_tag` and genre words), optional folder genre hints,
//! and AI sorting for existing unclassified items — all grouped under a single
//! `batch_id` so one-click undo reverts the entire migration cleanly.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

use crate::db::sorting_log::{
    ClassificationSnapshot, ItemUndoPayload, SubjectAssignmentSnapshot, UndoPayload,
};
use crate::db::{folders, new_id, sorting_log, sources, subjects, taxonomy, VAULT};

use super::{sort_item, SortError, SortOutcome, MIN_AUTO_SORT_WORDS};

static CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn cancel_migration() {
    CANCEL_REQUESTED.store(true, Ordering::SeqCst);
}

#[derive(Debug, Clone, Serialize)]
pub struct LegacyTagSummary {
    pub id: String,
    pub name: String,
    pub item_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TagMergeSuggestion {
    pub from_tag_id: String,
    pub from_name: String,
    pub into_tag_id: String,
    pub into_name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderHintPreview {
    pub folder_id: String,
    pub folder_name: String,
    pub genre_id: String,
    pub genre_name: String,
    pub unclassified_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MigrationPreview {
    pub unclassified_notes: i64,
    pub unclassified_sources: i64,
    pub total_unclassified_eligible: i64,
    pub legacy_tags: Vec<LegacyTagSummary>,
    pub duplicate_tag_merges: Vec<TagMergeSuggestion>,
    pub folder_hints: Vec<FolderHintPreview>,
    pub author_context_tag: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MigrationOptions {
    pub convert_tags: bool,
    pub approved_tag_merges: Vec<(String, String)>,
    pub use_folder_hints: bool,
    pub run_ai_sort: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MigrationSummary {
    pub batch_id: String,
    pub tags_converted: usize,
    pub folder_hints_applied: usize,
    pub items_sorted: usize,
    pub needs_look: usize,
    pub cancelled: bool,
}

fn normalized_stem(raw: &str) -> String {
    let clean: String = raw
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    if clean.len() > 4 && clean.ends_with("ies") {
        format!("{}y", &clean[..clean.len() - 3])
    } else if clean.len() > 4 && clean.ends_with("es") {
        clean[..clean.len() - 2].to_string()
    } else if clean.len() > 3 && clean.ends_with('s') {
        clean[..clean.len() - 1].to_string()
    } else {
        clean
    }
}

fn is_style_tag(name: &str, author_context_tag: &str) -> bool {
    let style = author_context_tag.trim();
    !style.is_empty() && name.trim().eq_ignore_ascii_case(style)
}

/// Inspect the library (never Vault items) for unclassified documents, legacy
/// tags (excluding `author_context_tag`), duplicate tag pairs, and folder hints.
pub async fn migration_preview(
    pool: &SqlitePool,
    author_context_tag: &str,
) -> Result<MigrationPreview, String> {
    let note_bodies = sqlx::query_as::<_, (String, String)>(
        "SELECT n.title, n.body_md FROM notes n
         WHERE n.folder_id <> ?
           AND n.id <> COALESCE((SELECT value FROM app_state WHERE key = 'style_sheet_note_id'), '')
           AND NOT EXISTS (
               SELECT 1 FROM item_classifications ic
               WHERE ic.item_kind = 'note' AND ic.item_id = n.id
           )",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let unclassified_notes = note_bodies.len() as i64;
    let mut eligible = note_bodies
        .into_iter()
        .filter(|(t, b)| super::count_words(&format!("{t} {b}")) >= MIN_AUTO_SORT_WORDS)
        .count() as i64;

    let src_ids: Vec<String> = sqlx::query_scalar(
        "SELECT s.id FROM sources s
         WHERE s.folder_id <> ?
           AND NOT EXISTS (
               SELECT 1 FROM item_classifications ic
               WHERE ic.item_kind = 'source' AND ic.item_id = s.id
           )",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let unclassified_sources = src_ids.len() as i64;
    for sid in src_ids {
        if let Ok(txt) = sources::text(pool, &sid).await {
            if super::count_words(&txt) >= MIN_AUTO_SORT_WORDS {
                eligible += 1;
            }
        }
    }

    // Legacy tags with non-vault usage counts (excluding `author_context_tag` and genre words).
    let tag_rows = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT t.id, t.name,
                (SELECT COUNT(*) FROM note_tags nt JOIN notes n ON n.id = nt.note_id
                 WHERE nt.tag_id = t.id AND n.folder_id <> ?)
                +
                (SELECT COUNT(*) FROM source_tags st JOIN sources s ON s.id = st.source_id
                 WHERE st.tag_id = t.id AND s.folder_id <> ?)
         FROM tags t
         ORDER BY 3 DESC, t.name COLLATE NOCASE",
    )
    .bind(VAULT)
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut legacy_tags = Vec::new();
    let mut by_stem: HashMap<String, Vec<LegacyTagSummary>> = HashMap::new();
    for (id, name, count) in tag_rows {
        if count <= 0
            || is_style_tag(&name, author_context_tag)
            || bacon_taxonomy::metadata::is_genre_word(&name)
        {
            continue;
        }
        let summary = LegacyTagSummary {
            id,
            name: name.clone(),
            item_count: count,
        };
        by_stem
            .entry(normalized_stem(&name))
            .or_default()
            .push(summary.clone());
        legacy_tags.push(summary);
    }

    let mut duplicate_tag_merges = Vec::new();
    for group in by_stem.into_values() {
        if group.len() < 2 {
            continue;
        }
        let target = &group[0];
        for dup in &group[1..] {
            duplicate_tag_merges.push(TagMergeSuggestion {
                from_tag_id: dup.id.clone(),
                from_name: dup.name.clone(),
                into_tag_id: target.id.clone(),
                into_name: target.name.clone(),
            });
        }
    }

    let mut folder_hints = Vec::new();
    for f in folders::list(pool).await? {
        if f.id == VAULT || f.id == crate::db::GENERAL {
            continue;
        }
        let Some(gid) = bacon_taxonomy::metadata::folder_genre_hint(&f.name) else {
            continue;
        };
        let n_unclass: i64 = sqlx::query_scalar(
            "SELECT
                (SELECT COUNT(*) FROM notes n WHERE n.folder_id = ?1
                 AND NOT EXISTS (SELECT 1 FROM item_classifications ic WHERE ic.item_kind = 'note' AND ic.item_id = n.id))
                +
                (SELECT COUNT(*) FROM sources s WHERE s.folder_id = ?1
                 AND NOT EXISTS (SELECT 1 FROM item_classifications ic WHERE ic.item_kind = 'source' AND ic.item_id = s.id))",
        )
        .bind(&f.id)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
        if n_unclass > 0 {
            let gname = bacon_taxonomy::find_genre(gid)
                .map(|g| g.name.to_string())
                .unwrap_or_else(|| gid.to_string());
            folder_hints.push(FolderHintPreview {
                folder_id: f.id,
                folder_name: f.name,
                genre_id: gid.to_string(),
                genre_name: gname,
                unclassified_count: n_unclass,
            });
        }
    }

    let style_clean = author_context_tag.trim();
    Ok(MigrationPreview {
        unclassified_notes,
        unclassified_sources,
        total_unclassified_eligible: eligible,
        legacy_tags,
        duplicate_tag_merges,
        folder_hints,
        author_context_tag: (!style_clean.is_empty()).then(|| style_clean.to_string()),
    })
}

async fn snapshot_item_undo(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
) -> Result<
    (
        Option<ClassificationSnapshot>,
        Vec<SubjectAssignmentSnapshot>,
    ),
    String,
> {
    let prev_cls = taxonomy::get_classification(pool, kind, id).await?;
    let prev_subjs = taxonomy::get_item_subjects(pool, kind, id).await?;
    Ok((
        prev_cls.map(|c| ClassificationSnapshot {
            genre_id: c.genre_id,
            schema_type: c.schema_type,
            main_entity_type: c.main_entity_type,
            set_by: c.set_by,
            confidence: c.confidence,
            reason: c.reason,
            confirmed_at: c.confirmed_at,
            needs_look: c.needs_look,
            needs_look_reason: c.needs_look_reason,
            sorted_word_count: c.sorted_word_count,
            sorted_fingerprint: c.sorted_fingerprint,
            updated_at: c.updated_at,
        }),
        prev_subjs
            .into_iter()
            .map(|s| SubjectAssignmentSnapshot {
                subject_id: s.subject_id,
                subject_name: s.name,
                is_primary: s.is_primary,
                set_by: s.set_by,
                confidence: s.confidence,
                reason: s.reason,
                confirmed_at: s.confirmed_at,
                assigned_at: s.assigned_at,
            })
            .collect(),
    ))
}

/// Migrate non-vault legacy tags and unclassified items under one shared
/// `batch_id` so one-click undo reverts the entire migration cleanly.
pub async fn run_migration(
    app: &AppHandle,
    pool: &SqlitePool,
    options: &MigrationOptions,
    author_context_tag: &str,
) -> Result<MigrationSummary, String> {
    CANCEL_REQUESTED.store(false, Ordering::SeqCst);
    let batch_id = new_id("mig");
    let mut tags_converted = 0usize;
    let mut folder_hints_applied = 0usize;
    let mut items_sorted = 0usize;
    let mut needs_look = 0usize;
    let mut cancelled = false;

    let emit_progress = |phase: &str, done: usize, total: usize, message: &str| {
        let _ = app.emit(
            "migration://progress",
            serde_json::json!({
                "phase": phase,
                "done": done,
                "total": total,
                "message": message,
            }),
        );
    };

    // 1. Convert non-style, non-genre legacy tags into subjects + item_subjects.
    if options.convert_tags {
        emit_progress("tags", 0, 1, "Converting existing tags into subjects…");
        let merge_map: HashMap<String, String> =
            options.approved_tag_merges.iter().cloned().collect();
        let preview = migration_preview(pool, author_context_tag).await?;
        let tag_by_id: HashMap<String, LegacyTagSummary> = preview
            .legacy_tags
            .into_iter()
            .map(|t| (t.id.clone(), t))
            .collect();

        // Map canonical tag id -> subject id
        let mut canonical_subj: HashMap<String, (String, bool)> = HashMap::new();
        for (tid, tag) in &tag_by_id {
            let target_tid = merge_map.get(tid).cloned().unwrap_or_else(|| tid.clone());
            let target_name = tag_by_id
                .get(&target_tid)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| tag.name.clone());
            if !canonical_subj.contains_key(&target_tid) {
                let existed = subjects::find_by_name_or_alias(pool, &target_name)
                    .await?
                    .is_some();
                let count = tag_by_id
                    .get(&target_tid)
                    .map(|t| t.item_count)
                    .unwrap_or(tag.item_count);
                let status = if count >= 2 {
                    "established"
                } else {
                    "provisional"
                };
                let subj =
                    subjects::create_or_get(pool, &target_name, "", status, "migration").await?;
                canonical_subj.insert(target_tid.clone(), (subj.id.clone(), !existed));
            }
            if let Some((sid, _)) = canonical_subj.get(&target_tid) {
                if target_tid != *tid {
                    let _ = subjects::add_alias(pool, sid, &tag.name).await;
                }
            }
        }

        // Attach to non-vault notes and sources (snapshotting before mutation).
        let mut created_recorded: HashSet<String> = HashSet::new();
        for tid in tag_by_id.keys() {
            let target_tid = merge_map.get(tid).unwrap_or(tid);
            let Some((sid, created_flag)) = canonical_subj.get(target_tid) else {
                continue;
            };
            let note_ids: Vec<String> = sqlx::query_scalar(
                "SELECT nt.note_id FROM note_tags nt JOIN notes n ON n.id = nt.note_id
                 WHERE nt.tag_id = ? AND n.folder_id <> ?",
            )
            .bind(tid)
            .bind(VAULT)
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
            let src_ids: Vec<String> = sqlx::query_scalar(
                "SELECT st.source_id FROM source_tags st JOIN sources s ON s.id = st.source_id
                 WHERE st.tag_id = ? AND s.folder_id <> ?",
            )
            .bind(tid)
            .bind(VAULT)
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;

            for (item_kind, item_ids) in [("note", note_ids), ("source", src_ids)] {
                for iid in item_ids {
                    let (prev_cls, prev_subjs) = snapshot_item_undo(pool, item_kind, &iid).await?;
                    if taxonomy::add_subject(
                        pool,
                        item_kind,
                        &iid,
                        sid,
                        prev_subjs.is_empty(),
                        "migration",
                        0.9,
                        "Migrated from existing tag.",
                    )
                    .await
                    .is_ok()
                    {
                        let _ = subjects::maybe_promote(pool, sid).await;
                        let mut created_ids = Vec::new();
                        if *created_flag && created_recorded.insert(sid.clone()) {
                            created_ids.push(sid.clone());
                        }
                        let payload = UndoPayload::ItemSort(ItemUndoPayload {
                            item_kind: item_kind.to_string(),
                            item_id: iid.clone(),
                            prev_classification: prev_cls,
                            prev_subjects: prev_subjs,
                            created_subject_ids: created_ids,
                        });
                        let _ = sorting_log::record(
                            pool,
                            Some(&batch_id),
                            "migration",
                            Some(item_kind),
                            Some(&iid),
                            "Migrated tag to subject",
                            &payload,
                        )
                        .await;
                    }
                }
            }
            tags_converted += 1;
        }
    }

    // 2. Opt-in folder genre hints (skipping Vault and General).
    if options.use_folder_hints && !CANCEL_REQUESTED.load(Ordering::SeqCst) {
        let preview = migration_preview(pool, author_context_tag).await?;
        for hint in preview.folder_hints {
            if CANCEL_REQUESTED.load(Ordering::SeqCst) {
                cancelled = true;
                break;
            }
            let note_ids: Vec<String> = sqlx::query_scalar(
                "SELECT n.id FROM notes n WHERE n.folder_id = ?
                 AND NOT EXISTS (SELECT 1 FROM item_classifications ic WHERE ic.item_kind = 'note' AND ic.item_id = n.id)",
            )
            .bind(&hint.folder_id)
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
            let src_ids: Vec<String> = sqlx::query_scalar(
                "SELECT s.id FROM sources s WHERE s.folder_id = ?
                 AND NOT EXISTS (SELECT 1 FROM item_classifications ic WHERE ic.item_kind = 'source' AND ic.item_id = s.id)",
            )
            .bind(&hint.folder_id)
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;

            for (item_kind, item_ids) in [("note", note_ids), ("source", src_ids)] {
                for iid in item_ids {
                    let (prev_cls, prev_subjs) = snapshot_item_undo(pool, item_kind, &iid).await?;
                    if taxonomy::set_genre(
                        pool,
                        item_kind,
                        &iid,
                        &hint.genre_id,
                        None,
                        None,
                        "migration",
                        0.60,
                        &format!("Hinted from folder “{}”.", hint.folder_name),
                        true,
                        None,
                        None,
                    )
                    .await
                    .is_ok()
                    {
                        let payload = UndoPayload::ItemSort(ItemUndoPayload {
                            item_kind: item_kind.to_string(),
                            item_id: iid.clone(),
                            prev_classification: prev_cls,
                            prev_subjects: prev_subjs,
                            created_subject_ids: Vec::new(),
                        });
                        let _ = sorting_log::record(
                            pool,
                            Some(&batch_id),
                            "migration",
                            Some(item_kind),
                            Some(&iid),
                            &format!("Applied folder genre hint ({})", hint.genre_name),
                            &payload,
                        )
                        .await;
                        folder_hints_applied += 1;
                    }
                }
            }
        }
    }

    // 3. Background AI sorting across remaining unclassified / unsort-fingerprinted items.
    if options.run_ai_sort && !cancelled && !CANCEL_REQUESTED.load(Ordering::SeqCst) {
        let mut queue: Vec<(String, String)> = Vec::new();
        let n_ids: Vec<String> = sqlx::query_scalar(
            "SELECT n.id FROM notes n
             WHERE n.folder_id <> ?
               AND NOT EXISTS (
                   SELECT 1 FROM item_classifications ic
                   WHERE ic.item_kind = 'note' AND ic.item_id = n.id AND ic.sorted_fingerprint <> ''
               )
             ORDER BY n.updated_at DESC",
        )
        .bind(VAULT)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
        for id in n_ids {
            queue.push(("note".to_string(), id));
        }

        let s_ids: Vec<String> = sqlx::query_scalar(
            "SELECT s.id FROM sources s
             WHERE s.folder_id <> ?
               AND NOT EXISTS (
                   SELECT 1 FROM item_classifications ic
                   WHERE ic.item_kind = 'source' AND ic.item_id = s.id AND ic.sorted_fingerprint <> ''
               )
             ORDER BY s.imported_at DESC",
        )
        .bind(VAULT)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
        for id in s_ids {
            queue.push(("source".to_string(), id));
        }

        let total = queue.len();
        for (idx, (kind, id)) in queue.into_iter().enumerate() {
            if CANCEL_REQUESTED.load(Ordering::SeqCst) {
                cancelled = true;
                break;
            }
            emit_progress(
                "sorting",
                idx,
                total,
                &format!("Sorting item {} of {total}…", idx + 1),
            );
            match sort_item(app, pool, &kind, &id, Some(&batch_id), "migration", false).await {
                Ok(SortOutcome::Sorted { needs_look: nl, .. }) => {
                    items_sorted += 1;
                    if nl {
                        needs_look += 1;
                    }
                }
                Ok(_) => {}
                Err(SortError::Offline(e)) => {
                    tracing::warn!("migration stopped (offline): {e}");
                    break;
                }
                Err(SortError::Failed(e)) => {
                    tracing::debug!("migration item skipped ({kind}:{id}): {e}");
                }
            }
        }
    }

    let summary = MigrationSummary {
        batch_id,
        tags_converted,
        folder_hints_applied,
        items_sorted,
        needs_look,
        cancelled,
    };
    let _ = app.emit("db://changed", ());
    let _ = app.emit("migration://done", &summary);
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, tags, test_pool, GENERAL};

    #[tokio::test]
    async fn preview_excludes_style_sample_tag_and_vault_items() {
        let pool = test_pool().await;
        let pub_note = notes::create_note(&pool, Some(GENERAL), "Public note")
            .await
            .unwrap();
        let body = vec!["topic"; 60].join(" ");
        notes::update(&pool, &pub_note.id, Some("Public note"), Some(&body))
            .await
            .unwrap();

        let style_tag = tags::create_tag(&pool, "My Writing").await.unwrap();
        let topic_tag = tags::create_tag(&pool, "Linear Algebra").await.unwrap();
        let dup_tag = tags::create_tag(&pool, "linear-algebras").await.unwrap();
        tags::set_note_tags(
            &pool,
            &pub_note.id,
            &[
                style_tag.id.clone(),
                topic_tag.id.clone(),
                dup_tag.id.clone(),
            ],
            "user",
        )
        .await
        .unwrap();

        // Vault note with its own secret tag must stay completely excluded.
        let v_note = notes::create_note(&pool, Some(VAULT), "Private")
            .await
            .unwrap();
        notes::update(&pool, &v_note.id, Some("Private"), Some(&body))
            .await
            .unwrap();
        let v_tag = tags::create_tag(&pool, "Secret Vault Tag").await.unwrap();
        tags::set_note_tags(&pool, &v_note.id, std::slice::from_ref(&v_tag.id), "user")
            .await
            .unwrap();

        let prev = migration_preview(&pool, "My Writing").await.unwrap();
        assert_eq!(prev.unclassified_notes, 1);
        assert_eq!(prev.total_unclassified_eligible, 1);
        let names: Vec<&str> = prev.legacy_tags.iter().map(|t| t.name.as_str()).collect();
        assert!(!names.contains(&"My Writing"));
        assert!(!names.contains(&"Secret Vault Tag"));
        assert!(names.contains(&"Linear Algebra"));
        assert_eq!(prev.duplicate_tag_merges.len(), 1);
    }

    #[tokio::test]
    async fn tag_conversion_and_batch_undo_work_cleanly() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, Some(GENERAL), "Research")
            .await
            .unwrap();
        let t1 = tags::create_tag(&pool, "Thermodynamics").await.unwrap();
        tags::set_note_tags(&pool, &note.id, &[t1.id], "user")
            .await
            .unwrap();

        // Simulate one migration batch entry adding a subject + created subject id.
        let batch_id = new_id("mig");
        let (prev_cls, prev_subjs) = snapshot_item_undo(&pool, "note", &note.id).await.unwrap();
        let subj = subjects::create_or_get(&pool, "Thermodynamics", "", "provisional", "migration")
            .await
            .unwrap();
        taxonomy::add_subject(
            &pool,
            "note",
            &note.id,
            &subj.id,
            true,
            "migration",
            0.9,
            "Migrated tag",
        )
        .await
        .unwrap();
        let payload = UndoPayload::ItemSort(ItemUndoPayload {
            item_kind: "note".to_string(),
            item_id: note.id.clone(),
            prev_classification: prev_cls,
            prev_subjects: prev_subjs,
            created_subject_ids: vec![subj.id.clone()],
        });
        sorting_log::record(
            &pool,
            Some(&batch_id),
            "migration",
            Some("note"),
            Some(&note.id),
            "Migrated tag",
            &payload,
        )
        .await
        .unwrap();

        assert_eq!(
            taxonomy::get_item_subjects(&pool, "note", &note.id)
                .await
                .unwrap()
                .len(),
            1
        );
        let undone = sorting_log::undo_batch(&pool, &batch_id).await.unwrap();
        assert_eq!(undone, 1);
        assert!(taxonomy::get_item_subjects(&pool, "note", &note.id)
            .await
            .unwrap()
            .is_empty());
        assert!(subjects::get(&pool, &subj.id).await.is_err());
    }
}
