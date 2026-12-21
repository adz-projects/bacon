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
    let (session, run_id) = crate::turns::request_stop_target(&key);
    if let Ok(client) = crate::bigtiny::client::ensure_client(&app) {
        if let Some(run_id) = run_id {
            crate::bigtiny::cartridges::cancel_run(&client, &run_id).await;
        } else if let Some(session) = session {
            crate::bigtiny::chat::cancel(&client, &session).await;
        }
    }
    Ok(())
}
