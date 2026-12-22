//! Notes, folders, tags, version history and the filing log — the Phase 1
//! command surface. Thin handlers; the rules live in `crate::db`.

use tauri::AppHandle;

use crate::db::{filing, folders, notes, tags, versions};

use super::pool;

#[tauri::command]
pub async fn list_folders(app: AppHandle) -> Result<Vec<folders::Folder>, String> {
    folders::list(&pool(&app)?).await
}

#[tauri::command]
pub async fn create_folder(
    app: AppHandle,
    name: String,
    parent_id: Option<String>,
) -> Result<folders::Folder, String> {
    folders::create_folder(&pool(&app)?, &name, parent_id.as_deref()).await
}

#[tauri::command]
pub async fn rename_folder(app: AppHandle, id: String, name: String) -> Result<(), String> {
    folders::rename(&pool(&app)?, &id, &name).await
}

#[tauri::command]
pub async fn move_folder(
    app: AppHandle,
    id: String,
    parent_id: Option<String>,
) -> Result<(), String> {
    folders::move_folder(&pool(&app)?, &id, parent_id.as_deref()).await
}

#[tauri::command]
pub async fn delete_folder(app: AppHandle, id: String) -> Result<(), String> {
    folders::delete(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn list_notes(
    app: AppHandle,
    folder_id: Option<String>,
    tag_id: Option<String>,
) -> Result<Vec<notes::NoteSummary>, String> {
    notes::list(&pool(&app)?, folder_id.as_deref(), tag_id.as_deref()).await
}

#[tauri::command]
pub async fn create_note(
    app: AppHandle,
    folder_id: Option<String>,
    title: Option<String>,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    let note = notes::create_note(
        &pool,
        folder_id.as_deref(),
        title.as_deref().unwrap_or("Untitled"),
    )
    .await?;
    notes::set_last_note_id(&pool, Some(&note.id)).await?;
    Ok(note)
}

#[tauri::command]
pub async fn get_note(app: AppHandle, id: String) -> Result<notes::Note, String> {
    notes::get(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn update_note(
    app: AppHandle,
    id: String,
    title: Option<String>,
    body_md: Option<String>,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    let note = {
        let _lock = crate::db::note_lock(&id).await;
        notes::update(&pool, &id, title.as_deref(), body_md.as_deref()).await?
    };
    notes::set_last_note_id(&pool, Some(&id)).await?;
    if body_md.is_some() {
        reindex_in_background(&app, &id);
    }
    Ok(note)
}

/// What saving the open note came to.
#[derive(serde::Serialize)]
pub struct SaveOutcome {
    pub note: notes::Note,
    /// The note had changed since the edit began: nothing was written, and
    /// `note` is what it says now, for the editor to put together.
    pub changed: bool,
}

/// Save what the editor shows, unless the note changed under it (another
/// window, bacon-mcp): `base_*` is the stored text the edit grew from.
#[tauri::command]
pub async fn save_note(
    app: AppHandle,
    id: String,
    title: String,
    body_md: String,
    base_title: String,
    base_body: String,
) -> Result<SaveOutcome, String> {
    let pool = pool(&app)?;
    let saved = {
        let _lock = crate::db::note_lock(&id).await;
        notes::update_from(&pool, &id, &title, &body_md, (&base_title, &base_body)).await?
    };
    match saved {
        notes::Saved::Written(note) => {
            notes::set_last_note_id(&pool, Some(&id)).await?;
            if body_md != base_body {
                reindex_in_background(&app, &id);
            }
            Ok(SaveOutcome {
                note,
                changed: false,
            })
        }
        notes::Saved::ChangedSince(note) => Ok(SaveOutcome {
            note,
            changed: true,
        }),
    }
}

/// The window's page is handling its close request (`windows::watch`).
#[tauri::command]
pub fn ack_close(window: tauri::WebviewWindow) -> Result<(), String> {
    crate::windows::ack_close(window.label());
    Ok(())
}

/// Chunking + embedding happen off the save path: the user's typing is never
/// blocked on the engine.
fn reindex_in_background(app: &AppHandle, note_id: &str) {
    let app = app.clone();
    let note_id = note_id.to_string();
    tauri::async_runtime::spawn(async move {
        let Ok(pool) = super::pool(&app) else {
            return;
        };
        if let Err(e) = crate::db::chunks::reindex_note(&pool, &note_id).await {
            tracing::warn!("reindex {note_id}: {e}");
            return;
        }
        crate::bigtiny::embeddings::spawn_index_sweep(&app);
    });
}

#[tauri::command]
pub async fn delete_note(app: AppHandle, id: String) -> Result<(), String> {
    // The note's engine conversations (comment threads, partner) would
    // otherwise outlive it in the shared daemon. Best effort: the note goes
    // either way.
    if let Err(e) = super::comments::purge_threads(&app, &id).await {
        tracing::warn!("could not remove a deleted note's comment threads: {e}");
    }
    if let Err(e) = super::partner::purge_partner(&app, &id).await {
        tracing::warn!("could not remove a deleted note's partner conversation: {e}");
    }
    notes::delete(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn move_note(
    app: AppHandle,
    id: String,
    folder_id: String,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    let was_in_vault = notes::in_vault(&pool, &id).await?;
    // Move first (it fails when the vault is locked and must be sealed), then
    // drop what a model could have kept of the note.
    let note = notes::move_note(&pool, &id, &folder_id).await?;
    after_move(&app, &id, was_in_vault, &folder_id).await;
    Ok(note)
}

/// What every move of a note must do after `notes::move_note`: into the vault,
/// its comment threads and their engine conversations go (a model may have
/// kept the note there), and so does its partner conversation; out of it, the
/// note becomes searchable again.
pub(crate) async fn after_move(app: &AppHandle, id: &str, was_in_vault: bool, folder_id: &str) {
    let entering = folder_id == crate::db::VAULT && !was_in_vault;
    if entering {
        if let Err(e) = super::comments::purge_threads(app, id).await {
            tracing::warn!("could not remove a vault note's comment threads: {e}");
        }
        if let Err(e) = super::partner::purge_partner(app, id).await {
            tracing::warn!("could not remove a vault note's partner conversation: {e}");
        }
        // What the user did with its proposed edits is note text too.
        if let Ok(pool) = pool(app) {
            if let Err(e) = crate::db::style_evidence::purge_note(&pool, id).await {
                tracing::warn!("could not remove a vault note's style evidence: {e}");
            }
        }
    }
    if was_in_vault && folder_id != crate::db::VAULT {
        reindex_in_background(app, id);
    }
}

#[tauri::command]
pub async fn list_tags(app: AppHandle) -> Result<Vec<tags::Tag>, String> {
    tags::list(&pool(&app)?).await
}

#[tauri::command]
pub async fn create_tag(app: AppHandle, name: String) -> Result<tags::Tag, String> {
    tags::create_tag(&pool(&app)?, &name).await
}

#[tauri::command]
pub async fn rename_tag(app: AppHandle, id: String, name: String) -> Result<(), String> {
    tags::rename(&pool(&app)?, &id, &name).await
}

#[tauri::command]
pub async fn delete_tag(app: AppHandle, id: String) -> Result<(), String> {
    tags::delete(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn tags_for_note(app: AppHandle, note_id: String) -> Result<Vec<tags::Tag>, String> {
    tags::for_note(&pool(&app)?, &note_id).await
}

#[tauri::command]
pub async fn set_note_tags(
    app: AppHandle,
    note_id: String,
    tag_ids: Vec<String>,
) -> Result<(), String> {
    let pool = pool(&app)?;
    if notes::in_vault(&pool, &note_id).await? {
        return Err("Notes in the vault do not take tags".to_string());
    }
    tags::set_note_tags(&pool, &note_id, &tag_ids, "user").await
}

/// The tag ids each listed note or source carries, keyed `note:{id}` /
/// `source:{id}` (the notes list's tag dialog shows which are shared).
#[tauri::command]
pub async fn tags_for_items(
    app: AppHandle,
    items: Vec<tags::TagTarget>,
) -> Result<std::collections::HashMap<String, Vec<String>>, String> {
    tags::for_targets(&pool(&app)?, &items).await
}

/// Add and remove tags on several notes and sources at once. Vault notes
/// take no tags: any in the list refuses the whole edit.
#[tauri::command]
pub async fn edit_item_tags(
    app: AppHandle,
    items: Vec<tags::TagTarget>,
    add: Vec<String>,
    remove: Vec<String>,
) -> Result<(), String> {
    let pool = pool(&app)?;
    for item in &items {
        if item.kind == tags::TargetKind::Note && notes::in_vault(&pool, &item.id).await? {
            return Err("Notes in the vault do not take tags".to_string());
        }
    }
    tags::edit_targets(&pool, &items, &add, &remove).await
}

#[tauri::command]
pub async fn list_versions(
    app: AppHandle,
    note_id: String,
) -> Result<Vec<versions::VersionMeta>, String> {
    versions::list(&pool(&app)?, &note_id).await
}

#[tauri::command]
pub async fn get_version(app: AppHandle, version_id: String) -> Result<versions::Version, String> {
    versions::get(&pool(&app)?, &version_id).await
}

#[tauri::command]
pub async fn restore_version(
    app: AppHandle,
    note_id: String,
    version_id: String,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    let note = versions::restore(&pool, &note_id, &version_id).await?;
    notes::set_last_note_id(&pool, Some(&note_id)).await?;
    reindex_in_background(&app, &note_id);
    Ok(note)
}

#[tauri::command]
pub async fn set_last_note(app: AppHandle, note_id: Option<String>) -> Result<(), String> {
    notes::set_last_note_id(&pool(&app)?, note_id.as_deref()).await
}

#[tauri::command]
pub async fn take_initial_note(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<String>, String> {
    // Opened on a note: that one (the frontend opens it the normal way, so a
    // locked vault note asks for the password as usual).
    if let Some(id) = crate::windows::take_open_on(window.label()) {
        let _ = crate::windows::take_restore(window.label());
        return Ok(Some(id));
    }
    if !crate::windows::take_restore(window.label()) {
        return Ok(None);
    }
    notes::get_last_note_id(&pool(&app)?).await
}

/// The close/idle snapshot (version rule 2). Idempotent while nothing
/// changed, so the frontend can call it on every idle tick.
#[tauri::command]
pub async fn snapshot_note(app: AppHandle, note_id: String) -> Result<bool, String> {
    Ok(
        versions::snapshot_if_changed(&pool(&app)?, &note_id, "edit")
            .await?
            .is_some(),
    )
}

/// Save a named, pinned milestone of the note's current state (rule 8).
/// The frontend flushes unsaved typing first.
#[tauri::command]
pub async fn save_milestone(
    app: AppHandle,
    note_id: String,
    label: String,
) -> Result<versions::VersionMeta, String> {
    versions::save_milestone(&pool(&app)?, &note_id, &label).await
}

/// Name a version (null or empty clears the name).
#[tauri::command]
pub async fn label_version(
    app: AppHandle,
    version_id: String,
    label: Option<String>,
) -> Result<(), String> {
    versions::set_label(&pool(&app)?, &version_id, label.as_deref()).await
}

/// Pin or unpin a version; pinned versions are never thinned.
#[tauri::command]
pub async fn pin_version(app: AppHandle, version_id: String, pinned: bool) -> Result<(), String> {
    versions::set_pinned(&pool(&app)?, &version_id, pinned).await
}

#[tauri::command]
pub async fn list_filing_log(
    app: AppHandle,
    note_id: Option<String>,
) -> Result<Vec<filing::FilingEntry>, String> {
    filing::list(&pool(&app)?, note_id.as_deref()).await
}

#[tauri::command]
pub async fn undo_filing(app: AppHandle, entry_id: String) -> Result<(), String> {
    filing::undo(&pool(&app)?, &entry_id).await
}

/// Where the user was reading in a note (UTF-8 byte offset), so it reopens there.
#[tauri::command]
pub async fn get_note_position(app: AppHandle, id: String) -> Result<Option<i64>, String> {
    notes::get_position(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn set_note_position(app: AppHandle, id: String, offset: i64) -> Result<(), String> {
    notes::set_position(&pool(&app)?, &id, offset).await
}
