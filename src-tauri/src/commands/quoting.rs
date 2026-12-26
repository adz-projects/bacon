//! Which chats hold a note's text. Moving a note into the vault ends its own
//! comments and partner chat, but its passages may have been sent in other
//! conversations too, and the engine keeps every prompt. Those chats are the
//! user's, with other things in them, so Bacon lists them and the user decides
//! which to delete.

use futures_util::StreamExt;
use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use tauri::AppHandle;

use super::pool;
use crate::bigtiny::client::BigTinyClient;

/// Transcripts read at a time.
const AT_ONCE: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuotingChat {
    /// `ask`, `folder`, `comment` or `partner`.
    pub kind: String,
    /// What deletes it: the conversation, the thread, or the note whose
    /// partner chat it is.
    pub id: String,
    pub title: String,
    /// The folder, or the note, it belongs to.
    pub place: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Quoting {
    pub chats: Vec<QuotingChat>,
    /// Chats whose transcript could not be read.
    pub unchecked: usize,
}

/// The chats that were sent text from any of these notes, other than the
/// notes' own (which go with the move).
#[tauri::command]
pub async fn chats_quoting_notes(app: AppHandle, note_ids: Vec<String>) -> Result<Quoting, String> {
    let chats = other_chats(&pool(&app)?, &note_ids).await?;
    if chats.is_empty() {
        return Ok(Quoting::default());
    }
    let client = crate::bigtiny::client::ensure_client(&app)?;
    let (client, note_ids) = (&client, &note_ids);
    let read: Vec<(QuotingChat, Result<bool, String>)> = futures_util::stream::iter(chats)
        .map(|(chat, session)| async move {
            let held = holds_any(client, &session, note_ids).await;
            (chat, held)
        })
        .buffered(AT_ONCE)
        .collect()
        .await;
    let mut out = Quoting::default();
    for (chat, held) in read {
        match held {
            Ok(true) => out.chats.push(chat),
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("could not check a chat for a note's text: {e}");
                out.unchecked += 1;
            }
        }
    }
    Ok(out)
}

/// Every chat with an engine session, with it, apart from the notes' own.
async fn other_chats(
    pool: &SqlitePool,
    note_ids: &[String],
) -> Result<Vec<(QuotingChat, String)>, String> {
    let ids = serde_json::to_string(note_ids).map_err(|e| e.to_string())?;
    let rows = sqlx::query_as::<_, (String, String, String, Option<String>, String)>(
        "SELECT kind, id, title, place, session_id FROM (
             SELECT CASE WHEN c.scope_folder_id IS NULL THEN 'ask' ELSE 'folder' END AS kind,
                    c.id AS id, c.title AS title, f.name AS place,
                    c.session_id AS session_id, c.created_at AS at
             FROM conversations c LEFT JOIN folders f ON f.id = c.scope_folder_id
             UNION ALL
             SELECT 'comment', t.id, t.anchor_quote, n.title, t.session_id, NULL
             FROM comment_threads t JOIN notes n ON n.id = t.note_id
             WHERE t.note_id NOT IN (SELECT value FROM json_each(?1))
             UNION ALL
             SELECT 'partner', p.note_id, n.title, NULL, p.session_id, p.created_at
             FROM note_partners p JOIN notes n ON n.id = p.note_id
             WHERE p.note_id NOT IN (SELECT value FROM json_each(?1))
         )
         WHERE session_id IS NOT NULL AND session_id <> ''
         ORDER BY at DESC",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(kind, id, title, place, session)| {
            (
                QuotingChat {
                    kind,
                    id,
                    title,
                    place,
                },
                session,
            )
        })
        .collect())
}

async fn holds_any(
    client: &BigTinyClient,
    session_id: &str,
    note_ids: &[String],
) -> Result<bool, String> {
    let rows = match client
        .get_json(&format!("/api/chat/{session_id}/history"))
        .await
    {
        Ok(rows) => rows,
        // The engine no longer has it, so it holds nothing.
        Err(e) if e.contains("404") => return Ok(false),
        Err(e) => return Err(e),
    };
    let rows = rows
        .as_array()
        .ok_or("the engine's history was not a list")?;
    Ok(rows
        .iter()
        .any(|row| note_ids.iter().any(|id| holds_text(row, id))))
}

/// Whether one stored message carries text from the note. Being named is not
/// enough: every Ask question goes with a map of the whole library, which has
/// each note's id and title.
fn holds_text(row: &Value, note_id: &str) -> bool {
    let raw = row.to_string();
    if !raw.contains(note_id) {
        return false;
    }
    // A passage of it, sent, found by a search or cited.
    raw.contains(&format!("note:{note_id}:"))
        // The model read it whole.
        || (row["role"] != "user" && raw.contains("bacon_read_note"))
        // Text selected in it went with a question.
        || (raw.contains("<selected_text>")
            && raw.contains(&format!("[{note_id}] open while they ask")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{comments, conversations, folders, notes, partners, test_pool};
    use serde_json::json;

    #[test]
    fn a_chat_holds_a_note_by_its_text_not_its_name() {
        let row = |role: &str, content: &str| json!({ "role": role, "content": content });
        for (held, row) in [
            (true, row("user", "<passages>\n[chunk:note:note_a:0]\nText")),
            (true, row("assistant", "It rose [chunk:note:note_a:3].")),
            (
                true,
                row("tool", r#"{"hits":[{"chunk_id":"note:note_a:1"}]}"#),
            ),
            (
                true,
                json!({ "role": "assistant", "content": "", "tool_calls":
                    r#"[{"name":"bacon_read_note","arguments":"{\"note_id\":\"note_a\"}"}]"# }),
            ),
            (
                true,
                row(
                    "user",
                    "The user has the note \"A\" [note_a] open while they ask, so…\n\
                     <selected_text>\nText\n</selected_text>",
                ),
            ),
            // The library map, another note, and one whose id starts the same.
            (false, row("user", "<library_map>\n- A [note_a], 200 words")),
            (false, row("user", "[chunk:note:note_b:0]\nText")),
            (false, row("user", "[chunk:note:note_ab:0]\nText")),
            (
                false,
                row(
                    "user",
                    "The user has the note \"B\" [note_b] open while they ask, so…\n\
                     <selected_text>\nText\n</selected_text>\n- A [note_a]",
                ),
            ),
        ] {
            assert_eq!(holds_text(&row, "note_a"), held, "{row}");
        }
    }

    #[tokio::test]
    async fn every_chat_but_the_notes_own_is_checked() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let moving = notes::create_note(&pool, None, "Moving").await.unwrap();
        let other = notes::create_note(&pool, None, "Other").await.unwrap();
        for (scope, title, session) in [
            (None, "A question", Some("s-ask")),
            (Some(folder.id.as_str()), "Its question", Some("s-folder")),
            (None, "Never asked", None),
        ] {
            let conv = conversations::create(&pool, scope, title).await.unwrap();
            if let Some(s) = session {
                conversations::set_session(&pool, &conv.id, s)
                    .await
                    .unwrap();
            }
        }
        for note in [&moving, &other] {
            notes::update(&pool, &note.id, None, Some("quoted"))
                .await
                .unwrap();
            let thread = comments::create_thread(&pool, &note.id, 0, 6, "quoted")
                .await
                .unwrap();
            comments::set_session(&pool, &thread.id, &format!("s-comment-{}", note.title))
                .await
                .unwrap();
            partners::ensure(&pool, &note.id).await.unwrap();
            partners::set_session(&pool, &note.id, &format!("s-partner-{}", note.title))
                .await
                .unwrap();
        }
        let found = other_chats(&pool, std::slice::from_ref(&moving.id))
            .await
            .unwrap();
        let mut seen: Vec<(&str, &str, Option<&str>)> = found
            .iter()
            .map(|(c, session)| (c.kind.as_str(), session.as_str(), c.place.as_deref()))
            .collect();
        seen.sort_unstable();
        assert_eq!(
            seen,
            [
                ("ask", "s-ask", None),
                ("comment", "s-comment-Other", Some("Other")),
                ("folder", "s-folder", Some("Work")),
                ("partner", "s-partner-Other", None),
            ]
        );
    }
}
