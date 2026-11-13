//! The filing rules engine (spec rules 1–6). The model proposes; Rust
//! decides. Every rule here has a test below.
//!
//! 1. Only notes with `placed_by = 'default'` in To Be Filed may be moved.
//! 2. The model picks one EXISTING folder; a new folder is a suggestion the
//!    user approves.
//! 3. Below the confidence threshold the note stays, with the suggestion shown.
//! 4. Tagging prefers existing tags; new tags per note are capped.
//! 5. Every move and model-added tag is logged and undoable in one action.
//! 6. Filing never runs while the note is being edited (the trigger is
//!    close/idle, and `should_run` re-checks).

use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;

use crate::db::{filing, folders, notes, tags, TO_BE_FILED};

#[derive(Debug, Clone, PartialEq)]
pub struct FilerDecision {
    pub folder_id: String,
    pub confidence: f32,
    pub tags: Vec<String>,
    pub new_folder: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum FilingOutcome {
    Filed {
        entry_id: String,
        folder_name: String,
        tags_added: Vec<String>,
    },
    Stayed {
        suggestion_id: Option<String>,
    },
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
pub struct FilingSuggestion {
    pub id: String,
    pub note_id: String,
    pub kind: String, // move | new_folder
    pub payload: Value,
    pub status: String,
    pub created_at: String,
}

/// Rule 1: the note must be default-placed and sitting in To Be Filed.
pub fn can_file(note: &notes::Note) -> bool {
    note.placed_by == "default" && note.folder_id == TO_BE_FILED
}

/// Whether this note has ever had a filing suggestion (pending, dismissed or
/// approved). Filing is proposed at most once per note: a dismissed suggestion
/// must never resurface, and an approved/handled one is already resolved.
pub async fn has_prior_suggestion(pool: &SqlitePool, note_id: &str) -> Result<bool, String> {
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM filing_suggestions WHERE note_id = ?")
            .bind(note_id)
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())?;
    Ok(count > 0)
}

/// Auto-tag a note without moving it (it is not a default-placed TBF note).
/// Tags are merged as model-added and logged as a tag-only entry so they stay
/// undoable in one action (rule 5). Returns the tag names actually added.
pub async fn apply_tags_only(
    pool: &SqlitePool,
    note: &notes::Note,
    decision: &FilerDecision,
    max_new_tags: u32,
) -> Result<Vec<String>, String> {
    if decision.tags.is_empty() {
        return Ok(Vec::new());
    }
    let (tag_ids, tag_names) = resolve_tags(pool, &decision.tags, max_new_tags).await?;
    let before = tags::for_note(pool, &note.id).await?;
    tags::add_note_tags(pool, &note.id, &tag_ids, "model").await?;
    let after = tags::for_note(pool, &note.id).await?;
    let added: Vec<String> = tag_names
        .into_iter()
        .filter(|name| {
            after.iter().any(|t| t.name == *name) && !before.iter().any(|t| t.name == *name)
        })
        .collect();
    if !added.is_empty() {
        // Tag-only log entry (from == to) so undo removes exactly these tags.
        let added_ids: Vec<String> = after
            .iter()
            .filter(|t| added.contains(&t.name))
            .map(|t| t.id.clone())
            .collect();
        filing::log_move(pool, &note.id, &note.folder_id, &note.folder_id, &added_ids).await?;
    }
    Ok(added)
}

/// Rule 6: never while editing (the trigger is close/idle by construction;
/// this is the belt-and-braces re-check at run time).
pub fn should_run(note: &notes::Note, editing: bool) -> bool {
    can_file(note) && !editing
}

/// The specialist result may be a JSON object or a JSON string.
pub fn parse_decision(result: &Value) -> Result<FilerDecision, String> {
    let obj = match result {
        Value::Object(_) => result.clone(),
        Value::String(s) => serde_json::from_str(s).map_err(|e| format!("invalid JSON: {e}"))?,
        _ => return Err("the filer returned no JSON".to_string()),
    };
    let folder_id = obj
        .get("folder_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let confidence = obj
        .get("confidence")
        .and_then(Value::as_f64)
        .ok_or("the filer returned no confidence")? as f32;
    let tags = obj
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let new_folder = obj
        .get("new_folder")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Ok(FilerDecision {
        folder_id,
        confidence,
        tags,
        new_folder,
    })
}

/// Apply a decision under the rules. Returns what happened; the caller
/// emits the matching event.
pub async fn apply_decision(
    pool: &SqlitePool,
    note: &notes::Note,
    decision: &FilerDecision,
    confidence_threshold: f32,
    max_new_tags: u32,
) -> Result<FilingOutcome, String> {
    if !can_file(note) {
        return Ok(FilingOutcome::Skipped);
    }
    let all_folders = folders::list(pool).await?;
    let target = all_folders.iter().find(|f| f.id == decision.folder_id);

    // Rule 3: below threshold the note stays, suggestion shown.
    if decision.confidence < confidence_threshold {
        let suggestion = suggest(
            pool,
            &note.id,
            "move",
            serde_json::json!({
                "folder_id": decision.folder_id,
                "folder_name": target.map(|f| f.name.clone()).unwrap_or_default(),
                "confidence": decision.confidence,
                "tags": decision.tags,
            }),
        )
        .await?;
        return Ok(FilingOutcome::Stayed {
            suggestion_id: Some(suggestion.id),
        });
    }

    // Rule 2: only an existing folder may be used.
    let Some(target) = target else {
        if let Some(name) = &decision.new_folder {
            let suggestion = suggest(
                pool,
                &note.id,
                "new_folder",
                serde_json::json!({
                    "name": name,
                    "tags": decision.tags,
                    "confidence": decision.confidence,
                }),
            )
            .await?;
            return Ok(FilingOutcome::Stayed {
                suggestion_id: Some(suggestion.id),
            });
        }
        return Ok(FilingOutcome::Stayed {
            suggestion_id: None,
        });
    };

    let (tag_ids, tag_names) = resolve_tags(pool, &decision.tags, max_new_tags).await?;
    file_note(pool, note, &target.id, &tag_ids).await?;
    Ok(FilingOutcome::Filed {
        entry_id: last_entry_id(pool, &note.id).await?,
        folder_name: target.name.clone(),
        tags_added: tag_names,
    })
}

/// Rule 4: prefer existing tags (case-insensitive); create at most
/// `max_new_tags` new ones.
async fn resolve_tags(
    pool: &SqlitePool,
    wanted: &[String],
    max_new_tags: u32,
) -> Result<(Vec<String>, Vec<String>), String> {
    let existing = tags::list(pool).await?;
    let mut ids = Vec::new();
    let mut names = Vec::new();
    let mut created = 0u32;
    for name in wanted {
        if let Some(tag) = existing.iter().find(|t| t.name.eq_ignore_ascii_case(name)) {
            if !ids.contains(&tag.id) {
                ids.push(tag.id.clone());
                names.push(tag.name.clone());
            }
            continue;
        }
        if created >= max_new_tags {
            continue;
        }
        let tag = tags::create_tag(pool, name).await?;
        created += 1;
        ids.push(tag.id.clone());
        names.push(tag.name);
    }
    Ok((ids, names))
}

/// The move itself: rule 1 placement state, rule 4 model-added tags merged
/// (never replacing the user's), rule 5 log entry.
async fn file_note(
    pool: &SqlitePool,
    note: &notes::Note,
    folder_id: &str,
    tag_ids: &[String],
) -> Result<(), String> {
    sqlx::query("UPDATE notes SET folder_id = ?, placed_by = 'model' WHERE id = ?")
        .bind(folder_id)
        .bind(&note.id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    tags::add_note_tags(pool, &note.id, tag_ids, "model").await?;
    filing::log_move(pool, &note.id, TO_BE_FILED, folder_id, tag_ids).await?;
    Ok(())
}

async fn last_entry_id(pool: &SqlitePool, note_id: &str) -> Result<String, String> {
    filing::list(pool, Some(note_id))
        .await?
        .into_iter()
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "filing log entry missing".to_string())
}

async fn suggest(
    pool: &SqlitePool,
    note_id: &str,
    kind: &str,
    payload: Value,
) -> Result<FilingSuggestion, String> {
    let suggestion = FilingSuggestion {
        id: crate::db::new_id("fsugg"),
        note_id: note_id.to_string(),
        kind: kind.to_string(),
        payload,
        status: "pending".to_string(),
        created_at: crate::db::now(),
    };
    sqlx::query(
        "INSERT INTO filing_suggestions (id, note_id, kind, payload, status, created_at)
         VALUES (?, ?, ?, ?, 'pending', ?)",
    )
    .bind(&suggestion.id)
    .bind(&suggestion.note_id)
    .bind(&suggestion.kind)
    .bind(suggestion.payload.to_string())
    .bind(&suggestion.created_at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(suggestion)
}

pub async fn list_suggestions(
    pool: &SqlitePool,
    note_id: Option<&str>,
) -> Result<Vec<FilingSuggestion>, String> {
    let sql = match note_id {
        Some(_) => "SELECT id, note_id, kind, payload, status, created_at FROM filing_suggestions WHERE note_id = ? AND status = 'pending' ORDER BY created_at DESC",
        None => "SELECT id, note_id, kind, payload, status, created_at FROM filing_suggestions WHERE status = 'pending' ORDER BY created_at DESC",
    };
    let mut query = sqlx::query_as::<_, (String, String, String, String, String, String)>(sql);
    if let Some(id) = note_id {
        query = query.bind(id);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            Some(FilingSuggestion {
                id: r.0,
                note_id: r.1,
                kind: r.2,
                payload: serde_json::from_str(&r.3).ok()?,
                status: r.4,
                created_at: r.5,
            })
        })
        .collect())
}

/// User approval: a new-folder suggestion creates the folder first, then
/// the move proceeds exactly as a confident decision would.
pub async fn approve_suggestion(pool: &SqlitePool, id: &str) -> Result<FilingOutcome, String> {
    let suggestion = get_suggestion(pool, id).await?;
    if suggestion.status != "pending" {
        return Err("That suggestion was already handled".to_string());
    }
    let note = notes::get(pool, &suggestion.note_id).await?;
    if !can_file(&note) {
        set_suggestion_status(pool, id, "dismissed").await?;
        return Ok(FilingOutcome::Skipped);
    }
    let tags: Vec<String> = suggestion.payload["tags"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let folder_id = if suggestion.kind == "new_folder" {
        let name = suggestion.payload["name"]
            .as_str()
            .ok_or("suggestion has no folder name")?;
        folders::create_folder(pool, name, None).await?.id
    } else {
        suggestion.payload["folder_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("suggestion has no folder")?
            .to_string()
    };

    let (tag_ids, tag_names) = resolve_tags(pool, &tags, u32::MAX).await?;
    file_note(pool, &note, &folder_id, &tag_ids).await?;
    set_suggestion_status(pool, id, "approved").await?;
    let folder_name = folders::list(pool)
        .await?
        .into_iter()
        .find(|f| f.id == folder_id)
        .map(|f| f.name)
        .unwrap_or_default();
    Ok(FilingOutcome::Filed {
        entry_id: last_entry_id(pool, &note.id).await?,
        folder_name,
        tags_added: tag_names,
    })
}

pub async fn dismiss_suggestion(pool: &SqlitePool, id: &str) -> Result<(), String> {
    let suggestion = get_suggestion(pool, id).await?;
    if suggestion.status != "pending" {
        return Err("That suggestion was already handled".to_string());
    }
    set_suggestion_status(pool, id, "dismissed").await
}

async fn get_suggestion(pool: &SqlitePool, id: &str) -> Result<FilingSuggestion, String> {
    let row = sqlx::query_as::<_, (String, String, String, String, String, String)>(
        "SELECT id, note_id, kind, payload, status, created_at FROM filing_suggestions WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let r = row.ok_or("That suggestion does not exist")?;
    Ok(FilingSuggestion {
        id: r.0,
        note_id: r.1,
        kind: r.2,
        payload: serde_json::from_str(&r.3).map_err(|e| e.to_string())?,
        status: r.4,
        created_at: r.5,
    })
}

async fn set_suggestion_status(pool: &SqlitePool, id: &str, status: &str) -> Result<(), String> {
    sqlx::query("UPDATE filing_suggestions SET status = ? WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    async fn tbf_note(pool: &SqlitePool) -> notes::Note {
        notes::create_note(pool, None, "a note").await.unwrap()
    }

    fn decision(folder_id: &str, confidence: f32, tags: &[&str]) -> FilerDecision {
        FilerDecision {
            folder_id: folder_id.to_string(),
            confidence,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            new_folder: None,
        }
    }

    /// Rule 1: only default-placed notes in To Be Filed may be moved.
    #[tokio::test]
    async fn rule1_only_default_placed_tbf_notes_are_fileable() {
        let pool = test_pool().await;
        let note = tbf_note(&pool).await;
        assert!(can_file(&note));

        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let user_note = notes::create_note(&pool, Some(&folder.id), "n")
            .await
            .unwrap();
        assert!(!can_file(&user_note));

        let moved = notes::move_note(&pool, &note.id, &folder.id).await.unwrap();
        assert!(!can_file(&moved));

        sqlx::query("UPDATE notes SET placed_by = 'model' WHERE id = ?")
            .bind(&note.id)
            .execute(&pool)
            .await
            .unwrap();
        let model_placed = notes::get(&pool, &note.id).await.unwrap();
        assert!(!can_file(&model_placed));
    }

    /// Rule 2: an unknown folder is never created behind the user's back;
    /// a new-folder proposal becomes a suggestion.
    #[tokio::test]
    async fn rule2_new_folders_need_approval() {
        let pool = test_pool().await;
        let note = tbf_note(&pool).await;
        let mut d = decision("no-such-folder", 0.95, &[]);
        d.new_folder = Some("Proposed".to_string());
        let outcome = apply_decision(&pool, &note, &d, 0.7, 3).await.unwrap();
        assert!(matches!(outcome, FilingOutcome::Stayed { .. }));
        assert!(folders::list(&pool)
            .await
            .unwrap()
            .iter()
            .all(|f| f.name != "Proposed"));
        let suggestions = list_suggestions(&pool, Some(&note.id)).await.unwrap();
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].kind, "new_folder");

        // Approval creates the folder and files the note.
        let outcome = approve_suggestion(&pool, &suggestions[0].id).await.unwrap();
        assert!(matches!(outcome, FilingOutcome::Filed { .. }));
        let filed = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(filed.placed_by, "model");
        assert!(folders::list(&pool)
            .await
            .unwrap()
            .iter()
            .any(|f| f.name == "Proposed"));
    }

    /// Rule 3: below threshold the note stays and the suggestion is shown.
    #[tokio::test]
    async fn rule3_low_confidence_stays_with_a_suggestion() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = tbf_note(&pool).await;
        let d = decision(&folder.id, 0.4, &["x"]);
        let outcome = apply_decision(&pool, &note, &d, 0.7, 3).await.unwrap();
        let FilingOutcome::Stayed { suggestion_id } = outcome else {
            panic!("expected Stayed");
        };
        assert!(suggestion_id.is_some());
        let unchanged = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(unchanged.folder_id, TO_BE_FILED);
        assert_eq!(unchanged.placed_by, "default");
    }

    /// Rule 4: existing tags are preferred; new tags are capped.
    #[tokio::test]
    async fn rule4_existing_tags_preferred_and_new_capped() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let existing = tags::create_tag(&pool, "Research").await.unwrap();
        let note = tbf_note(&pool).await;
        let d = decision(&folder.id, 0.9, &["research", "new1", "new2", "new3"]);
        apply_decision(&pool, &note, &d, 0.7, 2).await.unwrap();

        let all = tags::list(&pool).await.unwrap();
        // research reused (no duplicate), only 2 of the 3 new tags created.
        assert_eq!(
            all.iter()
                .filter(|t| t.name.eq_ignore_ascii_case("research"))
                .count(),
            1
        );
        assert_eq!(all.len(), 3);
        let on_note = tags::for_note(&pool, &note.id).await.unwrap();
        assert!(on_note.iter().any(|t| t.id == existing.id));
        assert_eq!(on_note.len(), 3);
    }

    /// Rule 5: every move and model tag is logged and undoable in one action.
    #[tokio::test]
    async fn rule5_filing_is_logged_and_undoable() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = tbf_note(&pool).await;
        let d = decision(&folder.id, 0.9, &["tagged"]);
        let outcome = apply_decision(&pool, &note, &d, 0.7, 3).await.unwrap();
        let FilingOutcome::Filed { entry_id, .. } = outcome else {
            panic!("expected Filed");
        };
        filing::undo(&pool, &entry_id).await.unwrap();
        let restored = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(restored.folder_id, TO_BE_FILED);
        assert_eq!(restored.placed_by, "default");
        assert!(tags::for_note(&pool, &note.id).await.unwrap().is_empty());
    }

    /// Rule 6: filing never runs while the note is being edited.
    #[test]
    fn rule6_never_while_editing() {
        let note = notes::Note {
            id: "n".into(),
            folder_id: TO_BE_FILED.into(),
            title: String::new(),
            body_md: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            placed_by: "default".into(),
            created_by: "user".into(),
        };
        assert!(should_run(&note, false));
        assert!(!should_run(&note, true));
    }

    #[test]
    fn decisions_parse_from_objects_and_strings() {
        let obj = serde_json::json!({
            "folder_id": "f1", "confidence": 0.8, "tags": ["a"], "new_folder": null
        });
        let d = parse_decision(&obj).unwrap();
        assert_eq!(d.folder_id, "f1");
        assert_eq!(d.confidence, 0.8);
        assert!(d.new_folder.is_none());
        let d2 = parse_decision(&Value::String(obj.to_string())).unwrap();
        assert_eq!(d, d2);
        assert!(parse_decision(&Value::Null).is_err());
    }

    #[tokio::test]
    async fn user_placed_notes_are_never_filed_even_with_a_good_decision() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = notes::create_note(&pool, Some(&folder.id), "n")
            .await
            .unwrap();
        let outcome = apply_decision(&pool, &note, &decision(&folder.id, 0.99, &[]), 0.7, 3)
            .await
            .unwrap();
        assert!(matches!(outcome, FilingOutcome::Skipped));
    }
}
