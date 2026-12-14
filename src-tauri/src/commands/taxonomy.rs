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
    let (wc, fp) = if kind == "note" {
        let note = notes::get(&pool, &id).await?;
        let combined = format!("{} {}", note.title, note.body_md);
        (
            crate::sorting::count_words(&combined),
            crate::sorting::content_fingerprint(&note.title, &note.body_md),
        )
    } else {
        let source = crate::db::sources::get(&pool, &id).await?;
        let body = crate::db::sources::text(&pool, &id).await?;
        let combined = format!("{} {body}", source.title);
        (
            crate::sorting::count_words(&combined),
            crate::sorting::content_fingerprint(&source.title, &body),
        )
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
        Some(wc),
        Some(&fp),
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

#[derive(sqlx::FromRow)]
struct ReviewBatchRow {
    item_kind: String,
    item_id: String,
    genre_id: String,
    schema_type: String,
    main_entity_type: Option<String>,
    set_by: String,
    confidence: f64,
    reason: String,
    confirmed_at: Option<String>,
    needs_look: i64,
    needs_look_reason: Option<String>,
    sorted_word_count: i64,
    sorted_fingerprint: String,
    updated_at: String,
    title: String,
    folder_id: String,
    note_snippet: String,
}

#[derive(sqlx::FromRow)]
struct ReviewSubjectRow {
    item_kind: String,
    item_id: String,
    subject_id: String,
    name: String,
    description: String,
    status: String,
    is_primary: i64,
    set_by: String,
    confidence: f64,
    reason: String,
    confirmed_at: Option<String>,
    assigned_at: String,
}

/// List non-vault items >= 50 words currently flagged `needs_look = 1` for
/// keyboard-driven batch review (batched SQL with bounded snippet reads).
#[tauri::command]
pub async fn list_review_batch(
    app: AppHandle,
    limit: Option<i64>,
) -> Result<Vec<ReviewBatchItem>, String> {
    let pool = pool(&app)?;
    let cap = limit.unwrap_or(50).clamp(1, 200);
    let rows = sqlx::query_as::<_, ReviewBatchRow>(
        "SELECT ic.item_kind, ic.item_id, ic.genre_id, ic.schema_type, ic.main_entity_type,
                ic.set_by, ic.confidence, ic.reason, ic.confirmed_at, ic.needs_look,
                ic.needs_look_reason, ic.sorted_word_count, ic.sorted_fingerprint, ic.updated_at,
                COALESCE(n.title, s.title, '') AS title,
                COALESCE(n.folder_id, s.folder_id, '') AS folder_id,
                COALESCE(substr(n.body_md, 1, 800), '') AS note_snippet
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

    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let folders: std::collections::HashMap<String, String> = crate::db::folders::list(&pool)
        .await?
        .into_iter()
        .map(|f| (f.id, f.name))
        .collect();

    // Bulk-load subjects for all items in the review batch.
    let subj_rows = sqlx::query_as::<_, ReviewSubjectRow>(
        "SELECT isub.item_kind, isub.item_id, isub.subject_id, s.name, s.description, s.status,
                isub.is_primary, isub.set_by, isub.confidence, isub.reason,
                isub.confirmed_at, isub.assigned_at
         FROM item_subjects isub
         JOIN subjects s ON s.id = isub.subject_id
         JOIN item_classifications ic
           ON ic.item_kind = isub.item_kind AND ic.item_id = isub.item_id
         WHERE ic.needs_look = 1 AND ic.sorted_word_count >= 50
         ORDER BY isub.is_primary DESC, isub.assigned_at ASC, s.name COLLATE NOCASE",
    )
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut subjs_by_item: std::collections::HashMap<
        (String, String),
        Vec<taxonomy::ItemSubjectView>,
    > = std::collections::HashMap::new();
    for r in subj_rows {
        subjs_by_item
            .entry((r.item_kind, r.item_id))
            .or_default()
            .push(taxonomy::ItemSubjectView {
                subject_id: r.subject_id,
                name: r.name,
                description: r.description,
                status: r.status,
                is_primary: r.is_primary != 0,
                set_by: r.set_by,
                confidence: r.confidence as f32,
                reason: r.reason,
                confirmed_at: r.confirmed_at,
                assigned_at: r.assigned_at,
            });
    }

    // Bulk-load bounded first-chunk snippets for any sources in the batch.
    let mut source_snippets: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    if rows.iter().any(|r| r.item_kind == "source") {
        let src_rows = sqlx::query_as::<_, (String, String)>(
            "SELECT c.source_id, substr(c.text, 1, 800)
             FROM chunks c
             JOIN item_classifications ic
               ON ic.item_kind = 'source' AND ic.item_id = c.source_id
             WHERE ic.needs_look = 1 AND ic.sorted_word_count >= 50
             ORDER BY c.source_id, c.ordinal ASC",
        )
        .fetch_all(&pool)
        .await
        .map_err(|e| e.to_string())?;
        for (sid, txt) in src_rows {
            source_snippets.entry(sid).or_insert(txt);
        }
    }

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let def = bacon_taxonomy::find_genre(&r.genre_id);
        let cls = taxonomy::ItemClassification {
            item_kind: r.item_kind.clone(),
            item_id: r.item_id.clone(),
            genre_id: r.genre_id.clone(),
            genre_name: def
                .map(|g| g.name.to_string())
                .unwrap_or_else(|| r.genre_id.clone()),
            schema_type: r.schema_type,
            main_entity_type: r.main_entity_type,
            set_by: r.set_by,
            confidence: r.confidence as f32,
            reason: r.reason,
            confirmed_at: r.confirmed_at,
            needs_look: r.needs_look != 0,
            needs_look_reason: r.needs_look_reason,
            sorted_word_count: r.sorted_word_count,
            sorted_fingerprint: r.sorted_fingerprint,
            updated_at: r.updated_at,
        };
        let raw_text = if r.item_kind == "source" {
            source_snippets.remove(&r.item_id).unwrap_or_default()
        } else {
            r.note_snippet
        };
        let folder_name = folders
            .get(&r.folder_id)
            .cloned()
            .unwrap_or_else(|| r.folder_id.clone());
        let snippet: String = raw_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(260)
            .collect();
        let subjects = subjs_by_item
            .remove(&(r.item_kind.clone(), r.item_id.clone()))
            .unwrap_or_default();
        out.push(ReviewBatchItem {
            item_kind: r.item_kind,
            item_id: r.item_id,
            title: r.title,
            snippet,
            folder_id: r.folder_id,
            folder_name,
            classification: cls,
            subjects,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn list_folder_rules(
    app: AppHandle,
) -> Result<Vec<crate::folder_rules::FolderRule>, String> {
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
