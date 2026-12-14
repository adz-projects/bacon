//! Opt-in folder rules: user-approved rules evaluated after Step 4 sorting
//! (never created or enabled automatically by a model without user opt-in).
//! Vault notes and sources are always excluded.

use serde::Serialize;
use sqlx::SqlitePool;

use crate::db::sorting_log::{FolderMoveSnapshot, FolderOpUndoPayload, UndoPayload};
use crate::db::{folders, new_id, notes, now, sorting_log, sources, taxonomy, VAULT};

#[derive(Debug, Clone, Serialize)]
pub struct FolderRule {
    pub id: String,
    pub name: String,
    pub folder_id: String,
    pub folder_name: String,
    pub filter: taxonomy::ItemFilter,
    pub enabled: bool,
    pub created_at: String,
}

pub async fn list_rules(pool: &SqlitePool) -> Result<Vec<FolderRule>, String> {
    let rows = sqlx::query_as::<_, (String, String, String, String, String, i64, String)>(
        "SELECT r.id, r.name, r.folder_id, COALESCE(f.name, r.folder_id), r.filter_json, r.enabled, r.created_at
         FROM folder_rules r
         LEFT JOIN folders f ON f.id = r.folder_id
         WHERE r.folder_id <> ?
         ORDER BY r.created_at DESC",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let filter: taxonomy::ItemFilter = serde_json::from_str(&r.4).ok()?;
            Some(FolderRule {
                id: r.0,
                name: r.1,
                folder_id: r.2,
                folder_name: r.3,
                filter,
                enabled: r.5 != 0,
                created_at: r.6,
            })
        })
        .collect())
}

fn has_criteria(filter: &taxonomy::ItemFilter) -> bool {
    filter
        .genre_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || filter
            .schema_type
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        || !filter.subject_ids.is_empty()
}

pub async fn create_rule(
    pool: &SqlitePool,
    name: &str,
    folder_id: &str,
    filter: &taxonomy::ItemFilter,
) -> Result<FolderRule, String> {
    if folder_id == VAULT {
        return Err("Folder rules can never target the Vault".to_string());
    }
    if !has_criteria(filter) {
        return Err("Choose at least one genre, schema type, or subject criterion".to_string());
    }
    let folder = folders::list(pool)
        .await?
        .into_iter()
        .find(|f| f.id == folder_id)
        .ok_or_else(|| "That folder does not exist".to_string())?;
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("A folder rule needs a name".to_string());
    }
    let id = new_id("frule");
    let stamp = now();
    let json = serde_json::to_string(filter).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO folder_rules (id, name, folder_id, filter_json, enabled, created_at)
         VALUES (?, ?, ?, ?, 1, ?)",
    )
    .bind(&id)
    .bind(clean_name)
    .bind(folder_id)
    .bind(&json)
    .bind(&stamp)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(FolderRule {
        id,
        name: clean_name.to_string(),
        folder_id: folder_id.to_string(),
        folder_name: folder.name,
        filter: filter.clone(),
        enabled: true,
        created_at: stamp,
    })
}

pub async fn toggle_rule(pool: &SqlitePool, id: &str, enabled: bool) -> Result<(), String> {
    sqlx::query("UPDATE folder_rules SET enabled = ? WHERE id = ?")
        .bind(i64::from(enabled))
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn delete_rule(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM folder_rules WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn rule_matches(
    tax: &taxonomy::ItemTaxonomy,
    current_folder: &str,
    filter: &taxonomy::ItemFilter,
) -> bool {
    if !has_criteria(filter) {
        return false;
    }
    if let Some(ref want_gid) = filter.genre_id {
        if !want_gid.trim().is_empty()
            && tax
                .classification
                .as_ref()
                .map_or(true, |c| c.genre_id != *want_gid)
        {
            return false;
        }
    }
    if let Some(ref want_schema) = filter.schema_type {
        let trim = want_schema.trim();
        if !trim.is_empty() {
            let desc = bacon_taxonomy::descendants(trim);
            let ok = tax.classification.as_ref().is_some_and(|c| {
                desc.iter().any(|t| {
                    t.eq_ignore_ascii_case(&c.schema_type)
                        || c.main_entity_type
                            .as_deref()
                            .is_some_and(|me| t.eq_ignore_ascii_case(me))
                })
            });
            if !ok {
                return false;
            }
        }
    }
    for sid in &filter.subject_ids {
        if !tax.subjects.iter().any(|s| s.subject_id == *sid) {
            return false;
        }
    }
    if let Some(ref from_folder) = filter.folder_id {
        if !from_folder.trim().is_empty() && current_folder != from_folder {
            return false;
        }
    }
    true
}

/// Evaluate enabled opt-in folder rules for one non-vault item after sorting.
/// Returns `Some(target_folder_id)` if the item was moved.
pub async fn evaluate_folder_rules(
    pool: &SqlitePool,
    item_kind: &str,
    item_id: &str,
    batch_id: Option<&str>,
) -> Result<Option<String>, String> {
    let (current_folder, current_placed_by, title) = match item_kind {
        "note" => {
            if notes::in_vault(pool, item_id).await? || notes::is_style_sheet(pool, item_id).await?
            {
                return Ok(None);
            }
            let n = notes::get(pool, item_id).await?;
            (n.folder_id, Some(n.placed_by), n.title)
        }
        "source" => {
            if sources::in_vault(pool, item_id).await? {
                return Ok(None);
            }
            let s = sources::get(pool, item_id).await?;
            (s.folder_id, None, s.title)
        }
        _ => return Ok(None),
    };

    let rules = list_rules(pool).await?;
    let active: Vec<FolderRule> = rules.into_iter().filter(|r| r.enabled).collect();
    if active.is_empty() {
        return Ok(None);
    }

    let tax = taxonomy::get_item_taxonomy(pool, item_kind, item_id).await?;
    for rule in active {
        if rule.folder_id == VAULT || rule.folder_id == current_folder {
            continue;
        }
        if !rule_matches(&tax, &current_folder, &rule.filter) {
            continue;
        }

        match item_kind {
            "note" => {
                notes::move_note_with_placer(pool, item_id, &rule.folder_id, "rule").await?;
            }
            "source" => {
                sources::move_to_folder(pool, item_id, &rule.folder_id).await?;
            }
            _ => return Ok(None),
        }

        let payload = UndoPayload::FolderOp(FolderOpUndoPayload {
            created_folder_ids: Vec::new(),
            moves: vec![FolderMoveSnapshot {
                item_kind: item_kind.to_string(),
                item_id: item_id.to_string(),
                from_folder_id: current_folder,
                from_placed_by: current_placed_by,
                to_folder_id: rule.folder_id.clone(),
            }],
            renames: Vec::new(),
            created_rule_id: None,
        });
        let summary = format!(
            "Moved “{}” into “{}” (rule: {})",
            title, rule.folder_name, rule.name
        );
        let _ = sorting_log::record(
            pool,
            batch_id,
            "folder_rule",
            Some(item_kind),
            Some(item_id),
            &summary,
            &payload,
        )
        .await;
        return Ok(Some(rule.folder_id));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{subjects, test_pool, GENERAL};

    #[tokio::test]
    async fn disabled_and_vault_items_stay_put_while_enabled_rule_moves_and_undoes() {
        let pool = test_pool().await;
        let target = folders::create_folder(&pool, "Papers", None).await.unwrap();
        let subj = subjects::create_or_get(&pool, "Robotics", "", "established", "user")
            .await
            .unwrap();

        let filter = taxonomy::ItemFilter {
            genre_id: Some("research-article".to_string()),
            subject_ids: vec![subj.id.clone()],
            ..Default::default()
        };
        let rule = create_rule(&pool, "Move Robotics Papers", &target.id, &filter)
            .await
            .unwrap();

        // Vault note never moves.
        let v_note = notes::create_note(&pool, Some(VAULT), "Secret")
            .await
            .unwrap();
        assert_eq!(
            evaluate_folder_rules(&pool, "note", &v_note.id, None)
                .await
                .unwrap(),
            None
        );

        // Regular matching note moves when enabled, not when disabled.
        let pub_note = notes::create_note(&pool, Some(GENERAL), "Kinematics")
            .await
            .unwrap();
        taxonomy::set_genre(
            &pool,
            "note",
            &pub_note.id,
            "research-article",
            None,
            None,
            "user",
            1.0,
            "user",
            false,
            Some(100),
            None,
        )
        .await
        .unwrap();
        taxonomy::add_subject(
            &pool,
            "note",
            &pub_note.id,
            &subj.id,
            true,
            "user",
            1.0,
            "user",
        )
        .await
        .unwrap();

        toggle_rule(&pool, &rule.id, false).await.unwrap();
        assert_eq!(
            evaluate_folder_rules(&pool, "note", &pub_note.id, None)
                .await
                .unwrap(),
            None
        );

        toggle_rule(&pool, &rule.id, true).await.unwrap();
        let moved = evaluate_folder_rules(&pool, "note", &pub_note.id, None)
            .await
            .unwrap();
        assert_eq!(moved.as_deref(), Some(target.id.as_str()));
        assert_eq!(
            notes::get(&pool, &pub_note.id).await.unwrap().folder_id,
            target.id
        );

        // Undo reverts folder move via unified sorting_log.
        let logs = sorting_log::list(&pool, 10).await.unwrap();
        sorting_log::undo_entry(&pool, &logs[0].id).await.unwrap();
        assert_eq!(
            notes::get(&pool, &pub_note.id).await.unwrap().folder_id,
            GENERAL
        );
    }
}
