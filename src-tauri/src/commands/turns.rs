//! Stop: the composers' Send button turns into Stop while a reply is on its
//! way (`crate::turns`).

use tauri::AppHandle;

/// Stop the running turn of a chat surface: `kind` is `ask` (Ask everything
/// and folder chat; `id` = the conversation), `comment` (`id` = the thread)
/// or `partner` (`id` = the note). Stopping a turn that has already ended is
/// a no-op. What the model had written so far stays in the conversation.
#[tauri::command]
pub async fn stop_turn(app: AppHandle, kind: String, id: String) -> Result<(), String> {
    let key = match kind.as_str() {
        "ask" => crate::turns::ask_key(&id),
        "comment" => crate::turns::comment_key(&id),
        "partner" => crate::turns::partner_key(&id),
        _ => return Err("Nothing to stop there".to_string()),
    };
    if let Some(session) = crate::turns::request_stop(&key) {
        if let Ok(client) = crate::bigtiny::client::ensure_client(&app) {
            crate::bigtiny::chat::cancel(&client, &session).await;
        }
    }
    Ok(())
}
