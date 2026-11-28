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
//! `FULL_EVERY` turns, when the changes are most of the text, and after the
//! engine compacts the session (`forget`).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use similar::TextDiff;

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
}

static SENT: LazyLock<Mutex<HashMap<String, Record>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn key(session: &str, slot: &str) -> String {
    format!("{session}\u{1f}{slot}")
}

/// The note slot of a comment thread or partner chat.
pub const NOTE: &str = "note";
/// The library-map slot of an Ask conversation.
pub const MAP: &str = "map";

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
    let mut map = SENT.lock().unwrap_or_else(|p| p.into_inner());
    let entry = map.entry(key(session, slot)).or_insert(Record {
        text: String::new(),
        turns_since_full: 0,
    });
    entry.text = text.to_string();
    entry.turns_since_full = if *sent == Sent::Full {
        0
    } else {
        entry.turns_since_full + 1
    };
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
