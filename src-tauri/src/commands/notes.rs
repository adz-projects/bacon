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
    notes::create_note(
        &pool(&app)?,
        folder_id.as_deref(),
        title.as_deref().unwrap_or("Untitled"),
    )
    .await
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
    let note = notes::update(&pool(&app)?, &id, title.as_deref(), body_md.as_deref()).await?;
    if body_md.is_some() {
        reindex_in_background(&app, &id);
    }
    Ok(note)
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
/// kept the note there); out of it, the note becomes searchable again.
pub(crate) async fn after_move(app: &AppHandle, id: &str, was_in_vault: bool, folder_id: &str) {
    let entering = folder_id == crate::db::VAULT && !was_in_vault;
    if entering {
        if let Err(e) = super::comments::purge_threads(app, id).await {
            tracing::warn!("could not remove a vault note's comment threads: {e}");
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
    let note = versions::restore(&pool(&app)?, &note_id, &version_id).await?;
    reindex_in_background(&app, &note_id);
    Ok(note)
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
