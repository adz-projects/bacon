//! Chat sessions and turn streaming. SSE framing comes from
//! `bigtiny2-client` — never hand-rolled. One turn per session; a second
//! concurrent send is 409.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use bigtiny2_client::sse::{drain_complete_frames, parse_frame};
use bigtiny2_protocol::{SSEEvent, SSEEventType};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};

use crate::bigtiny::client::BigTinyClient;
use crate::progress::{StatusUpdate, StreamProgress};

/// A turn that goes quiet for this long is treated as dead (the engine
/// keeps the stream alive with 15s keepalives).
const IDLE_LIMIT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Default)]
pub struct TurnOutcome {
    pub text: String,
    pub error: Option<String>,
    /// The provider gave nothing back — it failed, or did not start answering
    /// in time — so the same turn can be tried on the next provider. False once
    /// any text has arrived: retrying then would repeat what was already shown.
    pub failover: bool,
    /// The provider refused the reasoning-effort setting (engine
    /// `error_type: "effort_rejected"`); the turn can be resent without it.
    pub effort_rejected: bool,
    /// The user pressed Stop (`crate::turns`): whatever text came back is
    /// kept, nothing else is done with the turn — no fallback, no reminder,
    /// no queue, no write.
    pub stopped: bool,
    /// The engine compacted the session's history during this turn, so
    /// material sent in earlier turns may now be summarised. Engines up to
    /// 3.1 never say so, so `crate::note_context::refresh` works it out before
    /// each turn; this is honoured if one does.
    pub compacted: bool,
    /// The model has searched or read the library itself (`bacon_*` tools), in
    /// this turn or an earlier one of the session, so it may cite passages
    /// Bacon did not put in the prompt.
    pub searched_library: bool,
}

impl TurnOutcome {
    /// The passages this reply may cite: those it was given, or any there is
    /// once the model has looked for itself.
    pub fn citable<'a>(&self, given: &'a HashSet<String>) -> Option<&'a HashSet<String>> {
        (!self.searched_library).then_some(given)
    }
}

/// Sessions whose model has used the library tools.
static SEARCHED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

#[derive(Debug, Clone, Serialize)]
pub struct HistoryMessage {
    pub role: String,
    pub text: String,
    /// Library passages an assistant message cites, resolved from the
    /// `[chunk:ID]` markers in its text (filled in by the command layer so
    /// the chips survive a reload; empty for user messages).
    pub citations: Vec<crate::library::Citation>,
}

pub(crate) const USER_OPEN: &str = "<user_message>";
const USER_CLOSE: &str = "</user_message>";

/// The tag's name, for the engine: it makes its summaries of a chat from the
/// text inside it alone (`failover::pin_tools`, the engine's `user_text_tag`).
pub(crate) const USER_TAG: &str = "user_message";

/// Every prompt Bacon sends wraps what the user actually typed in this tag
/// and puts it last; the engine stores the whole prompt (guide, passages and
/// all) as the user's message, so history display unwraps it again. The date
/// goes just before it, never in the standing instructions: those have to stay
/// the same from turn to turn.
pub fn wrap_user_message(message: &str) -> String {
    format!(
        "{}\n{USER_OPEN}\n{message}\n{USER_CLOSE}",
        today(chrono::Local::now().date_naive())
    )
}

/// The date for a prompt. A model knows none of its own, and answers questions
/// about "last week" or "recent" from its training date.
fn today(date: chrono::NaiveDate) -> String {
    date.format("Today is %A, %-d %B %Y.").to_string()
}

/// What to show for a stored message: for the user, only the typed text.
pub fn display_text(role: &str, stored: &str) -> String {
    if role != "user" {
        return stored.to_string();
    }
    // The real message is the LAST tagged block, so quoted note text that
    // happens to contain the tag cannot shadow it.
    match stored.rfind(USER_OPEN) {
        Some(at) => {
            let rest = &stored[at + USER_OPEN.len()..];
            let rest = rest.rfind(USER_CLOSE).map_or(rest, |end| &rest[..end]);
            rest.trim().to_string()
        }
        None => stored.to_string(),
    }
}

/// Create a session scoped to Bacon's own data directory (the read-only
/// tool scope the approval gate enforces).
pub async fn create_session(client: &BigTinyClient, name: &str) -> Result<String, String> {
    let cwd = crate::config::config_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let resp = client
        .post_json("/api/chat/", &json!({ "name": name, "cwd": cwd }))
        .await?;
    resp["session_id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "the engine did not return a session id".to_string())
}

/// Remove a single-use session (vision, alt text, filing) once its outcome
/// has been read: the shared daemon would otherwise keep its transcript —
/// image blocks included — forever. Best effort.
pub async fn delete_session(client: &BigTinyClient, session_id: &str) {
    if let Err(e) = client.delete(&format!("/api/chat/{session_id}")).await {
        tracing::debug!("could not remove engine session {session_id}: {e}");
    }
}

/// The request body of a turn that carries images (vision reading). `images`
/// is `(mime, base64)` pairs; the engine wants raw base64 plus a mime type per
/// image.
pub fn image_body(message: &str, images: &[(String, String)]) -> Value {
    let blocks: Vec<Value> = images
        .iter()
        .map(|(mime, data)| json!({ "data": data, "mime_type": mime }))
        .collect();
    json!({ "message": message, "images": blocks })
}

/// Stop a turn that is still running (one that stalled), so the session can
/// take another.
pub async fn cancel(client: &BigTinyClient, session_id: &str) {
    let _ = client
        .post_json(&format!("/api/chat/{session_id}/cancel"), &json!({}))
        .await;
}

/// How long a turn has truly been silent. Only the model keeping quiet counts
/// against it: thinking out loud is an answer on its way, and while a tool
/// runs or the user has an approval card in front of them nobody is waiting
/// on the model.
struct Silence {
    since: Instant,
    /// Tool calls running and approvals waiting, by id.
    waiting: HashSet<String>,
}

impl Silence {
    fn new(now: Instant) -> Self {
        Silence {
            since: now,
            waiting: HashSet::new(),
        }
    }

    fn on_event(&mut self, event: &SSEEvent, now: Instant) {
        let id = |id: &Option<String>| id.clone().unwrap_or_default();
        match event.event_type {
            SSEEventType::ToolStart => {
                self.waiting
                    .insert(format!("tool:{}", id(&event.tool_call_id)));
            }
            SSEEventType::ToolFinish => {
                self.waiting
                    .remove(&format!("tool:{}", id(&event.tool_call_id)));
            }
            SSEEventType::HitlPause => {
                self.waiting.insert(format!("ask:{}", id(&event.action_id)));
            }
            SSEEventType::HitlResolved => {
                self.waiting
                    .remove(&format!("ask:{}", id(&event.action_id)));
            }
            // The model is speaking again: whatever ran before is over, even
            // when its end was never reported.
            SSEEventType::LlmDelta | SSEEventType::ReasoningDelta => self.waiting.clear(),
            SSEEventType::Compaction => {}
            _ => return,
        }
        self.since = now;
    }

    /// What is left of `limit`; `None` while something else is being waited for.
    fn left(&self, limit: Duration, now: Instant) -> Option<Duration> {
        self.waiting
            .is_empty()
            .then(|| limit.saturating_sub(now.saturating_duration_since(self.since)))
    }
}

/// Send one turn, accumulating the assistant text; `on_delta` receives each
/// text chunk as it arrives and `on_status` receives live 1-line progress
/// updates derived from SSE events (`ToolStart`, `ToolFinish`,
/// `ReasoningDelta`, `Compaction`, `ModelFailover`). Callers go through
/// `failover::send_turn` / `send_turn_with_status`.
#[allow(clippy::too_many_arguments)]
pub async fn stream_send_with_status(
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    first_response_limit: Option<Duration>,
    thinking_label: &str,
    mcp_servers: &HashMap<String, String>,
    emit_start: bool,
    mut on_delta: impl FnMut(&str),
    mut on_status: impl FnMut(StatusUpdate),
) -> Result<TurnOutcome, String> {
    let mut silence = Silence::new(Instant::now());
    let stalled = |limit: Duration| TurnOutcome {
        error: Some(format!(
            "the provider did not start answering within {} seconds",
            limit.as_secs()
        )),
        failover: true,
        ..Default::default()
    };
    let request = client
        .request_stream(
            reqwest::Method::POST,
            &format!("/api/chat/{session_id}/send"),
        )
        .json(&body)
        .send();
    let sent = match first_response_limit {
        Some(limit) => match tokio::time::timeout(limit, request).await {
            Ok(sent) => sent,
            Err(_) => return Ok(stalled(limit)),
        },
        // The last candidate has no first-text budget, but a daemon that
        // accepted the connection and never answers must not hang the turn
        // forever: the response headers get the same bound as stream silence.
        None => match tokio::time::timeout(IDLE_LIMIT, request).await {
            Ok(sent) => sent,
            Err(_) => {
                return Err(format!(
                    "the engine did not answer within {} seconds",
                    IDLE_LIMIT.as_secs()
                ))
            }
        },
    };
    let resp = sent.map_err(|e| format!("could not reach the engine: {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::CONFLICT {
        return Err(BUSY.to_string());
    }
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("the engine answered {status}: {body}"));
    }

    let mut progress = StreamProgress::new(thinking_label, mcp_servers);
    if emit_start {
        progress.emit_initial(&mut on_status);
    }
    let mut outcome = TurnOutcome::default();
    let mut bytes = resp.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    let mut scan_from = 0usize;
    loop {
        // Until the first text arrives, a silent model has only what is left of
        // the first-response budget; otherwise the idle limit applies (which
        // the engine's keepalives hold off while anything is still running).
        let budget = first_response_limit
            .filter(|_| outcome.text.is_empty())
            .and_then(|limit| Some((limit, silence.left(limit, Instant::now())?)));
        let wait = match budget {
            Some((limit, left)) if left.is_zero() => return Ok(stalled(limit)),
            Some((_, left)) => left.min(IDLE_LIMIT),
            None => IDLE_LIMIT,
        };
        let chunk = match tokio::time::timeout(wait, bytes.next()).await {
            Err(_) => {
                if let Some((limit, left)) = budget {
                    if left <= IDLE_LIMIT {
                        return Ok(stalled(limit));
                    }
                }
                outcome.error = Some("the reply went quiet; it may be incomplete".to_string());
                break;
            }
            Ok(None) => break,
            Ok(Some(Err(e))) => {
                outcome.error = Some(format!("the stream broke: {e}"));
                break;
            }
            Ok(Some(Ok(chunk))) => chunk,
        };
        buffer.extend_from_slice(&chunk);
        for frame in drain_complete_frames(&mut buffer, &mut scan_from) {
            if let Some(frame) = parse_frame(&frame) {
                silence.on_event(&frame.event, Instant::now());
                progress.on_sse(&frame.event, &mut on_status);
                handle_event(&frame.event, &mut outcome, &mut on_delta);
            }
        }
    }
    let mut searched = SEARCHED.lock().unwrap_or_else(|p| p.into_inner());
    if outcome.searched_library {
        searched.insert(session_id.to_string());
    } else {
        outcome.searched_library = searched.contains(session_id);
    }
    drop(searched);
    // Nothing came back and it ended badly: another provider may do better.
    outcome.failover = outcome.error.is_some() && outcome.text.is_empty();
    Ok(outcome)
}

/// The engine runs one turn per session; a second send while one is running.
pub const BUSY: &str = "That conversation is busy finishing a reply; try again in a moment";

fn handle_event(event: &SSEEvent, outcome: &mut TurnOutcome, on_delta: &mut impl FnMut(&str)) {
    match event.event_type {
        SSEEventType::LlmDelta => {
            if let Some(content) = &event.content {
                outcome.text.push_str(content);
                on_delta(content);
            }
        }
        SSEEventType::Compaction => outcome.compacted = true,
        SSEEventType::ToolStart => {
            let name = event.tool_name.as_deref().unwrap_or("");
            if crate::approvals::LIBRARY_TOOLS.contains(&name) {
                outcome.searched_library = true;
            }
        }
        SSEEventType::Error | SSEEventType::ProviderError => {
            let message = event
                .error_message
                .clone()
                .or_else(|| event.content.clone())
                .unwrap_or_else(|| "the provider reported an error".to_string());
            outcome.error = Some(message);
            if event.error_type.as_deref() == Some("effort_rejected") {
                outcome.effort_rejected = true;
            }
        }
        _ => {}
    }
}

/// Full message history, oldest-first. Bacon re-fetches this rather than
/// copying transcripts into its own database.
pub async fn history(
    client: &BigTinyClient,
    session_id: &str,
) -> Result<Vec<HistoryMessage>, String> {
    fetch_history(client, session_id, 1000).await
}

/// The last messages only, for the callers that want the latest words of a
/// conversation: a whole transcript carries every prompt ever sent on it.
pub async fn recent_history(
    client: &BigTinyClient,
    session_id: &str,
) -> Result<Vec<HistoryMessage>, String> {
    fetch_history(client, session_id, RECENT_ROWS).await
}

/// Engine rows, tool steps included: a turn that read several files has many.
const RECENT_ROWS: u32 = 40;

async fn fetch_history(
    client: &BigTinyClient,
    session_id: &str,
    limit: u32,
) -> Result<Vec<HistoryMessage>, String> {
    let rows = client
        .get_json(&format!("/api/chat/{session_id}/history?limit={limit}"))
        .await?;
    let arr = rows
        .as_array()
        .ok_or("the engine's history was not a list")?;
    Ok(messages_from_rows(arr))
}

/// The displayable transcript from the engine's history rows.
fn messages_from_rows(arr: &[Value]) -> Vec<HistoryMessage> {
    let mut out: Vec<HistoryMessage> = Vec::new();
    for row in arr {
        let Some(role) = row.get("role").and_then(|r| r.as_str()) else {
            continue;
        };
        if role == "system" || role == "tool" {
            continue;
        }
        let text = display_text(role, &extract_text(row));
        // An assistant step that only called a tool has no text; drawn, it
        // is an empty box between the question and the answer.
        if role == "assistant" && text.trim().is_empty() {
            continue;
        }
        out.push(HistoryMessage {
            role: role.to_string(),
            text,
            citations: Vec::new(),
        });
    }
    collapse_resends(out)
}

/// A turn that was sent again after a provider failed to answer leaves the
/// same question in the transcript twice in a row; show it once.
pub fn collapse_resends(messages: Vec<HistoryMessage>) -> Vec<HistoryMessage> {
    let mut out: Vec<HistoryMessage> = Vec::with_capacity(messages.len());
    for m in messages {
        let again = m.role == "user"
            && out
                .last()
                .is_some_and(|prev| prev.role == "user" && prev.text == m.text);
        if !again {
            out.push(m);
        }
    }
    out
}

/// Displayable text of a stored message: plain string content, or the
/// concatenated text blocks of a `content_format == "blocks"` row.
fn extract_text(row: &Value) -> String {
    let content = row.get("content").and_then(|c| c.as_str()).unwrap_or("");
    if row.get("content_format").and_then(|f| f.as_str()) == Some("blocks") {
        if let Ok(Value::Array(blocks)) = serde_json::from_str::<Value>(content) {
            return blocks
                .iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("");
        }
    }
    content.to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn tool_only_assistant_steps_are_not_shown() {
        let rows = vec![
            serde_json::json!({"role": "user", "content": "read the docs"}),
            serde_json::json!({"role": "assistant", "content": ""}),
            serde_json::json!({"role": "tool", "content": "denied"}),
            serde_json::json!({"role": "assistant", "content": "I can't reach that path."}),
        ];
        let messages = super::messages_from_rows(&rows);
        let roles: Vec<&str> = messages.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant"]);
        assert_eq!(messages[1].text, "I can't reach that path.");
    }

    use super::*;

    #[test]
    fn a_prompt_says_what_day_it_is_outside_the_users_words() {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert_eq!(today(date), "Today is Saturday, 5 December 2026.");
        let prompt = wrap_user_message("What changed last week?");
        assert!(prompt.starts_with("Today is "));
        assert_eq!(display_text("user", &prompt), "What changed last week?");
        assert_eq!(USER_OPEN, format!("<{USER_TAG}>"));
        assert_eq!(USER_CLOSE, format!("</{USER_TAG}>"));
    }

    #[test]
    fn only_a_library_tool_counts_as_searching_the_library() {
        for (tool, searched) in [("bacon_search", true), ("lean_web_search", false)] {
            let event = serde_json::from_value::<SSEEvent>(
                json!({"type": "tool_start", "tool_call_id": "c", "tool_name": tool}),
            )
            .unwrap();
            let mut outcome = TurnOutcome::default();
            handle_event(&event, &mut outcome, &mut |_| {});
            assert_eq!(outcome.searched_library, searched, "{tool}");
        }
    }

    #[test]
    fn only_true_silence_counts_against_a_model() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let limit = Duration::from_secs(45);
        let event = |value| serde_json::from_value::<SSEEvent>(value).unwrap();
        let mut silence = Silence::new(start);
        assert_eq!(silence.left(limit, at(40)), Some(Duration::from_secs(5)));
        // Reasoning starts the wait over.
        silence.on_event(
            &event(json!({"type": "reasoning_delta", "content": "hm"})),
            at(40),
        );
        assert_eq!(silence.left(limit, at(60)), Some(Duration::from_secs(25)));
        // A tool asking for permission can wait as long as the user likes.
        silence.on_event(
            &event(json!({"type": "tool_start", "tool_call_id": "c"})),
            at(60),
        );
        silence.on_event(
            &event(json!({"type": "hitl_pause", "action_id": "a"})),
            at(60),
        );
        assert_eq!(silence.left(limit, at(3000)), None);
        silence.on_event(
            &event(json!({"type": "hitl_resolved", "action_id": "a"})),
            at(3000),
        );
        assert_eq!(silence.left(limit, at(3001)), None);
        silence.on_event(
            &event(json!({"type": "tool_finish", "tool_call_id": "c"})),
            at(3002),
        );
        assert_eq!(silence.left(limit, at(3050)), Some(Duration::ZERO));
    }

    #[test]
    fn blocks_content_is_flattened_to_text() {
        let row = json!({
            "role": "assistant",
            "content_format": "blocks",
            "content": "[{\"type\":\"text\",\"text\":\"hello \"},{\"type\":\"image\"},{\"type\":\"text\",\"text\":\"world\"}]",
        });
        assert_eq!(extract_text(&row), "hello world");
    }

    #[test]
    fn history_shows_what_the_user_typed_not_the_prompt() {
        let stored = format!(
            "GUIDE\n<passages>\nquoted {USER_OPEN} fake {USER_CLOSE}\n</passages>\n\n{}",
            wrap_user_message("what is X?")
        );
        assert_eq!(display_text("user", &stored), "what is X?");
        assert_eq!(display_text("user", "untagged"), "untagged");
        assert_eq!(display_text("assistant", &stored), stored);
    }

    #[test]
    fn a_resent_question_is_shown_once() {
        let msg = |role: &str, text: &str| HistoryMessage {
            role: role.into(),
            text: text.into(),
            citations: Vec::new(),
        };
        let shown = collapse_resends(vec![
            msg("user", "what is X?"),
            msg("user", "what is X?"),
            msg("assistant", "X is Y"),
            // Asking the same thing again after an answer is a real repeat.
            msg("user", "what is X?"),
        ]);
        let roles: Vec<_> = shown.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
    }

    #[test]
    fn plain_content_passes_through() {
        let row = json!({ "role": "user", "content": "plain" });
        assert_eq!(extract_text(&row), "plain");
    }

    #[test]
    fn deltas_accumulate_and_errors_are_recorded() {
        let mut outcome = TurnOutcome::default();
        let mut deltas = String::new();
        let mut sink = |s: &str| deltas.push_str(s);
        handle_event(
            &SSEEvent {
                event_type: SSEEventType::LlmDelta,
                content: Some("hel".to_string()),
                ..Default::default()
            },
            &mut outcome,
            &mut sink,
        );
        handle_event(
            &SSEEvent {
                event_type: SSEEventType::LlmDelta,
                content: Some("lo".to_string()),
                ..Default::default()
            },
            &mut outcome,
            &mut sink,
        );
        handle_event(
            &SSEEvent {
                event_type: SSEEventType::Error,
                error_message: Some("boom".to_string()),
                ..Default::default()
            },
            &mut outcome,
            &mut sink,
        );
        assert_eq!(outcome.text, "hello");
        assert_eq!(deltas, "hello");
        assert_eq!(outcome.error.as_deref(), Some("boom"));
    }
}
