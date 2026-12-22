//! Client helpers for BigTiny V3 cartridges (`/api/cartridges`,
//! `POST /api/chat/{id}/cartridge`, `POST /api/cartridge-runs/{id}/cancel`,
//! `GET /api/cartridge-runs/{id}`).

use serde_json::{json, Value};

use crate::bigtiny::client::BigTinyClient;
use crate::progress::StatusPhase;

pub const CRITIQUE_COMMAND: &str = "critique";
pub const FACTCHECK_VARIANT: &str = "factcheck";

/// Whether the user's words ask for facts, sources, citations, figures, dates
/// or quotes to be checked on the web.
///
/// The engine also checks exact phrases and (when enabled) the decision model;
/// this catches natural phrasings ("verification of sources", "double-check
/// the numbers") without one. A checked critique searches the web and takes
/// longer, so the checking word and the thing to check must belong together:
/// "check the flow, and say whether my claims land" asks for neither.
pub fn wants_factcheck(text: &str) -> bool {
    const VERIFY: &[&str] = &[
        "verify",
        "verifying",
        "verification",
        "verified",
        "check",
        "checking",
        "checked",
        "double-check",
        "validate",
        "confirm",
        "cross-check",
        "audit",
        "lookup",
    ];
    // Plurals mostly: "the link between sections", "the number of examples"
    // and "a claim" are ordinary words about writing.
    const TARGETS: &[&str] = &[
        "fact",
        "facts",
        "source",
        "sources",
        "citation",
        "citations",
        "reference",
        "references",
        "quotes",
        "quotation",
        "quotations",
        "figures",
        "numbers",
        "stats",
        "statistic",
        "statistics",
        "dates",
        "claims",
        "links",
        "urls",
        "bibliography",
        "footnotes",
    ];
    const NEGATIONS: &[&str] = &[
        "don't", "dont", "not", "no", "without", "skip", "never", "needn't",
    ];
    /// How far after the checking word the thing to check may come.
    const REACH: usize = 4;

    let lower = text.to_lowercase().replace('\u{2019}', "'");
    // Sentences and clauses are read apart.
    lower
        .split(['.', ',', ';', ':', '!', '?', '\n', '(', ')', '—'])
        .any(|clause| {
            let words: Vec<&str> = clause
                .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'')
                .filter(|w| !w.is_empty())
                .collect();
            let negated = |at: usize| {
                words[at.saturating_sub(3)..at]
                    .iter()
                    .any(|w| NEGATIONS.contains(w))
            };
            (0..words.len()).any(|i| {
                let word = words[i];
                let next = words.get(i + 1).copied().unwrap_or_default();
                let named = matches!(
                    word,
                    "factcheck" | "fact-check" | "fact-checked" | "fact-checking"
                ) || matches!(word, "source-check" | "cite-check")
                    || (matches!(word, "fact" | "source" | "cite" | "citation")
                        && matches!(next, "check" | "checks" | "checked" | "checking"))
                    || (word == "source" && next == "verification");
                let looked_up = word == "up" && i > 0 && words[i - 1] == "look";
                let checked = (looked_up || VERIFY.contains(&word))
                    && words[i + 1..]
                        .iter()
                        .take(REACH)
                        .any(|w| TARGETS.contains(w));
                (named || checked) && !negated(i)
            })
        })
}

/// Start a cartridge run tied to `session_id`.
///
/// `message` is stored as the chat's user message so the note body itself does
/// not flood the transcript. When `variant` is `Some`, the engine runs that
/// variant directly; when `None`, the engine chooses via triggers / decision
/// model / default.
pub async fn start(
    client: &BigTinyClient,
    session_id: &str,
    command: &str,
    text: &str,
    documents: &[String],
    variant: Option<&str>,
    message: Option<&str>,
) -> Result<Value, String> {
    let mut body = json!({
        "command": command,
        "text": text,
        "documents": documents,
    });
    if let Some(v) = variant.filter(|s| !s.is_empty()) {
        body["variant"] = json!(v);
    }
    if let Some(m) = message.map(str::trim).filter(|s| !s.is_empty()) {
        body["message"] = json!(m);
    }

    let resp = client
        .request(
            reqwest::Method::POST,
            &format!("/api/chat/{session_id}/cartridge"),
        )
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Could not reach Bacon's engine: {e}"))?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .unwrap_or_else(|_| json!({ "error": format!("Engine returned {status}") }));

    if status.is_success() {
        return Ok(payload);
    }

    if let Some(missing) = payload.get("missing_tools").and_then(Value::as_array) {
        let names: Vec<&str> = missing.iter().filter_map(Value::as_str).collect();
        if names.contains(&"lean_web_search") {
            return Err(
                "Web search is turned off, so fact-checking isn’t available right now. \
                 Enable Web search in Settings → MCP servers, or run a standard critique."
                    .to_string(),
            );
        }
        return Err(format!(
            "This critique needs a tool that isn’t turned on: {}.",
            names.join(", ")
        ));
    }

    let msg = payload
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("Could not start the critique.");
    Err(msg.to_string())
}

/// Fetch one cartridge run's current state.
pub async fn get_run(client: &BigTinyClient, run_id: &str) -> Result<Value, String> {
    client
        .get_json(&format!("/api/cartridge-runs/{run_id}"))
        .await
}

/// Best-effort cancel of a running cartridge run.
pub async fn cancel_run(client: &BigTinyClient, run_id: &str) {
    let _ = client
        .post_json(&format!("/api/cartridge-runs/{run_id}/cancel"), &json!({}))
        .await;
}

/// Translate a cartridge run view into a friendly 1-line status update.
pub fn status_line(run: &Value) -> (String, StatusPhase) {
    let variant = run
        .get("variant")
        .and_then(Value::as_str)
        .unwrap_or("default");
    let is_factcheck = variant == FACTCHECK_VARIANT;
    let current = run.get("current");

    if let Some(cur) = current {
        let tool_calls = cur.get("tool_calls").and_then(Value::as_u64).unwrap_or(0);
        let running_web = cur
            .get("tools")
            .and_then(Value::as_array)
            .is_some_and(|tools| {
                tools.iter().any(|t| {
                    t.get("status").and_then(Value::as_str) == Some("running")
                        && t.get("name").and_then(Value::as_str) == Some("lean_web_search")
                })
            });
        if running_web {
            let line = if tool_calls > 0 {
                format!("Checking sources on the web ({tool_calls}/5)…")
            } else {
                "Checking sources on the web…".to_string()
            };
            return (line, StatusPhase::Tool);
        }
        if cur
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            return (
                if is_factcheck {
                    "Writing fact-checked critique…".to_string()
                } else {
                    "Writing critique…".to_string()
                },
                StatusPhase::Thinking,
            );
        }
    }

    if is_factcheck {
        (
            "Critiquing and fact-checking your note…".to_string(),
            StatusPhase::Thinking,
        )
    } else {
        ("Critiquing your note…".to_string(), StatusPhase::Thinking)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_natural_factcheck_and_verification_requests() {
        for msg in [
            "Please fact-check this draft.",
            "Can you fact check the opening?",
            "I want verification of sources and dates.",
            "Verify sources before I send this.",
            "Double-check the numbers and citations.",
            "Could you check my references?",
            "Please confirm the quotes and statistics.",
            "Look up the claims in section 2.",
            "factcheck",
            "Run a source check as well.",
            "Fact-check and verify sources.",
            "Critique the pacing. Check all of the dates.",
        ] {
            assert!(wants_factcheck(msg), "expected factcheck for {msg:?}");
        }
    }

    #[test]
    fn leaves_plain_critiques_as_oneshot() {
        for msg in [
            "",
            "Critique this note.",
            "Is the argument clear?",
            "Tighten the structure and pacing.",
            "Tell me what most limits this draft.",
            "Does the opening grab the reader?",
            "How is my tone for a general audience?",
            "Review the conclusion.",
            "Check the tone, and tell me whether my claims land.",
            "Check the link between the two sections.",
            "Don't fact-check it, just look at the structure.",
            "No need to verify sources.",
        ] {
            assert!(!wants_factcheck(msg), "expected oneshot for {msg:?}");
        }
    }

    #[test]
    fn formats_friendly_status_lines() {
        let running = json!({ "variant": "default" });
        assert_eq!(status_line(&running).0, "Critiquing your note…");

        let fc = json!({
            "variant": "factcheck",
            "current": {
                "tool_calls": 2,
                "tools": [{ "name": "lean_web_search", "status": "running" }],
                "text": ""
            }
        });
        assert_eq!(
            status_line(&fc),
            (
                "Checking sources on the web (2/5)…".to_string(),
                StatusPhase::Tool
            )
        );
    }
}
