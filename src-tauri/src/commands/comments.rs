//! Comment threads: one engine session per thread, the note and selection
//! sent as quoted data, proposed edits parsed from fenced `edit` blocks into
//! suggestions. The model never writes to a note — acceptance is a user
//! action (commands below), and it snapshots a version first.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::bigtiny::chat;
use crate::db::{comments, notes};
use crate::library::{self, Citation};

use super::pool;

/// Passages from the rest of the library that go into a comment's prompt, and
/// how much of the commented text is used as a retrieval cue.
const COMMENT_PASSAGES: usize = 10;
const QUOTE_CUE_CHARS: usize = 300;

#[derive(Debug, Clone, Serialize)]
pub struct ThreadView {
    #[serde(flatten)]
    pub thread: comments::CommentThread,
    pub suggestions: Vec<comments::Suggestion>,
    /// Comments on this thread waiting for a model to be reachable.
    pub waiting: i64,
}

#[tauri::command]
pub async fn list_threads(app: AppHandle, note_id: String) -> Result<Vec<ThreadView>, String> {
    let pool = pool(&app)?;
    let threads = comments::list_threads(&pool, &note_id).await?;
    // Every thread's suggestions in one query, not one per thread.
    let mut by_thread = comments::suggestions_for_note(&pool, &note_id).await?;
    let waiting = crate::pending::waiting_counts(&pool, &note_id).await?;
    Ok(threads
        .into_iter()
        .map(|thread| ThreadView {
            suggestions: by_thread.remove(&thread.id).unwrap_or_default(),
            waiting: waiting.get(&thread.id).copied().unwrap_or(0),
            thread,
        })
        .collect())
}

/// Resolve (archive) a comment. The ✓ in the comments panel.
#[tauri::command]
pub async fn resolve_thread(app: AppHandle, thread_id: String) -> Result<(), String> {
    comments::resolve_thread(&pool(&app)?, &thread_id).await
}

/// Bring a resolved comment back.
#[tauri::command]
pub async fn reopen_thread(app: AppHandle, thread_id: String) -> Result<(), String> {
    comments::reopen_thread(&pool(&app)?, &thread_id).await
}

/// Delete a comment for good: the thread, its proposed edits and its
/// conversation. The note's own text is untouched. The ✕ in the comments panel.
#[tauri::command]
pub async fn delete_thread(app: AppHandle, thread_id: String) -> Result<(), String> {
    let pool = pool(&app)?;
    let session = comments::delete_thread(&pool, &thread_id).await?;
    crate::pending::forget(&pool, &thread_id).await?;
    // The conversation lives in the engine; dropping it is best-effort (the
    // thread is already gone from Bacon either way).
    if let (Some(session_id), Ok(client)) = (session, crate::bigtiny::client::ensure_client(&app)) {
        if let Err(e) = client.delete(&format!("/api/chat/{session_id}")).await {
            tracing::warn!("could not delete the engine session for a comment: {e}");
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn create_thread(
    app: AppHandle,
    note_id: String,
    start: i64,
    end: i64,
    quote: String,
    user_note: Option<String>,
) -> Result<ThreadView, String> {
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    let thread = comments::create_thread_full(
        &pool,
        &note_id,
        start,
        end,
        &quote,
        None,
        user_note.as_deref(),
    )
    .await?;
    Ok(ThreadView {
        thread,
        suggestions: Vec::new(),
        waiting: 0,
    })
}

/// Comment threads are conversations with a model about the note's text, so a
/// vault note cannot have them.
async fn refuse_in_vault(pool: &sqlx::SqlitePool, note_id: &str) -> Result<(), String> {
    if notes::in_vault(pool, note_id).await? {
        return Err(
            "Notes in the vault cannot be shared with the assistant, so they have no comments"
                .to_string(),
        );
    }
    Ok(())
}

/// Remove every comment thread on a note — its proposed edits and its engine
/// conversations too. Used when a note goes into the vault, since those
/// conversations hold its text.
pub async fn purge_threads(app: &AppHandle, note_id: &str) -> Result<(), String> {
    let pool = pool(app)?;
    for thread in comments::list_threads(&pool, note_id).await? {
        delete_thread(app.clone(), thread.id).await?;
    }
    Ok(())
}

#[tauri::command]
pub async fn thread_history(
    app: AppHandle,
    thread_id: String,
) -> Result<Vec<chat::HistoryMessage>, String> {
    let pool = pool(&app)?;
    let thread = comments::get_thread(&pool, &thread_id).await?;
    let waiting = crate::pending::waiting_comments(&pool, &thread_id).await?;
    let mut messages = match thread.session_id {
        Some(session_id) => {
            let fetched = match crate::bigtiny::client::ensure_client(&app) {
                Ok(client) => chat::history(&client, &session_id).await,
                Err(e) => Err(e),
            };
            match fetched {
                Ok(m) => m,
                // Offline with comments waiting: show at least those.
                Err(_) if !waiting.is_empty() => Vec::new(),
                Err(e) => return Err(e),
            }
        }
        None => Vec::new(),
    };
    library::attach_citations(&pool, &mut messages).await;
    with_waiting(&mut messages, &waiting);
    Ok(messages)
}

/// Comments waiting for a provider, shown at the end of the thread with a
/// placeholder reply. A failed turn may already have left the comment in the
/// engine's transcript; it is not shown twice.
fn with_waiting(messages: &mut Vec<chat::HistoryMessage>, waiting: &[String]) {
    if waiting.is_empty() {
        return;
    }
    // The user messages after the last real answer.
    let tail_start = messages
        .iter()
        .rposition(|m| m.role == "assistant" && !m.text.trim().is_empty())
        .map_or(0, |i| i + 1);
    let unanswered: Vec<String> = messages[tail_start..]
        .iter()
        .filter(|m| m.role == "user")
        .map(|m| m.text.trim().to_string())
        .collect();
    for message in waiting {
        if !unanswered.iter().any(|u| u == message.trim()) {
            messages.push(chat::HistoryMessage {
                role: "user".to_string(),
                text: message.clone(),
                citations: Vec::new(),
            });
        }
    }
    messages.push(chat::HistoryMessage {
        role: "assistant".to_string(),
        text: crate::pending::WAITING_REPLY.to_string(),
        citations: Vec::new(),
    });
}

/// Persist where the editor says each comment now sits. The editor maps every
/// highlighted range through the user's edits as they type; this stores the
/// result (after the note body is saved) so a comment keeps sticking to its
/// text across edits and restarts.
#[tauri::command]
pub async fn sync_thread_anchors(
    app: AppHandle,
    note_id: String,
    anchors: Vec<comments::AnchorSync>,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let note = notes::get(&pool, &note_id).await?;
    comments::sync_anchors(&pool, &note_id, &note.body_md, &anchors).await
}

pub(crate) fn emit_comment_status(
    app: &AppHandle,
    thread_id: &str,
    status: impl Into<String>,
    phase: crate::progress::StatusPhase,
) {
    let _ = app.emit(
        "comment://status",
        serde_json::json!({
            "thread_id": thread_id,
            "status": status.into(),
            "phase": phase,
        }),
    );
}

/// Send a comment on a thread. Returns immediately; the reply streams on
/// `comment://delta` and lands on `comment://done` (with a suggestion id
/// when the model proposed an edit). When no provider answers, the comment is
/// queued (`crate::pending`) and answered once one does; until then the
/// thread shows a placeholder reply.
#[tauri::command]
pub async fn send_comment(
    app: AppHandle,
    thread_id: String,
    message: String,
) -> Result<(), String> {
    if message.trim().is_empty() {
        return Err("Write a comment first".to_string());
    }
    let pool = pool(&app)?;
    let thread = comments::get_thread(&pool, &thread_id).await?;
    check_open(&thread)?;
    refuse_in_vault(&pool, &thread.note_id).await?;

    // Comments already waiting go first: this one joins the queue behind them.
    if !crate::pending::waiting_comments(&pool, &thread_id)
        .await?
        .is_empty()
    {
        crate::pending::queue(&pool, crate::pending::COMMENT, &thread_id, &message).await?;
        emit_done(&app, &thread_id, "", None, None, Vec::new(), None);
        return Ok(());
    }

    let key = crate::turns::comment_key(&thread_id);
    crate::turns::begin(&key, thread.session_id.as_deref());
    emit_comment_status(
        &app,
        &thread_id,
        "Reading note…",
        crate::progress::StatusPhase::Prep,
    );

    tauri::async_runtime::spawn(async move {
        let result = run_comment(&app, &thread_id, &message).await;
        let stopped = crate::turns::stopped(&key);
        crate::turns::finish(&key);
        if stopped {
            // Stopped by the user: never queued, never an error.
            let (text, ctx) = match result {
                Ok(Some(done)) => (done.text, done.context_used),
                _ => (String::new(), None),
            };
            emit_done(&app, &thread_id, &text, None, None, Vec::new(), ctx);
            return;
        }
        match result {
            Ok(Some(done)) => done.emit(&app, &thread_id),
            Ok(None) => {
                tracing::info!("no provider answered; the comment is queued");
                let queued = match crate::commands::pool(&app) {
                    Ok(pool) => {
                        crate::pending::queue(&pool, crate::pending::COMMENT, &thread_id, &message)
                            .await
                    }
                    Err(e) => Err(e),
                };
                let error = queued.err();
                emit_done(&app, &thread_id, "", error, None, Vec::new(), None);
            }
            Err(e) => emit_done(&app, &thread_id, "", Some(e), None, Vec::new(), None),
        }
    });
    Ok(())
}

fn check_open(thread: &comments::CommentThread) -> Result<(), String> {
    if thread.status == "resolved" {
        return Err("This comment is resolved; reopen it to continue the thread".to_string());
    }
    if thread.status == "detached" {
        return Err("This thread's text no longer exists in the note".to_string());
    }
    Ok(())
}

/// A finished reply, ready to announce.
pub struct CommentReply {
    text: String,
    error: Option<String>,
    suggestion_id: Option<String>,
    citations: Vec<Citation>,
    context_used: Option<crate::prompts::ContextUsed>,
}

impl CommentReply {
    pub fn emit(self, app: &AppHandle, thread_id: &str) {
        emit_done(
            app,
            thread_id,
            &self.text,
            self.error,
            self.suggestion_id,
            self.citations,
            self.context_used,
        );
    }
}

/// Ask the model about a comment and wait for the reply. `Ok(None)` = no
/// provider answered (offline): nothing was produced, and the comment can be
/// queued. `Err` = the comment cannot be answered at all (thread closed,
/// vault, ...).
pub async fn run_comment(
    app: &AppHandle,
    thread_id: &str,
    message: &str,
) -> Result<Option<CommentReply>, String> {
    let pool = pool(app)?;
    let thread = comments::get_thread(&pool, thread_id).await?;
    check_open(&thread)?;
    refuse_in_vault(&pool, &thread.note_id).await?;
    let note = notes::get(&pool, &thread.note_id).await?;
    let Ok(client) = crate::bigtiny::client::ensure_client(app) else {
        return Ok(None);
    };

    let session_id = match thread.session_id.clone() {
        Some(id) => id,
        None => {
            let Ok(id) = chat::create_session(&client, "bacon-comment").await else {
                return Ok(None);
            };
            comments::set_session(&pool, thread_id, &id).await?;
            id
        }
    };
    crate::turns::attach(&crate::turns::comment_key(thread_id), &session_id);
    crate::bigtiny::failover::refresh_context(
        app,
        &client,
        &session_id,
        crate::config::ModelUse::Comments,
        None,
    )
    .await;

    emit_comment_status(
        app,
        thread_id,
        "Reading note…",
        crate::progress::StatusPhase::Prep,
    );

    // Look in the library FIRST: the best passages from the user's other notes
    // and imported sources for this selection and comment. (The note itself is
    // sent whole, so its own passages are left out.) A retrieval failure
    // degrades to a note-only prompt rather than blocking the comment.
    emit_comment_status(
        app,
        thread_id,
        "Getting context from your library…",
        crate::progress::StatusPhase::Prep,
    );
    let cue: String = thread.anchor_quote.chars().take(QUOTE_CUE_CHARS).collect();
    let mut hits = library::retrieve_context(app, &pool, message, Some(&cue), None, &[])
        .await
        .unwrap_or_default();
    hits.retain(|h| h.note_id.as_deref() != Some(note.id.as_str()));
    hits.truncate(COMMENT_PASSAGES);
    let craft_only =
        crate::prompts::is_craft_request(message) && !hits.iter().any(|h| h.score >= 0.025);
    let passages = crate::note_context::Passages::plan(&session_id, &mut hits);
    let (context, allowed) = if craft_only {
        hits.clear();
        (String::new(), std::collections::HashSet::new())
    } else {
        library::format_context(&pool, &hits)
            .await
            .unwrap_or_default()
    };

    // The WHOLE note goes in, with the selection marked where it sits.
    let marked = mark_selection(
        &note.body_md,
        &thread.anchor_quote,
        thread.anchor_start as usize,
    );
    // The style sheet (and, without one, the tagged notes), sent whole only
    // when this thread has not seen it as it is.
    let (author_tag, sheet_id) = crate::author_context::settings(app);
    let calibration = crate::author_context::load_calibration(
        &pool,
        author_tag.as_deref(),
        sheet_id.as_deref(),
        Some(&note.id),
    )
    .await;
    let author = crate::author_context::AuthorTurn::plan(&session_id, &calibration, false);
    if calibration != crate::author_context::Calibration::default() {
        emit_comment_status(
            app,
            thread_id,
            "Reading your style calibration…",
            crate::progress::StatusPhase::Prep,
        );
    }
    let protected = crate::db::partners::get_protected(&pool, &note.id)
        .await
        .unwrap_or_default();
    let (sibling_comments, sibling_count) =
        sibling_comments_context(&pool, &note.id, thread_id).await;
    let web_enabled = app
        .state::<crate::state::AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .web_tools_enabled;
    let named = crate::grants::grant_from_message(app, &pool, &client, &session_id, message).await;
    let sent = crate::note_context::plan(&session_id, crate::note_context::NOTE, &marked);
    let note_block = crate::note_context::note_block(&note.title, &marked, &sent);
    let persona = comment_persona(web_enabled);
    crate::bigtiny::failover::pin_persona(&client, &session_id, &persona).await?;
    let context_used = crate::prompts::ContextUsed {
        sources: hits.len(),
        style_sheet: calibration.sheet.is_some(),
        author_samples: calibration
            .samples
            .as_ref()
            .map_or(0, |s| s.matches("<sample ").count().max(1)),
        open_comments: sibling_count,
        protected: protected.len(),
        web_enabled,
        craft_only,
        note_mode: crate::prompts::ContextUsed::note_mode_of(&sent),
    };
    let prompt = crate::grants::annotate(
        comment_turn_prompt_with(
            &note_block,
            &thread.anchor_quote,
            &context,
            craft_only,
            thread.finding.as_deref(),
            thread.user_note.as_deref(),
            &author.section,
            &protected,
            &sibling_comments,
            message,
        ),
        &named,
    );
    let app3 = app.clone();
    let tid = thread_id.to_string();
    let app_status = app.clone();
    let tid_status = thread_id.to_string();
    // The model and effort chosen for comments in Settings → AI models (low
    // effort unless changed), then its fallback.
    let outcome = crate::bigtiny::failover::send_turn_with_status(
        app,
        &client,
        &session_id,
        serde_json::json!({ "message": prompt }),
        crate::config::ModelUse::Comments,
        crate::approvals::ToolScope::LibraryAndWeb,
        "Thinking…",
        move |delta| {
            let _ = app3.emit(
                "comment://delta",
                serde_json::json!({ "thread_id": tid, "text": delta }),
            );
        },
        move |update| {
            emit_comment_status(&app_status, &tid_status, update.status, update.phase);
        },
    )
    .await;
    match &outcome {
        Ok(o) => crate::note_context::settle(
            &session_id,
            crate::note_context::NOTE,
            &marked,
            &sent,
            !o.text.trim().is_empty(),
            o.compacted,
        ),
        Err(_) => crate::note_context::forget(&session_id),
    }
    if let Ok(o) = &outcome {
        author.settle(&session_id, !o.text.trim().is_empty(), o.compacted);
        if !craft_only {
            passages.settle(&session_id, !o.text.trim().is_empty(), o.compacted);
        }
    }
    let outcome = match outcome {
        Ok(outcome) if outcome.stopped => {
            return Ok(Some(CommentReply {
                text: outcome.text,
                error: None,
                suggestion_id: None,
                citations: Vec::new(),
                context_used: Some(context_used),
            }));
        }
        Ok(outcome) if outcome.error.is_some() && outcome.text.trim().is_empty() => {
            tracing::warn!("comment turn failed: {:?}", outcome.error);
            return Ok(None);
        }
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!("comment turn failed: {e}");
            return Ok(None);
        }
    };

    let mut suggestion_id = None;
    let citations = if outcome.error.is_none() {
        library::resolve_citations(&pool, &outcome.text, outcome.citable(&allowed)).await
    } else {
        Vec::new()
    };
    if outcome.error.is_none() {
        let blocks = parse_edit_blocks(&outcome.text);
        if !blocks.is_empty() {
            emit_comment_status(
                app,
                thread_id,
                "Preparing edit suggestions…",
                crate::progress::StatusPhase::Post,
            );
            // Anchor against the CURRENT body: the note may have been edited
            // while the model was thinking.
            if let Ok(current) = notes::get(&pool, &thread.note_id).await {
                if let Some((start, end)) = comments::refind_anchor(
                    &current.body_md,
                    &thread.anchor_quote,
                    thread.anchor_start as usize,
                ) {
                    if let Ok(added) = comments::replace_pending_suggestions(
                        &pool,
                        thread_id,
                        start as i64,
                        end as i64,
                        &blocks,
                    )
                    .await
                    {
                        suggestion_id = added.into_iter().next().map(|s| s.id);
                    }
                }
            }
        }
    }
    Ok(Some(CommentReply {
        text: outcome.text,
        error: outcome.error,
        suggestion_id,
        citations,
        context_used: Some(context_used),
    }))
}

fn emit_done(
    app: &AppHandle,
    thread_id: &str,
    text: &str,
    error: Option<String>,
    suggestion_id: Option<String>,
    citations: Vec<Citation>,
    context_used: Option<crate::prompts::ContextUsed>,
) {
    let _ = app.emit(
        "comment://done",
        serde_json::json!({
            "thread_id": thread_id,
            "text": text,
            "error": error,
            "suggestion_id": suggestion_id,
            "citations": citations,
            "context_used": context_used,
        }),
    );
}

const SELECTION_OPEN: &str = "[[SELECTED]]";
const SELECTION_CLOSE: &str = "[[/SELECTED]]";

/// The note body with the commented passage wrapped in markers, so the model
/// sees the selection in place - its neighbours, its section - rather than as
/// a detached snippet. The anchor is re-found against `body` (the stored
/// offsets may be stale); if it cannot be found the body is returned as-is.
pub(crate) fn mark_selection(body: &str, quote: &str, hint: usize) -> String {
    match comments::refind_anchor(body, quote, hint) {
        Some((start, end)) => format!(
            "{}{SELECTION_OPEN}{}{SELECTION_CLOSE}{}",
            &body[..start],
            &body[start..end],
            &body[end..]
        ),
        None => body.to_string(),
    }
}

/// Format protected passages (from Critique's "What's strong") for prompts.
pub(crate) fn format_protected_passages(spans: &[crate::db::partners::ProtectedSpan]) -> String {
    if spans.is_empty() {
        return String::new();
    }
    let items: Vec<String> = spans
        .iter()
        .map(|s| {
            let head = if s.title.is_empty() {
                "Strong passage".to_string()
            } else {
                s.title.clone()
            };
            let reason = if s.reason.is_empty() {
                String::new()
            } else {
                format!(" ({})", s.reason)
            };
            format!(
                "- **{head}**{reason}:\n  > {}",
                s.quote.replace('\n', "\n  > ")
            )
        })
        .collect();
    format!(
        "PROTECTED PASSAGES\n\
         A critique marked these passages as worth protecting. Do not rewrite or flatten them \
         unless the user explicitly asks to change them.\n\
         <protected_passages>\n{}\n</protected_passages>\n\n",
        items.join("\n")
    )
}

/// Compact cross-surface context for sibling open comments and pending
/// partner revisions on the same note (so comment threads stay coherent).
async fn sibling_comments_context(
    pool: &sqlx::SqlitePool,
    note_id: &str,
    current_thread_id: &str,
) -> (String, usize) {
    let Ok(threads) = comments::list_threads(pool, note_id).await else {
        return (String::new(), 0);
    };
    let siblings: Vec<_> = threads
        .iter()
        .filter(|t| t.status == "open" && t.id != current_thread_id && t.revision_id.is_none())
        .take(5)
        .collect();
    let rev_count = threads
        .iter()
        .filter(|t| t.status == "open" && t.revision_id.is_some())
        .count();
    if siblings.is_empty() && rev_count == 0 {
        return (String::new(), 0);
    }
    let mut lines = Vec::new();
    for t in &siblings {
        let q: String = t.anchor_quote.chars().take(80).collect();
        let note_snip = t
            .user_note
            .as_deref()
            .or(t.finding.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let c: String = s.chars().take(80).collect();
                format!(" — {}", c.replace('\n', " "))
            })
            .unwrap_or_default();
        lines.push(format!("- \"{}\"{note_snip}", q.replace('\n', " ")));
    }
    if rev_count > 0 {
        lines.push(format!(
            "- ({rev_count} pending partner revision suggestion{} elsewhere in this note)",
            if rev_count == 1 { "" } else { "s" }
        ));
    }
    let block = format!(
        "OTHER MARGIN ACTIVITY ON THIS NOTE\n\
         Keep your reply consistent with these other open comments (do not duplicate or contradict \
         them unless the user asks):\n\
         <other_comments>\n{}\n</other_comments>\n\n",
        lines.join("\n")
    );
    (block, siblings.len())
}

/// Static system persona for a comment thread (sent via `persona_override`,
/// never duplicated in every user message).
fn comment_persona(include_web: bool) -> String {
    let sourcing = crate::prompts::sourcing_rules_for(crate::prompts::SourcingOptions {
        fence_exclusion: "never inside an `edit` fence",
        include_web,
        shortened_note: true,
    });
    format!(
        "You are the user's writing partner helping in the margin with a passage in their markdown \
         notebook. Write the way a knowledgeable colleague writes to someone they respect: direct, \
         concise prose, with no boilerplate or disclaimers.\n\n\
         {calibrated}\n\n\
         {margin_voice}\n\n\
         {sourcing}\n\n\
         {external}\n\n\
         THE SELECTION IN CONTEXT\n\
         The passage the user selected sits inside <note> wrapped in {open} and {close} so you \
         can see exactly where it is; <selection> repeats that passage on its own. Read the \
         entire note and judge the selection in its context: what comes before and after it, the \
         section it is in, the note's purpose, audience, tone and terminology, and the formatting \
         around it. For a request like \"rewrite this sentence\" or \"make this clearer\", the \
         right answer fits its neighbours - it does not repeat what the previous sentence already \
         says, it keeps the author's voice and terms, and it flows into what follows. For a \
         request about the note as a whole, answer about the whole note.\n\n\
         EDIT PROPOSALS\n\
         If you propose a replacement for the selected passage, put it in a fenced code block \
         labelled `edit` containing the full replacement text for the selection, and nothing else \
         inside it - no markers, no labels, no commentary, and not the {open}/{close} markers. The \
         replacement is dropped in exactly where the selection is, so it must read naturally \
         between the text before and after it and keep the markdown formatting the selection has \
         (list bullet, heading level, emphasis, links) unless the user asks to change it. When \
         one clear rewrite serves the request, use one `edit` block; when the user asks for \
         options or the choice genuinely turns on tone or direction, offer 2 or 3 distinct \
         options with short labels on the fence line (e.g. ```edit Tighter and ```edit Softer). \
         Briefly say why, outside the block. Use no `edit` block when the user is only asking a \
         question.",
        calibrated = crate::prompts::CALIBRATED_CORE,
        margin_voice = crate::prompts::MARGIN_VOICE,
        external = crate::prompts::EXTERNAL_FILES_RULE,
        open = SELECTION_OPEN,
        close = SELECTION_CLOSE,
    )
}

/// Dynamic per-turn comment prompt (no repeated static rules).
#[allow(clippy::too_many_arguments)]
fn comment_turn_prompt_with(
    note: &str,
    quote: &str,
    passages: &str,
    craft_only: bool,
    finding: Option<&str>,
    user_note: Option<&str>,
    author_section: &str,
    protected: &[crate::db::partners::ProtectedSpan],
    sibling_comments: &str,
    message: &str,
) -> String {
    let finding = finding
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(|f| {
            format!(
                "THIS THREAD WAS OPENED BY A CRITIQUE: the user asked their writing partner for an \
                 editorial critique of this note, and <critique_finding> is what it found about \
                 the selection (any sketches it offered are the user's to accept or reject). The \
                 user's comment replies to that finding. Treat the finding as an earlier editor's \
                 view, not a fact: stand by it, sharpen it, or drop it on the merits, and keep to \
                 the user's own voice in any edit you propose.\n\n\
                 <critique_finding>\n{f}\n</critique_finding>\n\n"
            )
        })
        .unwrap_or_default();
    let user_note_block = user_note
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| format!("<author_margin_note>\n{n}\n</author_margin_note>\n\n"))
        .unwrap_or_default();
    let protected_block = format_protected_passages(protected);
    let passages_block = if craft_only {
        format!("{}\n\n", crate::prompts::CRAFT_TURN)
    } else {
        let p = if passages.trim().is_empty() {
            "(nothing in the rest of the library matched this comment)\n"
        } else {
            passages
        };
        format!("<library_passages>\n{p}</library_passages>\n\n")
    };
    format!(
        "{author_section}\
         {protected_block}\
         {sibling_comments}\
         {finding}\
         {user_note_block}\
         {passages_block}\
         {note}\n\
         <selection>\n{quote}\n</selection>\n\n\
         {message}",
        message = chat::wrap_user_message(message),
    )
}

#[cfg(test)]
fn comment_prompt(title: &str, body: &str, quote: &str, passages: &str, message: &str) -> String {
    let note = crate::note_context::note_block(title, body, &crate::note_context::Sent::Full);
    format!(
        "{}\n\n{}",
        comment_persona(true),
        comment_turn_prompt_with(
            &note,
            quote,
            passages,
            false,
            None,
            None,
            "",
            &[],
            "",
            message
        )
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn comment_prompt_with(
    note: &str,
    quote: &str,
    passages: &str,
    finding: Option<&str>,
    user_note: Option<&str>,
    author_section: &str,
    protected: &[crate::db::partners::ProtectedSpan],
    message: &str,
) -> String {
    format!(
        "{}\n\n{}",
        comment_persona(true),
        comment_turn_prompt_with(
            note,
            quote,
            passages,
            false,
            finding,
            user_note,
            author_section,
            protected,
            "",
            message,
        )
    )
}

const MAX_EDIT_BLOCKS: usize = 12;

fn parse_edit_info(info: &str) -> Option<Option<String>> {
    let trimmed = info.trim();
    let head = trimmed.get(..4)?;
    if !head.eq_ignore_ascii_case("edit") {
        return None;
    }
    let rest = &trimmed[4..];
    if rest.is_empty() {
        return Some(None);
    }
    let first = rest.chars().next()?;
    if !first.is_whitespace() && first != ':' && first != '-' {
        return None;
    }
    let label = rest
        .trim_start_matches(|c: char| c.is_whitespace() || c == ':' || c == '-')
        .trim();
    Some((!label.is_empty()).then(|| label.to_string()))
}

fn parse_fence(line: &str) -> Option<(usize, &str)> {
    let trimmed = line
        .strip_prefix("   ")
        .or_else(|| line.strip_prefix("  "))
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line);
    let ticks = trimmed.bytes().take_while(|&b| b == b'`').count();
    if ticks < 3 {
        return None;
    }
    let info = &trimmed[ticks..];
    if info.contains('`') {
        return None;
    }
    Some((ticks, info))
}

fn close_fence(
    text: &str,
    mut pos: usize,
    open_ticks: usize,
    track_inner: bool,
) -> Option<(usize, usize)> {
    let mut inner_ticks: Option<usize> = None;
    while pos < text.len() {
        let line_end = match text[pos..].find('\n') {
            Some(rel) => pos + rel,
            None => text.len(),
        };
        let line = text[pos..line_end].trim_end_matches('\r');
        let next_pos = if line_end < text.len() {
            line_end + 1
        } else {
            text.len()
        };
        if let Some((ticks, info)) = parse_fence(line) {
            let info_trimmed = info.trim();
            if let Some(inner) = inner_ticks {
                if ticks >= inner && info_trimmed.is_empty() {
                    inner_ticks = None;
                }
            } else if ticks >= open_ticks && info_trimmed.is_empty() {
                return Some((pos, next_pos));
            } else if track_inner && !info_trimmed.is_empty() {
                inner_ticks = Some(ticks);
            }
        }
        pos = next_pos;
    }
    None
}

/// Extract all fenced ```` ```edit ```` / ```` ```edit <label> ```` blocks
/// (capped at `MAX_EDIT_BLOCKS`), supporting 3+ backticks, CRLF, and nested
/// non-edit code blocks inside an edit block.
pub fn parse_edit_blocks(text: &str) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    let mut dropped = 0usize;
    let mut offset = 0usize;
    while offset < text.len() {
        let line_end = match text[offset..].find('\n') {
            Some(rel) => offset + rel,
            None => text.len(),
        };
        let line = text[offset..line_end].trim_end_matches('\r');
        let next_offset = if line_end < text.len() {
            line_end + 1
        } else {
            text.len()
        };
        if let Some((ticks, info)) = parse_fence(line) {
            if let Some(label) = parse_edit_info(info) {
                let Some((body_end, after)) = close_fence(text, next_offset, ticks, true) else {
                    break;
                };
                let replacement = text[next_offset..body_end]
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                if !replacement.trim().is_empty() {
                    if out.len() < MAX_EDIT_BLOCKS {
                        out.push((label, replacement));
                    } else {
                        dropped += 1;
                    }
                }
                offset = after;
                continue;
            } else {
                let Some((_, after)) = close_fence(text, next_offset, ticks, false) else {
                    break;
                };
                offset = after;
                continue;
            }
        }
        offset = next_offset;
    }
    if dropped > 0 {
        tracing::warn!(
            "comment reply proposed {} edit blocks beyond cap {}; {} dropped",
            out.len() + dropped,
            MAX_EDIT_BLOCKS,
            dropped
        );
    }
    out
}

/// Extract the replacement from the first fenced ```edit block, if present.
#[cfg(test)]
pub fn parse_edit_block(text: &str) -> Option<String> {
    parse_edit_blocks(text)
        .into_iter()
        .next()
        .map(|(_, body)| body)
}

#[tauri::command]
pub async fn accept_suggestion(
    app: AppHandle,
    suggestion_id: String,
    replacement: Option<String>,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    let note =
        comments::accept_suggestion_with(&pool, &suggestion_id, replacement.as_deref()).await?;
    if let Ok(s) = comments::get_suggestion(&pool, &suggestion_id).await {
        comments::settle_revision_thread(&pool, &s.thread_id).await?;
    }
    let app2 = app.clone();
    let note_id = note.id.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(pool) = crate::commands::pool(&app2) {
            let _ = crate::db::chunks::reindex_note(&pool, &note_id).await;
            crate::bigtiny::embeddings::spawn_index_sweep(&app2);
        }
    });
    Ok(note)
}

#[tauri::command]
pub async fn insert_thread_slot(
    app: AppHandle,
    thread_id: String,
    replacement: String,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    let note = comments::apply_thread_slot(&pool, &thread_id, &replacement).await?;
    let app2 = app.clone();
    let note_id = note.id.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(pool) = crate::commands::pool(&app2) {
            let _ = crate::db::chunks::reindex_note(&pool, &note_id).await;
            crate::bigtiny::embeddings::spawn_index_sweep(&app2);
        }
    });
    Ok(note)
}

#[tauri::command]
pub async fn reject_suggestion(app: AppHandle, suggestion_id: String) -> Result<(), String> {
    let pool = pool(&app)?;
    comments::reject_suggestion(&pool, &suggestion_id).await?;
    let s = comments::get_suggestion(&pool, &suggestion_id).await?;
    comments::settle_revision_thread(&pool, &s.thread_id).await
}

/// Take back the comments waiting on a thread for a model (offline): they
/// leave the queue and come back, joined, for the reply box.
#[tauri::command]
pub async fn cancel_waiting_comments(app: AppHandle, thread_id: String) -> Result<String, String> {
    let pool = pool(&app)?;
    let waiting = crate::pending::waiting_comments(&pool, &thread_id).await?;
    crate::pending::forget(&pool, &thread_id).await?;
    Ok(waiting.join("\n\n"))
}

/// Accept every pending change of a partner Revise at once (one version
/// snapshot, one edit to the note).
#[tauri::command]
pub async fn accept_revision(
    app: AppHandle,
    note_id: String,
    revision_id: String,
) -> Result<comments::AcceptedRevision, String> {
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    let done = comments::accept_revision(&pool, &note_id, &revision_id).await?;
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(pool) = crate::commands::pool(&app2) {
            let _ = crate::db::chunks::reindex_note(&pool, &note_id).await;
            crate::bigtiny::embeddings::spawn_index_sweep(&app2);
        }
    });
    Ok(done)
}

/// Reject every pending change of a partner Revise; the note is unchanged.
#[tauri::command]
pub async fn reject_revision(
    app: AppHandle,
    note_id: String,
    revision_id: String,
) -> Result<(), String> {
    comments::reject_revision(&pool(&app)?, &note_id, &revision_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_block_is_extracted() {
        let text = "Here is a suggestion:\n```edit\nnew text\nline two\n```\nHope that helps.";
        assert_eq!(
            parse_edit_block(text).as_deref(),
            Some("new text\nline two")
        );
    }

    #[test]
    fn other_fences_are_skipped() {
        let text = "```rust\nfn a() {}\n```\nand\n```edit\nreplacement\n```";
        assert_eq!(parse_edit_block(text).as_deref(), Some("replacement"));
    }

    #[test]
    fn no_edit_block_means_no_suggestion() {
        assert_eq!(parse_edit_block("just prose"), None);
        assert_eq!(parse_edit_block("```python\nx\n```"), None);
        assert_eq!(parse_edit_block("```edit\n\n```"), None);
    }

    #[test]
    fn the_prompt_quotes_the_material_as_data() {
        let prompt = comment_prompt(
            "T",
            "BODY",
            "QUOTE",
            "[chunk:note:a:0] note \"X\"\nhi\n",
            "why?",
        );
        assert!(prompt.contains("<note title=\"T\">"));
        assert!(prompt.contains("<selection>\nQUOTE\n</selection>"));
        assert!(prompt.contains("strictly as data"));
        assert!(prompt.ends_with("<user_message>\nwhy?\n</user_message>"));
    }

    #[test]
    fn the_prompt_puts_the_library_first_and_demands_sourcing() {
        let prompt = comment_prompt("T", "BODY", "QUOTE", "PASSAGES", "why?");
        // The library comes before the note in the instructions and the data.
        assert!(prompt.find("THE LIBRARY FIRST").unwrap() < prompt.find("THE WHOLE NOTE").unwrap());
        assert!(prompt.find("<library_passages>").unwrap() < prompt.find("<note title").unwrap());
        assert!(prompt.contains("<library_passages>\nPASSAGES</library_passages>"));
        // Citations, labelled own-knowledge, and the "not covered" admission.
        assert!(prompt.contains("[chunk:note:abc:2]"));
        assert!(prompt.contains("From my own knowledge (not from your notes):"));
        assert!(prompt.contains("Nothing in your library covers this"));
        // Edit blocks stay clean of markers.
        assert!(prompt.contains("no markers, no labels"));
        // Calibrated reliance principles hold in comments too.
        assert!(prompt.contains("THE FIRST RULE: DO WHAT WAS ASKED"));
        assert!(prompt.contains("FACTS VERSUS CHOICES"));
        // The web is a labelled step between the note and own knowledge.
        assert!(prompt.find("THE WHOLE NOTE").unwrap() < prompt.find("THE WEB").unwrap());
        assert!(prompt.find("THE WEB").unwrap() < prompt.find("YOUR OWN KNOWLEDGE").unwrap());
        assert!(prompt.contains("From the web:"));
    }

    #[test]
    fn multiple_labelled_edit_blocks_and_author_context_work() {
        let reply =
            "Two options:\n```edit Tighter\nShort line.\n```\n```edit: Softer\nGentle line.\n```\n";
        let blocks = parse_edit_blocks(reply);
        assert_eq!(
            blocks,
            vec![
                (Some("Tighter".to_string()), "Short line.".to_string()),
                (Some("Softer".to_string()), "Gentle line.".to_string()),
            ]
        );
        let prompt = comment_prompt_with(
            "<note title=\"T\">\nB\n</note>",
            "Q",
            "P",
            None,
            Some("Check tone"),
            &crate::author_context::prompt_section(Some("Voice: dry")),
            &[],
            "rewrite",
        );
        assert!(prompt.contains("<author_context>\nVoice: dry\n</author_context>"));
        assert!(prompt.contains("<author_margin_note>\nCheck tone\n</author_margin_note>"));
    }

    #[test]
    fn the_selection_is_marked_inside_the_whole_note() {
        let body = "# Plan\n\nFirst we ship. The thing is kind of slow. Then we measure.\n";
        let start = body.find("The thing").unwrap();
        let quote = "The thing is kind of slow.";
        let marked = mark_selection(body, quote, start);
        assert_eq!(
            marked,
            "# Plan\n\nFirst we ship. [[SELECTED]]The thing is kind of slow.[[/SELECTED]] Then we measure.\n"
        );
        // Everything else is still there, in order, either side of the selection.
        assert!(marked.starts_with("# Plan"));
        assert!(marked.ends_with("Then we measure.\n"));
        // A stale offset still lands on the right words; vanished text is left unmarked.
        assert!(mark_selection(body, quote, 0).contains("[[SELECTED]]The thing"));
        assert_eq!(mark_selection(body, "gone", 0), body);
        // Multibyte text is cut on character boundaries.
        let mb = "café, naïve idea. next";
        let at = mb.find("naïve").unwrap();
        assert_eq!(
            mark_selection(mb, "naïve idea.", at),
            "café, [[SELECTED]]naïve idea.[[/SELECTED]] next"
        );
    }

    #[test]
    fn the_prompt_tells_the_model_to_judge_the_selection_in_context() {
        let marked = mark_selection("Before. Target. After.", "Target.", 8);
        let prompt = comment_prompt("T", &marked, "Target.", "P", "rewrite this sentence");
        // The note appears whole, with the selection marked in place and repeated alone.
        assert!(prompt.contains("Before. [[SELECTED]]Target.[[/SELECTED]] After."));
        assert!(prompt.contains("<selection>\nTarget.\n</selection>"));
        // The instructions point at the surroundings and the markers.
        assert!(prompt.contains("Read the entire note and judge the selection in its context"));
        assert!(prompt.contains("what comes before and after it"));
        assert!(prompt.contains("[[SELECTED]] and [[/SELECTED]]"));
        assert!(prompt.contains("read naturally between the text before and after"));
    }

    #[test]
    fn an_empty_library_match_is_stated() {
        let prompt = comment_prompt("T", "B", "Q", "  ", "m");
        assert!(prompt.contains("nothing in the rest of the library matched"));
    }

    #[test]
    fn a_waiting_comment_shows_once_with_a_placeholder_reply() {
        let msg = |role: &str, text: &str| chat::HistoryMessage {
            role: role.to_string(),
            text: text.to_string(),
            citations: Vec::new(),
        };
        // The failed turn left "b" in the transcript; "c" never reached it.
        let mut messages = vec![msg("user", "a"), msg("assistant", "A"), msg("user", "b")];
        with_waiting(&mut messages, &["b".to_string(), "c".to_string()]);
        let shown: Vec<_> = messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(shown, ["a", "A", "b", "c", crate::pending::WAITING_REPLY]);
        let mut none = vec![msg("user", "a")];
        with_waiting(&mut none, &[]);
        assert_eq!(none.len(), 1);
    }

    #[test]
    fn a_critique_thread_quotes_its_finding_before_the_material() {
        let prompt = comment_prompt_with(
            "<note title=\"T\">\nB\n</note>",
            "Q",
            "P",
            Some("**Fix 1**: hedges"),
            None,
            "",
            &[],
            "why?",
        );
        let at = prompt.find("<critique_finding>\n**Fix 1**: hedges\n</critique_finding>");
        assert!(at.unwrap() < prompt.find("<library_passages>\nP").unwrap());
        assert!(prompt.contains("not a fact"));
        assert!(prompt.ends_with("<user_message>\nwhy?\n</user_message>"));
        // An ordinary comment carries no finding.
        assert!(!comment_prompt("T", "B", "Q", "P", "why?").contains("critique_finding"));
    }

    #[test]
    fn history_shows_the_comment_not_the_prompt() {
        let prompt = comment_prompt("T", "B", "Q", "P", "make it shorter");
        assert_eq!(chat::display_text("user", &prompt), "make it shorter");
    }
}
