//! Partner mode: the comment panel's second tab. One engine session per note
//! for planning a piece of writing, then drafting on the user's behalf.
//! The composer has two buttons: Send (talk) and Write — Revise once the note
//! has text — which sends what the user typed with the instruction to write
//! the note. That turn returns the whole note in a fenced `draft` block, which
//! is written into the note after a version snapshot. The model never changes
//! a note without that explicit click.
//!
//! Retrieval, citations and the turn itself go through the same paths as
//! comments and ask (`crate::library`, `crate::bigtiny::failover`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::bigtiny::cartridges::{self, Command};
use crate::bigtiny::{chat, failover};
use crate::db::{comments, notes, partners, versions};
use crate::library::{self, Citation};
use crate::note_context::Sent;
use crate::progress::StatusPhase;
use crate::state::AppState;

use super::pool;

/// Live editor selection passed with a Partner message or write action.
#[derive(Debug, Clone, Deserialize)]
pub struct SelectionInput {
    pub start: usize,
    pub quote: String,
}

/// Passages from the rest of the library that go into a partner turn.
const PARTNER_PASSAGES: usize = 10;

/// What a Write / Revise click says in the transcript when nothing was typed.
const WRITE_MESSAGE: &str = "Write the note now.";
const REVISE_MESSAGE: &str = "Revise the note now.";
const NEW_NOTE_MESSAGE: &str = "Write this up as a new note.";

/// The effort a Revise turn runs at (the nearest level the model offers).
const REVISE_EFFORT: &str = "low";

/// The Revise task: only the changes, as SEARCH/REPLACE edits
/// (`crate::revision`), never the whole note copied back.
const REVISE_TASK: &str = "\
The user pressed Revise. Make ONLY the changes the user asked for, in their message below or \
earlier in this conversation; if they gave no specific instruction, make the smallest edits that \
carry out what was agreed, and nothing else. Return the changes, NOT the whole note: one fenced \
code block labelled `edits` holding one block per change, in this exact form:
<<<<<<< SEARCH
the passage to change, copied EXACTLY from the note - character for character, markup included
=======
what replaces it
>>>>>>> REPLACE
Keep each SEARCH to the sentence or paragraph that changes, but long enough to occur only once in \
the note. To delete, leave the replacement empty; to add, SEARCH the passage the addition follows \
and repeat it with the addition after it. Everything you do not SEARCH stays exactly as it is. \
Each change is shown to the user in the note as its own suggestion to accept or reject, so make \
every SEARCH stand on its own: never SEARCH text another of your edits produces, and never let \
two edits touch the same passage. Only if the user asked to rewrite most of the note, return the complete note in a single block \
labelled `draft` instead. No [chunk:] markers inside either block. Do not fix, polish or \
restructure anything unrequested; list such observations outside the block instead.";

/// The fence a "Save as new note" turn writes in (a revision writes `draft`),
/// so history can tell the two apart.
const NEW_NOTE_FENCE: &str = "newnote";

/// How the chat keeps a research question (the frontend tells its report from
/// a reply by it).
const RESEARCH_PREFIX: &str = "Research: ";
/// What a Critique / Run critique click says when nothing was typed.
const CRITIQUE_MESSAGE: &str = "Critique this note.";
const RUN_CRITIQUE_MESSAGE: &str = "Run the critique.";

/// Whether a user message is one of the default button messages (not words
/// the user typed).
fn is_button_message(m: &str) -> bool {
    let m = m.trim();
    m == WRITE_MESSAGE
        || m == REVISE_MESSAGE
        || m == NEW_NOTE_MESSAGE
        || m == CRITIQUE_MESSAGE
        || m == RUN_CRITIQUE_MESSAGE
        || is_block_reminder(m)
}

/// What a partner turn is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    /// Talk: plan, discuss, answer.
    Chat,
    /// Write the whole piece into an empty note.
    Write,
    /// Revise the note's existing text.
    Revise,
    /// Write the piece as a new, separate note; this note stays as it is.
    WriteNew,
    /// Critique: propose the brief (the playbook rides on this turn).
    CritiqueBrief,
    /// Run critique: the memo in the chat, the findings marked in the note.
    CritiqueRun,
}

impl Turn {
    /// A turn that writes note text (Write / Revise / Save as new note).
    fn writes(self) -> bool {
        matches!(self, Turn::Write | Turn::Revise | Turn::WriteNew)
    }

    /// A turn whose reply must carry a fenced block Bacon reads.
    fn needs_block(self) -> bool {
        self.writes() || self == Turn::CritiqueRun
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PartnerReply {
    pub text: String,
    pub error: Option<String>,
    pub citations: Vec<Citation>,
    /// Some when a revision turn wrote the note: the frontend adopts it.
    pub note: Option<notes::Note>,
    /// Some when "Save as new note" made a note from the draft.
    pub new_note: Option<notes::Note>,
    /// Some when a critique run marked the note.
    pub critique: Option<crate::critique::Marked>,
    /// Version snapshot right before a Write/Revise overwrite (for Diff & Undo).
    pub version_id: Option<String>,
    /// Whether the note already had text before this write (drives auto-diff).
    pub had_prior_text: bool,
    /// Titles of critique-protected passages altered by this Write/Revise.
    pub protected_touched: Vec<String>,
    /// The user pressed Stop: the text that came is kept, nothing was done
    /// with it (no write, no marking, no reminder).
    pub stopped: bool,
    /// Some when a Revise marked its changes as suggestions for review.
    pub revision: Option<comments::PendingRevision>,
    /// Compact summary of what context Bacon sent on this turn.
    pub context_used: Option<crate::prompts::ContextUsed>,
}

impl PartnerReply {
    fn failed(error: String) -> Self {
        PartnerReply {
            error: Some(error),
            ..Default::default()
        }
    }

    fn stopped(text: String) -> Self {
        PartnerReply {
            text,
            stopped: true,
            ..Default::default()
        }
    }
}

#[tauri::command]
pub async fn partner_history(
    app: AppHandle,
    note_id: String,
) -> Result<Vec<chat::HistoryMessage>, String> {
    let pool = pool(&app)?;
    let Some(partner) = partners::get(&pool, &note_id).await? else {
        return Ok(Vec::new());
    };
    let Some(session_id) = partner.session_id else {
        return Ok(Vec::new());
    };
    let client = crate::bigtiny::client::ensure_client(&app)?;
    let mut messages = chat::history(&client, &session_id).await?;
    // Bacon's own "you left the block out" reminders are not the user's words.
    messages.retain(|m| !(m.role == "user" && is_block_reminder(&m.text)));
    library::attach_citations(&pool, &mut messages).await;
    Ok(messages)
}

fn is_block_reminder(text: &str) -> bool {
    let t = text.trim();
    t == block_reminder(Turn::WriteNew)
        || t == block_reminder(Turn::Write)
        || t == block_reminder(Turn::Revise)
        || t == block_reminder(Turn::CritiqueRun)
        || t.starts_with(EDITS_RETRY_HEAD)
}

fn emit_partner_status(
    app: &AppHandle,
    note_id: &str,
    status: impl Into<String>,
    phase: StatusPhase,
) {
    let _ = app.emit(
        "partner://status",
        json!({
            "note_id": note_id,
            "status": status.into(),
            "phase": phase,
        }),
    );
}

/// Send a partner message. Returns immediately; the reply streams on
/// `partner://delta` and lands on `partner://done`. Unlike comments, a turn
/// nobody answers is an error state, not a queued task: planning is a
/// conversation, and the user resends.
#[tauri::command]
pub async fn send_partner(
    app: AppHandle,
    note_id: String,
    message: String,
    selection: Option<SelectionInput>,
) -> Result<(), String> {
    if message.trim().is_empty() {
        return Err("Write a message first".to_string());
    }
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    crate::bigtiny::client::ensure_client(&app)?;
    crate::turns::begin(&crate::turns::partner_key(&note_id), None);
    emit_partner_status(&app, &note_id, "Reading note…", StatusPhase::Prep);
    tauri::async_runtime::spawn(async move {
        run_partner_turn(&app, &note_id, &message, Turn::Chat, selection).await;
    });
    Ok(())
}

/// Write (empty note) or Revise (note with text): what the user typed, if
/// anything, plus the instruction to write the note. The reply's `draft`
/// block is written into the note (version snapshot first) and the new note
/// comes back on `partner://done`.
#[tauri::command]
pub async fn write_with_partner(
    app: AppHandle,
    note_id: String,
    message: Option<String>,
    as_new_note: Option<bool>,
    selection: Option<SelectionInput>,
) -> Result<(), String> {
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    let note = notes::get(&pool, &note_id).await?;
    let turn = if as_new_note.unwrap_or(false) {
        Turn::WriteNew
    } else if note.body_md.trim().is_empty() {
        Turn::Write
    } else {
        Turn::Revise
    };
    crate::bigtiny::client::ensure_client(&app)?;
    let message = message
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| default_message(turn).to_string());
    crate::turns::begin(&crate::turns::partner_key(&note_id), None);
    emit_partner_status(&app, &note_id, "Reading note…", StatusPhase::Prep);
    tauri::async_runtime::spawn(async move {
        run_partner_turn(&app, &note_id, &message, turn, selection).await;
    });
    Ok(())
}

fn default_message(turn: Turn) -> &'static str {
    match turn {
        Turn::Revise => REVISE_MESSAGE,
        Turn::WriteNew => NEW_NOTE_MESSAGE,
        Turn::CritiqueBrief => CRITIQUE_MESSAGE,
        Turn::CritiqueRun => RUN_CRITIQUE_MESSAGE,
        _ => WRITE_MESSAGE,
    }
}

/// Critique (BigTiny V3 `critique` cartridge): runs as a drop-in replacement
/// in the partner conversation — no slash command and no two-step brief.
/// If the user's words ask to verify sources, fact-check, or check claims /
/// citations / dates / figures / quotes, the `factcheck` variant runs;
/// otherwise the one-shot `default` variant runs.
#[tauri::command]
pub async fn critique_with_partner(
    app: AppHandle,
    note_id: String,
    message: Option<String>,
    _run: bool,
) -> Result<(), String> {
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    let note = notes::get(&pool, &note_id).await?;
    if note.body_md.trim().is_empty() {
        return Err("The note is empty - write something to critique first".to_string());
    }
    crate::bigtiny::client::ensure_client(&app)?;
    // Clear any stale waiting brief from the pre-cartridge two-step flow.
    if partners::get(&pool, &note_id)
        .await?
        .is_some_and(|p| p.critique_brief)
    {
        let _ = partners::set_critique_brief(&pool, &note_id, false).await;
    }
    let message = message
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| CRITIQUE_MESSAGE.to_string());
    let initial_status = if crate::bigtiny::cartridges::wants_factcheck(&message) {
        "Starting fact-checked critique…"
    } else {
        "Starting critique…"
    };
    crate::turns::begin(&crate::turns::partner_key(&note_id), None);
    emit_partner_status(&app, &note_id, initial_status, StatusPhase::Prep);
    tauri::async_runtime::spawn(async move {
        let key = crate::turns::partner_key(&note_id);
        let reply = match run_critique_cartridge(&app, &note_id, &message).await {
            Ok(r) => r,
            Err(e) => PartnerReply::failed(e),
        };
        crate::turns::finish(&key);
        emit_done(&app, &note_id, &reply);
    });
    Ok(())
}

/// Deep research (the engine's `deepresearch` cartridge): a sourced report on
/// `question` from the web, shown in the partner chat and saved as a note
/// beside this one. It takes minutes; Stop ends it. Only the question is sent,
/// never the note: it becomes web searches. `thorough` searches in two rounds.
#[tauri::command]
pub async fn research_with_partner(
    app: AppHandle,
    note_id: String,
    question: String,
    thorough: bool,
) -> Result<(), String> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("Write what to research first".to_string());
    }
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    let web = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .web_tools_enabled;
    if !web {
        return Err(
            "Deep research needs the web, which is switched off. Switch kitty-web on in \
             Settings → MCP servers."
                .to_string(),
        );
    }
    crate::bigtiny::client::ensure_client(&app)?;
    crate::turns::begin(&crate::turns::partner_key(&note_id), None);
    emit_partner_status(&app, &note_id, "Starting the research…", StatusPhase::Prep);
    tauri::async_runtime::spawn(async move {
        let key = crate::turns::partner_key(&note_id);
        let reply = match run_research(&app, &note_id, &question, thorough).await {
            Ok(r) => r,
            Err(e) => PartnerReply::failed(e),
        };
        crate::turns::finish(&key);
        emit_done(&app, &note_id, &reply);
    });
    Ok(())
}

async fn run_research(
    app: &AppHandle,
    note_id: &str,
    question: &str,
    thorough: bool,
) -> Result<PartnerReply, String> {
    let mut reply = run_cartridge(
        app,
        note_id,
        RunRequest {
            command: Command::DeepResearch,
            text: question,
            stored_message: &format!("{RESEARCH_PREFIX}{question}"),
            documents: &[],
            variant: Some(if thorough {
                cartridges::THOROUGH_VARIANT
            } else {
                cartridges::ONE_ROUND_VARIANT
            }),
        },
    )
    .await?;
    if reply.stopped || reply.error.is_some() || reply.text.trim().is_empty() {
        return Ok(reply);
    }
    emit_partner_status(app, note_id, "Saving the report…", StatusPhase::Post);
    let pool = pool(app)?;
    let note = notes::get(&pool, note_id).await?;
    match save_as_new_note(&pool, &note, &report_note(question, &reply.text)).await {
        Ok(made) => {
            reindex_in_background(app, &made.id);
            reply.new_note = Some(made);
        }
        // The report is in the chat either way.
        Err(e) => reply.error = Some(format!("The report could not be saved as a note: {e}")),
    }
    Ok(reply)
}

/// A report as a note: under its own title, or the question's when it has none.
fn report_note(question: &str, report: &str) -> String {
    let (title, body) = split_title(report);
    if !title.is_empty() {
        return format!("# {title}\n\n{body}");
    }
    let mut name: String = question.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() > 80 {
        name = format!("{}…", name.chars().take(79).collect::<String>().trim_end());
    }
    format!("# Research - {name}\n\n{body}")
}

/// Run the engine's built-in `critique` cartridge on the note, streaming live
/// status and text from `cartridge_progress` (with a fallback poll in case the
/// app event stream reconnects mid-run).
async fn run_critique_cartridge(
    app: &AppHandle,
    note_id: &str,
    message: &str,
) -> Result<PartnerReply, String> {
    let pool = pool(app)?;
    refuse_in_vault(&pool, note_id).await?;
    let note = notes::get(&pool, note_id).await?;
    if note.body_md.trim().is_empty() {
        return Err("The note is empty - write something to critique first".to_string());
    }
    let doc = if note.title.trim().is_empty() {
        note.body_md.clone()
    } else {
        format!("# {}\n\n{}", note.title.trim(), note.body_md)
    };
    let stored_message = if message.eq_ignore_ascii_case(CRITIQUE_MESSAGE)
        || message.to_ascii_lowercase().starts_with("critique:")
    {
        message.to_string()
    } else {
        format!("Critique: {message}")
    };
    run_cartridge(
        app,
        note_id,
        RunRequest {
            command: Command::Critique,
            text: message,
            stored_message: &stored_message,
            documents: &[doc],
            variant: cartridges::wants_factcheck(message).then_some(cartridges::FACTCHECK_VARIANT),
        },
    )
    .await
}

/// What a cartridge is asked.
#[derive(Clone, Copy)]
struct RunRequest<'a> {
    command: Command,
    text: &'a str,
    /// The request as the chat keeps it.
    stored_message: &'a str,
    documents: &'a [String],
    variant: Option<&'a str>,
}

/// Run a cartridge in the note's partner chat, on the partner's model and then
/// its fallback.
async fn run_cartridge(
    app: &AppHandle,
    note_id: &str,
    request: RunRequest<'_>,
) -> Result<PartnerReply, String> {
    let pool = pool(app)?;
    let client = crate::bigtiny::client::ensure_client(app)?;
    let partner = partners::ensure(&pool, note_id).await?;
    let session_id = match partner.session_id.clone() {
        Some(id) => id,
        None => {
            let id = chat::create_session(&client, "bacon-partner").await?;
            partners::set_session(&pool, note_id, &id).await?;
            id
        }
    };
    let key = crate::turns::partner_key(note_id);
    crate::turns::attach(&key, &session_id);

    // Pin this chat's model (or the Writing partner default) so the cartridge
    // stages inherit it from session metadata.
    let chosen = failover::Chosen {
        model: partner.chosen_model(),
        effort: None,
    };
    let models =
        failover::models_to_try(app, crate::config::ModelUse::Partner, Some(&chosen)).await?;

    let run = CartridgeRun {
        app,
        client: &client,
        note_id,
        session_id: &session_id,
        key: &key,
        request,
    };
    failover::run_ranked(
        &models,
        |candidate| {
            let candidate = candidate.clone();
            let (client, session_id) = (&client, &session_id);
            async move { failover::pin_model(client, session_id, &candidate).await }
        },
        |_, _| run.attempt(),
        |switched| {
            emit_partner_status(
                app,
                note_id,
                format!("Switching to {}…", switched.to),
                StatusPhase::Thinking,
            );
            let _ = app.emit("providers://failover", switched);
        },
    )
    .await
}

/// How long the engine may go without answering before a run is given up.
const RUN_UNREACHABLE: std::time::Duration = std::time::Duration::from_secs(60);

/// One critique or research run, ready to be run on whichever model is pinned.
struct CartridgeRun<'a> {
    app: &'a AppHandle,
    client: &'a crate::bigtiny::client::BigTinyClient,
    note_id: &'a str,
    session_id: &'a str,
    /// The turn's key: Stop marks it.
    key: &'a str,
    request: RunRequest<'a>,
}

impl CartridgeRun<'_> {
    /// Start the run and follow it to its end. A model that failed without
    /// writing anything is a `Failover`: the fallback may do better.
    async fn attempt(&self) -> Result<failover::Step<PartnerReply>, String> {
        use failover::Step;

        let CartridgeRun {
            app,
            client,
            note_id,
            session_id,
            key,
            request,
        } = *self;
        let command = request.command;
        let what = command.noun();
        if crate::turns::stopped(key) {
            return Ok(Step::Done(PartnerReply::stopped(String::new())));
        }
        let initial = cartridges::start(
            client,
            session_id,
            command,
            request.text,
            request.documents,
            request.variant,
            Some(request.stored_message),
        )
        .await?;

        let run_id = initial
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "The engine did not return a run id.".to_string())?
            .to_string();
        crate::turns::attach_run(key, session_id, &run_id);

        // If Stop was pressed while starting, cancel immediately.
        if crate::turns::stopped(key) {
            cartridges::cancel_run(client, &run_id).await;
            return Ok(Step::Done(PartnerReply::stopped(String::new())));
        }

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        app.state::<AppState>()
            .cartridge_watchers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run_id.clone(), tx);

        struct WatcherGuard {
            app: AppHandle,
            run_id: String,
        }
        impl Drop for WatcherGuard {
            fn drop(&mut self) {
                self.app
                    .state::<AppState>()
                    .cartridge_watchers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&self.run_id);
            }
        }
        let _guard = WatcherGuard {
            app: app.clone(),
            run_id: run_id.clone(),
        };

        let mut last_status = String::new();
        let mut streamed = String::new();

        // Emit initial status and re-fetch once right after registering the watcher
        // so a fast transition cannot slip between `start()` and subscribe.
        let mut current_view = Some(
            cartridges::get_run(client, &run_id)
                .await
                .unwrap_or(initial),
        );
        let mut last_heard = std::time::Instant::now();

        loop {
            // Stop works here even when the engine is not there to be told.
            if crate::turns::stopped(key) {
                cartridges::cancel_run(client, &run_id).await;
                return Ok(Step::Done(PartnerReply::stopped(streamed)));
            }
            let view = match current_view.take() {
                Some(v) => v,
                None => {
                    match tokio::time::timeout(std::time::Duration::from_secs(3), rx.recv()).await {
                        Ok(Some(v)) => v,
                        Ok(None) => {
                            return Err(format!("The {what} lost its connection. Try again."))
                        }
                        Err(_) => match cartridges::get_run(client, &run_id).await {
                            Ok(v) => v,
                            Err(e) if last_heard.elapsed() < RUN_UNREACHABLE => {
                                tracing::debug!("{what} run {run_id} could not be read: {e}");
                                continue;
                            }
                            Err(e) => {
                                tracing::warn!("{what} run {run_id} given up: {e}");
                                return Err(format!(
                                    "Bacon's engine stopped answering during the {what}. Try again."
                                ));
                            }
                        },
                    }
                }
            };
            last_heard = std::time::Instant::now();

            let status = view
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("running");
            if status == "running" {
                let (line, phase) = cartridges::status_line(command, &view);
                if line != last_status {
                    last_status = line.clone();
                    emit_partner_status(app, note_id, line, phase);
                }
                // A research run writes working notes between its searches;
                // only the finished report is shown.
                let live = match command {
                    Command::Critique => view["current"]["text"].as_str(),
                    Command::DeepResearch => None,
                };
                if let Some(cur_text) = live {
                    if cur_text.len() > streamed.len() && cur_text.starts_with(&streamed) {
                        let delta = &cur_text[streamed.len()..];
                        streamed.push_str(delta);
                        let _ = app.emit(
                            "partner://delta",
                            json!({ "note_id": note_id, "text": delta }),
                        );
                    } else if cur_text.is_empty() && !streamed.is_empty() {
                        streamed.clear();
                    } else if !cur_text.is_empty() && cur_text != streamed {
                        streamed = cur_text.to_string();
                    }
                }
                continue;
            }

            return match status {
                "done" => {
                    let text = view
                        .get("deliverable")
                        .and_then(Value::as_str)
                        .unwrap_or(&streamed)
                        .to_string();
                    let used_web = view
                        .get("variant")
                        .and_then(Value::as_str)
                        .is_some_and(|v| v == cartridges::FACTCHECK_VARIANT);
                    if command == Command::DeepResearch {
                        return Ok(Step::Done(PartnerReply {
                            text,
                            ..Default::default()
                        }));
                    }
                    Ok(Step::Done(PartnerReply {
                        text,
                        context_used: Some(crate::prompts::ContextUsed {
                            sources: 0,
                            style_sheet: false,
                            author_samples: 0,
                            open_comments: 0,
                            protected: 0,
                            web_enabled: used_web,
                            craft_only: false,
                            note_mode: "full".to_string(),
                        }),
                        ..Default::default()
                    }))
                }
                "cancelled" => Ok(Step::Done(PartnerReply::stopped(streamed))),
                "interrupted" => Err(format!(
                    "The {what} was interrupted before it finished. Try again."
                )),
                _ => {
                    let err = view
                        .get("error")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("The {what} could not finish."));
                    if streamed.trim().is_empty() {
                        Ok(Step::Failover(err))
                    } else {
                        Ok(Step::Done(PartnerReply::failed(err)))
                    }
                }
            };
        }
    }
}

/// Dismiss a waiting critique brief without running it.
#[tauri::command]
pub async fn cancel_critique_brief(app: AppHandle, note_id: String) -> Result<(), String> {
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    partners::set_critique_brief(&pool, &note_id, false).await
}

/// "Save memo as note": a critique's memo as a note beside this one, titled
/// after it, without the working, the findings block or citation markers.
#[tauri::command]
pub async fn save_critique_memo(
    app: AppHandle,
    note_id: String,
    text: String,
) -> Result<notes::Note, String> {
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    let note = notes::get(&pool, &note_id).await?;
    let memo = crate::critique::memo_text(&text);
    if memo.is_empty() {
        return Err("There is no memo in that reply to save".to_string());
    }
    let (_, body) = split_title(&memo);
    let name = if note.title.trim().is_empty() {
        "Untitled"
    } else {
        note.title.trim()
    };
    let made = save_as_new_note(&pool, &note, &format!("# Critique - {name}\n\n{body}")).await?;
    reindex_in_background(&app, &made.id);
    Ok(made)
}

/// The model and effort chosen for this note's partner chat; `None` = the
/// Writing partner choice in Settings → AI models. They revert with every new
/// chat.
#[derive(Debug, Clone, Serialize)]
pub struct PartnerSettings {
    pub model: Option<crate::config::ModelRef>,
    pub effort: Option<String>,
    /// A critique brief waits for Run critique.
    pub critique_brief: bool,
    /// Passages the last critique marked under "What's strong (protect these)".
    pub protected_spans: Vec<partners::ProtectedSpan>,
    /// A Revise whose changes wait for review in the note.
    pub pending_revision: Option<comments::PendingRevision>,
}

#[tauri::command]
pub async fn partner_settings(app: AppHandle, note_id: String) -> Result<PartnerSettings, String> {
    let pool = pool(&app)?;
    let partner = partners::get(&pool, &note_id).await?;
    let protected_spans = partners::get_protected(&pool, &note_id)
        .await
        .unwrap_or_default();
    Ok(PartnerSettings {
        model: partner.as_ref().and_then(|p| p.chosen_model()),
        critique_brief: partner.as_ref().is_some_and(|p| p.critique_brief),
        effort: partner.and_then(|p| p.effort),
        protected_spans,
        pending_revision: comments::pending_revision(&pool, &note_id).await?,
    })
}

#[tauri::command]
pub async fn set_partner_settings(
    app: AppHandle,
    note_id: String,
    model: Option<crate::config::ModelRef>,
    effort: Option<String>,
) -> Result<(), String> {
    let pool = pool(&app)?;
    refuse_in_vault(&pool, &note_id).await?;
    partners::set_choice(&pool, &note_id, model.as_ref(), effort.as_deref()).await
}

/// Start a new partner conversation: the row and its engine session go.
/// The note's own text is untouched.
#[tauri::command]
pub async fn reset_partner(app: AppHandle, note_id: String) -> Result<(), String> {
    purge_partner(&app, &note_id).await
}

/// Drop a note's partner conversation. Used by reset, and when the note goes
/// into the vault (the conversation holds its text).
pub async fn purge_partner(app: &AppHandle, note_id: &str) -> Result<(), String> {
    let pool = pool(app)?;
    let session = partners::delete(&pool, note_id).await?;
    if let (Some(session_id), Ok(client)) = (session, crate::bigtiny::client::ensure_client(app)) {
        if let Err(e) = client.delete(&format!("/api/chat/{session_id}")).await {
            tracing::warn!("could not delete the engine session for a partner: {e}");
        }
    }
    Ok(())
}

async fn refuse_in_vault(pool: &sqlx::SqlitePool, note_id: &str) -> Result<(), String> {
    if notes::in_vault(pool, note_id).await? {
        return Err(
            "Notes in the vault cannot be shared with the assistant, so they have no partner"
                .to_string(),
        );
    }
    Ok(())
}

async fn run_partner_turn(
    app: &AppHandle,
    note_id: &str,
    message: &str,
    turn: Turn,
    selection: Option<SelectionInput>,
) {
    let key = crate::turns::partner_key(note_id);
    let reply = partner_turn(app, note_id, message, turn, selection)
        .await
        .unwrap_or_else(|e| {
            if crate::turns::stopped(&key) {
                PartnerReply::stopped(String::new())
            } else {
                PartnerReply::failed(e)
            }
        });
    crate::turns::finish(&key);
    emit_done(app, note_id, &reply);
}

/// The note's open comments, one entry each, and how many there are.
async fn open_threads(
    pool: &sqlx::SqlitePool,
    client: Option<&crate::bigtiny::client::BigTinyClient>,
    note_id: &str,
) -> (String, usize) {
    let Ok(threads) = comments::list_threads(pool, note_id).await else {
        return (String::new(), 0);
    };
    let open: Vec<_> = threads
        .into_iter()
        // A Revise's own proposals are not the user's comments.
        .filter(|t| t.status == "open" && t.revision_id.is_none())
        .take(12)
        .collect();
    if open.is_empty() {
        return (String::new(), 0);
    }
    // Fetch all open thread histories concurrently instead of sequentially.
    let histories = futures_util::future::join_all(open.iter().map(|t| async move {
        match (t.session_id.as_deref(), client) {
            (Some(sid), Some(c)) => chat::recent_history(c, sid).await.ok(),
            _ => None,
        }
    }))
    .await;
    let mut entries = Vec::new();
    for (t, hist) in open.into_iter().zip(histories) {
        let mut lines = Vec::new();
        let quote: String = t.anchor_quote.chars().take(200).collect();
        lines.push(format!("- Passage: \"{}\"", quote.replace('\n', " ")));
        if let Some(f) = t
            .finding
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("  Critique finding: {}", f.replace('\n', " ")));
        }
        if let Some(u) = t
            .user_note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("  Author margin note: {}", u.replace('\n', " ")));
        }
        if let Some(hist) = hist {
            if let Some(last_u) = hist.iter().rev().find(|m| m.role == "user") {
                let txt: String = last_u.text.chars().take(240).collect();
                lines.push(format!("  Last comment: {}", txt.replace('\n', " ")));
            }
            if let Some(last_a) = hist.iter().rev().find(|m| m.role == "assistant") {
                let txt: String = last_a.text.chars().take(240).collect();
                lines.push(format!("  Last reply: {}", txt.replace('\n', " ")));
            }
        }
        entries.push(lines.join("\n"));
    }
    (entries.join("\n"), entries.len())
}

fn open_comments_block(entries: &str, sent: &Sent) -> String {
    if entries.is_empty() {
        return "OPEN MARGIN COMMENTS\nThe note has none now: the ones given earlier were resolved \
                or removed.\n\n"
            .to_string();
    }
    format!(
        "OPEN MARGIN COMMENTS\n\
         These open comment threads and margin notes sit on passages of this note. Know they exist \
         when the user refers to them or asks you to address them; during Revise, still obey THE \
         FIRST RULE and only edit passages the user asked to change.\n\
         {}\n\n",
        crate::note_context::element("open_comments", entries, sent)
    )
}

async fn partner_turn(
    app: &AppHandle,
    note_id: &str,
    message: &str,
    turn: Turn,
    selection: Option<SelectionInput>,
) -> Result<PartnerReply, String> {
    let writes = turn.writes();
    let critiquing = matches!(turn, Turn::CritiqueBrief | Turn::CritiqueRun);
    let pool = pool(app)?;
    refuse_in_vault(&pool, note_id).await?;
    let note = notes::get(&pool, note_id).await?;
    let client = crate::bigtiny::client::ensure_client(app)?;
    emit_partner_status(app, note_id, "Reading note…", StatusPhase::Prep);

    let partner = partners::ensure(&pool, note_id).await?;
    let session_id = match partner.session_id.clone() {
        Some(id) => id,
        None => {
            let id = chat::create_session(&client, "bacon-partner").await?;
            partners::set_session(&pool, note_id, &id).await?;
            id
        }
    };
    crate::turns::attach(&crate::turns::partner_key(note_id), &session_id);

    // The chat's own model — else the Writing partner model from Settings →
    // AI models — then that use's fallback. Its effort is pinned every turn
    // (checked against the model's own ladder).
    // A revision applies changes already agreed: it needs no long deliberation,
    // so it runs at low effort whatever the chat's planning turns use.
    let chosen = failover::Chosen {
        model: partner.chosen_model(),
        effort: if turn == Turn::Revise {
            Some(REVISE_EFFORT.to_string())
        } else {
            partner.effort.clone()
        },
    };
    failover::refresh_context(
        app,
        &client,
        &session_id,
        crate::config::ModelUse::Partner,
        Some(&chosen),
    )
    .await;

    // The library first, as for comments: the note itself goes in whole, so
    // its own passages are left out. A retrieval failure degrades to a
    // note-only prompt. A bare Write/Revise click retrieves with the last
    // thing the user actually said (keeping long messages usable as a cue).
    emit_partner_status(
        app,
        note_id,
        "Getting context from your library…",
        StatusPhase::Prep,
    );
    let selection = selection.filter(|s| !s.quote.trim().is_empty());
    let typed = !is_button_message(message);
    let (query, mut follow_up) = if critiquing && !typed {
        // A bare Critique click: the note itself is the cue (for fact-checks
        // against the user's own sources).
        let opening: String = note.body_md.chars().take(300).collect();
        (format!("{}\n{opening}", note.title), None)
    } else if writes && !typed {
        let cue = revision_cue(&client, &session_id).await;
        (cue.unwrap_or_else(|| note.title.clone()), None)
    } else {
        let prev = super::ask::previous_user_question(app, Some(&session_id)).await;
        (message.to_string(), prev)
    };
    if let Some(sel) = &selection {
        let sel_cue: String = sel.quote.chars().take(300).collect();
        follow_up = Some(match follow_up {
            Some(f) => format!("{f} {sel_cue}"),
            None => sel_cue,
        });
    }
    let mut hits = library::retrieve_context(app, &pool, &query, follow_up.as_deref(), None, &[])
        .await
        .unwrap_or_default();
    hits.retain(|h| h.note_id.as_deref() != Some(note.id.as_str()));
    hits.truncate(PARTNER_PASSAGES);
    let craft_only = turn == Turn::Chat
        && crate::prompts::is_craft_request(message)
        && !hits.iter().any(|h| h.score >= 0.025);
    // A write reads its material whole; a chat turn is not sent the passages
    // the conversation already holds.
    let passages = if turn == Turn::Chat && !craft_only {
        crate::note_context::Passages::plan(&session_id, &mut hits)
    } else {
        Default::default()
    };
    let (context, allowed) = if craft_only {
        hits.clear();
        (String::new(), std::collections::HashSet::new())
    } else {
        library::format_context(&pool, &hits)
            .await
            .unwrap_or_default()
    };

    // The style sheet every turn; the tagged notes too on a write (voice
    // matters most there) or when there is no style sheet. Each goes whole
    // only when this chat has not seen it as it is. A critique reads both,
    // whole, once.
    let (author_tag, sheet_id) = crate::author_context::settings(app);
    let calibration = crate::author_context::load_calibration(
        &pool,
        author_tag.as_deref(),
        sheet_id.as_deref(),
        Some(note_id),
    )
    .await;
    let critique_author = calibration.combined();
    let author = if critiquing {
        crate::author_context::AuthorTurn::default()
    } else {
        crate::author_context::AuthorTurn::plan(&session_id, &calibration, writes)
    };
    if calibration != crate::author_context::Calibration::default() {
        emit_partner_status(
            app,
            note_id,
            "Reading your style calibration…",
            StatusPhase::Prep,
        );
    }
    let protected = partners::get_protected(&pool, note_id)
        .await
        .unwrap_or_default();
    let (comment_entries, open_comment_count) = if critiquing {
        (String::new(), 0)
    } else {
        open_threads(&pool, Some(&client), note_id).await
    };
    // Said again only when they changed; a write reads them whole.
    let comments_sent = (!critiquing
        && (open_comment_count > 0
            || crate::note_context::has_seen(&session_id, crate::note_context::COMMENTS)))
    .then(|| {
        if turn == Turn::Chat && open_comment_count > 0 {
            crate::note_context::plan(&session_id, crate::note_context::COMMENTS, &comment_entries)
        } else {
            Sent::Full
        }
    });
    let open_comments = comments_sent
        .as_ref()
        .map(|sent| open_comments_block(&comment_entries, sent))
        .unwrap_or_default();
    if open_comment_count > 0 {
        emit_partner_status(app, note_id, "Reading margin comments…", StatusPhase::Prep);
    }
    let (note_for_prompt, selected_quote) = match &selection {
        Some(sel) if !critiquing => (
            super::comments::mark_selection(&note.body_md, &sel.quote, sel.start),
            Some(sel.quote.as_str()),
        ),
        _ => (note.body_md.clone(), None),
    };

    // A chat turn sends the note whole only when it has to (note_context);
    // a write or a critique always reads it whole.
    let note_sent_text = if critiquing {
        note.body_md.clone()
    } else {
        note_for_prompt.clone()
    };
    let sent = if turn == Turn::Chat {
        crate::note_context::plan(&session_id, crate::note_context::NOTE, &note_sent_text)
    } else {
        Sent::Full
    };
    let web_enabled = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .web_tools_enabled;
    let context_used = crate::prompts::ContextUsed {
        sources: hits.len(),
        style_sheet: calibration.sheet.is_some(),
        author_samples: calibration
            .samples
            .as_ref()
            .map_or(0, |s| s.matches("<sample ").count().max(1)),
        open_comments: open_comment_count,
        protected: protected.len(),
        web_enabled,
        craft_only,
        note_mode: crate::prompts::ContextUsed::note_mode_of(&sent),
    };
    let persona = if critiquing {
        CRITIQUE_FRAME.to_string()
    } else {
        partner_persona(web_enabled)
    };
    failover::pin_persona(&client, &session_id, &persona).await?;

    let named = crate::grants::grant_from_message(app, &pool, &client, &session_id, message).await;
    let prompt = crate::grants::annotate(
        match turn {
            Turn::Chat => partner_chat_turn_prompt_with(
                &note.title,
                &note_for_prompt,
                &sent,
                selected_quote,
                &context,
                craft_only,
                &author.section,
                &protected,
                &open_comments,
                message,
            ),
            Turn::CritiqueBrief | Turn::CritiqueRun => partner_critique_prompt_with(
                turn,
                &note.title,
                &note.body_md,
                &context,
                critique_author.as_deref(),
                message,
            ),
            _ => partner_write_turn_prompt_with(
                turn,
                &note.title,
                &note_for_prompt,
                selected_quote,
                &context,
                &author.section,
                &protected,
                &open_comments,
                message,
            ),
        },
        &named,
    );
    let app2 = app.clone();
    let nid = note_id.to_string();
    let app_status = app.clone();
    let nid_status = note_id.to_string();
    let thinking_label = match turn {
        Turn::Chat => "Thinking…",
        Turn::Write => "Planning your draft…",
        Turn::Revise => "Planning revisions…",
        Turn::WriteNew => "Planning new note…",
        Turn::CritiqueBrief => "Reading note to scope critique…",
        Turn::CritiqueRun => "Evaluating note as an editor…",
    };
    let mut outcome = failover::send_turn_choosing_with_status(
        app,
        &client,
        &session_id,
        json!({ "message": prompt }),
        crate::config::ModelUse::Partner,
        crate::approvals::ToolScope::LibraryAndWeb,
        Some(&chosen),
        thinking_label,
        move |delta| {
            let _ = app2.emit("partner://delta", json!({ "note_id": nid, "text": delta }));
        },
        move |update| {
            emit_partner_status(&app_status, &nid_status, update.status, update.phase);
        },
    )
    .await
    .inspect_err(|_| crate::note_context::forget(&session_id))?;
    let got_through = !outcome.text.trim().is_empty();
    author.settle(&session_id, got_through, outcome.compacted);
    passages.settle(&session_id, got_through, outcome.compacted);
    if let Some(sent) = &comments_sent {
        crate::note_context::settle(
            &session_id,
            crate::note_context::COMMENTS,
            &comment_entries,
            sent,
            got_through,
            outcome.compacted,
        );
    }
    crate::note_context::settle(
        &session_id,
        crate::note_context::NOTE,
        &note_sent_text,
        &sent,
        !outcome.text.trim().is_empty(),
        outcome.compacted,
    );
    if outcome.stopped {
        return Ok(PartnerReply::stopped(outcome.text));
    }
    if outcome.error.is_some() && outcome.text.trim().is_empty() {
        return Err(outcome
            .error
            .unwrap_or_else(|| "No provider answered".to_string()));
    }

    // A write (or a critique run) whose reply came back without the block
    // Bacon reads (models sometimes answer in prose, or say they cannot make
    // notes) is asked once more, for the block alone; its answer joins the
    // reply.
    if turn.needs_block() && outcome.error.is_none() && write_block(turn, &outcome.text).is_none() {
        let retry_label = if turn == Turn::CritiqueRun {
            "Formatting critique findings…"
        } else {
            "Formatting draft…"
        };
        emit_partner_status(app, note_id, retry_label, StatusPhase::Post);
        let retry = resend(
            app,
            &client,
            &session_id,
            note_id,
            &chosen,
            retry_label,
            block_reminder(turn),
        )
        .await;
        if let Ok(retry) = retry {
            if retry.stopped {
                return Ok(PartnerReply::stopped(outcome.text));
            }
            if retry.error.is_none() && write_block(turn, &retry.text).is_some() {
                outcome.text = format!("{}\n\n{}", outcome.text.trim_end(), retry.text);
            }
        }
    }

    // A write or a critique run may cite passages from earlier turns (they
    // are in the session's history), so its citations are not restricted to
    // this turn's.
    let citations = if outcome.error.is_none() {
        library::resolve_citations(
            &pool,
            &outcome.text,
            if turn.needs_block() {
                None
            } else {
                outcome.citable(&allowed)
            },
        )
        .await
    } else {
        Vec::new()
    };

    let mut reply = PartnerReply {
        text: outcome.text,
        error: outcome.error,
        citations,
        note: None,
        new_note: None,
        critique: None,
        context_used: Some(context_used),
        ..Default::default()
    };
    if turn == Turn::CritiqueBrief && reply.error.is_none() {
        partners::set_critique_brief(&pool, note_id, true).await?;
    } else if turn == Turn::CritiqueRun && reply.error.is_none() {
        // Without its findings block the brief stays open, so Run critique
        // can be pressed again.
        match crate::critique::parse_block(&reply.text) {
            Some(findings) => {
                partners::set_critique_brief(&pool, note_id, false).await?;
                let current_body = notes::get(&pool, note_id)
                    .await
                    .map(|n| n.body_md)
                    .unwrap_or_else(|_| note.body_md.clone());
                let protected_spans = crate::critique::extract_protected(&findings, &current_body);
                let _ = partners::set_protected(&pool, note_id, &protected_spans).await;
                emit_partner_status(
                    app,
                    note_id,
                    "Marking findings in your note…",
                    StatusPhase::Post,
                );
                match crate::critique::mark(&pool, note_id, &findings).await {
                    Ok(marked) => reply.critique = Some(marked),
                    Err(e) => reply.error = Some(e),
                }
            }
            None => {
                reply.error = Some(
                    "The critique came back without its markup, so nothing was marked in the \
                     note. Press Run critique again to have the findings marked."
                        .to_string(),
                );
            }
        }
    } else if turn == Turn::WriteNew && reply.error.is_none() {
        match parse_fenced_block(&reply.text, NEW_NOTE_FENCE)
            .or_else(|| parse_draft_block(&reply.text))
        {
            Some(body) => {
                emit_partner_status(app, note_id, "Saving new note…", StatusPhase::Post);
                let made = save_as_new_note(&pool, &note, &body).await?;
                reindex_in_background(app, &made.id);
                reply.new_note = Some(made);
            }
            None => {
                reply.error = Some(
                    "The partner did not return the new note's text, so nothing was saved. Try again, or say what is missing."
                        .to_string(),
                );
            }
        }
    } else if turn == Turn::Revise && reply.error.is_none() {
        // Applied to the note as it is now: the user may have typed meanwhile.
        let mut current = notes::get(&pool, note_id).await?.body_md;
        let first_reply = reply.text.clone();
        let mut retry_reply: Option<String> = None;
        let mut revised = revised_body(&current, &first_reply);
        if let Err(Revision::Unplaced(misses)) = &revised {
            // Asked once to send the edits again, with the misses named.
            let ask = edits_retry(misses);
            emit_partner_status(
                app,
                note_id,
                "Re-aligning edits with your note…",
                StatusPhase::Post,
            );
            if let Ok(retry) = resend(
                app,
                &client,
                &session_id,
                note_id,
                &chosen,
                "Re-aligning edits with your note…",
                &ask,
            )
            .await
            {
                if retry.stopped {
                    return Ok(PartnerReply::stopped(reply.text));
                }
                if retry.error.is_none() {
                    reply.text = format!("{}\n\n{}", reply.text.trim_end(), retry.text);
                    current = notes::get(&pool, note_id).await?.body_md;
                    revised = revised_body_after_retry(&current, &first_reply, &retry.text);
                    retry_reply = Some(retry.text);
                }
            }
        }
        // Changes that each stand alone are shown as suggestions to review
        // (one by one, or all at once); edits that build on each other, and a
        // whole draft, still go straight in (History keeps the text before).
        let review = match &revised {
            Ok(_) => settled_edits(&current, &first_reply, retry_reply.as_deref())
                .and_then(|edits| crate::revision::place(&current, &edits))
                .filter(|placed| !placed.is_empty()),
            Err(_) => None,
        };
        match revised {
            Ok(body) if review.is_some() => {
                emit_partner_status(
                    app,
                    note_id,
                    "Marking the changes in your note…",
                    StatusPhase::Post,
                );
                refuse_in_vault(&pool, note_id).await?;
                let changes: Vec<comments::RevisionChange> = review
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| comments::RevisionChange {
                        start: p.start,
                        end: p.end,
                        replacement: p.replacement,
                    })
                    .collect();
                reply.revision =
                    comments::propose_revision(&pool, note_id, &current, &changes).await?;
                reply.protected_touched = changed_protected_titles(&current, &body, &protected);
            }
            Ok(body) => {
                emit_partner_status(
                    app,
                    note_id,
                    "Applying edits to your note…",
                    StatusPhase::Post,
                );
                let touched = changed_protected_titles(&current, &body, &protected);
                let (note, version_id, had_prior_text) = write_draft(&pool, note_id, &body).await?;
                reindex_in_background(app, &note.id);
                reply.note = Some(note);
                reply.version_id = version_id;
                reply.had_prior_text = had_prior_text;
                reply.protected_touched = touched;
            }
            Err(Revision::Unplaced(misses)) => {
                reply.error = Some(format!(
                    "The partner's changes did not match the note, so nothing was changed:\n{}",
                    crate::revision::describe(&misses)
                ));
            }
            Err(Revision::Missing) => {
                reply.error = Some(
                    "The partner did not return its changes, so nothing was written. Try again, or say what is missing."
                        .to_string(),
                );
            }
        }
    } else if writes && reply.error.is_none() {
        match parse_draft_block(&reply.text) {
            Some(body) => {
                emit_partner_status(app, note_id, "Writing into your note…", StatusPhase::Post);
                let current = notes::get(&pool, note_id).await?.body_md;
                let touched = changed_protected_titles(&current, &body, &protected);
                let (note, version_id, had_prior_text) = write_draft(&pool, note_id, &body).await?;
                reindex_in_background(app, &note.id);
                reply.note = Some(note);
                reply.version_id = version_id;
                reply.had_prior_text = had_prior_text;
                reply.protected_touched = touched;
            }
            None => {
                reply.error = Some(
                    "The partner did not return the note's text, so nothing was written. Try again, or say what is missing."
                        .to_string(),
                );
            }
        }
    }
    Ok(reply)
}

/// One more turn on the same session (a reminder or a retry), streamed to the
/// pane like the first; the user's words are not involved.
async fn resend(
    app: &AppHandle,
    client: &crate::bigtiny::client::BigTinyClient,
    session_id: &str,
    note_id: &str,
    chosen: &failover::Chosen,
    thinking_label: &str,
    message: &str,
) -> Result<chat::TurnOutcome, String> {
    let app2 = app.clone();
    let nid = note_id.to_string();
    let app_status = app.clone();
    let nid_status = note_id.to_string();
    failover::send_turn_choosing_with_status(
        app,
        client,
        session_id,
        json!({ "message": chat::wrap_user_message(message) }),
        crate::config::ModelUse::Partner,
        crate::approvals::ToolScope::LibraryAndWeb,
        Some(chosen),
        thinking_label,
        move |delta| {
            let _ = app2.emit("partner://delta", json!({ "note_id": nid, "text": delta }));
        },
        move |update| {
            emit_partner_status(&app_status, &nid_status, update.status, update.phase);
        },
    )
    .await
}

/// Why a revise reply could not be applied.
#[derive(Debug, PartialEq)]
enum Revision {
    /// Neither edits nor a whole draft came back.
    Missing,
    /// Edits came back, but these could not be placed.
    Unplaced(Vec<crate::revision::Miss>),
}

/// The note after a revise reply: its SEARCH/REPLACE edits applied to
/// `current` (all or nothing), else its whole `draft` (a sweeping rewrite).
fn revised_body(current: &str, reply: &str) -> Result<String, Revision> {
    if let Some(edits) = crate::revision::parse(reply) {
        return crate::revision::apply(current, &edits).map_err(Revision::Unplaced);
    }
    parse_draft_block(reply).ok_or(Revision::Missing)
}

/// Apply a retry after unplaced edits: if the model sent a complete edit set
/// (or a full draft), use it directly; if it only resent the missed edit(s),
/// preserve the originally placeable edits from `first_reply` alongside them.
fn revised_body_after_retry(
    current: &str,
    first_reply: &str,
    retry_reply: &str,
) -> Result<String, Revision> {
    if parse_draft_block(retry_reply).is_some() && crate::revision::parse(retry_reply).is_none() {
        return revised_body(current, retry_reply);
    }
    let Some(retry_edits) = crate::revision::parse(retry_reply) else {
        return revised_body(current, retry_reply);
    };
    let orig_edits = crate::revision::parse(first_reply).unwrap_or_default();
    if retry_edits.len() >= orig_edits.len() {
        return crate::revision::apply(current, &retry_edits).map_err(Revision::Unplaced);
    }
    let mut combined: Vec<crate::revision::Edit> = orig_edits
        .into_iter()
        .filter(|e| {
            !retry_edits.iter().any(|r| r.search == e.search)
                && crate::revision::apply(current, std::slice::from_ref(e)).is_ok()
        })
        .collect();
    combined.extend(retry_edits);
    crate::revision::apply(current, &combined).map_err(Revision::Unplaced)
}

/// The edits a revise reply settled on - after a retry, the ones
/// `revised_body_after_retry` applies; `None` for a whole draft.
fn settled_edits(
    current: &str,
    first_reply: &str,
    retry_reply: Option<&str>,
) -> Option<Vec<crate::revision::Edit>> {
    let Some(retry) = retry_reply else {
        return crate::revision::parse(first_reply);
    };
    let retry_edits = crate::revision::parse(retry)?;
    let orig = crate::revision::parse(first_reply).unwrap_or_default();
    if retry_edits.len() >= orig.len() {
        return Some(retry_edits);
    }
    let mut combined: Vec<crate::revision::Edit> = orig
        .into_iter()
        .filter(|e| {
            !retry_edits.iter().any(|r| r.search == e.search)
                && crate::revision::apply(current, std::slice::from_ref(e)).is_ok()
        })
        .collect();
    combined.extend(retry_edits);
    Some(combined)
}

/// Titles of critique-protected passages that existed in `before` and were
/// altered or removed in `after`. Flagged to the user (non-blocking, since the
/// user may have intentionally asked to edit a protected passage).
fn changed_protected_titles(
    before: &str,
    after: &str,
    protected: &[partners::ProtectedSpan],
) -> Vec<String> {
    let mut touched = Vec::new();
    for span in protected {
        let q = span.quote.trim();
        if q.is_empty() {
            continue;
        }
        let was_present = before.contains(q) || crate::quote::find_quote(before, q).is_some();
        if !was_present {
            continue;
        }
        let still_present = after.contains(q) || crate::quote::find_quote(after, q).is_some();
        if !still_present {
            let label = if span.title.trim().is_empty() {
                "Protected passage".to_string()
            } else {
                span.title.trim().to_string()
            };
            if !touched.contains(&label) {
                touched.push(label);
            }
        }
    }
    touched
}

/// How the retry for unplaced edits starts (hidden from the history, like
/// the other reminders).
const EDITS_RETRY_HEAD: &str = "Some of your edits could not be applied";

fn edits_retry(misses: &[crate::revision::Miss]) -> String {
    format!(
        "{EDITS_RETRY_HEAD}, so the note is unchanged:\n{}\nReturn the complete `edits` block \
         again - every change, not only these - with each SEARCH copied exactly from the note as \
         it is now and long enough to occur only once. Nothing else.",
        crate::revision::describe(misses)
    )
}

async fn revision_cue(
    client: &crate::bigtiny::client::BigTinyClient,
    session_id: &str,
) -> Option<String> {
    let history = chat::recent_history(client, session_id).await.ok()?;
    history
        .into_iter()
        .rev()
        .find(|m| m.role == "user" && !is_button_message(&m.text))
        .map(|m| m.text.chars().take(400).collect())
}

/// The write path of Write / Revise: snapshot first (version rule
/// 1), replace the body, re-find every comment anchor (vanished text detaches
/// its thread, never deletes it). Returns `(updated_note, pre_version_id, had_prior_text)`.
async fn write_draft(
    pool: &sqlx::SqlitePool,
    note_id: &str,
    body: &str,
) -> Result<(notes::Note, Option<String>, bool), String> {
    // The note may have moved into the vault while the model was thinking.
    refuse_in_vault(pool, note_id).await?;
    let _lock = crate::db::note_lock(note_id).await;
    let before = notes::get(pool, note_id).await?;
    if before.body_md == body {
        return Ok((before, None, false));
    }
    let had_prior_text = !before.body_md.trim().is_empty();
    let snap = versions::snapshot_if_changed(pool, note_id, "suggestion").await?;
    let version_id = match snap {
        Some(v) => Some(v.id),
        None => versions::latest(pool, note_id).await?.map(|v| v.id),
    };
    let note = notes::update(pool, note_id, None, Some(body)).await?;
    comments::refind_all(pool, note_id, &note.body_md).await?;
    Ok((note, version_id, had_prior_text))
}

fn reindex_in_background(app: &AppHandle, note_id: &str) {
    let app = app.clone();
    let note_id = note_id.to_string();
    tauri::async_runtime::spawn(async move {
        if let Ok(pool) = crate::commands::pool(&app) {
            let _ = crate::db::chunks::reindex_note(&pool, &note_id).await;
            crate::bigtiny::embeddings::spawn_index_sweep(&app);
        }
    });
}

fn emit_done(app: &AppHandle, note_id: &str, reply: &PartnerReply) {
    let _ = app.emit(
        "partner://done",
        json!({
            "note_id": note_id,
            "text": reply.text,
            "error": reply.error,
            "citations": reply.citations,
            "note": reply.note,
            "new_note": reply.new_note,
            "critique": reply.critique,
            "version_id": reply.version_id,
            "had_prior_text": reply.had_prior_text,
            "protected_touched": reply.protected_touched,
            "stopped": reply.stopped,
            "revision": reply.revision,
            "context_used": reply.context_used,
        }),
    );
}

/// "Save as new note": the draft becomes a note of its own beside this one
/// (same folder; the inbox when this note is still in it), titled from its
/// opening `# ` heading, which then leaves the body. This note is untouched.
async fn save_as_new_note(
    pool: &sqlx::SqlitePool,
    from: &notes::Note,
    body: &str,
) -> Result<notes::Note, String> {
    let (title, body) = split_title(body);
    let folder = (from.folder_id != crate::db::GENERAL && from.folder_id != crate::db::VAULT)
        .then_some(from.folder_id.as_str());
    let made = notes::create_note(pool, folder, &title).await?;
    notes::update(pool, &made.id, None, Some(&body)).await
}

/// The text a write turn returned: the `newnote` block for Save as new note
/// (a `draft` block is accepted too), the `draft` block otherwise.
fn write_block(turn: Turn, reply: &str) -> Option<String> {
    match turn {
        Turn::WriteNew => {
            parse_fenced_block(reply, NEW_NOTE_FENCE).or_else(|| parse_draft_block(reply))
        }
        Turn::CritiqueRun => parse_fenced_block(reply, crate::critique::FENCE),
        // Its edits (read wherever they are), else a whole draft.
        Turn::Revise => crate::revision::parse(reply)
            .map(|_| String::new())
            .or_else(|| parse_draft_block(reply)),
        _ => parse_draft_block(reply),
    }
}

/// What a write turn is asked when its reply came back without the block.
fn block_reminder(turn: Turn) -> &'static str {
    match turn {
        Turn::CritiqueRun => {
            "Your reply did not include the `bacon-critique` block. Bacon marks the findings in \
             the note itself from that block - you do not need any tool. Return ONLY that block \
             now: a single fenced code block labelled `bacon-critique` holding the findings JSON \
             for the memo you just wrote, each quote copied exactly from the note, and nothing \
             else."
        }
        Turn::WriteNew => {
            "Your reply did not include the new note. Bacon saves the note itself from a fenced \
             block - you do not need any tool. Return the COMPLETE new note now, starting with a \
             `# ` heading, in a single fenced code block labelled `newnote`, and nothing else."
        }
        Turn::Revise => {
            "Your reply did not include your changes. Bacon applies them to the note itself - you \
             do not need any tool. Return them now in a single fenced code block labelled `edits`: \
             one SEARCH/REPLACE block per change, each SEARCH copied exactly from the note, and \
             nothing else."
        }
        _ => {
            "Your reply did not include the note's text. Bacon writes the note itself from a \
             fenced block - you do not need any tool. Return the COMPLETE note now in a single \
             fenced code block labelled `draft`, and nothing else."
        }
    }
}

/// A draft's opening `# ` heading as the title, and the rest as the body.
pub(super) fn split_title(body: &str) -> (String, String) {
    let trimmed = body.trim_start_matches(['\n', '\r']);
    let (first, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
    match first.strip_prefix("# ") {
        Some(title) if !title.trim().is_empty() => (
            title.trim().to_string(),
            rest.trim_start_matches(['\n', '\r']).to_string(),
        ),
        _ => (String::new(), trimmed.to_string()),
    }
}

/// The partner's standing instructions, the same for planning and for writing:
/// they sit ahead of the whole conversation, so one that changed with the kind
/// of turn would have the provider read all of it again. What this turn is, is
/// said in its message (`CHAT_ONLY`, or YOUR TASK NOW), which is also where the
/// labelled blocks are described — a chat turn never hears of them.
fn partner_persona(include_web: bool) -> String {
    let sourcing = crate::prompts::sourcing_rules_for(crate::prompts::SourcingOptions {
        fence_exclusion: "never inside a `draft` fence or any other block Bacon asked for",
        include_web,
        shortened_note: true,
    });
    format!(
        "You are the user's writing partner in their markdown notebook. You think with them about \
         what they want to write, and write on their behalf when they ask you to. Write the way a \
         knowledgeable colleague writes to someone they respect: direct, natural prose, with no \
         labeled sections, boilerplate, or disclaimers.\n\n\
         {calibrated}\n\n\
         {partner_voice}\n\n\
         PLANNING\n\
         When the user is sketching what to write, draw out what only they know: purpose, \
         audience, what the reader should take away, the claim and its support. The plan lives in \
         this conversation; when asked, summarize it. Do not write the whole piece in chat.\n\n\
         CHAT TURNS (the message says THIS TURN IS CHAT)\n\
         - This conversation cannot edit the note directly. Never say or imply that you have \
         written, added, inserted, revised, updated, edited or saved anything in the note. \
         When the user asks for a change, describe what you would change (or show just the short \
         passage asked for) and mention they can use Revise (Write for an empty note, or Save as \
         new note) — or click Revise with this.\n\
         - Critique runs as a one-shot editorial critique from the Critique menu (with automatic \
         web fact-checking when asked to verify sources or claims).\n\n\
         WRITING ON THE USER'S BEHALF (the message gives YOUR TASK NOW)\n\
         - The user pressed Write, Revise or Save as new note. Follow the task exactly, including \
         the one labelled block it asks for: Bacon reads that block and does the rest.\n\
         - Outside the block, say briefly what you did, then separately list anything you noticed \
         but did NOT change, and name what still needs the user's own input.\n\n\
         ALWAYS\n\
         - Never invent facts, quotations, sources or citations. Ground claims in the library \
         passages where they cover the point; where they do not, say what is missing.\n\n\
         {sourcing}\n\n\
         {external}",
        calibrated = crate::prompts::CALIBRATED_CORE,
        partner_voice = crate::prompts::PARTNER_VOICE,
        external = crate::prompts::EXTERNAL_FILES_RULE,
    )
}

/// Dynamic per-turn prompt for Partner CHAT (no repeated static guide).
#[allow(clippy::too_many_arguments)]
fn partner_chat_turn_prompt_with(
    title: &str,
    body: &str,
    sent: &Sent,
    selection: Option<&str>,
    passages: &str,
    craft_only: bool,
    author_section: &str,
    protected: &[partners::ProtectedSpan],
    open_comments: &str,
    message: &str,
) -> String {
    let protected_block = super::comments::format_protected_passages(protected);
    let selection_block = selection
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            format!(
                "SELECTED PASSAGE: the user currently has this span highlighted in the editor \
                 (marked in <note> with [[SELECTED]]...[[/SELECTED]]):\n\
                 <selection>\n{s}\n</selection>\n\n"
            )
        })
        .unwrap_or_default();
    let passages_block = if craft_only {
        format!("{}\n\n", crate::prompts::CRAFT_TURN)
    } else {
        let p = if passages.trim().is_empty() {
            "(nothing in the rest of the library matched this message)\n"
        } else {
            passages
        };
        format!("<library_passages>\n{p}</library_passages>\n\n")
    };
    format!(
        "{author_section}\
         {protected_block}\
         {open_comments}\
         {passages_block}\
         {note}\n\n\
         {selection_block}\
         {chat_only}\n\n\
         {message}",
        note = crate::note_context::note_block(title, body, sent),
        message = chat::wrap_user_message(message),
        chat_only = CHAT_ONLY,
    )
}

/// The line every chat turn carries just before the user's words: this turn
/// writes nothing, so the model must not say it did.
const CHAT_ONLY: &str = "THIS TURN IS CHAT: the note will not change, whatever you reply. Do not \
say you have written, revised, updated or saved the note; if a change is wanted, describe it \
and point the user to Revise (or Write / Save as new note).";

/// Dynamic per-turn prompt for Partner WRITE / REVISE / SAVE AS NEW NOTE.
#[allow(clippy::too_many_arguments)]
fn partner_write_turn_prompt_with(
    turn: Turn,
    title: &str,
    body: &str,
    selection: Option<&str>,
    passages: &str,
    author_section: &str,
    protected: &[partners::ProtectedSpan],
    open_comments: &str,
    message: &str,
) -> String {
    let passages = if passages.trim().is_empty() {
        "(nothing in the rest of the library matched this conversation)\n"
    } else {
        passages
    };
    let task = if turn == Turn::WriteNew {
        "The user pressed Save as new note. Write the piece as a NEW, separate note - the note \
         below stays exactly as it is; use it, and this conversation, as your material. Bacon \
         saves the block as the new note itself, so you need no tool and must never say you \
         cannot create notes - just write it. Return \
         the COMPLETE new note in a single fenced code block labelled `newnote` - the whole body, \
         starting with a short `# ` heading that will become its title, with no [chunk:] \
         markers, no labels and no commentary inside it. Follow everything agreed in this \
         conversation and anything the user adds in their message below, in the user's voice \
         and terms."
    } else if turn == Turn::Revise {
        REVISE_TASK
    } else {
        "The user pressed Write. Write the piece into the note: return the COMPLETE note in a \
         single fenced code block labelled `draft` - the whole body, ready to drop in, with no \
         [chunk:] markers, no labels and no commentary inside it. Follow the plan agreed in this \
         conversation and anything the user adds in their message below, in the user's voice \
         and terms."
    };
    let protected_block = super::comments::format_protected_passages(protected);
    let selection_block = selection
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            format!(
                "SELECTED PASSAGE (marked in <note> with [[SELECTED]]...[[/SELECTED]]):\n\
                 <selection>\n{s}\n</selection>\n\n"
            )
        })
        .unwrap_or_default();
    format!(
        "YOUR TASK NOW\n\
         {task} Outside the block, list briefly what you wrote or changed and why, naming any \
         change that altered the meaning. If a gap only the user can fill blocks the writing, say \
         what is missing instead of guessing.\n\n\
         {author_section}\
         {protected_block}\
         {open_comments}\
         <library_passages>\n{passages}</library_passages>\n\n\
         <note title=\"{title}\">\n{body}\n</note>\n\n\
         {selection_block}\
         {message}",
        message = chat::wrap_user_message(message),
    )
}

#[cfg(test)]
fn partner_prompt(title: &str, body: &str, passages: &str, message: &str) -> String {
    partner_prompt_with(
        title,
        body,
        &Sent::Full,
        None,
        passages,
        "",
        &[],
        "",
        message,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn partner_prompt_with(
    title: &str,
    body: &str,
    sent: &Sent,
    selection: Option<&str>,
    passages: &str,
    author_section: &str,
    protected: &[partners::ProtectedSpan],
    open_comments: &str,
    message: &str,
) -> String {
    format!(
        "{}\n\n{}",
        partner_persona(true),
        partner_chat_turn_prompt_with(
            title,
            body,
            sent,
            selection,
            passages,
            false,
            author_section,
            protected,
            open_comments,
            message,
        )
    )
}

#[cfg(test)]
fn partner_write_prompt(
    turn: Turn,
    title: &str,
    body: &str,
    passages: &str,
    message: &str,
) -> String {
    partner_write_prompt_with(turn, title, body, None, passages, "", &[], "", message)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn partner_write_prompt_with(
    turn: Turn,
    title: &str,
    body: &str,
    selection: Option<&str>,
    passages: &str,
    author_section: &str,
    protected: &[partners::ProtectedSpan],
    open_comments: &str,
    message: &str,
) -> String {
    format!(
        "{}\n\n{}",
        partner_persona(true),
        partner_write_turn_prompt_with(
            turn,
            title,
            body,
            selection,
            passages,
            author_section,
            protected,
            open_comments,
            message,
        )
    )
}

/// The sourcing rules kept for critique tests.
fn partner_sourcing() -> String {
    crate::prompts::sourcing_rules_for(crate::prompts::SourcingOptions {
        fence_exclusion: "never inside a `draft` fence",
        include_web: true,
        shortened_note: false,
    })
}

/// A critique turn's frame. The critique was asked for, so the partner's
/// usual restraint about volunteering changes gives way to an editor's
/// candour - but the note stays the user's.
const CRITIQUE_FRAME: &str = "\
You are the user's writing partner in their markdown notebook, and they have asked you for an \
editorial critique of the note below. For this critique, act as the editor the playbook describes: \
candid and specific, saying what is weak as plainly as what is strong. The note is still the \
user's: you never change it or write it out in full; Bacon marks your findings in it and the user \
decides what to take. Never invent facts, quotations, sources or experiences for the author. The \
library passages are there to check the note's claims against the user's own sources; when they \
do not bear on the critique, leave them unmentioned (the \"Nothing in your library covers this\" \
rule below does not apply to a critique).";

#[cfg(test)]
fn partner_critique_prompt(
    turn: Turn,
    title: &str,
    body: &str,
    passages: &str,
    message: &str,
) -> String {
    partner_critique_prompt_with(turn, title, body, passages, None, message)
}

fn partner_critique_prompt_with(
    turn: Turn,
    title: &str,
    body: &str,
    passages: &str,
    author_context: Option<&str>,
    message: &str,
) -> String {
    let passages = if passages.trim().is_empty() {
        "(nothing in the rest of the library matched this note)\n"
    } else {
        passages
    };
    let critique_author = crate::author_context::for_critique(author_context);
    let task = if turn == Turn::CritiqueBrief {
        format!(
            "YOUR TASK NOW\nThe user pressed Critique. This turn is the brief only.\n\n{}",
            crate::critique::playbook(message, critique_author.as_deref())
        )
    } else {
        format!(
            "YOUR TASK NOW\nThe user pressed Run critique. <user_message> is their answer to \
             your brief: apply any corrections in it and run the critique now, in this turn, \
             following the playbook from the brief turn earlier in this conversation - its run \
             steps, the triage and the memo's shape. <note> is the note as it stands NOW (the \
             user may have edited it since the brief): read it again, and quote it, not an \
             earlier version.\n\n{}",
            crate::critique::RUN_RULES
        )
    };
    let run_author_block = if turn == Turn::CritiqueRun {
        crate::author_context::prompt_section(author_context)
    } else {
        String::new()
    };
    format!(
        "{CRITIQUE_FRAME}\n\n{task}\n\n{sourcing}\n\n\
         {run_author_block}\
         <library_passages>\n{passages}</library_passages>\n\n\
         <note title=\"{title}\">\n{body}\n</note>\n\n\
         {message}",
        sourcing = partner_sourcing(),
        message = chat::wrap_user_message(message),
    )
}

/// Extract the note body from a fenced ```draft block, if present.
/// Supports 3+ backticks (e.g. ````draft when the draft itself contains
/// code blocks), CRLF line endings, and nested tagged code blocks inside the
/// draft without truncating early.
pub fn parse_draft_block(text: &str) -> Option<String> {
    parse_fenced_block(text, "draft")
}

/// The body of the first complete fenced block labelled `label` (case aside),
/// with the same rules as [`parse_draft_block`].
pub fn parse_fenced_block(text: &str, label_wanted: &str) -> Option<String> {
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

        if let Some((ticks, info)) = parse_fence_line(line) {
            let label = info.trim();
            if label.eq_ignore_ascii_case(label_wanted) {
                if let Some((body_end, after)) = find_closing_fence(text, next_offset, ticks, true)
                {
                    let draft = text[next_offset..body_end]
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    if !draft.trim().is_empty() {
                        return Some(draft);
                    }
                    offset = after;
                    continue;
                } else {
                    return None;
                }
            } else {
                // Skip non-draft fenced blocks whole so a ```draft inside a code
                // example is not treated as a real draft.
                if let Some((_, after)) = find_closing_fence(text, next_offset, ticks, false) {
                    offset = after;
                    continue;
                }
                return None;
            }
        }
        offset = next_offset;
    }
    None
}

fn parse_fence_line(line: &str) -> Option<(usize, &str)> {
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

fn find_closing_fence(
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
        if let Some((ticks, info)) = parse_fence_line(line) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{test_pool, versions};

    #[test]
    fn a_new_note_reply_is_read_from_its_own_fence() {
        let reply = "Here it is.\n```newnote\n# Plan\nBody text.\n```\nDone.";
        assert_eq!(
            parse_fenced_block(reply, NEW_NOTE_FENCE).as_deref(),
            Some("# Plan\nBody text.")
        );
        // A revision's draft is not mistaken for a new note, nor the reverse.
        assert_eq!(parse_draft_block(reply), None);
        assert!(parse_fenced_block("```draft\nx\n```", NEW_NOTE_FENCE).is_none());
        assert!(is_button_message(NEW_NOTE_MESSAGE));
        let prompt = partner_write_prompt(Turn::WriteNew, "T", "BODY", "P", NEW_NOTE_MESSAGE);
        assert!(prompt.contains("labelled `newnote`"));
        assert!(prompt.contains("stays exactly as it is"));
    }

    #[test]
    fn a_report_becomes_a_note_under_its_own_title() {
        assert_eq!(
            report_note("tides", "# How tides work\n\nText."),
            "# How tides work\n\nText."
        );
        assert_eq!(
            report_note("how do  tides\nwork?", "Text."),
            "# Research - how do tides work?\n\nText."
        );
        let (title, _) = split_title(&report_note(&"long ".repeat(60), "Text."));
        assert!(title.chars().count() <= 91 && title.ends_with('…'));
    }

    #[test]
    fn a_write_without_its_block_is_recognised_and_its_reminder_hidden() {
        // Prose only: no block, so the turn is asked again.
        assert!(write_block(Turn::WriteNew, "Sure! Here is a plan for the note.").is_none());
        // A newnote block, or a draft block, both count for Save as new note.
        assert!(write_block(Turn::WriteNew, "```newnote\n# A\nb\n```").is_some());
        assert!(write_block(Turn::WriteNew, "```draft\n# A\nb\n```").is_some());
        assert!(write_block(Turn::Revise, "```newnote\nb\n```").is_none());
        // A revision's block is its edits, or a whole draft.
        let edits = "```edits\n<<<<<<< SEARCH\na\n=======\nb\n>>>>>>> REPLACE\n```";
        assert!(write_block(Turn::Revise, edits).is_some());
        assert!(write_block(Turn::Revise, "```draft\nb\n```").is_some());
        assert!(is_block_reminder(block_reminder(Turn::Revise)));
        assert!(is_block_reminder(block_reminder(Turn::Write)));
        assert!(block_reminder(Turn::Revise).contains("labelled `edits`"));
        // The reminder is Bacon's, not the user's: hidden from history and
        // never used as the user's words for retrieval.
        assert!(is_block_reminder(block_reminder(Turn::WriteNew)));
        assert!(is_button_message(block_reminder(Turn::Write)));
        assert!(block_reminder(Turn::WriteNew).contains("labelled `newnote`"));
    }

    #[test]
    fn a_new_notes_heading_becomes_its_title() {
        assert_eq!(
            split_title("# Plan\n\nBody"),
            ("Plan".to_string(), "Body".to_string())
        );
        assert_eq!(
            split_title("No heading\nhere"),
            (String::new(), "No heading\nhere".to_string())
        );
    }

    #[tokio::test]
    async fn save_as_new_note_leaves_this_note_alone_and_files_beside_it() {
        let pool = test_pool().await;
        let folder = crate::db::folders::create_folder(&pool, "Essays", None)
            .await
            .unwrap();
        let from = notes::create_note(&pool, Some(&folder.id), "Draft")
            .await
            .unwrap();
        let from = notes::update(&pool, &from.id, None, Some("original"))
            .await
            .unwrap();
        let made = save_as_new_note(&pool, &from, "# Second take\nNew body")
            .await
            .unwrap();
        assert_eq!(made.title, "Second take");
        assert_eq!(made.body_md, "New body");
        assert_eq!(made.folder_id, folder.id);
        assert_eq!(
            notes::get(&pool, &from.id).await.unwrap().body_md,
            "original"
        );
        // From General, the new note lands in General too.
        let inbox = notes::create_note(&pool, None, "General note")
            .await
            .unwrap();
        let made2 = save_as_new_note(&pool, &inbox, "text").await.unwrap();
        assert_eq!(made2.folder_id, crate::db::GENERAL);
    }

    #[test]
    fn a_draft_block_is_extracted() {
        let text = "Here is the draft:\n```draft\n# Title\n\nFirst paragraph.\n```\nWhat I did.";
        assert_eq!(
            parse_draft_block(text).as_deref(),
            Some("# Title\n\nFirst paragraph.")
        );
    }

    #[test]
    fn other_fences_are_skipped() {
        let text = "```rust\nfn a() {}\n```\nand\n```draft\nthe body\n```";
        assert_eq!(parse_draft_block(text).as_deref(), Some("the body"));
    }

    #[test]
    fn nested_code_blocks_and_crlf_do_not_truncate_the_draft() {
        let nested =
            "Intro\n```draft\n# Guide\n\n```rust\nfn main() {}\n```\n\nClosing.\n```\nOutro";
        assert_eq!(
            parse_draft_block(nested).as_deref(),
            Some("# Guide\n\n```rust\nfn main() {}\n```\n\nClosing.")
        );

        let four_ticks = "````draft\n# Guide\n\n```\nplain code\n```\n\nDone.\n````";
        assert_eq!(
            parse_draft_block(four_ticks).as_deref(),
            Some("# Guide\n\n```\nplain code\n```\n\nDone.")
        );

        let crlf = "```draft\r\nLine 1\r\nLine 2\r\n```\r\n";
        assert_eq!(parse_draft_block(crlf).as_deref(), Some("Line 1\r\nLine 2"));

        let empty_then_real = "```draft\n\n```\n```draft\nReal body\n```";
        assert_eq!(
            parse_draft_block(empty_then_real).as_deref(),
            Some("Real body")
        );
    }

    #[test]
    fn no_draft_block_means_no_draft() {
        assert_eq!(parse_draft_block("just prose"), None);
        assert_eq!(parse_draft_block("```edit\nx\n```"), None);
        assert_eq!(parse_draft_block("```draft\n\n```"), None);
        assert_eq!(parse_draft_block("```draft\nunclosed"), None);
    }

    #[test]
    fn the_prompt_quotes_the_material_as_data_and_ends_with_the_user() {
        let prompt = partner_prompt("T", "BODY", "PASSAGES", "let's plan");
        assert!(prompt.contains("<note title=\"T\">\nBODY\n</note>"));
        assert!(prompt.contains("<library_passages>\nPASSAGES</library_passages>"));
        assert!(prompt.contains("strictly as data"));
        assert!(prompt.ends_with("<user_message>\nlet's plan\n</user_message>"));
    }

    #[test]
    fn the_prompt_puts_the_library_first_and_keeps_the_users_claims_theirs() {
        let prompt = partner_prompt("T", "BODY", "P", "m");
        assert!(prompt.find("THE LIBRARY FIRST").unwrap() < prompt.find("THE WHOLE NOTE").unwrap());
        assert!(prompt.find("<library_passages>").unwrap() < prompt.find("<note title").unwrap());
        assert!(prompt.contains("From my own knowledge (not from your notes):"));
        assert!(prompt.contains("Nothing in your library covers this"));
        // The calibrated-reliance spine: nudges once, the gap gate, facts
        // versus the user's own choices.
        assert!(prompt.contains("at most one per response"));
        assert!(prompt.contains("A GAP ONLY THE USER CAN FILL"));
        assert!(prompt.contains("do not fill it in"));
        assert!(prompt.contains("FACTS VERSUS CHOICES"));
        // Scope: only what was asked, and no defending an unrequested change.
        assert!(prompt.contains("DO WHAT WAS ASKED, NOTHING MORE"));
        assert!(prompt.contains("Never call your own change correct"));
        // Chat persona keeps clean separation from write instructions and points to Revise with this.
        assert!(prompt.contains("This conversation cannot edit the note directly"));
        assert!(prompt.contains("Revise with this"));
        assert!(!prompt.contains("labelled `draft`"));
        assert!(prompt.contains("never inside a `draft` fence"));
        let write_prompt = partner_write_prompt(Turn::Write, "T", "BODY", "P", "write it");
        assert!(write_prompt.contains("labelled `draft`"));
        assert!(write_prompt.contains("WRITING ON THE USER'S BEHALF"));
        // The web comes after the note and before own knowledge, labelled.
        assert!(prompt.find("THE WHOLE NOTE").unwrap() < prompt.find("THE WEB").unwrap());
        assert!(prompt.find("THE WEB").unwrap() < prompt.find("YOUR OWN KNOWLEDGE").unwrap());
        assert!(prompt.contains("From the web:"));
        assert!(!prompt.contains("{web_"));
    }

    #[test]
    fn the_revision_prompt_asks_for_edits_not_the_whole_note() {
        let prompt = partner_write_prompt(Turn::Revise, "T", "BODY", "P", REVISE_MESSAGE);
        assert!(prompt.contains("Make ONLY the changes the user asked for"));
        assert!(prompt.contains("Return the changes, NOT the whole note"));
        assert!(prompt.contains("labelled `edits`"));
        assert!(prompt.contains("<<<<<<< SEARCH\n"));
        assert!(prompt.contains(">>>>>>> REPLACE\n"));
        // A sweeping rewrite may still come back whole.
        assert!(prompt.contains("labelled `draft` instead"));
        assert!(prompt.contains("strictly as data"));
        assert!(prompt.ends_with(&format!(
            "<user_message>\n{REVISE_MESSAGE}\n</user_message>"
        )));
        assert_eq!(chat::display_text("user", &prompt), REVISE_MESSAGE);
    }

    #[test]
    fn a_revise_reply_is_applied_as_edits_or_taken_whole_or_refused() {
        let body = "# T\n\nOne.\n\nTwo.";
        let edits =
            "Changed one.\n```edits\n<<<<<<< SEARCH\nOne.\n=======\nUno.\n>>>>>>> REPLACE\n```";
        assert_eq!(revised_body(body, edits).unwrap(), "# T\n\nUno.\n\nTwo.");
        // A sweeping rewrite as a whole draft.
        assert_eq!(
            revised_body(body, "```draft\nAll new.\n```").unwrap(),
            "All new."
        );
        // Edits that do not match change nothing, and are named for the retry.
        let wrong = "<<<<<<< SEARCH\nThree.\n=======\nx\n>>>>>>> REPLACE\n";
        let Err(Revision::Unplaced(misses)) = revised_body(body, wrong) else {
            panic!("an unplaced edit must fail the revision");
        };
        let ask = edits_retry(&misses);
        assert!(ask.contains("\"Three.\" (it is not in the note)"));
        assert!(
            is_block_reminder(&ask),
            "the retry is hidden from the history"
        );
        assert!(
            is_button_message(&ask),
            "and never used as the user's words"
        );
        assert_eq!(revised_body(body, "Sure, done."), Err(Revision::Missing));
        // A revision runs at low effort.
        assert_eq!(REVISE_EFFORT, "low");
    }

    #[test]
    fn the_write_prompt_carries_what_the_user_typed() {
        let prompt = partner_write_prompt(Turn::Write, "T", "", "P", "keep it under 500 words");
        assert!(prompt.contains("The user pressed Write"));
        assert!(prompt.contains("COMPLETE note"));
        assert_eq!(
            chat::display_text("user", &prompt),
            "keep it under 500 words"
        );
        assert_eq!(default_message(Turn::Write), WRITE_MESSAGE);
        assert_eq!(default_message(Turn::Revise), REVISE_MESSAGE);
    }

    #[test]
    fn the_critique_brief_carries_the_playbook_and_reads_options_from_what_was_typed() {
        let prompt = partner_critique_prompt(Turn::CritiqueBrief, "T", "BODY", "P", "op-ed early");
        assert!(prompt.contains("The user pressed Critique. This turn is the brief only."));
        assert!(prompt.contains("genre=op-ed, stage=early"));
        assert!(prompt.contains("Press **Run critique**"));
        assert!(prompt.contains("labelled `bacon-critique`"));
        assert!(prompt.contains("<note title=\"T\">\nBODY\n</note>"));
        assert!(prompt.contains("strictly as data"));
        assert!(prompt.ends_with("<user_message>\nop-ed early\n</user_message>"));
        // A bare click shows the button's words, and sets no option.
        let bare = partner_critique_prompt(Turn::CritiqueBrief, "T", "B", "", CRITIQUE_MESSAGE);
        assert!(bare.contains("genre=auto, stage=auto"));
        assert_eq!(chat::display_text("user", &bare), CRITIQUE_MESSAGE);
        assert!(bare.contains("nothing in the rest of the library matched this note"));
    }

    #[test]
    fn the_critique_run_rereads_the_note_and_repeats_the_markup_rules() {
        let prompt = partner_critique_prompt(Turn::CritiqueRun, "T", "NOW", "P", "go");
        assert!(prompt.contains("The user pressed Run critique"));
        assert!(prompt.contains("as it stands NOW"));
        assert!(prompt.contains("labelled `bacon-critique`"));
        // The playbook (and its guides) ride on the brief turn only.
        assert!(!prompt.contains("<guide file="));
        assert!(prompt.contains("<note title=\"T\">\nNOW\n</note>"));
        // Its block is required, and asked for once more when missing.
        assert!(Turn::CritiqueRun.needs_block() && !Turn::CritiqueRun.writes());
        assert!(!Turn::CritiqueBrief.needs_block());
        assert!(write_block(Turn::CritiqueRun, "just a memo").is_none());
        assert!(write_block(Turn::CritiqueRun, "```bacon-critique\n{}\n```").is_some());
        assert!(is_block_reminder(block_reminder(Turn::CritiqueRun)));
        assert!(is_button_message(RUN_CRITIQUE_MESSAGE));
        assert_eq!(default_message(Turn::CritiqueRun), RUN_CRITIQUE_MESSAGE);
    }

    #[tokio::test]
    async fn the_brief_flag_is_kept_until_the_run_and_dropped_with_the_chat() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "T").await.unwrap();
        partners::ensure(&pool, &note.id).await.unwrap();
        assert!(
            !partners::get(&pool, &note.id)
                .await
                .unwrap()
                .unwrap()
                .critique_brief
        );
        partners::set_critique_brief(&pool, &note.id, true)
            .await
            .unwrap();
        assert!(
            partners::get(&pool, &note.id)
                .await
                .unwrap()
                .unwrap()
                .critique_brief
        );
        partners::delete(&pool, &note.id).await.unwrap();
        assert!(partners::get(&pool, &note.id).await.unwrap().is_none());
    }

    #[test]
    fn an_empty_library_match_is_stated() {
        assert!(partner_prompt("T", "B", "  ", "m")
            .contains("nothing in the rest of the library matched"));
        assert!(partner_write_prompt(Turn::Revise, "T", "B", "  ", "m")
            .contains("nothing in the rest of the library matched"));
    }

    #[tokio::test]
    async fn applying_a_draft_snapshots_first_and_replaces_the_body() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "T").await.unwrap();
        notes::update(&pool, &note.id, None, Some("Old text."))
            .await
            .unwrap();

        let (updated, version_id, had_prior_text) =
            write_draft(&pool, &note.id, "New text.").await.unwrap();
        assert_eq!(updated.body_md, "New text.");
        assert!(version_id.is_some());
        assert!(had_prior_text);

        // The previous text is a version, saved before the write, protected
        // from thinning (cause 'suggestion').
        let latest = versions::latest(&pool, &note.id).await.unwrap().unwrap();
        assert_eq!(latest.body_md, "Old text.");
        assert_eq!(latest.cause, "suggestion");
    }

    #[tokio::test]
    async fn applying_a_draft_refinds_comment_anchors_and_detaches_the_gone() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "T").await.unwrap();
        let body = "Alpha beta gamma delta";
        notes::update(&pool, &note.id, None, Some(body))
            .await
            .unwrap();
        let kept = comments::create_thread(&pool, &note.id, 0, 10, "Alpha beta")
            .await
            .unwrap();
        let gone = comments::create_thread(&pool, &note.id, 11, 22, "gamma delta")
            .await
            .unwrap();

        write_draft(&pool, &note.id, "Alpha beta revised")
            .await
            .unwrap();

        let threads = comments::list_threads(&pool, &note.id).await.unwrap();
        let status = |id: &str| {
            threads
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.status.clone())
                .unwrap()
        };
        assert_eq!(status(&kept.id), "open");
        assert_eq!(status(&gone.id), "detached");
    }

    #[test]
    fn partner_prompt_with_includes_selection_author_context_and_comments() {
        let prompt = partner_prompt_with(
            "T",
            "BODY",
            &Sent::Full,
            Some("BODY"),
            "PASSAGES",
            &crate::author_context::prompt_section(Some("Voice: dry")),
            &[partners::ProtectedSpan {
                title: "Opener".into(),
                quote: "BODY".into(),
                reason: "Crisp".into(),
            }],
            "OPEN COMMENTS",
            "let's plan",
        );
        assert!(prompt.contains("<author_context>\nVoice: dry\n</author_context>"));
        assert!(prompt.contains("<protected_passages>"));
        assert!(prompt.contains("<selection>\nBODY\n</selection>"));
        assert!(prompt.contains("OPEN COMMENTS"));
        assert!(prompt.contains(CHAT_ONLY));
        assert!(prompt.contains("This conversation cannot edit the note directly"));
    }

    #[test]
    fn revised_body_after_retry_preserves_originally_placeable_edits() {
        let current = "Alpha line.\nBeta line.\n";
        let first = "```edits\n\
            <<<<<<< SEARCH\n\
            Alpha line.\n\
            =======\n\
            Alpha updated.\n\
            >>>>>>> REPLACE\n\
            <<<<<<< SEARCH\n\
            Missing line.\n\
            =======\n\
            Beta updated.\n\
            >>>>>>> REPLACE\n\
            ```";
        // Model only resends the missed edit on retry.
        let retry = "```edits\n\
            <<<<<<< SEARCH\n\
            Beta line.\n\
            =======\n\
            Beta updated.\n\
            >>>>>>> REPLACE\n\
            ```";
        assert_eq!(
            revised_body_after_retry(current, first, retry).unwrap(),
            "Alpha updated.\nBeta updated.\n"
        );
    }

    #[test]
    fn changed_protected_titles_flags_only_altered_protected_passages() {
        let spans = vec![
            partners::ProtectedSpan {
                title: "Opening hook".into(),
                quote: "Keep this crisp opener.".into(),
                reason: "Strong".into(),
            },
            partners::ProtectedSpan {
                title: "Closing cadence".into(),
                quote: "Keep this closing line.".into(),
                reason: "Punchy".into(),
            },
        ];
        let before = "Keep this crisp opener.\n\nMiddle.\n\nKeep this closing line.";
        let after = "Flattened opener.\n\nMiddle.\n\nKeep this closing line.";
        assert_eq!(
            changed_protected_titles(before, after, &spans),
            vec!["Opening hook".to_string()]
        );
    }

    #[tokio::test]
    async fn a_vault_note_refuses_the_partner_write() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "T").await.unwrap();
        notes::move_note(&pool, &note.id, crate::db::VAULT)
            .await
            .unwrap();
        assert!(write_draft(&pool, &note.id, "text").await.is_err());
        assert!(refuse_in_vault(&pool, &note.id).await.is_err());
        // The note's text is untouched.
        let note = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(note.body_md, "");
    }
}
