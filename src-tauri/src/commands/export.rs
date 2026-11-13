//! Export commands: pre-export checks, Word, per-table CSV, folder list CSV.
//! All deterministic — no model in the path.

use tauri::AppHandle;

use crate::db::{notes, sources, tags};
use crate::export::{self, ExportCheck};

use super::pool;

#[tauri::command]
pub async fn preexport_checks(app: AppHandle, note_id: String) -> Result<Vec<ExportCheck>, String> {
    let note = notes::get(&pool(&app)?, &note_id).await?;
    Ok(export::preexport_checks(&note.body_md))
}

#[tauri::command]
pub async fn export_note_docx(app: AppHandle, note_id: String, dest: String) -> Result<(), String> {
    let note = notes::get(&pool(&app)?, &note_id).await?;
    let dest = std::path::PathBuf::from(dest);
    let title = note.title.clone();
    let body = note.body_md.clone();
    tokio::task::spawn_blocking(move || export::export_docx(&title, &body, &dest))
        .await
        .map_err(|e| format!("export task panicked: {e}"))?
}

#[tauri::command]
pub async fn export_note_csv(
    app: AppHandle,
    note_id: String,
    dest_dir: String,
) -> Result<Vec<String>, String> {
    let note = notes::get(&pool(&app)?, &note_id).await?;
    let dir = std::path::PathBuf::from(dest_dir);
    let title = note.title.clone();
    let body = note.body_md.clone();
    let paths = tokio::task::spawn_blocking(move || export::export_tables_csv(&title, &body, &dir))
        .await
        .map_err(|e| format!("export task panicked: {e}"))??;
    Ok(paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

#[tauri::command]
pub async fn export_folder_csv(
    app: AppHandle,
    folder_id: String,
    dest: String,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let folder = crate::db::folders::list(&pool)
        .await?
        .into_iter()
        .find(|f| f.id == folder_id)
        .ok_or("That folder does not exist")?;
    let notes_in = notes::list(&pool, Some(&folder_id), None).await?;
    let mut rows = Vec::new();
    for summary in notes_in {
        let tag_names: Vec<String> = tags::for_note(&pool, &summary.id)
            .await?
            .into_iter()
            .map(|t| t.name)
            .collect();
        let full = notes::get(&pool, &summary.id).await?;
        rows.push((
            full.title,
            folder.name.clone(),
            tag_names.join("; "),
            full.created_at,
            full.updated_at,
        ));
    }
    let dest = std::path::PathBuf::from(dest);
    tokio::task::spawn_blocking(move || export::export_folder_csv(&rows, &dest))
        .await
        .map_err(|e| format!("export task panicked: {e}"))?
}

/// Sources are exported as their extracted text (the original file already
/// lives in Bacon's data dir; Word/CSV apply to notes).
#[tauri::command]
pub async fn export_source_text(
    app: AppHandle,
    source_id: String,
    dest: String,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let source = sources::get(&pool, &source_id).await?;
    let text = sources::text(&pool, &source_id).await?;
    let header = format!("{}\nOrigin: {}\n\n", source.title, source.origin);
    std::fs::write(&dest, format!("{header}{text}")).map_err(|e| format!("{dest}: {e}"))
}
