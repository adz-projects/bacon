//! Ranked providers. The cards in Settings are an ordered list; a turn goes to
//! the first, and when it fails or stays silent for too long, to the second,
//! and so on. The engine's own failover is daemon-wide and off, and Bacon must
//! not reconfigure a shared daemon, so the walk down the ranking happens here:
//! before each attempt Bacon pins the candidate on the turn's own session
//! (`PATCH /api/chat/{id}/config`, which the engine prefers over the app
//! default) — never another app's rows, and never a setting that a concurrent
//! turn (ask, comments, vision, filing) could see change under it.
//!
//! Only a turn that produced nothing is retried. Once text has reached the
//! screen the answer stands (a second provider would repeat it).
//!
//! A provider that fails is put on a short cooldown, so the next question does
//! not wait out the same timeout again; it is tried last until the cooldown
//! passes, then first again.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::approvals::ToolScope;
use crate::bigtiny::chat::{self, TurnOutcome, BUSY};
use crate::bigtiny::client::BigTinyClient;
use crate::config::providers::get_secret_async;
use crate::state::AppState;

/// How long a provider that just failed is tried last.
const COOLDOWN: Duration = Duration::from_secs(90);

static COOLED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
/// Cards whose model refused a reasoning-effort setting: they get the model's
/// default from then on (until the cards are synced again, e.g. edited).
static EFFORT_REJECTED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn effort_rejected(card: &str) -> bool {
    EFFORT_REJECTED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .is_some_and(|s| s.contains(card))
}

fn mark_effort_rejected(card: &str) {
    EFFORT_REJECTED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(card.to_string());
}

/// The cards changed (a sync): their models may take effort settings now.
pub fn forget_effort_rejections() {
    *EFFORT_REJECTED.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

fn cooled_now() -> HashSet<String> {
    let mut guard = COOLED.lock().unwrap_or_else(|p| p.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    map.retain(|_, until| *until > Instant::now());
    map.keys().cloned().collect()
}

fn cool(id: &str) {
    COOLED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(id.to_string(), Instant::now() + COOLDOWN);
}

fn recovered(id: &str) {
    if let Some(map) = COOLED.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        map.remove(id);
    }
}

/// One provider that may be tried.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
}

/// The order to try providers in: ranked, with any on cooldown moved behind
/// the rest (still tried, last — better a slow answer than none).
/// Move the card the user chose for this conversation to the front (even if
/// it is cooling down: it was asked for by name). The rest stay behind it
/// as fallbacks. An unknown id changes nothing.
pub fn prefer(mut plan: Vec<Candidate>, preferred: Option<&str>) -> Vec<Candidate> {
    if let Some(at) = preferred.and_then(|id| plan.iter().position(|c| c.id == id)) {
        let chosen = plan.remove(at);
        plan.insert(0, chosen);
    }
    plan
}

pub fn order(ranked: Vec<Candidate>, cooled: &HashSet<String>) -> Vec<Candidate> {
    let (fresh, tired): (Vec<_>, Vec<_>) =
        ranked.into_iter().partition(|c| !cooled.contains(&c.id));
    fresh.into_iter().chain(tired).collect()
}

/// What an attempt came to.
pub enum Step<T> {
    Done(T),
    /// This provider gave nothing; the text says why.
    Failover(String),
}

/// A switch from one provider to the next, for the UI to mention.
#[derive(Debug, Clone, Serialize)]
pub struct Switched {
    pub from: String,
    pub to: String,
    pub reason: String,
}

/// Walk the candidates in order until one produces an answer. `select` makes a
/// candidate the one the engine uses; `attempt(is_last)` runs the work on it.
/// `Err` from either is not a provider failing — the engine itself is
/// unreachable — and stops the walk.
pub async fn run_ranked<T, S, SF, A, AF>(
    candidates: &[Candidate],
    mut select: S,
    mut attempt: A,
    mut on_switch: impl FnMut(&Switched),
) -> Result<T, String>
where
    S: FnMut(&Candidate) -> SF,
    SF: Future<Output = Result<(), String>>,
    A: FnMut(&Candidate, bool) -> AF,
    AF: Future<Output = Result<Step<T>, String>>,
{
    let mut failures: Vec<String> = Vec::new();
    for (i, candidate) in candidates.iter().enumerate() {
        let is_last = i + 1 == candidates.len();
        select(candidate).await?;
        match attempt(candidate, is_last).await? {
            Step::Done(value) => {
                recovered(&candidate.id);
                return Ok(value);
            }
            Step::Failover(reason) => {
                cool(&candidate.id);
                tracing::warn!("provider “{}” did not answer: {reason}", candidate.name);
                if let Some(next) = candidates.get(i + 1) {
                    on_switch(&Switched {
                        from: candidate.name.clone(),
                        to: next.name.clone(),
                        reason: reason.clone(),
                    });
                }
                failures.push(if candidates.len() == 1 {
                    reason
                } else {
                    format!("{}: {reason}", candidate.name)
                });
            }
        }
    }
    match failures.len() {
        0 => Err("No provider is set up".to_string()),
        1 => Err(failures.remove(0)),
        _ => Err(format!(
            "None of your providers answered. {}",
            failures.join("; ")
        )),
    }
}

/// The providers a turn may use, in rank order: those with a key where one is
/// needed (and, for vision, those marked as seeing images).
async fn candidates(app: &AppHandle, need_vision: bool) -> Vec<Candidate> {
    let profiles = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap()
        .providers
        .clone();
    let profiles: Vec<_> = profiles
        .into_iter()
        .filter(|p| !need_vision || p.supports_vision)
        .collect();
    // Only cards that need a key are asked for one, all at once.
    let has_key = futures_util::future::join_all(
        profiles
            .iter()
            .map(|p| async move { !p.requires_key() || get_secret_async(&p.id).await.is_some() }),
    )
    .await;
    profiles
        .into_iter()
        .zip(has_key)
        .filter(|(_, ok)| *ok)
        .map(|(p, _)| Candidate {
            id: p.id,
            name: p.name,
        })
        .collect()
}

/// Pin `candidate` on this session, so this turn (and only this turn's
/// session) uses it. The model is cleared with it: a model name belongs to the
/// provider it came from. With `effort`, the session's reasoning effort is set
/// too (`""` = the model's default; always that for a card that refused one).
async fn pin(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    candidate: &Candidate,
    effort: Option<&str>,
) -> Result<(), String> {
    let mut body = json!({ "provider": candidate.id, "model": Value::Null });
    if let Some(wanted) = effort {
        // Checked against this card's own detected ladder (crate::effort):
        // a fallback card gets the nearest level it takes.
        let level = if effort_rejected(&candidate.id) {
            String::new()
        } else {
            let state = app.state::<AppState>();
            let cfg = state.config.lock().unwrap();
            crate::effort::level_for(&cfg, &candidate.id, wanted)
        };
        body["thinking_effort"] = json!(level);
    }
    client
        .patch_json(&format!("/api/chat/{session_id}/config"), &body)
        .await
        .map(|_| ())
}

/// Send one turn through the ranked providers. Same result as a plain turn,
/// except that a provider that fails or stays silent hands over to the next.
pub async fn send_turn(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    need_vision: bool,
    tools: ToolScope,
    on_delta: impl FnMut(&str) + Send,
) -> Result<TurnOutcome, String> {
    send_turn_with_effort(
        app,
        client,
        session_id,
        body,
        need_vision,
        tools,
        None,
        on_delta,
    )
    .await
}

/// Pin the session's tool allow-list before its turn. Done on every turn,
/// not only at creation, so sessions made before the list existed are
/// brought under it too. Fails closed: a turn whose scope could not be set
/// is not sent.
pub async fn pin_tools(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    tools: ToolScope,
) -> Result<(), String> {
    // The user's own servers join the comment / partner scope only.
    let extra = if tools == ToolScope::LibraryAndWeb {
        crate::bigtiny::mcp::partner_tool_names(app, client).await
    } else {
        Vec::new()
    };
    client
        .patch_json(
            &format!("/api/chat/{session_id}/config"),
            &json!({ "tool_allow": crate::approvals::tool_allow(tools, &extra) }),
        )
        .await
        .map(|_| ())
        .map_err(|e| {
            tracing::warn!("could not set the tool scope of session {session_id}: {e}");
            "Bacon could not prepare the conversation; try again".to_string()
        })
}

/// `send_turn` with a reasoning effort for this session (`Some("")` = the
/// model's default). A provider that refuses the effort is asked again,
/// once, at its default, and is not asked for an effort again.
#[allow(clippy::too_many_arguments)]
pub async fn send_turn_with_effort(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    need_vision: bool,
    tools: ToolScope,
    effort: Option<String>,
    on_delta: impl FnMut(&str) + Send,
) -> Result<TurnOutcome, String> {
    send_turn_preferring(
        app,
        client,
        session_id,
        body,
        need_vision,
        tools,
        effort,
        None,
        on_delta,
    )
    .await
}

/// `send_turn_with_effort`, trying the card `preferred` first (a model the
/// user chose for this conversation); the ranked rest follow as fallbacks.
#[allow(clippy::too_many_arguments)]
pub async fn send_turn_preferring(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    need_vision: bool,
    tools: ToolScope,
    effort: Option<String>,
    preferred: Option<&str>,
    on_delta: impl FnMut(&str) + Send,
) -> Result<TurnOutcome, String> {
    pin_tools(app, client, session_id, tools).await?;
    let effort = effort.as_deref();
    let timeout = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap()
        .provider_timeout();
    let ranked = candidates(app, need_vision).await;
    if ranked.is_empty() {
        // No usable card: let the engine answer with whatever it has.
        return chat::stream_send(client, session_id, body, None, on_delta).await;
    }
    let plan = prefer(order(ranked, &cooled_now()), preferred);
    let app2 = app.clone();
    let sink = Mutex::new(on_delta);
    run_ranked(
        &plan,
        |c| {
            let c = c.clone();
            async move { pin(app, client, session_id, &c, effort).await }
        },
        |c, is_last| {
            let body = body.clone();
            let sink = &sink;
            let c = c.clone();
            async move {
                // Only a provider with another behind it is hurried along.
                let limit = (!is_last).then_some(timeout);
                let mut forward = |delta: &str| {
                    let mut f = sink.lock().unwrap_or_else(|p| p.into_inner());
                    (*f)(delta)
                };
                let mut outcome =
                    send_when_free(client, session_id, body.clone(), limit, &mut forward).await?;
                if outcome.effort_rejected
                    && effort.is_some_and(|e| !e.is_empty())
                    && !effort_rejected(&c.id)
                {
                    // The model takes no effort setting: ask again at its default.
                    tracing::info!("{} refused the reasoning effort; using its default", c.name);
                    mark_effort_rejected(&c.id);
                    crate::effort::on_effort_rejected(app, &c.id);
                    pin(app, client, session_id, &c, effort).await?;
                    outcome = send_when_free(client, session_id, body, limit, &mut forward).await?;
                }
                if outcome.failover {
                    if limit.is_some() {
                        // It may still be running: stop it so the next can start.
                        chat::cancel(client, session_id).await;
                    }
                    return Ok(Step::Failover(
                        outcome
                            .error
                            .unwrap_or_else(|| "it gave no answer".to_string()),
                    ));
                }
                Ok(Step::Done(outcome))
            }
        },
        |switched| {
            let _ = app2.emit("providers://failover", switched);
        },
    )
    .await
}

/// A stopped turn can take a moment to let go of its session.
async fn send_when_free(
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    limit: Option<Duration>,
    on_delta: &mut impl FnMut(&str),
) -> Result<TurnOutcome, String> {
    let mut tries = 0;
    loop {
        match chat::stream_send(client, session_id, body.clone(), limit, &mut *on_delta).await {
            Err(e) if e == BUSY && tries < 8 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn cand(id: &str) -> Candidate {
        Candidate {
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    #[test]
    fn a_provider_on_cooldown_is_tried_last_not_dropped() {
        let ranked = vec![cand("a"), cand("b"), cand("c")];
        let cooled: HashSet<String> = ["a".to_string()].into();
        let ids: Vec<_> = order(ranked, &cooled).into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["b", "c", "a"]);
    }

    #[test]
    fn with_nothing_cooled_the_ranking_is_the_order() {
        let ranked = vec![cand("a"), cand("b")];
        let ids: Vec<_> = order(ranked, &HashSet::new())
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, ["a", "b"]);
    }

    async fn walk(
        candidates: &[Candidate],
        silent: &[&str],
    ) -> (Result<String, String>, Vec<String>, Vec<Switched>) {
        let selected = std::cell::RefCell::new(Vec::new());
        let switched = std::cell::RefCell::new(Vec::new());
        let result = run_ranked(
            candidates,
            |c| {
                selected.borrow_mut().push(c.id.clone());
                async { Ok(()) }
            },
            |c, _| {
                let id = c.id.clone();
                let down = silent.contains(&c.id.as_str());
                async move {
                    if down {
                        Ok(Step::Failover("timed out".to_string()))
                    } else {
                        Ok(Step::Done(format!("answered by {id}")))
                    }
                }
            },
            |s| switched.borrow_mut().push(s.clone()),
        )
        .await;
        (result, selected.into_inner(), switched.into_inner())
    }

    #[tokio::test]
    async fn the_first_provider_answers_when_it_can() {
        let (result, selected, switched) = walk(&[cand("a"), cand("b")], &[]).await;
        assert_eq!(result.unwrap(), "answered by a");
        assert_eq!(selected, ["a"]);
        assert!(switched.is_empty());
    }

    #[tokio::test]
    async fn a_silent_provider_hands_over_to_the_next() {
        let (result, selected, switched) = walk(&[cand("a"), cand("b"), cand("c")], &["a"]).await;
        assert_eq!(result.unwrap(), "answered by b");
        assert_eq!(selected, ["a", "b"]);
        assert_eq!(switched.len(), 1);
        assert_eq!(
            (switched[0].from.as_str(), switched[0].to.as_str()),
            ("A", "B")
        );
        assert_eq!(switched[0].reason, "timed out");
    }

    #[tokio::test]
    async fn the_walk_goes_all_the_way_down() {
        let (result, selected, _) = walk(&[cand("a"), cand("b"), cand("c")], &["a", "b"]).await;
        assert_eq!(result.unwrap(), "answered by c");
        assert_eq!(selected, ["a", "b", "c"]);
    }

    #[tokio::test]
    async fn when_none_answer_the_error_says_so_for_each() {
        let (result, _, _) = walk(&[cand("a"), cand("b")], &["a", "b"]).await;
        let err = result.unwrap_err();
        assert!(err.starts_with("None of your providers answered."), "{err}");
        assert!(err.contains("A: timed out") && err.contains("B: timed out"));
    }

    #[tokio::test]
    async fn a_lone_provider_reports_its_own_reason_plainly() {
        let (result, _, switched) = walk(&[cand("a")], &["a"]).await;
        assert_eq!(result.unwrap_err(), "timed out");
        assert!(switched.is_empty());
    }

    #[tokio::test]
    async fn an_engine_error_stops_the_walk_instead_of_trying_the_rest() {
        let tried = AtomicUsize::new(0);
        let result: Result<String, String> = run_ranked(
            &[cand("a"), cand("b")],
            |_| async { Ok(()) },
            |_, _| {
                tried.fetch_add(1, Ordering::SeqCst);
                async { Err("could not reach the engine".to_string()) }
            },
            |_| {},
        )
        .await;
        assert_eq!(result.unwrap_err(), "could not reach the engine");
        assert_eq!(tried.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn only_providers_with_another_behind_them_are_hurried() {
        let seen = std::cell::RefCell::new(Vec::new());
        let _: Result<String, String> = run_ranked(
            &[cand("a"), cand("b")],
            |_| async { Ok(()) },
            |c, is_last| {
                seen.borrow_mut().push((c.id.clone(), is_last));
                async { Ok(Step::Failover("x".to_string())) }
            },
            |_| {},
        )
        .await;
        assert_eq!(
            seen.into_inner(),
            [("a".to_string(), false), ("b".to_string(), true)]
        );
    }

    #[test]
    fn the_chosen_card_goes_first_and_the_rest_stay_as_fallbacks() {
        let c = |id: &str| Candidate {
            id: id.into(),
            name: id.into(),
        };
        let ids = |plan: Vec<Candidate>| plan.into_iter().map(|c| c.id).collect::<Vec<_>>();
        let plan = vec![c("a"), c("b"), c("c")];
        assert_eq!(ids(prefer(plan.clone(), Some("c"))), ["c", "a", "b"]);
        assert_eq!(ids(prefer(plan.clone(), None)), ["a", "b", "c"]);
        assert_eq!(ids(prefer(plan, Some("gone"))), ["a", "b", "c"]);
    }
}
