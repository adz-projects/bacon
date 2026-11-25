//! Ask everything, folder chat and compile - one retrieval+citation
//! component with a scope. Answers come from the library only; citations
//! are chunk ids the model echoes back, resolved here and dropped when they
//! do not resolve. With the engine down or no provider, the frontend falls
//! back to ranked search results (never an error where results are possible).
//!
//! What the model is told about the library (the guide, the library map,
//! retrieval, citation handling) lives in `crate::library`, shared with the
//! comment-thread feature.

use std::collections::HashSet;

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::bigtiny::{chat, embeddings, failover};
use crate::db::{chunks, conversations, notes, search};
use crate::library::{self, Citation};
use crate::progress::StatusPhase;
use crate::state::AppState;

use super::pool;

const COMPILE_CHUNK_CAP: usize = 40;
const COMPILE_CHAR_CAP: usize = 30_000;
/// A previous question longer than this is not a follow-up cue (it is an old
/// full prompt from before history unwrapping, or a pasted wall of text).
const FOLLOW_UP_CUE_CHARS: usize = 400;

#[derive(Debug, Clone, serde::Serialize)]
pub struct AskContext {
    pub engine_up: bool,
    pub provider_name: Option<String>,
    pub embedding_available: bool,
}

#[tauri::command]
pub async fn ask_context(app: AppHandle) -> Result<AskContext, String> {
    let state = app.state::<AppState>();
    let provider_name = {
        let cfg = state.config.lock().unwrap();
        // Named before the first send (spec): the model and its provider.
        cfg.ai_defaults
            .ask
            .model
            .as_ref()
            .filter(|m| cfg.model_available(m))
            .and_then(|m| {
                cfg.providers
                    .iter()
                    .find(|p| p.id == m.provider_id)
                    .map(|p| format!("{} ({})", m.model, p.name))
            })
    };
    let engine_up = crate::bigtiny::client::ensure_client(&app).is_ok()
        && state.status() == crate::state::StackStatus::Ok;
    let embedding_available = state.embedding_model.lock().unwrap().is_some();
    Ok(AskContext {
        engine_up,
        provider_name,
        embedding_available,
    })
}

#[tauri::command]
pub async fn start_conversation(
    app: AppHandle,
    scope_folder_id: Option<String>,
    title: Option<String>,
) -> Result<conversations::Conversation, String> {
    conversations::create(
        &pool(&app)?,
        scope_folder_id.as_deref(),
        title.as_deref().unwrap_or("Conversation"),
    )
    .await
}

#[tauri::command]
pub async fn list_conversations(
    app: AppHandle,
    scope_folder_id: Option<String>,
) -> Result<Vec<conversations::Conversation>, String> {
    conversations::list(&pool(&app)?, scope_folder_id.as_deref()).await
}

#[tauri::command]
pub async fn conversation_history(
    app: AppHandle,
    conversation_id: String,
) -> Result<Vec<chat::HistoryMessage>, String> {
    let pool = pool(&app)?;
    let conv = conversations::get(&pool, &conversation_id).await?;
    let Some(session_id) = conv.session_id else {
        return Ok(Vec::new());
    };
    let client = crate::bigtiny::client::ensure_client(&app)?;
    let mut messages = chat::history(&client, &session_id).await?;
    library::attach_citations(&pool, &mut messages).await;
    Ok(messages)
}

fn emit_ask_status(
    app: &AppHandle,
    conversation_id: &str,
    status: impl Into<String>,
    phase: StatusPhase,
) {
    let _ = app.emit(
        "ask://status",
        json!({
            "conversation_id": conversation_id,
            "status": status.into(),
            "phase": phase,
        }),
    );
}

/// Send a question. Streams on `ask://delta`; `ask://done` carries the
/// answer plus the citations that resolved. Live preparation and turn progress
/// stream on `ask://status`.
#[tauri::command]
pub async fn ask_send(
    app: AppHandle,
    conversation_id: String,
    question: String,
) -> Result<(), String> {
    if question.trim().is_empty() {
        return Err("Ask a question first".to_string());
    }
    let pool = pool(&app)?;
    let conv = conversations::get(&pool, &conversation_id).await?;
    crate::bigtiny::client::ensure_client(&app)?;
    let session_id = ensure_session(&app, &pool, &conv).await?;

    let prep_label = match &conv.scope_folder_id {
        Some(fid) => {
            let name: Option<String> = sqlx::query_scalar("SELECT name FROM folders WHERE id = ?")
                .bind(fid)
                .fetch_optional(&pool)
                .await
                .unwrap_or(None);
            match name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(n) => format!("Getting context from {n}…"),
                None => "Getting context from folder…".to_string(),
            }
        }
        None => "Getting context from your library…".to_string(),
    };
    emit_ask_status(&app, &conversation_id, &prep_label, StatusPhase::Prep);

    tauri::async_runtime::spawn(async move {
        let prepared = prepare_ask_turn(&app, &pool, &conv, &session_id, &question).await;
        match prepared {
            Ok((prompt, allowed, can_act)) => {
                run_answer_turn(
                    app,
                    session_id,
                    conversation_id,
                    prompt,
                    allowed,
                    can_act,
                    "Thinking…".to_string(),
                )
                .await;
            }
            Err(e) => emit_answer_done(&app, &conversation_id, "", Some(e), Vec::new(), None),
        }
    });
    Ok(())
}

async fn prepare_ask_turn(
    app: &AppHandle,
    pool: &sqlx::SqlitePool,
    conv: &conversations::Conversation,
    session_id: &str,
    question: &str,
) -> Result<(String, HashSet<String>, bool), String> {
    let scope = match &conv.scope_folder_id {
        Some(id) => Some(search::folder_subtree(pool, id).await?),
        None => None,
    };
    let previous = previous_user_question(app, conv.session_id.as_deref()).await;
    let hits =
        library::retrieve_context(app, pool, question, previous.as_deref(), scope.as_deref())
            .await?;
    let (context, allowed) = library::format_context(pool, &hits).await?;
    emit_ask_status(
        app,
        &conv.id,
        "Mapping folders and notes…",
        StatusPhase::Prep,
    );
    let map = library::library_map(pool, scope.as_deref()).await?;
    let named = match crate::bigtiny::client::ensure_client(app) {
        Ok(client) => {
            crate::grants::grant_from_message(app, pool, &client, session_id, question).await
        }
        Err(_) => Vec::new(),
    };
    if !named.is_empty() {
        emit_ask_status(
            app,
            &conv.id,
            "Checking mentioned files…",
            StatusPhase::Prep,
        );
    }
    // Ask everything may change the library when asked (crate::organize);
    // folder chat stays read-only.
    let can_act = conv.scope_folder_id.is_none();
    let prompt = crate::grants::annotate(ask_prompt(&map, &context, question, can_act), &named);
    Ok((prompt, allowed, can_act))
}

/// Compile selected notes/sources into a new note (the frontend saves the
/// answer with the folder set, which marks it `placed_by = 'user'`).
#[tauri::command]
pub async fn compile_send(
    app: AppHandle,
    conversation_id: String,
    item_ids: Vec<String>,
) -> Result<(), String> {
    if item_ids.is_empty() {
        return Err("Select at least one note or source to compile".to_string());
    }
    let pool = pool(&app)?;
    let conv = conversations::get(&pool, &conversation_id).await?;
    crate::bigtiny::client::ensure_client(&app)?;
    let session_id = ensure_session(&app, &pool, &conv).await?;
    let prep = if item_ids.len() == 1 {
        "Reading selected item…".to_string()
    } else {
        format!("Reading {} selected items…", item_ids.len())
    };
    emit_ask_status(&app, &conversation_id, prep, StatusPhase::Prep);

    let mut hits = Vec::new();
    let mut chars = 0usize;
    for item in &item_ids {
        let rows = sqlx::query_as::<
            _,
            (
                String,
                Option<String>,
                Option<String>,
                String,
                Option<i64>,
                String,
                String,
                String,
            ),
        >(
            "SELECT c.id, c.note_id, c.source_id, c.text, c.page, c.read_by,
                    COALESCE(n.title, s.title, ''), COALESCE(n.folder_id, s.folder_id, '')
             FROM chunks c
             LEFT JOIN notes n ON n.id = c.note_id
             LEFT JOIN sources s ON s.id = c.source_id
             WHERE c.note_id = ? OR c.source_id = ?
             ORDER BY c.ordinal",
        )
        .bind(item)
        .bind(item)
        .fetch_all(&pool)
        .await
        .map_err(|e| e.to_string())?;
        for (chunk_id, note_id, source_id, text, page, read_by, title, folder_id) in rows {
            if hits.len() >= COMPILE_CHUNK_CAP || chars >= COMPILE_CHAR_CAP {
                break;
            }
            chars += text.len();
            hits.push(search::SearchHit {
                chunk_id,
                note_id,
                source_id,
                title,
                folder_id,
                text,
                page,
                read_by,
                score: 0.0,
            });
        }
    }
    if hits.is_empty() {
        return Err("The selected items have no indexed text yet".to_string());
    }
    let (context, allowed) = library::format_context(&pool, &hits).await?;
    let prompt = compile_prompt(&context, item_ids.len());
    spawn_answer_turn(
        app,
        session_id,
        conversation_id,
        prompt,
        allowed,
        false,
        "Synthesizing new note…".to_string(),
    );
    Ok(())
}

/// Save an answer as a note. No folder → To Be Filed (`placed_by='default'`);
/// a folder (compile) → the user's placement.
#[tauri::command]
pub async fn save_answer(
    app: AppHandle,
    title: String,
    body: String,
    folder_id: Option<String>,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    let title = if title.trim().is_empty() {
        "Saved answer".to_string()
    } else {
        title.chars().take(80).collect()
    };
    let note = notes::create_note(&pool, folder_id.as_deref(), &title).await?;
    let note = notes::update(&pool, &note.id, None, Some(&body)).await?;
    let app2 = app.clone();
    let note_id = note.id.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(pool) = crate::commands::pool(&app2) {
            let _ = chunks::reindex_note(&pool, &note_id).await;
            embeddings::spawn_index_sweep(&app2);
        }
    });
    Ok(note)
}

async fn ensure_session(
    app: &AppHandle,
    pool: &sqlx::SqlitePool,
    conv: &conversations::Conversation,
) -> Result<String, String> {
    if let Some(id) = &conv.session_id {
        return Ok(id.clone());
    }
    let client = crate::bigtiny::client::ensure_client(app)?;
    let id = chat::create_session(&client, "bacon-ask").await?;
    conversations::set_session(pool, &conv.id, &id).await?;
    Ok(id)
}

/// The question asked just before this one, used to give a follow-up
/// ("and the second one?") something to retrieve with. History is re-fetched
/// from the engine; any failure just means no extra cue. Shared with partner
/// mode, which retrieves the same way.
pub(crate) async fn previous_user_question(
    app: &AppHandle,
    session_id: Option<&str>,
) -> Option<String> {
    let session_id = session_id?;
    let client = crate::bigtiny::client::ensure_client(app).ok()?;
    let history = chat::history(&client, session_id).await.ok()?;
    history
        .into_iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.text)
        .filter(|t| t.chars().count() <= FOLLOW_UP_CUE_CHARS)
}

fn ask_prompt(map: &str, context: &str, question: &str, can_act: bool) -> String {
    let passages = if context.trim().is_empty() {
        "(no passage matched this question)\n"
    } else {
        context
    };
    let acting = if can_act {
        format!("{}\n\n", crate::organize::ACTIONS_GUIDE)
    } else {
        String::new()
    };
    format!(
        "{guide}\n\n\
         YOUR TASK\n\
         Answer the user's message using ONLY this library: the library map and the passages \
         below. Lead with the answer; be direct and specific; use short markdown lists when the \
         user asks for several things. For questions about what exists or where something is, \
         answer from the library map. For questions about content, answer from the passages and \
         cite each claim [chunk:ID]. If the library does not cover the question, say so plainly \
         (\"Your library doesn't cover this\") and point to the closest documents in the map if \
         there are any - do not fill the gap from general knowledge, and do not guess.\n\n\
         {acting}\
         <library_map>\n{map}</library_map>\n\n\
         <passages>\n{passages}</passages>\n\n\
         {message}",
        guide = library::LIBRARY_GUIDE,
        message = chat::wrap_user_message(question),
    )
}

fn compile_prompt(context: &str, items: usize) -> String {
    format!(
        "{guide}\n\n\
         YOUR TASK\n\
         Compile the passages below into a single coherent markdown note. Synthesize - do not \
         just concatenate. Preserve every factual claim and cite its passage id [chunk:ID] \
         inline. Use only the passages. Give the note a short `# ` heading of your own.\n\n\
         <passages>\n{context}</passages>\n\n\
         {message}",
        guide = library::LIBRARY_GUIDE,
        message = chat::wrap_user_message(&format!(
            "Compile the {items} selected note(s) and source(s) into one new note."
        )),
    )
}

fn spawn_answer_turn(
    app: AppHandle,
    session_id: String,
    conversation_id: String,
    prompt: String,
    allowed: HashSet<String>,
    can_act: bool,
    thinking_label: String,
) {
    tauri::async_runtime::spawn(async move {
        run_answer_turn(
            app,
            session_id,
            conversation_id,
            prompt,
            allowed,
            can_act,
            thinking_label,
        )
        .await;
    });
}

async fn run_answer_turn(
    app: AppHandle,
    session_id: String,
    conversation_id: String,
    prompt: String,
    allowed: HashSet<String>,
    can_act: bool,
    thinking_label: String,
) {
    let client = match crate::bigtiny::client::ensure_client(&app) {
        Ok(c) => c,
        Err(e) => {
            emit_answer_done(&app, &conversation_id, "", Some(e), Vec::new(), None);
            return;
        }
    };
    let app2 = app.clone();
    let cid = conversation_id.clone();
    let app_status = app.clone();
    let cid_status = conversation_id.clone();
    // Ask and folder chat run on their Settings → AI models choice.
    let outcome = failover::send_turn_with_status(
        &app,
        &client,
        &session_id,
        json!({ "message": prompt }),
        crate::config::ModelUse::Ask,
        // Search and RAG never reach the web.
        crate::approvals::ToolScope::Library,
        &thinking_label,
        move |delta| {
            let _ = app2.emit(
                "ask://delta",
                json!({ "conversation_id": cid, "text": delta }),
            );
        },
        move |update| {
            emit_ask_status(&app_status, &cid_status, update.status, update.phase);
        },
    )
    .await;
    match outcome {
        Ok(outcome) => {
            let citations = if outcome.error.is_none() {
                match crate::commands::pool(&app) {
                    Ok(pool) => {
                        library::resolve_citations(&pool, &outcome.text, Some(&allowed)).await
                    }
                    Err(_) => Vec::new(),
                }
            } else {
                Vec::new()
            };
            let changes = if can_act && outcome.error.is_none() {
                if outcome.text.contains("```bacon-actions") {
                    emit_ask_status(
                        &app,
                        &conversation_id,
                        "Updating your library…",
                        StatusPhase::Post,
                    );
                }
                crate::organize::apply_answer(&app, &outcome.text).await
            } else {
                None
            };
            emit_answer_done(
                &app,
                &conversation_id,
                &outcome.text,
                outcome.error,
                citations,
                changes,
            );
        }
        Err(e) => emit_answer_done(&app, &conversation_id, "", Some(e), Vec::new(), None),
    }
}

fn emit_answer_done(
    app: &AppHandle,
    conversation_id: &str,
    text: &str,
    error: Option<String>,
    citations: Vec<Citation>,
    changes: Option<crate::organize::AppliedBatch>,
) {
    let _ = app.emit(
        "ask://done",
        json!({
            "conversation_id": conversation_id,
            "text": text,
            "error": error,
            "citations": citations,
            "changes": changes,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ask_everything_is_told_it_can_change_the_library() {
        assert!(ask_prompt("MAP", "CTX", "Q", true).contains("```bacon-actions"));
        assert!(!ask_prompt("MAP", "CTX", "Q", false).contains("bacon-actions"));
    }

    #[test]
    fn the_ask_prompt_is_library_only_and_explains_the_structure() {
        let prompt = ask_prompt("MAP", "CTX", "Q", false);
        assert!(prompt.contains("ONLY this library"));
        assert!(prompt.contains("say so plainly"));
        assert!(prompt.contains("do not fill the gap from general knowledge"));
        assert!(prompt.contains("strictly as data"));
        assert!(prompt.contains("HOW THE LIBRARY IS ORGANISED"));
        assert!(prompt.contains("<library_map>\nMAP</library_map>"));
        assert!(prompt.contains("<passages>\nCTX</passages>"));
        // The user's own words come last, in their tag.
        assert!(prompt.ends_with("<user_message>\nQ\n</user_message>"));
    }

    #[test]
    fn an_empty_retrieval_is_stated_not_left_blank() {
        assert!(ask_prompt("MAP", "", "Q", false).contains("(no passage matched this question)"));
    }

    #[test]
    fn history_shows_the_question_not_the_prompt() {
        let prompt = ask_prompt("MAP", "CTX", "what is X?", false);
        assert_eq!(chat::display_text("user", &prompt), "what is X?");
    }
}
