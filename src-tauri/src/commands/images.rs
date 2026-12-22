//! Keeping and showing the pictures in notes (see [`crate::images`]).

use tauri::AppHandle;

use super::pool;
use crate::images;

/// Keep a pasted picture (base64) and return the address the note uses.
#[tauri::command]
pub async fn save_image(app: AppHandle, note_id: String, data: String) -> Result<String, String> {
    if crate::db::notes::in_vault(&pool(&app)?, &note_id).await? {
        return Err("Pictures can’t be kept in the vault: they would not be encrypted".to_string());
    }
    let dir = images::dir()?;
    tokio::task::spawn_blocking(move || images::save(&dir, &data))
        .await
        .map_err(|e| format!("could not save the picture: {e}"))?
}

/// A picture as a data URL: one of Bacon's own, or one on the web, which is
/// asked for only when the user clicks it.
#[tauri::command]
pub async fn load_image(url: String) -> Result<String, String> {
    if images::file_name(&url).is_some() {
        let dir = images::dir()?;
        return tokio::task::spawn_blocking(move || images::data_url(&images::read(&dir, &url)?))
            .await
            .map_err(|e| format!("could not read the picture: {e}"))?;
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Bacon can’t open that picture".to_string());
    }
    let resp = crate::util::http_client()
        .get(&url)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| {
            tracing::warn!("could not fetch a picture: {}", e.without_url());
            "Could not fetch that picture".to_string()
        })?;
    if !resp.status().is_success() {
        return Err(format!("The picture’s site answered {}", resp.status()));
    }
    let bytes = super::sources::read_capped(resp, images::MAX_BYTES).await?;
    images::data_url(&bytes)
}
