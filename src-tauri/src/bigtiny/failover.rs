//! Main and fallback models. Each AI use (comments, partner, Ask, tagging and
//! organizing) has a model and, optionally, a fallback model (Settings → AI
//! models). A turn goes to the main model; when it fails or stays silent for
//! too long, to the fallback; when that fails too, the turn reports both. No
//! other model is ever tried. The engine's own failover is daemon-wide and
//! off, and Bacon must not reconfigure a shared daemon, so the walk happens
//! here: before each attempt Bacon pins the provider and model on the turn's
//! own session (`PATCH /api/chat/{id}/config`, which the engine prefers over
//! the app default) — never another app's rows, and never a setting that a
//! concurrent turn could see change under it.
//!
//! Only a turn that produced nothing is retried. Once text has reached the
//! screen the answer stands (a second model would repeat it).
//!
//! A model that fails is put on a short cooldown, so the next question does
//! not wait out the same timeout again: while it cools, the fallback goes
//! first.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::approvals::ToolScope;
use crate::bigtiny::chat::{self, TurnOutcome, BUSY};
use crate::bigtiny::client::BigTinyClient;
use crate::config::providers::get_secret_async;
use crate::config::{Config, ModelRef, ModelUse};
use crate::progress::{StatusPhase, StatusUpdate};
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

/// One model that may be tried.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// Provider + model (`crate::effort::effort_key`): the cooldown key.
    pub id: String,
    pub provider_id: String,
    pub model: String,
    /// "model (Provider)", for messages.
    pub name: String,
    /// The effort asked for (`""` = the ladder's default), resolved against
    /// this model's own ladder when pinned.
    pub effort: String,
}

impl Candidate {
    fn new(cfg: &Config, m: &ModelRef, effort: Option<&str>) -> Self {
        let provider = cfg
            .providers
            .iter()
            .find(|p| p.id == m.provider_id)
            .map(|p| p.name.as_str())
            .unwrap_or(m.provider_id.as_str());
        Candidate {
            id: crate::effort::effort_key(&m.provider_id, &m.model),
            provider_id: m.provider_id.clone(),
            model: m.model.clone(),
            name: format!("{} ({provider})", m.model),
            effort: effort.unwrap_or_default().to_string(),
        }
    }
}

/// A conversation's own choice of model (the partner picker): it replaces
/// the use's main model; the use's fallback stays behind it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chosen {
    pub model: Option<ModelRef>,
    pub effort: Option<String>,
}

/// The models a turn of `use_` may use, main first: the conversation's own
/// choice or the use's model, then the use's fallback. Models that were
/// removed or switched off are left out; with no main model the turn is
/// refused with where to choose one.
pub fn plan(
    cfg: &Config,
    use_: ModelUse,
    chosen: Option<&Chosen>,
) -> Result<Vec<Candidate>, String> {
    let d = cfg.ai_defaults.get(use_);
    let own = chosen
        .and_then(|c| c.model.as_ref())
        .filter(|m| cfg.model_available(m));
    let main = own
        .or(d.model.as_ref().filter(|m| cfg.model_available(m)))
        .ok_or_else(|| {
            format!(
                "Choose a model for {} in Settings → AI models",
                use_.label().to_lowercase()
            )
        })?;
    let effort = chosen
        .and_then(|c| c.effort.as_deref())
        .or(d.effort.as_deref());
    let mut out = vec![Candidate::new(cfg, main, effort)];
    if let Some(f) = d
        .fallback
        .as_ref()
        .filter(|f| cfg.model_available(&f.model) && &f.model != main)
    {
        out.push(Candidate::new(cfg, &f.model, f.effort.as_deref()));
    }
    Ok(out)
}

/// While the main model is cooling down, the fallback goes first (the main
/// one is still tried, last — better a slow answer than none).
pub fn order(planned: Vec<Candidate>, cooled: &HashSet<String>) -> Vec<Candidate> {
    let (fresh, tired): (Vec<_>, Vec<_>) =
        planned.into_iter().partition(|c| !cooled.contains(&c.id));
    fresh.into_iter().chain(tired).collect()
}

/// What an attempt came to.
pub enum Step<T> {
    Done(T),
    /// This model gave nothing; the text says why.
    Failover(String),
}

/// A switch from one model to the next, for the UI to mention.
#[derive(Debug, Clone, Serialize)]
pub struct Switched {
    pub from: String,
    pub to: String,
    pub reason: String,
}

/// Walk the candidates in order until one produces an answer. `select` makes a
/// candidate the one the engine uses; `attempt(is_last)` runs the work on it.
/// `Err` from either is not a model failing — the engine itself is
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
                tracing::warn!("model “{}” did not answer: {reason}", candidate.name);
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
        0 => Err("No model is set up".to_string()),
        1 => Err(failures.remove(0)),
        _ => Err(format!(
            "Neither the model nor its fallback answered. {}",
            failures.join("; ")
        )),
    }
}

/// `plan`, less the models whose provider needs a key it does not have.
async fn candidates(
    app: &AppHandle,
    use_: ModelUse,
    chosen: Option<&Chosen>,
) -> Result<Vec<Candidate>, String> {
    let (planned, needs_key) = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        let planned = plan(&cfg, use_, chosen)?;
        let needs_key: Vec<(bool, String)> = planned
            .iter()
            .map(|c| {
                let p = cfg.providers.iter().find(|p| p.id == c.provider_id);
                (
                    p.is_some_and(|p| p.requires_key()),
                    p.map(|p| p.name.clone()).unwrap_or_default(),
                )
            })
            .collect();
        (planned, needs_key)
    };
    let has_key = futures_util::future::join_all(
        planned
            .iter()
            .zip(&needs_key)
            .map(|(c, (needs, _))| async move {
                !*needs || get_secret_async(&c.provider_id).await.is_some()
            }),
    )
    .await;
    let missing = needs_key
        .iter()
        .zip(&has_key)
        .find(|(_, ok)| !**ok)
        .map(|((_, name), _)| name.clone());
    let usable: Vec<Candidate> = planned
        .into_iter()
        .zip(has_key)
        .filter(|(_, ok)| *ok)
        .map(|(c, _)| c)
        .collect();
    if usable.is_empty() {
        return Err(format!(
            "{} has no API key; add it in Settings → Providers",
            missing.unwrap_or_else(|| "The provider".to_string())
        ));
    }
    Ok(usable)
}

/// Pin `candidate` on this session, so this turn (and only this turn's
/// session) uses its provider and model, at its effort checked against the
/// model's own ladder (`""` = the model's default; always that for a model
/// that refused one).
async fn pin(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    candidate: &Candidate,
) -> Result<(), String> {
    let level = if effort_rejected(&candidate.id) {
        String::new()
    } else {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        crate::effort::level_for(
            &cfg,
            &candidate.provider_id,
            &candidate.model,
            &candidate.effort,
        )
    };
    client
        .patch_json(
            &format!("/api/chat/{session_id}/config"),
            &pin_body(candidate, &level),
        )
        .await
        .map(|_| ())
}

/// The models a use may run on, in the order to try them now, for work the
/// engine runs by itself (a cartridge) rather than as one of our turns.
pub async fn models_to_try(
    app: &AppHandle,
    use_: ModelUse,
    chosen: Option<&Chosen>,
) -> Result<Vec<Candidate>, String> {
    Ok(order(candidates(app, use_, chosen).await?, &cooled_now()))
}

/// Pin only the provider and model: a cartridge sets its own effort.
pub async fn pin_model(
    client: &BigTinyClient,
    session_id: &str,
    candidate: &Candidate,
) -> Result<(), String> {
    client
        .patch_json(
            &format!("/api/chat/{session_id}/config"),
            &json!({ "provider": candidate.provider_id, "model": candidate.model }),
        )
        .await
        .map(|_| ())
}

fn pin_body(candidate: &Candidate, level: &str) -> Value {
    json!({
        "provider": candidate.provider_id,
        "model": candidate.model,
        "thinking_effort": level,
    })
}

/// Pin the session's static system persona before its turn so rules and
/// editorial guidance are not duplicated in every user message of history.
/// The persona sits ahead of the whole conversation, so changing it makes the
/// provider read all of it anew: keep it the same from turn to turn and put
/// what differs in the message. A turn without its rules is not sent.
pub async fn pin_persona(
    client: &BigTinyClient,
    session_id: &str,
    persona: &str,
) -> Result<(), String> {
    client
        .patch_json(
            &format!("/api/chat/{session_id}/config"),
            &json!({ "persona_override": persona }),
        )
        .await
        .map(|_| ())
        .map_err(|e| {
            tracing::warn!("could not set the instructions of session {session_id}: {e}");
            "Bacon could not prepare the conversation; try again".to_string()
        })
}

/// Call before a turn of `use_` decides what to send again: forgets whatever
/// the model no longer has of this session (`crate::note_context::refresh`),
/// judged by the smallest context window the turn may run in.
pub async fn refresh_context(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    use_: ModelUse,
    chosen: Option<&Chosen>,
) {
    let window = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        smallest_window(&cfg, use_, chosen)
    };
    crate::note_context::refresh(client, session_id, window).await;
}

/// The smallest window among the providers a turn may run on, counting one
/// the engine knows nothing about as its default.
fn smallest_window(cfg: &Config, use_: ModelUse, chosen: Option<&Chosen>) -> Option<u32> {
    plan(cfg, use_, chosen)
        .ok()?
        .iter()
        .filter_map(|c| cfg.providers.iter().find(|p| p.id == c.provider_id))
        .map(|p| {
            super::providers::row_window(cfg, p).unwrap_or(crate::note_context::DEFAULT_WINDOW)
        })
        .min()
}

/// Pin the session's tool allow-list before its turn. Done on every turn,
/// not only at creation, so sessions made before the list existed are
/// brought under it too. Fails closed: a turn whose scope could not be set
/// is not sent. Returns a map from tool name -> MCP server display name for
/// live progress reporting. The same call tells the engine which part of each
/// prompt the user wrote, so its summaries of a long chat are made from their
/// words and not from the notes and rules around them. A folder chat gets no
/// working folder: the engine lists what is in it at the top of every prompt,
/// and Bacon's holds the originals of the whole library.
pub async fn pin_tools(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    tools: ToolScope,
) -> Result<HashMap<String, String>, String> {
    // The user's own servers join the comment / partner scope only.
    let partner = if tools == ToolScope::LibraryAndWeb {
        crate::bigtiny::mcp::partner_tools(app, client).await
    } else {
        crate::bigtiny::mcp::PartnerTools::default()
    };
    let mut config = json!({
        "tool_allow": crate::approvals::tool_allow(tools, &partner.names),
        "user_text_tag": chat::USER_TAG,
    });
    if tools == ToolScope::Folder {
        config["cwd"] = Value::Null;
    }
    client
        .patch_json(&format!("/api/chat/{session_id}/config"), &config)
        .await
        .map(|_| partner.server_by_tool)
        .map_err(|e| {
            tracing::warn!("could not set the tool scope of session {session_id}: {e}");
            "Bacon could not prepare the conversation; try again".to_string()
        })
}

/// Send one turn of `use_` on its model, falling back to its fallback model.
pub async fn send_turn(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    use_: ModelUse,
    tools: ToolScope,
    on_delta: impl FnMut(&str) + Send,
) -> Result<TurnOutcome, String> {
    send_turn_choosing(app, client, session_id, body, use_, tools, None, on_delta).await
}

/// Like `send_turn`, forwarding live 1-line progress updates to `on_status`.
#[allow(clippy::too_many_arguments)]
pub async fn send_turn_with_status(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    use_: ModelUse,
    tools: ToolScope,
    thinking_label: &str,
    on_delta: impl FnMut(&str) + Send,
    on_status: impl FnMut(StatusUpdate) + Send,
) -> Result<TurnOutcome, String> {
    send_turn_choosing_with_status(
        app,
        client,
        session_id,
        body,
        use_,
        tools,
        None,
        thinking_label,
        on_delta,
        on_status,
    )
    .await
}

/// `send_turn` with the conversation's own model choice (`chosen`) in place
/// of the use's main model. A model that refuses the effort is asked again,
/// once, at its default, and is not asked for an effort again.
#[allow(clippy::too_many_arguments)]
pub async fn send_turn_choosing(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    use_: ModelUse,
    tools: ToolScope,
    chosen: Option<&Chosen>,
    on_delta: impl FnMut(&str) + Send,
) -> Result<TurnOutcome, String> {
    send_turn_choosing_with_status(
        app,
        client,
        session_id,
        body,
        use_,
        tools,
        chosen,
        "Thinking…",
        on_delta,
        |_| {},
    )
    .await
}

/// Like `send_turn_choosing`, forwarding live 1-line progress updates to `on_status`.
#[allow(clippy::too_many_arguments)]
pub async fn send_turn_choosing_with_status(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    use_: ModelUse,
    tools: ToolScope,
    chosen: Option<&Chosen>,
    thinking_label: &str,
    on_delta: impl FnMut(&str) + Send,
    on_status: impl FnMut(StatusUpdate) + Send,
) -> Result<TurnOutcome, String> {
    let mcp_servers = pin_tools(app, client, session_id, tools).await?;
    let timeout = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .provider_timeout();
    let plan = order(candidates(app, use_, chosen).await?, &cooled_now());
    let app2 = app.clone();
    let sink = Mutex::new(on_delta);
    let status_sink = Mutex::new(on_status);
    let first_attempt = AtomicBool::new(true);
    run_ranked(
        &plan,
        |c| {
            let c = c.clone();
            async move { pin(app, client, session_id, &c).await }
        },
        |c, is_last| {
            let body = body.clone();
            let sink = &sink;
            let status_sink = &status_sink;
            let mcp_servers = &mcp_servers;
            let emit_start = first_attempt.swap(false, AtomicOrdering::SeqCst);
            let c = c.clone();
            async move {
                // Stopped before this model was even asked: nothing to send.
                if crate::turns::session_stopped(session_id) {
                    return Ok(Step::Done(TurnOutcome {
                        stopped: true,
                        ..Default::default()
                    }));
                }
                // Only a model with another behind it is hurried along.
                let limit = (!is_last).then_some(timeout);
                let mut forward = |delta: &str| {
                    let mut f = sink.lock().unwrap_or_else(|p| p.into_inner());
                    (*f)(delta)
                };
                let mut forward_status = |update: StatusUpdate| {
                    let mut f = status_sink.lock().unwrap_or_else(|p| p.into_inner());
                    (*f)(update)
                };
                let mut outcome = send_when_free(
                    client,
                    session_id,
                    body.clone(),
                    limit,
                    thinking_label,
                    mcp_servers,
                    emit_start,
                    &mut forward,
                    &mut forward_status,
                )
                .await?;
                if crate::turns::session_stopped(session_id) {
                    // The user stopped it: keep what came, try nothing else.
                    outcome.stopped = true;
                    outcome.error = None;
                    outcome.failover = false;
                    return Ok(Step::Done(outcome));
                }
                if outcome.effort_rejected && !effort_rejected(&c.id) {
                    // The model takes no effort setting: ask again at its default.
                    tracing::info!("{} refused the reasoning effort; using its default", c.name);
                    mark_effort_rejected(&c.id);
                    crate::effort::on_effort_rejected(app, &c.provider_id, &c.model);
                    pin(app, client, session_id, &c).await?;
                    outcome = send_when_free(
                        client,
                        session_id,
                        body,
                        limit,
                        thinking_label,
                        mcp_servers,
                        false,
                        &mut forward,
                        &mut forward_status,
                    )
                    .await?;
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
            {
                let mut f = status_sink.lock().unwrap_or_else(|p| p.into_inner());
                (*f)(StatusUpdate {
                    status: format!("Switching to {}…", switched.to),
                    phase: StatusPhase::Thinking,
                });
            }
            let _ = app2.emit("providers://failover", switched);
        },
    )
    .await
}

/// A stopped turn can take a moment to let go of its session.
#[allow(clippy::too_many_arguments)]
async fn send_when_free(
    client: &BigTinyClient,
    session_id: &str,
    body: Value,
    limit: Option<Duration>,
    thinking_label: &str,
    mcp_servers: &HashMap<String, String>,
    emit_start: bool,
    on_delta: &mut impl FnMut(&str),
    on_status: &mut impl FnMut(StatusUpdate),
) -> Result<TurnOutcome, String> {
    let mut tries = 0;
    loop {
        match chat::stream_send_with_status(
            client,
            session_id,
            body.clone(),
            limit,
            thinking_label,
            mcp_servers,
            emit_start && tries == 0,
            &mut *on_delta,
            &mut *on_status,
        )
        .await
        {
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
            provider_id: "p".into(),
            model: id.into(),
            name: id.to_uppercase(),
            effort: String::new(),
        }
    }

    #[test]
    fn a_model_on_cooldown_is_tried_last_not_dropped() {
        let planned = vec![cand("a"), cand("b")];
        let cooled: HashSet<String> = ["a".to_string()].into();
        let ids: Vec<_> = order(planned, &cooled).into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["b", "a"]);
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
        assert!(
            err.starts_with("Neither the model nor its fallback answered."),
            "{err}"
        );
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

    use crate::config::providers::ProviderProfile;
    use crate::config::FallbackChoice;

    fn cfg() -> Config {
        let mut cfg = Config::default();
        cfg.providers.push(ProviderProfile {
            id: "or".into(),
            name: "OpenRouter".into(),
            models: vec!["a".into(), "b".into(), "c".into(), "off".into()],
            disabled_models: vec!["off".into()],
            ..ProviderProfile::default()
        });
        cfg.ai_defaults.ask.model = Some(ModelRef::new("or", "a"));
        cfg.ai_defaults.ask.effort = Some("high".into());
        cfg.ai_defaults.ask.fallback = Some(FallbackChoice {
            model: ModelRef::new("or", "b"),
            effort: Some("low".into()),
        });
        cfg
    }

    fn models(plan: &[Candidate]) -> Vec<(&str, &str)> {
        plan.iter()
            .map(|c| (c.model.as_str(), c.effort.as_str()))
            .collect()
    }

    #[test]
    fn a_turn_tries_the_main_model_then_its_fallback_only() {
        let plan = plan(&cfg(), ModelUse::Ask, None).unwrap();
        assert_eq!(models(&plan), [("a", "high"), ("b", "low")]);
        assert_eq!(plan[0].name, "a (OpenRouter)");
    }

    #[test]
    fn a_conversations_own_choice_replaces_the_main_model() {
        let chosen = Chosen {
            model: Some(ModelRef::new("or", "c")),
            effort: None,
        };
        let planned = plan(&cfg(), ModelUse::Ask, Some(&chosen)).unwrap();
        assert_eq!(models(&planned), [("c", "high"), ("b", "low")]);
        // A switched-off choice falls back to the use's model.
        let off = Chosen {
            model: Some(ModelRef::new("or", "off")),
            effort: Some("max".into()),
        };
        let planned = plan(&cfg(), ModelUse::Ask, Some(&off)).unwrap();
        assert_eq!(models(&planned), [("a", "max"), ("b", "low")]);
    }

    #[test]
    fn a_use_without_a_model_says_where_to_choose_one() {
        let err = plan(&cfg(), ModelUse::Organize, None).unwrap_err();
        assert_eq!(
            err,
            "Choose a model for tagging and organizing in Settings → AI models"
        );
        let mut c = cfg();
        c.providers[0].disabled_models.push("a".into());
        // The main model switched off: refused, never silently replaced.
        assert!(plan(&c, ModelUse::Ask, None).is_err());
        let mut c = cfg();
        c.providers[0].disabled_models.push("b".into());
        assert_eq!(
            models(&plan(&c, ModelUse::Ask, None).unwrap()),
            [("a", "high")]
        );
    }

    #[test]
    fn the_pin_names_the_provider_and_the_model() {
        let c = &plan(&cfg(), ModelUse::Ask, None).unwrap()[0];
        assert_eq!(
            pin_body(c, "high"),
            json!({"provider": "or", "model": "a", "thinking_effort": "high"})
        );
    }
}
