//! Automatic 4-step Genre & Subject sorting pipeline.
//!
//! Hard invariants:
//! - Vault items are skipped before reading any text or metadata.
//! - Auto-sort requires >= 50 words; explicit Re-sort (`force = true`) runs on any non-empty item.
//! - `'user'`-locked genre and `'user'`-locked subjects are never overwritten or removed.
//! - Provisional status is strictly internal (precedent weight / promotion threshold 2) and
//!   is never collapsed or hidden in user views.

pub mod drift;
pub mod genre;
pub mod intrinsic;
pub mod migrate;
pub mod precedent;
pub mod upkeep;

use std::collections::HashSet;
use std::fmt;

use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};

use crate::bigtiny::chat;
use crate::db::sorting_log::{
    ClassificationSnapshot, ItemUndoPayload, SubjectAssignmentSnapshot, UndoPayload,
};
use crate::db::{notes, sorting_log, sources, taxonomy};
use crate::state::AppState;

pub const MIN_AUTO_SORT_WORDS: i64 = 50;
pub const GENRE_CONFIDENCE_THRESHOLD: f32 = 0.65;

#[derive(Debug, Clone)]
pub enum SortError {
    Offline(String),
    Failed(String),
}

impl fmt::Display for SortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SortError::Offline(m) | SortError::Failed(m) => f.write_str(m),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SortOutcome {
    SkippedVault,
    SkippedShort,
    Sorted {
        genre_id: String,
        subject_count: usize,
        needs_look: bool,
    },
}

#[derive(Debug, Clone)]
pub struct ItemContent {
    pub item_kind: String,
    pub item_id: String,
    pub title: String,
    pub text: String,
    pub word_count: i64,
    pub imported_meta: Option<crate::import::SourceImportedMeta>,
}

pub fn count_words(text: &str) -> i64 {
    text.split_whitespace().count() as i64
}

/// Deterministic content fingerprint (normalized length + top-term signature)
/// used so drift detection never re-sorts items merely because a model changed.
pub fn content_fingerprint(title: &str, text: &str) -> String {
    drift::fingerprint(title, text)
}

pub fn strip_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after) = trimmed.strip_prefix("```") {
        let body = after
            .strip_prefix("json")
            .or_else(|| after.strip_prefix("JSON"))
            .unwrap_or(after);
        if let Some(idx) = body.rfind("```") {
            return body[..idx].trim();
        }
    }
    trimmed
}

/// Load item text only after verifying the item is outside the Vault.
pub async fn load_item_content(
    pool: &SqlitePool,
    item_kind: &str,
    item_id: &str,
) -> Result<Option<ItemContent>, String> {
    match item_kind {
        "note" => {
            if notes::in_vault(pool, item_id).await? || notes::is_style_sheet(pool, item_id).await?
            {
                return Ok(None);
            }
            let note = notes::get(pool, item_id).await?;
            let wc = count_words(&format!("{} {}", note.title, note.body_md));
            Ok(Some(ItemContent {
                item_kind: "note".to_string(),
                item_id: note.id,
                title: note.title,
                text: note.body_md,
                word_count: wc,
                imported_meta: None,
            }))
        }
        "source" => {
            if sources::in_vault(pool, item_id).await? {
                return Ok(None);
            }
            let src = sources::get(pool, item_id).await?;
            let meta_raw = sources::get_imported_meta(pool, item_id).await?;
            let imported_meta = meta_raw
                .as_deref()
                .and_then(|s| serde_json::from_str::<crate::import::SourceImportedMeta>(s).ok());
            let body = sources::text(pool, item_id).await?;
            let wc = count_words(&format!("{} {}", src.title, body));
            Ok(Some(ItemContent {
                item_kind: "source".to_string(),
                item_id: src.id,
                title: src.title,
                text: body,
                word_count: wc,
                imported_meta,
            }))
        }
        other => Err(format!("Unknown item kind: {other}")),
    }
}

fn current_organize_label(app: &AppHandle) -> String {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
    cfg.ai_defaults
        .organize
        .model
        .as_ref()
        .map(|m| m.model.clone())
        .unwrap_or_else(|| "organize".to_string())
}

/// Run the full 4-step sorting pipeline for one note or source.
#[allow(clippy::too_many_arguments)]
pub async fn sort_item(
    app: &AppHandle,
    pool: &SqlitePool,
    item_kind: &str,
    item_id: &str,
    batch_id: Option<&str>,
    kind_label: &str,
    force: bool,
) -> Result<SortOutcome, SortError> {
    crate::crash_log::crumb!("sorting {item_kind} {item_id} ({kind_label})");
    // 1. Structural Vault exclusion + word-count guard.
    let Some(item) = load_item_content(pool, item_kind, item_id)
        .await
        .map_err(SortError::Failed)?
    else {
        return Ok(SortOutcome::SkippedVault);
    };

    if item.text.trim().is_empty() || (!force && item.word_count < MIN_AUTO_SORT_WORDS) {
        return Ok(SortOutcome::SkippedShort);
    }

    let model_label = current_organize_label(app);
    let fingerprint = content_fingerprint(&item.title, &item.text);

    // 2. Snapshot prior state for full Undo.
    let prev_cls = taxonomy::get_classification(pool, item_kind, item_id)
        .await
        .map_err(SortError::Failed)?;
    let prev_subjs = taxonomy::get_item_subjects(pool, item_kind, item_id)
        .await
        .map_err(SortError::Failed)?;

    let client = crate::bigtiny::client::ensure_client(app).map_err(SortError::Offline)?;
    let session_id = chat::create_session(&client, "bacon-sort")
        .await
        .map_err(SortError::Offline)?;

    let run_result = run_steps_with_session(
        app,
        &client,
        &session_id,
        pool,
        &item,
        &model_label,
        &fingerprint,
        prev_cls,
        prev_subjs,
        batch_id,
        kind_label,
    )
    .await;

    chat::delete_session(&client, &session_id).await;
    run_result
}

#[allow(clippy::too_many_arguments)]
async fn run_steps_with_session(
    app: &AppHandle,
    client: &crate::bigtiny::client::BigTinyClient,
    session_id: &str,
    pool: &SqlitePool,
    item: &ItemContent,
    model_label: &str,
    fingerprint: &str,
    prev_cls: Option<taxonomy::ItemClassification>,
    prev_subjs: Vec<taxonomy::ItemSubjectView>,
    batch_id: Option<&str>,
    kind_label: &str,
) -> Result<SortOutcome, SortError> {
    // Step 1: Decide genre unless user-locked.
    let genre_locked_by_user = prev_cls.as_ref().is_some_and(|c| c.set_by == "user");
    let genre_decision = if !genre_locked_by_user {
        Some(genre::classify_genre(app, client, session_id, item, model_label).await?)
    } else {
        None
    };

    // Preserve all `'user'`-locked subjects before selecting new model subjects.
    let user_subjects: Vec<&taxonomy::ItemSubjectView> =
        prev_subjs.iter().filter(|s| s.set_by == "user").collect();
    let user_ids: HashSet<String> = user_subjects.iter().map(|s| s.subject_id.clone()).collect();
    let slots_left = taxonomy::MAX_SUBJECTS_PER_ITEM.saturating_sub(user_subjects.len());

    // Step 2: Existing-subject matching + weighted precedent voting.
    let mut additions: Vec<(String, f32, String, bool)> = Vec::new();
    let mut created_subject_ids: Vec<String> = Vec::new();
    if slots_left > 0 {
        let candidates = precedent::gather_candidates(app, client, pool, item, &user_ids)
            .await
            .map_err(SortError::Failed)?;
        let matched =
            precedent::score_candidates(app, client, session_id, item, &candidates, slots_left)
                .await?;
        for m in matched {
            additions.push((m.subject_id, m.confidence, m.reason, false));
        }
    }

    // Step 3: Intrinsic proposals when no subjects exist yet on this item.
    if user_subjects.is_empty() && additions.is_empty() && slots_left > 0 {
        let proposed =
            intrinsic::propose_and_resolve(app, client, session_id, pool, item, slots_left).await?;
        for p in proposed {
            if p.newly_created {
                created_subject_ids.push(p.subject_id.clone());
            }
            additions.push((p.subject_id, p.confidence, p.reason, p.newly_created));
        }
    }

    // Commit all DB updates atomically in one transaction so a failure can
    // never leave removed subjects without writing their replacements.
    {
        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|e| SortError::Failed(e.to_string()))?;
        let stamp = crate::db::now();

        let (
            cls_genre_id,
            cls_schema,
            cls_entity,
            cls_set_by,
            cls_conf,
            cls_reason,
            cls_unsure,
            cls_confirmed,
        ) = if let Some(ref g) = genre_decision {
            let (genre, schema, entity) = bacon_taxonomy::normalize_classification(
                &g.genre_id,
                Some(&g.schema_type),
                g.main_entity_type.as_deref(),
            );
            let confirmed = if g.set_by == "user" {
                Some(stamp.clone())
            } else if prev_cls.as_ref().is_some_and(|e| e.genre_id == genre.id) {
                prev_cls.as_ref().and_then(|e| e.confirmed_at.clone())
            } else {
                None
            };
            (
                genre.id.to_string(),
                schema.to_string(),
                entity.map(str::to_string),
                g.set_by.clone(),
                g.confidence,
                g.reason.trim().to_string(),
                g.unsure,
                confirmed,
            )
        } else if let Some(ref existing) = prev_cls {
            (
                existing.genre_id.clone(),
                existing.schema_type.clone(),
                existing.main_entity_type.clone(),
                "user".to_string(),
                existing.confidence,
                existing.reason.clone(),
                false,
                existing
                    .confirmed_at
                    .clone()
                    .or_else(|| Some(stamp.clone())),
            )
        } else {
            (
                bacon_taxonomy::FALLBACK_GENRE_ID.to_string(),
                "Article".to_string(),
                None,
                format!("model:{model_label}"),
                0.5,
                String::new(),
                true,
                None,
            )
        };

        // Remove previous non-user subjects.
        sqlx::query(
            "DELETE FROM item_subjects
             WHERE item_kind = ? AND item_id = ? AND set_by <> 'user'",
        )
        .bind(&item.item_kind)
        .bind(&item.item_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| SortError::Failed(e.to_string()))?;

        // Insert new subjects (preserving user-locked subjects and enforcing the 4-subject cap).
        let user_has_primary = user_subjects.iter().any(|s| s.is_primary);
        let set_by_model = format!("model:{model_label}");
        for (idx, (sid, conf, reason, _)) in additions.iter().enumerate() {
            let make_primary = !user_has_primary && idx == 0;
            if make_primary {
                sqlx::query(
                    "UPDATE item_subjects SET is_primary = 0 WHERE item_kind = ? AND item_id = ?",
                )
                .bind(&item.item_kind)
                .bind(&item.item_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| SortError::Failed(e.to_string()))?;
            }
            sqlx::query(
                "INSERT INTO item_subjects
                 (item_kind, item_id, subject_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, NULL, ?)
                 ON CONFLICT(item_kind, item_id, subject_id) DO UPDATE SET
                   is_primary = CASE WHEN excluded.is_primary = 1 THEN 1 ELSE item_subjects.is_primary END",
            )
            .bind(&item.item_kind)
            .bind(&item.item_id)
            .bind(sid)
            .bind(i64::from(make_primary))
            .bind(&set_by_model)
            .bind(*conf as f64)
            .bind(reason.trim())
            .bind(&stamp)
            .execute(&mut *tx)
            .await
            .map_err(|e| SortError::Failed(e.to_string()))?;

            // Promote provisional subject if it now reaches threshold (2 items).
            sqlx::query(
                "UPDATE subjects SET status = 'established', updated_at = ?
                 WHERE id = ? AND status = 'provisional'
                   AND (SELECT COUNT(*) FROM item_subjects WHERE subject_id = ?) >= ?",
            )
            .bind(&stamp)
            .bind(sid)
            .bind(sid)
            .bind(2i64)
            .execute(&mut *tx)
            .await
            .map_err(|e| SortError::Failed(e.to_string()))?;
        }

        // Guarantee one primary subject when any exist.
        let subjs_now = sqlx::query_as::<_, (String, i64)>(
            "SELECT subject_id, is_primary FROM item_subjects
             WHERE item_kind = ? AND item_id = ?
             ORDER BY is_primary DESC, assigned_at ASC",
        )
        .bind(&item.item_kind)
        .bind(&item.item_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| SortError::Failed(e.to_string()))?;
        if !subjs_now.is_empty() && !subjs_now.iter().any(|(_, pri)| *pri != 0) {
            sqlx::query(
                "UPDATE item_subjects SET is_primary = 1
                 WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
            )
            .bind(&item.item_kind)
            .bind(&item.item_id)
            .bind(&subjs_now[0].0)
            .execute(&mut *tx)
            .await
            .map_err(|e| SortError::Failed(e.to_string()))?;
        }

        // Compute `needs_look` and upsert `item_classifications`.
        let eligible = item.word_count >= 50;
        let unsure_flag = cls_set_by != "user" && cls_unsure;
        let no_subjects = subjs_now.is_empty();
        let (needs_look_flag, needs_look_reason): (bool, Option<&str>) = if !eligible {
            (false, None)
        } else {
            match (unsure_flag, no_subjects) {
                (true, true) => (true, Some("both")),
                (true, false) => (true, Some("unsure_genre")),
                (false, true) => (true, Some("no_subject")),
                (false, false) => (false, None),
            }
        };

        sqlx::query(
            "INSERT INTO item_classifications
             (item_kind, item_id, genre_id, schema_type, main_entity_type, set_by, confidence, reason,
              confirmed_at, needs_look, needs_look_reason, sorted_word_count, sorted_fingerprint, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(item_kind, item_id) DO UPDATE SET
               genre_id = excluded.genre_id,
               schema_type = excluded.schema_type,
               main_entity_type = excluded.main_entity_type,
               set_by = excluded.set_by,
               confidence = excluded.confidence,
               reason = excluded.reason,
               confirmed_at = excluded.confirmed_at,
               needs_look = excluded.needs_look,
               needs_look_reason = excluded.needs_look_reason,
               sorted_word_count = excluded.sorted_word_count,
               sorted_fingerprint = excluded.sorted_fingerprint,
               updated_at = excluded.updated_at",
        )
        .bind(&item.item_kind)
        .bind(&item.item_id)
        .bind(&cls_genre_id)
        .bind(&cls_schema)
        .bind(&cls_entity)
        .bind(&cls_set_by)
        .bind(cls_conf as f64)
        .bind(&cls_reason)
        .bind(&cls_confirmed)
        .bind(i64::from(needs_look_flag))
        .bind(needs_look_reason)
        .bind(item.word_count)
        .bind(fingerprint)
        .bind(&stamp)
        .execute(&mut *tx)
        .await
        .map_err(|e| SortError::Failed(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| SortError::Failed(e.to_string()))?;
    }

    let final_subjs = taxonomy::get_item_subjects(pool, &item.item_kind, &item.item_id)
        .await
        .map_err(SortError::Failed)?;
    let final_cls = taxonomy::get_classification(pool, &item.item_kind, &item.item_id)
        .await
        .map_err(SortError::Failed)?;
    let genre_id = final_cls
        .as_ref()
        .map(|c| c.genre_id.clone())
        .unwrap_or_else(|| bacon_taxonomy::FALLBACK_GENRE_ID.to_string());
    let genre_name = final_cls
        .as_ref()
        .map(|c| c.genre_name.clone())
        .unwrap_or_else(|| "Note".to_string());
    let needs_look = final_cls.as_ref().is_some_and(|c| c.needs_look);

    // Record unified sorting_log entry + metrics.
    let subj_names: Vec<String> = final_subjs.iter().map(|s| s.name.clone()).collect();
    let summary = if subj_names.is_empty() {
        format!("Sorted “{}” as {genre_name} (needs a look)", item.title)
    } else {
        format!(
            "Sorted “{}” as {genre_name} — {}",
            item.title,
            subj_names.join(", ")
        )
    };
    let undo_payload = UndoPayload::ItemSort(ItemUndoPayload {
        item_kind: item.item_kind.clone(),
        item_id: item.item_id.clone(),
        prev_classification: prev_cls.map(|c| ClassificationSnapshot {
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
        prev_subjects: prev_subjs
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
        created_subject_ids,
    });
    let _ = sorting_log::record(
        pool,
        batch_id,
        kind_label,
        Some(&item.item_kind),
        Some(&item.item_id),
        &summary,
        &undo_payload,
    )
    .await;
    let _ = sorting_log::record_metric(pool, "sort", Some(&item.item_id), &genre_id).await;
    let _ =
        crate::folder_rules::evaluate_folder_rules(pool, &item.item_kind, &item.item_id, batch_id)
            .await;
    // Emit per-item db://changed only for standalone sorts; batch runs emit once at the end.
    if batch_id.is_none() {
        let _ = app.emit("db://changed", ());
    }

    Ok(SortOutcome::Sorted {
        genre_id,
        subject_count: final_subjs.len(),
        needs_look,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, notes, test_pool, VAULT};

    #[test]
    fn strip_json_fence_removes_markdown_wrappers() {
        assert_eq!(strip_json_fence("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(strip_json_fence("  {\"a\":1}  "), "{\"a\":1}");
    }

    #[test]
    fn content_fingerprint_is_deterministic_across_whitespace() {
        let a = content_fingerprint("Hello", "Alpha   beta\n\ngamma delta");
        let b = content_fingerprint("Hello", "Alpha beta gamma delta");
        assert_eq!(a, b);
    }

    #[tokio::test]
    async fn load_item_content_skips_vault_notes_and_sources() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, Some(VAULT), "Secret note")
            .await
            .unwrap();
        let words = vec!["secret"; 80].join(" ");
        notes::update(&pool, &note.id, Some("Secret note"), Some(&words))
            .await
            .unwrap();
        assert!(load_item_content(&pool, "note", &note.id)
            .await
            .unwrap()
            .is_none());

        assert!(
            sources::create(&pool, VAULT, "pdf", "Secret PDF", "s.pdf", "fp")
                .await
                .is_err()
        );

        let gen_note = notes::create_note(
            &pool,
            Some(folders::list(&pool).await.unwrap()[0].id.as_str()),
            "Public",
        )
        .await
        .unwrap();
        notes::update(&pool, &gen_note.id, Some("Public"), Some(&words))
            .await
            .unwrap();
        let loaded = load_item_content(&pool, "note", &gen_note.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.word_count, 81);
    }
}
