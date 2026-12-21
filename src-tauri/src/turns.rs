//! Turns the user can stop. Every chat surface (Ask / folder chat, a comment
//! thread, a partner chat) names its running turn by a key — `ask:{conv}`,
//! `comment:{thread}`, `partner:{note}` — and, once it has one, the engine
//! session it runs on. Stop marks the key stopped and cancels the session's
//! turn; the failover walk (`bigtiny::failover`) reads the mark so a stopped
//! turn is never handed to the fallback model, re-sent, reminded or queued.
//!
//! The registry is in memory: a turn only lives as long as the process.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Debug, Default)]
struct Running {
    session: Option<String>,
    run_id: Option<String>,
    stopped: bool,
}

static TURNS: LazyLock<Mutex<HashMap<String, Running>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn turns() -> std::sync::MutexGuard<'static, HashMap<String, Running>> {
    TURNS.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn ask_key(conversation_id: &str) -> String {
    format!("ask:{conversation_id}")
}

pub fn comment_key(thread_id: &str) -> String {
    format!("comment:{thread_id}")
}

pub fn partner_key(note_id: &str) -> String {
    format!("partner:{note_id}")
}

/// A turn starts under `key` (a stop from an earlier turn is forgotten).
pub fn begin(key: &str, session: Option<&str>) {
    turns().insert(
        key.to_string(),
        Running {
            session: session.map(str::to_string),
            run_id: None,
            stopped: false,
        },
    );
}

/// The engine session the turn under `key` runs on, once it is known.
pub fn attach(key: &str, session: &str) {
    turns().entry(key.to_string()).or_default().session = Some(session.to_string());
}

/// Attach a BigTiny V3 cartridge run id to the turn under `key` so Stop cancels it.
pub fn attach_run(key: &str, session: &str, run_id: &str) {
    let mut map = turns();
    let entry = map.entry(key.to_string()).or_default();
    entry.session = Some(session.to_string());
    entry.run_id = Some(run_id.to_string());
}

/// The turn under `key` is over.
pub fn finish(key: &str) {
    turns().remove(key);
}

/// Mark the turn under `key` stopped. Returns its session, if it has one,
/// for the caller to cancel. Unknown keys are ignored (`None`).
#[cfg(test)]
pub fn request_stop(key: &str) -> Option<String> {
    request_stop_target(key).0
}

/// Mark the turn under `key` stopped. Returns `(session_id, cartridge_run_id)`.
pub fn request_stop_target(key: &str) -> (Option<String>, Option<String>) {
    let mut map = turns();
    let Some(running) = map.get_mut(key) else {
        return (None, None);
    };
    running.stopped = true;
    (running.session.clone(), running.run_id.clone())
}

pub fn stopped(key: &str) -> bool {
    turns().get(key).is_some_and(|r| r.stopped)
}

/// Whether a turn on `session` was stopped by the user.
pub fn session_stopped(session: &str) -> bool {
    turns()
        .values()
        .any(|r| r.stopped && r.session.as_deref() == Some(session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_marks_the_turn_and_its_session() {
        let key = comment_key("t-stop-1");
        begin(&key, None);
        assert!(!stopped(&key));
        attach(&key, "sess-stop-1");
        assert_eq!(request_stop(&key).as_deref(), Some("sess-stop-1"));
        assert!(stopped(&key));
        assert!(session_stopped("sess-stop-1"));
        finish(&key);
        assert!(!session_stopped("sess-stop-1"));
    }

    #[test]
    fn a_new_turn_forgets_the_last_stop() {
        let key = partner_key("n-stop-2");
        begin(&key, Some("sess-stop-2"));
        request_stop(&key);
        begin(&key, Some("sess-stop-2"));
        assert!(!stopped(&key));
        assert!(!session_stopped("sess-stop-2"));
        finish(&key);
    }

    #[test]
    fn stopping_nothing_is_harmless() {
        assert_eq!(request_stop("ask:none-running"), None);
        assert!(!stopped("ask:none-running"));
    }
}
