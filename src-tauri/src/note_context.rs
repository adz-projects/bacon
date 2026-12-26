//! What a conversation has already been shown. The engine keeps every prompt
//! of a session in its transcript, so a comment thread or partner chat that
//! sent the whole note every turn carried one copy of it per turn — slower,
//! dearer, and compacted early (which drops the real conversation first).
//! Now the note goes in whole on a conversation's first turn here, then only
//! as "unchanged" or as the lines that changed since the last turn; Ask does
//! the same with the library map.
//!
//! The whole text goes again when nothing is on record for the session
//! (first turn, or after a restart — the record is in memory), every
//! `FULL_EVERY` turns, when the changes are most of the text, and when the
//! model no longer has the messages it went in (`refresh`).
//!
//! That last one has two causes, and the engine announces neither. It folds
//! older exchanges into a summary in the background, and long before that it
//! leaves whole older exchanges out of the prompt once the recent history
//! passes a token budget. So every turn begins by asking the engine for the
//! session's rows and working out which messages it still sends (`Kept`).
//! Whatever was sent in one that is gone is forgotten, and goes again whole.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde_json::Value;
use similar::TextDiff;

use crate::bigtiny::client::BigTinyClient;

/// Turns between two full copies, so an early copy summarised away by the
/// engine is never relied on for long.
pub const FULL_EVERY: u32 = 6;
/// Changes are sent as a diff only while they are under this share of the
/// text's lines; past it, the whole text reads better.
const MAX_CHANGED_SHARE: f64 = 0.4;
/// Past this many lines a diff is not worth computing.
const MAX_DIFF_LINES: usize = 6_000;

/// What part of the material a turn sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    /// All of it.
    Full,
    /// Nothing: it is exactly as in the previous turn.
    Unchanged,
    /// A unified diff against the previous turn's text.
    Changes(String),
}

#[derive(Debug)]
struct Record {
    text: String,
    turns_since_full: u32,
    /// The messages this picture is made of: the whole copy, then each diff.
    /// Each is given as the engine's last row before that turn (`Kept::holds`),
    /// `None` when that could not be read.
    carried_after: Vec<Option<i64>>,
}

static SENT: LazyLock<Mutex<HashMap<String, Record>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The engine's last row of each session when its current turn began.
static BEGAN_AFTER: LazyLock<Mutex<HashMap<String, i64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Rows read back per turn. A picture older than this is sent again.
const ROWS: usize = 160;
/// The engine's own budget for recent history
/// (`agent::compaction::live_tail_budget`): this many tokens, or this share of
/// the context window when that is less.
const TAIL_TOKENS: i64 = 24_000;
const TAIL_WINDOW_SHARE: f64 = 0.35;
/// The window the engine assumes for a provider that names none.
pub(crate) const DEFAULT_WINDOW: u32 = 64_000;
/// Past this share of the budget a message counts as gone: the engine drops
/// it at the whole budget, and the counts here are its own, rounded up.
const HELD_SHARE: f64 = 0.9;
/// The same for a message with a code block. The engine shortens those in
/// older messages first, and keeps only this much of the tail untouched.
const HELD_SHARE_WITH_CODE: f64 = 0.3;

/// Which of a session's messages the engine still sends word for word.
#[derive(Debug)]
struct Kept {
    /// (rowid, is a user message, tokens, has a code block), oldest first.
    rows: Vec<(i64, bool, i64, bool)>,
    /// Older rows exist that were not read.
    truncated: bool,
    /// Everything up to this row is in the summary.
    folded_through: i64,
    /// A summary is being written now: how far it will reach is not known.
    folding: bool,
    budget: i64,
}

impl Kept {
    fn new(session: &Value, history: &Value, window: Option<u32>) -> Option<Self> {
        let rows = history
            .as_array()?
            .iter()
            .filter(|r| r["role"] != "system")
            .map(|r| {
                let text = r["content"].as_str().unwrap_or("");
                let calls = r["tool_calls"].as_str().unwrap_or("");
                let counted = match r["token_count"].as_i64() {
                    Some(n) if n > 0 => n,
                    _ => estimate(text) + estimate(calls),
                };
                Some((
                    r["rowid"].as_i64()?,
                    r["role"] == "user",
                    // Reasoning goes back to the model that wrote it.
                    counted + estimate(r["reasoning"].as_str().unwrap_or("")),
                    text.contains("```"),
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let window = window.unwrap_or(DEFAULT_WINDOW);
        Some(Kept {
            truncated: history.as_array()?.len() >= ROWS,
            rows,
            folded_through: session["compacted_through_rowid"].as_i64()?,
            folding: session["compaction_state"] == "running",
            budget: ((window as f64 * TAIL_WINDOW_SHARE) as i64).clamp(1_024, TAIL_TOKENS),
        })
    }

    fn last_row(&self) -> i64 {
        self.rows.last().map_or(0, |r| r.0)
    }

    /// Whether the model still has the message of the turn that began after
    /// row `after`.
    fn holds(&self, after: i64) -> bool {
        if self.folding || (self.truncated && self.rows.first().map_or(true, |r| after < r.0)) {
            return false;
        }
        let Some(at) = self.rows.iter().position(|r| r.1 && r.0 > after) else {
            return false;
        };
        let (row, _, _, has_code) = self.rows[at];
        if row <= self.folded_through {
            return false;
        }
        // The message a chat opens with is kept whole until it is folded.
        if !self.truncated && !self.rows[..at].iter().any(|r| r.1) {
            return true;
        }
        let since: i64 = self.rows[at..].iter().map(|r| r.2).sum();
        let share = if has_code {
            HELD_SHARE_WITH_CODE
        } else {
            HELD_SHARE
        };
        since <= (self.budget as f64 * share) as i64
    }
}

fn estimate(text: &str) -> i64 {
    (text.len() as i64 + 2) / 3
}

/// Call at the start of a turn, before any `plan` for it: ask the engine what
/// the model still has of `session`, and forget what it does not. `window` is
/// the context window the turn runs in. When the engine cannot say, everything
/// is forgotten: a note sent twice costs tokens, one that is missing costs the
/// answer.
pub async fn refresh(client: &BigTinyClient, session: &str, window: Option<u32>) {
    let session_path = format!("/api/chat/{session}");
    let history_path = format!("/api/chat/{session}/history?limit={ROWS}");
    let (row, history) = tokio::join!(
        client.get_json(&session_path),
        client.get_json(&history_path)
    );
    let kept = match (&row, &history) {
        (Ok(row), Ok(history)) => Kept::new(row, history, window),
        _ => None,
    };
    if kept.is_none() {
        tracing::debug!("could not read what session {session} still holds; sending all of it");
    }
    apply(session, kept.as_ref());
}

fn apply(session: &str, kept: Option<&Kept>) {
    let mut began = BEGAN_AFTER.lock().unwrap_or_else(|p| p.into_inner());
    let Some(kept) = kept else {
        began.remove(session);
        drop(began);
        forget(session);
        return;
    };
    began.insert(session.to_string(), kept.last_row());
    drop(began);
    let prefix = format!("{session}\u{1f}");
    SENT.lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|k, r| {
            !k.starts_with(&prefix)
                || r.carried_after
                    .iter()
                    .all(|after| after.is_some_and(|a| kept.holds(a)))
        });
}

fn key(session: &str, slot: &str) -> String {
    format!("{session}\u{1f}{slot}")
}

/// The note slot of a comment thread or partner chat.
pub const NOTE: &str = "note";
/// The library-map slot of an Ask conversation.
pub const MAP: &str = "map";
/// The open margin comments of a partner chat.
pub const COMMENTS: &str = "comments";

/// How `text` should go into this session's next turn.
pub fn plan(session: &str, slot: &str, text: &str) -> Sent {
    let map = SENT.lock().unwrap_or_else(|p| p.into_inner());
    let Some(record) = map.get(&key(session, slot)) else {
        return Sent::Full;
    };
    decide(record, text)
}

fn decide(record: &Record, text: &str) -> Sent {
    if record.turns_since_full + 1 >= FULL_EVERY {
        return Sent::Full;
    }
    if record.text == text {
        return Sent::Unchanged;
    }
    match changes(&record.text, text) {
        Some(diff) => Sent::Changes(diff),
        None => Sent::Full,
    }
}

/// The previous text → `text` as a unified diff, or `None` when the change
/// is too large to be worth a diff.
pub fn changes(before: &str, after: &str) -> Option<String> {
    let lines = before.lines().count().max(after.lines().count());
    if lines > MAX_DIFF_LINES {
        return None;
    }
    let diff = TextDiff::from_lines(before, after);
    let changed = diff
        .iter_all_changes()
        .filter(|c| c.tag() != similar::ChangeTag::Equal)
        .count();
    if lines == 0 || changed as f64 > (lines.max(1) as f64) * MAX_CHANGED_SHARE * 2.0 {
        return None;
    }
    let text = diff
        .unified_diff()
        .context_radius(2)
        .header("previous turn", "now")
        .to_string();
    if text.len() * 10 > after.len().max(1) * 6 {
        // The diff would be most of the note's size: send the note.
        return None;
    }
    Some(text)
}

/// Remember what this turn sent (call once the turn got through).
pub fn record(session: &str, slot: &str, text: &str, sent: &Sent) {
    let began = BEGAN_AFTER
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(session)
        .copied();
    let mut map = SENT.lock().unwrap_or_else(|p| p.into_inner());
    let entry = map.entry(key(session, slot)).or_insert(Record {
        text: String::new(),
        turns_since_full: 0,
        carried_after: Vec::new(),
    });
    entry.text = text.to_string();
    if *sent == Sent::Full {
        entry.turns_since_full = 0;
        entry.carried_after.clear();
    } else {
        entry.turns_since_full += 1;
    }
    // An unchanged text added nothing to what the model has to keep.
    if *sent != Sent::Unchanged {
        entry.carried_after.push(began);
    }
}

/// Forget everything sent on `session` (it was compacted, a turn failed, or
/// the conversation was reset): the next turn sends the whole text.
pub fn forget(session: &str) {
    let prefix = format!("{session}\u{1f}");
    SENT.lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|k, _| !k.starts_with(&prefix));
}

/// After a turn: remember what it sent, unless the engine compacted the
/// session or nothing came back (then the next turn starts afresh).
pub fn settle(
    session: &str,
    slot: &str,
    text: &str,
    sent: &Sent,
    got_through: bool,
    compacted: bool,
) {
    if compacted || !got_through {
        forget(session);
    } else {
        record(session, slot, text, sent);
    }
}

/// Whether anything is on record for this slot of the session.
pub fn has_seen(session: &str, slot: &str) -> bool {
    SENT.lock()
        .unwrap_or_else(|p| p.into_inner())
        .contains_key(&key(session, slot))
}

/// What stands in for a passage this conversation already holds word for word.
const PASSAGE_ABOVE: &str = "(This passage is given word for word under the same id earlier in \
this conversation; use it from there.)";

/// The library passages one turn sends. A follow-up question mostly finds the
/// passages the last one found: those are named again, not copied again.
#[derive(Debug, Default)]
pub struct Passages(Vec<(String, String, Sent)>);

impl Passages {
    /// Shorten the hits `session` has already seen, in place.
    pub fn plan(session: &str, hits: &mut [crate::db::search::SearchHit]) -> Self {
        Passages(
            hits.iter_mut()
                .map(|hit| {
                    let slot = format!("passage:{}", hit.chunk_id);
                    // A changed passage goes whole: it is short.
                    let sent = match plan(session, &slot, &hit.text) {
                        Sent::Unchanged => Sent::Unchanged,
                        _ => Sent::Full,
                    };
                    let text = hit.text.clone();
                    if sent == Sent::Unchanged && text.len() > PASSAGE_ABOVE.len() {
                        hit.text = PASSAGE_ABOVE.to_string();
                    }
                    (slot, text, sent)
                })
                .collect(),
        )
    }

    /// After the turn: remember what went.
    pub fn settle(&self, session: &str, got_through: bool, compacted: bool) {
        for (slot, text, sent) in &self.0 {
            settle(session, slot, text, sent, got_through, compacted);
        }
    }
}

/// The `<note>` element for a prompt.
pub fn note_block(title: &str, body: &str, sent: &Sent) -> String {
    match sent {
        Sent::Full => format!("<note title=\"{title}\">\n{body}\n</note>"),
        Sent::Unchanged => format!(
            "<note title=\"{title}\" unchanged=\"true\">\n(The note is exactly as it was in your \
             previous turn in this conversation, so it is not repeated here. Work from that copy.)\n\
             </note>"
        ),
        Sent::Changes(diff) => format!(
            "<note title=\"{title}\" changes=\"since your previous turn\">\n(The note is the one \
             from your previous turn in this conversation with the changes below applied - a \
             unified diff: lines starting \"-\" were removed, \"+\" were added, a space are \
             unchanged context.)\n{diff}\n</note>"
        ),
    }
}

/// Any element of a prompt, in full or as unchanged / changes.
pub fn element(tag: &str, body: &str, sent: &Sent) -> String {
    match sent {
        Sent::Full => format!("<{tag}>\n{body}\n</{tag}>"),
        Sent::Unchanged => format!(
            "<{tag} unchanged=\"true\">\n(Exactly as in your previous turn in this conversation; \
             use that one.)\n</{tag}>"
        ),
        Sent::Changes(diff) => format!(
            "<{tag} changes=\"since your previous turn\">\n(The one from your previous turn with \
             these changes - a unified diff: \"-\" removed, \"+\" added.)\n{diff}\n</{tag}>"
        ),
    }
}

/// The `<library_map>` element for an Ask prompt.
pub fn map_block(map: &str, sent: &Sent) -> String {
    match sent {
        Sent::Full => format!("<library_map>\n{map}</library_map>"),
        Sent::Unchanged => "<library_map unchanged=\"true\">\n(The library map is exactly as in \
                            your previous turn in this conversation; use that one.)\n\
                            </library_map>"
            .to_string(),
        Sent::Changes(diff) => format!(
            "<library_map changes=\"since your previous turn\">\n(The library map from your \
             previous turn with these changes - a unified diff: \"-\" removed, \"+\" added.)\n\
             {diff}</library_map>"
        ),
    }
}

/// How the prompts explain the shortened forms (sourcing rules, Ask guide).
pub const SHORTENED_NOTE: &str = "When <note> says it is unchanged, the note is exactly the \
copy from your previous turn in this conversation; when it gives changes, apply them to that copy. \
Either way, reason about the note as it stands now.";

#[cfg(test)]
mod tests {
    use super::*;

    fn body(lines: usize) -> String {
        (0..lines)
            .map(|i| format!("Line {i} of the note, with some words in it."))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_first_turn_sends_the_whole_note() {
        assert_eq!(plan("s-first", NOTE, "hello"), Sent::Full);
    }

    #[test]
    fn an_unchanged_note_is_not_sent_again() {
        let text = body(20);
        record("s-same", NOTE, &text, &Sent::Full);
        assert_eq!(plan("s-same", NOTE, &text), Sent::Unchanged);
    }

    #[test]
    fn a_small_edit_goes_as_a_diff() {
        let before = body(40);
        let after = before.replace("Line 7 of the note", "Line seven of the note");
        record("s-diff", NOTE, &before, &Sent::Full);
        match plan("s-diff", NOTE, &after) {
            Sent::Changes(diff) => {
                assert!(diff.contains("-Line 7 of the note"));
                assert!(diff.contains("+Line seven of the note"));
                assert!(!diff.contains("Line 30"), "only nearby context is sent");
            }
            other => panic!("expected a diff, got {other:?}"),
        }
    }

    #[test]
    fn a_rewrite_goes_whole() {
        record("s-rewrite", NOTE, &body(10), &Sent::Full);
        assert_eq!(
            plan("s-rewrite", NOTE, "Something else entirely."),
            Sent::Full
        );
    }

    #[test]
    fn the_whole_note_goes_again_every_few_turns() {
        let text = body(20);
        record("s-every", NOTE, &text, &Sent::Full);
        for _ in 0..FULL_EVERY - 1 {
            let sent = plan("s-every", NOTE, &text);
            assert_eq!(sent, Sent::Unchanged);
            record("s-every", NOTE, &text, &sent);
        }
        assert_eq!(plan("s-every", NOTE, &text), Sent::Full);
    }

    #[test]
    fn compaction_or_a_failed_turn_forgets_what_was_sent() {
        let text = body(5);
        record("s-forget", NOTE, &text, &Sent::Full);
        settle("s-forget", NOTE, &text, &Sent::Unchanged, true, true);
        assert_eq!(plan("s-forget", NOTE, &text), Sent::Full);
        record("s-forget", NOTE, &text, &Sent::Full);
        settle("s-forget", NOTE, &text, &Sent::Unchanged, false, false);
        assert_eq!(plan("s-forget", NOTE, &text), Sent::Full);
    }

    #[test]
    fn a_passage_already_given_is_named_not_repeated() {
        let hit = |id: &str, text: &str| crate::db::search::SearchHit {
            chunk_id: id.into(),
            note_id: None,
            source_id: Some("s".into()),
            title: "T".into(),
            folder_id: "f".into(),
            text: text.into(),
            page: None,
            read_by: "text".into(),
            score: 0.0,
            genre_id: None,
            genre_name: None,
            subjects: Vec::new(),
        };
        let long = "A passage. ".repeat(40);
        let mut first = [hit("c1", &long)];
        let sent = Passages::plan("s-passages", &mut first);
        assert_eq!(first[0].text, long);
        sent.settle("s-passages", true, false);

        let changed = format!("{long} More.");
        let mut second = [hit("c1", &long), hit("c2", &long)];
        let sent = Passages::plan("s-passages", &mut second);
        assert_eq!(second[0].text, PASSAGE_ABOVE);
        assert_eq!(second[1].text, long);
        sent.settle("s-passages", true, false);
        // One that was edited since goes whole.
        let mut third = [hit("c1", &changed)];
        Passages::plan("s-passages", &mut third);
        assert_eq!(third[0].text, changed);
        // A failed turn may not have reached the engine: all of it again.
        sent.settle("s-passages", false, false);
        let mut fourth = [hit("c2", &long)];
        Passages::plan("s-passages", &mut fourth);
        assert_eq!(fourth[0].text, long);
    }

    /// The engine's rows of a chat: per turn a prompt and a reply, with the
    /// prompt's tokens (`None` = it holds a code block of 200).
    fn chat(session: &str, turns: &[Option<i64>], folded: i64, state: &str) {
        let mut rows = Vec::new();
        for (i, tokens) in turns.iter().enumerate() {
            let row = i as i64 * 2 + 1;
            rows.push(serde_json::json!({
                "rowid": row, "role": "user", "token_count": tokens.unwrap_or(200),
                "content": if tokens.is_none() { "```js\nx\n```" } else { "text" },
            }));
            rows.push(serde_json::json!({
                "rowid": row + 1, "role": "assistant", "token_count": 100, "content": "ok",
            }));
        }
        let kept = Kept::new(
            &serde_json::json!({"compacted_through_rowid": folded, "compaction_state": state}),
            &Value::Array(rows),
            Some(10_000),
        );
        apply(session, Some(&kept.unwrap()));
    }

    /// Sends `text` as the turn that begins now would, and remembers it.
    fn turn(session: &str, text: &str) -> Sent {
        let sent = plan(session, NOTE, text);
        settle(session, NOTE, text, &sent, true, false);
        sent
    }

    #[test]
    fn a_note_folded_into_a_summary_goes_again() {
        let text = body(20);
        chat("s-fold", &[], 0, "idle");
        assert_eq!(turn("s-fold", &text), Sent::Full);
        chat("s-fold", &[Some(900)], 0, "idle");
        assert_eq!(turn("s-fold", &text), Sent::Unchanged);
        // The engine has folded the first exchange (rows 1 and 2) since.
        chat("s-fold", &[Some(900), Some(50)], 2, "idle");
        assert_eq!(turn("s-fold", &text), Sent::Full);
        chat("s-fold", &[Some(900), Some(50), Some(900)], 2, "idle");
        assert_eq!(turn("s-fold", &text), Sent::Unchanged);
    }

    #[test]
    fn while_a_summary_is_being_written_the_note_goes_whole() {
        let text = body(20);
        chat("s-folding", &[], 0, "idle");
        turn("s-folding", &text);
        chat("s-folding", &[Some(900)], 0, "running");
        assert_eq!(turn("s-folding", &text), Sent::Full);
    }

    /// Recent history has a budget of 3,500 tokens here (35% of 10,000). The
    /// opening message is outside it; anything after it is not.
    #[test]
    fn a_note_the_engine_no_longer_sends_goes_again() {
        let text = body(20);
        chat("s-tail", &[], 0, "idle");
        assert_eq!(turn("s-tail", &text), Sent::Full);
        // The opening message stays, however much follows it.
        chat("s-tail", &[Some(900), Some(9_000)], 0, "idle");
        assert_eq!(turn("s-tail", &text), Sent::Unchanged);
        // An edit goes as a diff in a later message, which can be dropped: then
        // the opening copy alone would show the model an older note.
        let edited = text.replace("Line 7 of the note", "Line seven of the note");
        let before = [Some(900), Some(9_000), Some(50)];
        chat("s-tail", &before, 0, "idle");
        assert!(matches!(turn("s-tail", &edited), Sent::Changes(_)));
        let mut after = [before.as_slice(), &[Some(200)]].concat();
        chat("s-tail", &after, 0, "idle");
        assert_eq!(turn("s-tail", &edited), Sent::Unchanged);
        after.push(Some(3_400));
        chat("s-tail", &after, 0, "idle");
        assert_eq!(turn("s-tail", &edited), Sent::Full);
    }

    #[test]
    fn a_message_with_code_is_trusted_for_less_long() {
        let text = body(20);
        for (session, later, expected) in [
            ("s-code-near", 300, Sent::Unchanged),
            ("s-code-far", 1_500, Sent::Full),
        ] {
            chat(session, &[Some(10)], 0, "idle");
            turn(session, &text);
            chat(session, &[Some(10), None, Some(later)], 0, "idle");
            assert_eq!(turn(session, &text), expected, "{session}");
        }
    }

    #[test]
    fn an_engine_that_cannot_say_means_everything_goes_again() {
        let text = body(20);
        chat("s-unknown", &[], 0, "idle");
        turn("s-unknown", &text);
        apply("s-unknown", None);
        assert_eq!(turn("s-unknown", &text), Sent::Full);
        // Sent without knowing where: not relied on next time either.
        chat("s-unknown", &[Some(50), Some(50)], 0, "idle");
        assert_eq!(turn("s-unknown", &text), Sent::Full);
        assert!(Kept::new(&serde_json::json!({}), &serde_json::json!([]), None).is_none());
    }

    #[test]
    fn slots_are_kept_apart() {
        record("s-slots", NOTE, "note text", &Sent::Full);
        assert_eq!(plan("s-slots", MAP, "note text"), Sent::Full);
    }

    #[test]
    fn the_blocks_say_what_they_carry() {
        assert_eq!(
            note_block("T", "BODY", &Sent::Full),
            "<note title=\"T\">\nBODY\n</note>"
        );
        assert!(note_block("T", "BODY", &Sent::Unchanged).contains("unchanged=\"true\""));
        assert!(!note_block("T", "BODY", &Sent::Unchanged).contains("BODY"));
        let changed = note_block("T", "", &Sent::Changes("@@ -1 +1 @@\n-a\n+b\n".into()));
        assert!(changed.contains("+b"));
        assert_eq!(
            map_block("M\n", &Sent::Full),
            "<library_map>\nM\n</library_map>"
        );
    }
}
