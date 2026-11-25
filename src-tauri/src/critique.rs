//! Critique in partner mode: Kitty's `/critique` (the `kitty-critique`
//! library) run by the partner chat's own model on the note.
//!
//! Two turns, both explicit clicks: **Critique** asks for the brief (genre,
//! reader, purpose, stage, preservation lock) with the playbook attached, and
//! **Run critique** runs it. The run's reply has two parts: the editorial
//! memo (shown in the chat) and a `bacon-critique` JSON block that Bacon reads
//! to mark the note — one comment thread per fix or nice-to-have, anchored on
//! the quoted span, with each sketch as a labelled suggestion (Accept takes a
//! version snapshot first, as every suggestion does). The model never changes
//! the note. The working (map, lenses, triage) is not written out: it doubled
//! the reply, and a thinking model does it while thinking anyway. A model
//! that writes it regardless puts it in a `critique-notes` fence, which is
//! hidden.
//!
//! Bacon has no specialists, so the editor always works alone
//! (`Delegation::Solo`) with the guides inlined.

use kitty_critique::{Delegation, GuideSource, PlaybookInput, Surface};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::db::{comments, notes};

/// The fence the run's machine-readable findings come in.
pub const FENCE: &str = "bacon-critique";
/// The fence a run's working (map, lenses, triage) goes in when a model
/// writes it out after all; never shown, never saved with the memo.
pub const NOTES_FENCE: &str = "critique-notes";

/// How the playbook names the draft: it is the note in the prompt.
const DRAFT: &str = "the user's note, in <note> below (as it stands now; read it whole)";

/// What the run must return so Bacon can mark the note. Rides in the
/// playbook (brief turn) and again in the run turn's own task.
pub const RUN_RULES: &str = "\
## In Bacon's notebook

The draft is the user's note, in <note>. You cannot write files, and you never change the note: \
Bacon marks your findings in it as comments, and the user decides what to take.

Do the working - the map, each lens, the triage - in your head: do NOT write it out. Your reply \
to Run critique has exactly two parts, in this order:
1. The memo, as ordinary markdown (not inside a code block), in the shape above.
2. ONE fenced code block labelled `bacon-critique` holding only JSON of this shape:
{\"findings\": [{\"bucket\": \"fix\", \"title\": \"...\", \"type\": \"MECHANICAL_REWRITE\", \
\"quote\": \"...\", \"issue\": \"...\", \"sketches\": [{\"label\": \"Structural - ...\", \"text\": \"...\"}]}]}
One entry for each high-priority fix (bucket \"fix\", in the memo's order), each nice-to-have \
(bucket \"nice\", with no sketches), and each \"What's strong (protect these)\" passage \
(bucket \"strong\", with a short \"title\", the verbatim \"quote\" to protect, \"issue\" saying \
why to protect it, and no sketches). \"type\" is MECHANICAL_REWRITE or HUMAN_SLOT (for fixes). \
\"quote\" is the target span copied EXACTLY from the note's markdown - character for character, \
markup included, one continuous passage of at most two paragraphs; never paraphrase it, shorten \
it, or join separate passages with an ellipsis. Each sketch's \"text\" replaces exactly that \
quote, so it must read on from the text before it and into the text after it, and keep the \
span's markdown (headings, list markers, emphasis). A HUMAN_SLOT fix keeps its bracketed \
[YOUR TURN: ...] slot in its sketches. No [chunk:] markers inside the block.";

/// The partner pane, as the critique's surface.
pub const SURFACE: Surface<'static> = Surface {
    started: "with the Critique button in their notebook's writing-partner pane",
    go_line: "Press **Run critique** to run it - type any corrections first and they go with it.",
    run_extra: Some(RUN_RULES),
};

/// The playbook for a brief turn. `typed` is what the user typed with the
/// click: its leading options (`memo`, `polish`, `factcheck`,
/// `sketches=off`) are read from it, as `/critique` reads its own.
pub fn playbook(typed: &str, author_context: Option<&str>) -> String {
    let drafts = [DRAFT.to_string()];
    kitty_critique::playbook_on(
        &PlaybookInput {
            options: kitty_critique::parse_options(typed),
            delegation: Delegation::Solo,
            guides: GuideSource::Inline,
            drafts: &drafts,
            author_context,
            outputs_dir: None,
        },
        &SURFACE,
    )
}

/// One finding of the `bacon-critique` block. Lenient: missing fields are
/// empty, unknown ones ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Finding {
    pub bucket: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub quote: String,
    pub issue: String,
    pub sketches: Vec<Sketch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Sketch {
    pub label: String,
    pub text: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Block {
    findings: Vec<Finding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Fix,
    Nice,
}

impl Finding {
    /// Which memo bucket the finding is from; `None` for anything Bacon does
    /// not mark (what's strong, stray buckets).
    fn bucket(&self) -> Option<Bucket> {
        match self.bucket.trim().to_ascii_lowercase().as_str() {
            "fix" | "high" | "high-priority" | "high_priority" | "priority" => Some(Bucket::Fix),
            "nice" | "nice-to-have" | "nice_to_have" | "time" | "if-you-have-time" => {
                Some(Bucket::Nice)
            }
            _ => None,
        }
    }

    fn human_slot(&self) -> bool {
        self.kind.trim().eq_ignore_ascii_case("HUMAN_SLOT")
    }
}

/// The findings in a run's reply; `None` when it has no readable block.
pub fn parse_block(reply: &str) -> Option<Vec<Finding>> {
    let json = crate::commands::partner::parse_fenced_block(reply, FENCE)?;
    let json = json.trim();
    serde_json::from_str::<Block>(json)
        .map(|b| b.findings)
        .or_else(|_| serde_json::from_str::<Vec<Finding>>(json))
        .ok()
}

/// The text of a critique thread's first card.
fn finding_markdown(f: &Finding, bucket: Bucket, fix_number: usize) -> String {
    let head = match bucket {
        Bucket::Fix => format!("Fix {fix_number}"),
        Bucket::Nice => "Nice-to-have".to_string(),
    };
    let title = f.title.trim();
    let mut out = if title.is_empty() {
        format!("**Critique · {head}**")
    } else {
        format!("**Critique · {head}: {title}**")
    };
    let issue = f.issue.trim();
    if !issue.is_empty() {
        out.push_str("\n\n");
        out.push_str(issue);
    }
    if f.human_slot() {
        out.push_str("\n\n_This one needs something only you can supply._");
        for s in f.sketches.iter().filter(|s| !s.text.trim().is_empty()) {
            out.push_str("\n\n");
            let label = s.label.trim();
            if !label.is_empty() {
                out.push_str(&format!("**{label}**\n\n"));
            }
            let quoted: Vec<String> = s.text.trim().lines().map(|l| format!("> {l}")).collect();
            out.push_str(&quoted.join("\n"));
        }
    }
    out
}

/// What marking the note did, for the chat.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Marked {
    /// Findings anchored in the note as comment threads.
    pub marked: usize,
    /// Titles of findings whose quote is no longer (or never was) in the note.
    pub missed: Vec<String>,
    /// Earlier critique threads put away (resolved) to make room.
    pub retired: u64,
}

/// Mark the note with the run's findings: the previous critique's untouched
/// threads are resolved first, then each fix and nice-to-have becomes a
/// thread on its quote, and each sketch of a mechanical fix a labelled
/// suggestion on it. A vault note is never marked.
pub async fn mark(
    pool: &SqlitePool,
    note_id: &str,
    findings: &[Finding],
) -> Result<Marked, String> {
    if notes::in_vault(pool, note_id).await? {
        return Err("The note moved into the vault, so the critique was not marked in it".into());
    }
    let mut result = Marked {
        retired: comments::retire_critique_threads(pool, note_id).await?,
        ..Marked::default()
    };
    let body = notes::get(pool, note_id).await?.body_md;
    let mut fixes = 0;
    for f in findings {
        let Some(bucket) = f.bucket() else { continue };
        if bucket == Bucket::Fix {
            fixes += 1;
        }
        let Some((start, end)) = crate::quote::find_quote(&body, &f.quote) else {
            let title = f.title.trim();
            result.missed.push(if title.is_empty() {
                "(untitled)".to_string()
            } else {
                title.to_string()
            });
            continue;
        };
        let text = finding_markdown(f, bucket, fixes);
        let thread = comments::create_thread_with(
            pool,
            note_id,
            start as i64,
            end as i64,
            &body[start..end],
            Some(&text),
        )
        .await?;
        if bucket == Bucket::Fix && !f.human_slot() {
            for s in &f.sketches {
                let replacement = s.text.trim_matches(['\r', '\n']);
                if replacement.trim().is_empty() || replacement == &body[start..end] {
                    continue;
                }
                let label = Some(s.label.trim()).filter(|l| !l.is_empty());
                comments::add_labelled_suggestion(
                    pool,
                    &thread.id,
                    start as i64,
                    end as i64,
                    replacement,
                    label,
                )
                .await?;
            }
        }
        result.marked += 1;
    }
    Ok(result)
}

/// Passages from `"What's strong (protect these)"` (`bucket == "strong"`),
/// resolved against `body` so revisions guard the exact text.
pub fn extract_protected(
    findings: &[Finding],
    body: &str,
) -> Vec<crate::db::partners::ProtectedSpan> {
    let mut out = Vec::new();
    for f in findings {
        if !f.bucket.trim().eq_ignore_ascii_case("strong") {
            continue;
        }
        let Some((start, end)) = crate::quote::find_quote(body, &f.quote) else {
            continue;
        };
        let quote = body[start..end].to_string();
        if out
            .iter()
            .any(|p: &crate::db::partners::ProtectedSpan| p.quote == quote)
        {
            continue;
        }
        out.push(crate::db::partners::ProtectedSpan {
            title: f.title.trim().to_string(),
            quote,
            reason: f.issue.trim().to_string(),
        });
    }
    out
}

/// A run's reply as a note of its own: the memo without the working, the
/// findings block or `[chunk:]` markers (which mean nothing outside the chat).
pub fn memo_text(reply: &str) -> String {
    let mut out = String::new();
    let mut skipping: Option<usize> = None;
    for line in reply.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        let fence = fence_ticks(bare);
        if let Some(open) = skipping {
            if fence.is_some_and(|(t, info)| t >= open && info.is_empty()) {
                skipping = None;
            }
            continue;
        }
        if let Some((ticks, info)) = fence {
            if info.eq_ignore_ascii_case(FENCE) || info.eq_ignore_ascii_case(NOTES_FENCE) {
                skipping = Some(ticks);
                continue;
            }
        }
        out.push_str(line);
    }
    let out = strip_markers(&out);
    collapse_blank_lines(out.trim()).to_string()
}

fn fence_ticks(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let ticks = t.bytes().take_while(|&b| b == b'`').count();
    (ticks >= 3).then(|| (ticks, t[ticks..].trim()))
}

/// Remove `[chunk:…]` markers and the space before each.
fn strip_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("[chunk:") {
        let Some(close) = rest[at..].find(']') else {
            break;
        };
        out.push_str(rest[..at].trim_end_matches(' '));
        rest = &rest[at + close + 1..];
    }
    out.push_str(rest);
    out
}

fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blanks = 0;
    for line in text.lines() {
        if line.trim().is_empty() {
            blanks += 1;
            if blanks > 1 {
                continue;
            }
        } else {
            blanks = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    #[test]
    fn the_playbook_is_worded_for_the_button_and_carries_bacons_rules() {
        let text = playbook("memo polish please be blunt", Some("Keep it concrete."));
        assert!(text.contains("started with the Critique button"));
        assert!(text.contains("Press **Run critique**"));
        assert!(!text.contains("/critique"));
        assert!(!text.contains("Reply **go**"));
        assert!(text.contains("genre=memo, stage=polish"));
        assert!(text.contains("- the user's note, in <note> below"));
        assert!(text.contains("<author_context>\nKeep it concrete."));
        // Bacon has no specialists: the editor works alone, guides inlined.
        assert!(!text.contains("call_specialist"));
        assert!(text.contains("<guide file=\"memo.md\">"));
        assert!(text.contains("labelled `bacon-critique`"));
        // The working stays in the model's head: only the memo and the block
        // are written, which keeps a long critique inside a reply's cap.
        assert!(text.contains("do NOT write it out"));
        assert!(text.contains("exactly two parts"));
        assert!(!text.contains("labelled `critique-notes`"));
        // Nothing to save to: no outputs folder.
        assert!(!text.contains("outputs/"));
    }

    #[test]
    fn extract_protected_resolves_strong_quotes_and_dedupes() {
        let body = "Opening line.\n\nMiddle.\n\nSharp kicker.";
        let findings = vec![
            Finding {
                bucket: "strong".into(),
                title: "Opening".into(),
                quote: "Opening line.".into(),
                issue: "Sets the stakes.".into(),
                ..Finding::default()
            },
            Finding {
                bucket: "fix".into(),
                title: "Middle".into(),
                quote: "Middle.".into(),
                ..Finding::default()
            },
            Finding {
                bucket: "strong".into(),
                title: "Gone".into(),
                quote: "Missing.".into(),
                ..Finding::default()
            },
        ];
        let protected = extract_protected(&findings, body);
        assert_eq!(protected.len(), 1);
        assert_eq!(protected[0].title, "Opening");
        assert_eq!(protected[0].quote, "Opening line.");
        assert_eq!(protected[0].reason, "Sets the stakes.");
    }

    #[test]
    fn the_findings_block_is_read_leniently() {
        let reply = "```critique-notes\nP1 | ...\n```\n# Editorial memo: X\n\nText.\n\n\
                     ```bacon-critique\n{\"findings\": [{\"bucket\": \"fix\", \"title\": \"Cut\", \
                     \"type\": \"MECHANICAL_REWRITE\", \"quote\": \"a b\", \"issue\": \"i\", \
                     \"sketches\": [{\"label\": \"Structural - x\", \"text\": \"b\"}], \
                     \"extra\": 1}, {\"bucket\": \"nice\", \"quote\": \"c\"}]}\n```";
        let found = parse_block(reply).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "Cut");
        assert_eq!(found[0].sketches[0].label, "Structural - x");
        assert_eq!(found[1].bucket(), Some(Bucket::Nice));
        assert!(found[1].sketches.is_empty());
        // A bare array is accepted too; prose or broken JSON is no block.
        assert_eq!(
            parse_block("```bacon-critique\n[{\"bucket\":\"fix\",\"quote\":\"q\"}]\n```")
                .unwrap()
                .len(),
            1
        );
        assert!(parse_block("no block here").is_none());
        assert!(parse_block("```bacon-critique\n{not json\n```").is_none());
    }

    #[test]
    fn the_memo_saved_as_a_note_drops_the_working_the_block_and_markers() {
        let reply = "```critique-notes\nmap\n```\n\n# Editorial memo: Essay\n\nStrong \
                     [chunk:note:a:1] point.\n\n\n```bacon-critique\n{}\n```\n";
        assert_eq!(memo_text(reply), "# Editorial memo: Essay\n\nStrong point.");
        // Other code blocks in the memo stay.
        assert!(memo_text("x\n```rust\nfn a() {}\n```").contains("fn a() {}"));
    }

    #[tokio::test]
    async fn findings_become_threads_with_labelled_sketches() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "T").await.unwrap();
        let body = "Opening line.\n\nThe weak middle paragraph.\n\nEnding.";
        notes::update(&pool, &note.id, None, Some(body))
            .await
            .unwrap();
        let findings = vec![
            Finding {
                bucket: "fix".into(),
                title: "Sharpen the middle".into(),
                kind: "MECHANICAL_REWRITE".into(),
                quote: "The weak middle paragraph.".into(),
                issue: "It hedges.".into(),
                sketches: vec![
                    Sketch {
                        label: "Structural - cut".into(),
                        text: "The middle.".into(),
                    },
                    Sketch {
                        label: "Voice - concrete".into(),
                        text: "A sharper middle.".into(),
                    },
                ],
            },
            Finding {
                bucket: "fix".into(),
                title: "Say where you stood".into(),
                kind: "HUMAN_SLOT".into(),
                quote: "Ending.".into(),
                issue: "Needs you.".into(),
                sketches: vec![Sketch {
                    label: "Voice - slot".into(),
                    text: "[YOUR TURN: where you stood]".into(),
                }],
            },
            Finding {
                bucket: "nice".into(),
                title: "Gone".into(),
                quote: "text that is not there".into(),
                ..Finding::default()
            },
            Finding {
                bucket: "strong".into(),
                quote: "Opening line.".into(),
                ..Finding::default()
            },
        ];
        let marked = mark(&pool, &note.id, &findings).await.unwrap();
        assert_eq!(marked.marked, 2);
        assert_eq!(marked.missed, vec!["Gone".to_string()]);

        let threads = comments::list_threads(&pool, &note.id).await.unwrap();
        assert_eq!(threads.len(), 2, "what's strong is not marked");
        let middle = threads
            .iter()
            .find(|t| t.anchor_quote == "The weak middle paragraph.")
            .unwrap();
        let finding = middle.finding.as_deref().unwrap();
        assert!(finding.starts_with("**Critique · Fix 1: Sharpen the middle**"));
        let sketches = comments::suggestions_for(&pool, &middle.id).await.unwrap();
        assert_eq!(sketches.len(), 2);
        assert_eq!(sketches[0].label.as_deref(), Some("Structural - cut"));

        // A HUMAN_SLOT fix is a question, not an edit: its sketch is shown, not offered.
        let ending = threads
            .iter()
            .find(|t| t.anchor_quote == "Ending.")
            .unwrap();
        assert!(comments::suggestions_for(&pool, &ending.id)
            .await
            .unwrap()
            .is_empty());
        let finding = ending.finding.as_deref().unwrap();
        assert!(finding.contains("Fix 2: Say where you stood"));
        assert!(finding.contains("> [YOUR TURN: where you stood]"));

        // Accepting one sketch applies it (after a snapshot) and drops the other.
        let note_after = comments::accept_suggestion(&pool, &sketches[1].id)
            .await
            .unwrap();
        assert!(note_after.body_md.contains("A sharper middle."));
        let after = comments::suggestions_for(&pool, &middle.id).await.unwrap();
        assert_eq!(after[0].status, "rejected");

        // A new run puts the untouched threads away, keeps the one taken up.
        let again = mark(&pool, &note.id, &[]).await.unwrap();
        assert_eq!(again.retired, 1);
        let threads = comments::list_threads(&pool, &note.id).await.unwrap();
        let status = |q: &str| {
            threads
                .iter()
                .find(|t| t.anchor_quote == q)
                .map(|t| t.status.clone())
                .unwrap()
        };
        assert_eq!(status("Ending."), "resolved");
        assert_eq!(status("A sharper middle."), "open");
    }

    #[tokio::test]
    async fn a_vault_note_is_never_marked() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "T").await.unwrap();
        notes::update(&pool, &note.id, None, Some("text"))
            .await
            .unwrap();
        notes::move_note(&pool, &note.id, crate::db::VAULT)
            .await
            .unwrap();
        let f = Finding {
            bucket: "fix".into(),
            quote: "text".into(),
            ..Finding::default()
        };
        assert!(mark(&pool, &note.id, &[f]).await.is_err());
    }
}
