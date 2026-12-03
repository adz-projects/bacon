//! Tauri commands for Genres, Subjects, Taxonomy Chips, Sidebar Trees,
//! Combined Filtering, Smart Views, and Style Sample toggling.

use tauri::{AppHandle, Emitter};

use crate::db::{notes, sorting_log, subjects, taxonomy};

use super::pool;

#[tauri::command]
pub fn list_genres() -> Vec<bacon_taxonomy::GenreInfo> {
    bacon_taxonomy::GENRES.iter().map(|g| g.info()).collect()
}

#[tauri::command]
pub async fn sidebar_taxonomy(app: AppHandle) -> Result<taxonomy::SidebarTaxonomy, String> {
    taxonomy::sidebar_summary(&pool(&app)?).await
}

#[tauri::command]
pub async fn list_subjects(app: AppHandle) -> Result<Vec<subjects::SubjectSummary>, String> {
    subjects::list_summaries(&pool(&app)?).await
}

#[tauri::command]
pub async fn create_subject(
    app: AppHandle,
    name: String,
    description: Option<String>,
) -> Result<subjects::Subject, String> {
    let subj = subjects::create_or_get(
        &pool(&app)?,
        &name,
        description.as_deref().unwrap_or(""),
        "established",
        "user",
    )
    .await?;
    let _ = app.emit("db://changed", ());
    Ok(subj)
}

#[tauri::command]
pub async fn update_subject_description(
    app: AppHandle,
    id: String,
    description: String,
) -> Result<subjects::Subject, String> {
    let subj = subjects::update_description(&pool(&app)?, &id, &description).await?;
    let _ = app.emit("db://changed", ());
    Ok(subj)
}

#[tauri::command]
pub async fn rename_subject(
    app: AppHandle,
    id: String,
    name: String,
) -> Result<subjects::Subject, String> {
    let subj = subjects::rename(&pool(&app)?, &id, &name).await?;
    let _ = app.emit("db://changed", ());
    Ok(subj)
}

#[tauri::command]
pub async fn delete_subject(app: AppHandle, id: String) -> Result<(), String> {
    subjects::delete(&pool(&app)?, &id).await?;
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn merge_subjects(
    app: AppHandle,
    source_id: String,
    target_id: String,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let undo = subjects::merge(&pool, &source_id, &target_id, None).await?;
    let target = subjects::get(&pool, &target_id).await?;
    let summary = format!("Merged “{}” into “{}”", undo.absorbed.name, target.name);
    sorting_log::record(
        &pool,
        None,
        "merge_subject",
        None,
        None,
        &summary,
        &sorting_log::UndoPayload::MergeSubject(undo),
    )
    .await?;
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn get_item_taxonomy(
    app: AppHandle,
    kind: String,
    id: String,
) -> Result<taxonomy::ItemTaxonomy, String> {
    taxonomy::get_item_taxonomy(&pool(&app)?, &kind, &id).await
}

#[tauri::command]
pub async fn set_item_genre(
    app: AppHandle,
    kind: String,
    id: String,
    genre_id: String,
    schema_type: Option<String>,
    main_entity_type: Option<String>,
) -> Result<taxonomy::ItemClassification, String> {
    let pool = pool(&app)?;
    let prev = taxonomy::get_classification(&pool, &kind, &id).await?;
    let wc = if kind == "note" {
        let note = notes::get(&pool, &id).await?;
        Some(
            (note.title.split_whitespace().count() + note.body_md.split_whitespace().count())
                as i64,
        )
    } else {
        Some(50) // Imported sources are treated as eligible unless empty.
    };
    let cls = taxonomy::set_genre(
        &pool,
        &kind,
        &id,
        &genre_id,
        schema_type.as_deref(),
        main_entity_type.as_deref(),
        "user",
        1.0,
        "Set by you",
        false,
        wc,
        None,
    )
    .await?;
    if prev
        .as_ref()
        .is_some_and(|p| p.set_by != "user" && p.genre_id != cls.genre_id)
    {
        let _ = sorting_log::record_metric(
            &pool,
            "genre_corrected",
            Some(&id),
            &serde_json::json!({ "from": prev.map(|p| p.genre_id), "to": cls.genre_id })
                .to_string(),
        )
        .await;
    }
    let _ = app.emit("db://changed", ());
    Ok(cls)
}

#[tauri::command]
pub async fn add_item_subject(
    app: AppHandle,
    kind: String,
    id: String,
    subject_id: String,
    is_primary: Option<bool>,
) -> Result<(), String> {
    let pool = pool(&app)?;
    taxonomy::add_subject(
        &pool,
        &kind,
        &id,
        &subject_id,
        is_primary.unwrap_or(false),
        "user",
        1.0,
        "Added by you",
    )
    .await?;
    let _ = sorting_log::record_metric(&pool, "subject_added_by_user", Some(&id), "{}").await;
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn remove_item_subject(
    app: AppHandle,
    kind: String,
    id: String,
    subject_id: String,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let before = taxonomy::get_item_subjects(&pool, &kind, &id).await?;
    let was_model = before
        .iter()
        .find(|s| s.subject_id == subject_id)
        .is_some_and(|s| s.set_by != "user");
    taxonomy::remove_subject(&pool, &kind, &id, &subject_id).await?;
    if was_model {
        let _ = sorting_log::record_metric(&pool, "subject_removed", Some(&id), "{}").await;
    }
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn set_primary_subject(
    app: AppHandle,
    kind: String,
    id: String,
    subject_id: String,
) -> Result<(), String> {
    taxonomy::set_primary_subject(&pool(&app)?, &kind, &id, &subject_id).await?;
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn confirm_item_taxonomy(
    app: AppHandle,
    kind: String,
    id: String,
    subject_id: Option<String>,
) -> Result<(), String> {
    let pool = pool(&app)?;
    taxonomy::confirm_item(&pool, &kind, &id, subject_id.as_deref()).await?;
    if subject_id.is_some() {
        let _ = sorting_log::record_metric(&pool, "subject_confirmed", Some(&id), "{}").await;
    }
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn list_filtered_items(
    app: AppHandle,
    filter: taxonomy::ItemFilter,
) -> Result<taxonomy::FilteredItems, String> {
    taxonomy::list_filtered_items(&pool(&app)?, &filter).await
}

#[tauri::command]
pub async fn set_note_style_sample(
    app: AppHandle,
    id: String,
    is_sample: bool,
) -> Result<notes::Note, String> {
    let note = notes::set_style_sample(&pool(&app)?, &id, is_sample).await?;
    let _ = app.emit("db://changed", ());
    Ok(note)
}

#[tauri::command]
pub async fn list_smart_views(app: AppHandle) -> Result<Vec<taxonomy::SmartView>, String> {
    taxonomy::list_smart_views(&pool(&app)?).await
}

#[tauri::command]
pub async fn create_smart_view(
    app: AppHandle,
    name: String,
    filter: taxonomy::ItemFilter,
) -> Result<taxonomy::SmartView, String> {
    let view = taxonomy::create_smart_view(&pool(&app)?, &name, &filter).await?;
    let _ = app.emit("db://changed", ());
    Ok(view)
}

#[tauri::command]
pub async fn delete_smart_view(app: AppHandle, id: String) -> Result<(), String> {
    taxonomy::delete_smart_view(&pool(&app)?, &id).await?;
    let _ = app.emit("db://changed", ());
    Ok(())
}

/// First-run subject seeding ("What are you working on?"): creates user
/// subjects immediately as `'established'` (skipping bare genre words).
#[tauri::command]
pub async fn seed_subjects(
    app: AppHandle,
    names: Vec<String>,
) -> Result<Vec<subjects::Subject>, String> {
    let pool = pool(&app)?;
    let mut created = Vec::new();
    for raw in names {
        let clean: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() || bacon_taxonomy::metadata::is_genre_word(&clean) {
            continue;
        }
        let s = subjects::create_or_get(&pool, &clean, "", "established", "user").await?;
        subjects::set_established(&pool, &s.id).await?;
        created.push(s);
    }
    if !created.is_empty() {
        crate::bigtiny::embeddings::spawn_index_sweep(&app);
        let _ = app.emit("db://changed", ());
    }
    Ok(created)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ReviewBatchItem {
    pub item_kind: String,
    pub item_id: String,
    pub title: String,
    pub snippet: String,
    pub folder_id: String,
    pub folder_name: String,
    pub classification: taxonomy::ItemClassification,
    pub subjects: Vec<taxonomy::ItemSubjectView>,
}

/// List non-vault items >= 50 words currently flagged `needs_look = 1` for
/// keyboard-driven batch review.
#[tauri::command]
pub async fn list_review_batch(
    app: AppHandle,
    limit: Option<i64>,
) -> Result<Vec<ReviewBatchItem>, String> {
    let pool = pool(&app)?;
    let cap = limit.unwrap_or(50).clamp(1, 200);
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT ic.item_kind, ic.item_id
         FROM item_classifications ic
         LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
         LEFT JOIN sources s ON ic.item_kind = 'source' AND s.id = ic.item_id
         WHERE ic.needs_look = 1
           AND ic.sorted_word_count >= 50
           AND ((ic.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
             OR (ic.item_kind = 'source' AND s.id IS NOT NULL AND s.folder_id <> ?))
         ORDER BY ic.updated_at DESC
         LIMIT ?",
    )
    .bind(crate::db::VAULT)
    .bind(crate::db::VAULT)
    .bind(cap)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    let folders: std::collections::HashMap<String, String> = crate::db::folders::list(&pool)
        .await?
        .into_iter()
        .map(|f| (f.id, f.name))
        .collect();

    let mut out = Vec::with_capacity(rows.len());
    for (kind, id) in rows {
        let Some(cls) = taxonomy::get_classification(&pool, &kind, &id).await? else {
            continue;
        };
        let subjs = taxonomy::get_item_subjects(&pool, &kind, &id).await?;
        let (title, raw_text, folder_id) = match kind.as_str() {
            "note" => {
                let n = notes::get(&pool, &id).await?;
                (n.title, n.body_md, n.folder_id)
            }
            "source" => {
                let s = crate::db::sources::get(&pool, &id).await?;
                let txt = crate::db::sources::text(&pool, &id).await.unwrap_or_default();
                (s.title, txt, s.folder_id)
            }
            _ => continue,
        };
        let folder_name = folders
            .get(&folder_id)
            .cloned()
            .unwrap_or_else(|| folder_id.clone());
        let snippet: String = raw_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(260)
            .collect();
        out.push(ReviewBatchItem {
            item_kind: kind,
            item_id: id,
            title,
            snippet,
            folder_id,
            folder_name,
            classification: cls,
            subjects: subjs,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn list_folder_rules(app: AppHandle) -> Result<Vec<crate::folder_rules::FolderRule>, String> {
    crate::folder_rules::list_rules(&pool(&app)?).await
}

#[tauri::command]
pub async fn create_folder_rule(
    app: AppHandle,
    name: String,
    folder_id: String,
    filter: taxonomy::ItemFilter,
) -> Result<crate::folder_rules::FolderRule, String> {
    let rule = crate::folder_rules::create_rule(&pool(&app)?, &name, &folder_id, &filter).await?;
    let _ = app.emit("db://changed", ());
    Ok(rule)
}

#[tauri::command]
pub async fn toggle_folder_rule(app: AppHandle, id: String, enabled: bool) -> Result<(), String> {
    crate::folder_rules::toggle_rule(&pool(&app)?, &id, enabled).await?;
    let _ = app.emit("db://changed", ());
    Ok(())
}

#[tauri::command]
pub async fn delete_folder_rule(app: AppHandle, id: String) -> Result<(), String> {
    crate::folder_rules::delete_rule(&pool(&app)?, &id).await?;
    let _ = app.emit("db://changed", ());
    Ok(())
}
