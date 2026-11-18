//! Reasoning effort, the way Kitty does it: each provider card's model has a
//! detected **ladder** (which levels it takes, whether reasoning can be
//! switched off), and every level Bacon sends is checked against the ladder of
//! the card the turn actually runs on.
//!
//! * [`ladder`] and [`detect`] are copied from Kitty (keep them in step).
//! * This module stores detections in `Config::effort_caps`, runs them (at
//!   startup for cards without one, when a card is saved, and again when a
//!   model rejects a level), and resolves the level for a turn.
//!
//! Each AI use (comments, partner, Ask/folder chat) has a default card and
//! effort in `Config::ai_defaults`. The effort is a level name (`low`,
//! `high`, `off`…) or none for "the ladder's default" (`medium` when offered,
//! else the middle). When a turn fails over to another card, the level is
//! re-resolved against that card's ladder ([`level_for`]).

pub mod detect;
mod hf_search;
// Plain copies of Kitty's files: helpers Bacon does not use stay in.
#[allow(dead_code)]
pub mod ladder;

use std::collections::HashSet;
use std::sync::Mutex;

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::config::Config;
use crate::state::AppState;
use detect::{CardSnapshot, Detection};
pub use ladder::EffortCaps;

/// A detection older than this is refreshed in the background on next use.
const STALE_AFTER_SECS: i64 = 30 * 24 * 60 * 60;

/// Cards being detected right now (one detection per card at a time).
static DETECTING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Key for `Config::effort_caps`: card id + model, as in Kitty.
pub fn effort_key(card_id: &str, model: &str) -> String {
    format!("{card_id}\u{0}{model}")
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

fn card_model(cfg: &Config, card_id: &str) -> Option<String> {
    let p = cfg.providers.iter().find(|p| p.id == card_id)?;
    Some(p.models.first().cloned().unwrap_or_default())
}

fn caps_for<'a>(cfg: &'a Config, card_id: &str) -> Option<&'a EffortCaps> {
    let model = card_model(cfg, card_id)?;
    cfg.effort_caps.get(&effort_key(card_id, &model))
}

/// The `thinking_effort` to pin for a turn on `card_id` when the use asks for
/// `wanted` (`""` = the ladder's default). `""` on the wire means the model's
/// own default — sent for a model with no control, or one not detected yet
/// when no particular level was asked for. A level the card does not offer
/// falls to the nearest one it does (by rank), else its default.
pub fn level_for(cfg: &Config, card_id: &str, wanted: &str) -> String {
    let wanted = wanted.trim().to_ascii_lowercase();
    let Some(caps) = caps_for(cfg, card_id) else {
        // Not detected yet: pass a named level through (a rejection comes back
        // as `effort_rejected` and is retried at the model's default).
        return if wanted == "default" {
            String::new()
        } else {
            wanted
        };
    };
    if !caps.has_control() {
        return String::new();
    }
    if (wanted == ladder::OFF || wanted == "none") && caps.can_disable {
        return ladder::OFF.to_string();
    }
    if caps.levels.contains(&wanted) {
        return wanted;
    }
    if let Some(level) = nearest(&caps.levels, &wanted) {
        return level;
    }
    ladder::default_level(&caps.levels)
        .or_else(|| caps.can_disable.then(|| ladder::OFF.to_string()))
        .unwrap_or_default()
}

/// The offered level closest to `wanted` by the known ranks.
fn nearest(levels: &[String], wanted: &str) -> Option<String> {
    const ORDER: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];
    let target = ORDER.iter().position(|l| *l == wanted)? as i64;
    levels
        .iter()
        .filter_map(|l| ORDER.iter().position(|o| o == l).map(|i| (i as i64, l)))
        .min_by_key(|(i, _)| ((i - target).abs(), *i))
        .map(|(_, l)| l.clone())
}

// ------------------------------------------------------------- detection

/// Make sure a card has a ladder: detect now when it has none, or in the
/// background when the one it has is stale.
pub async fn ensure_caps(app: &AppHandle, card_id: &str) {
    let (missing, stale) = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        match caps_for(&cfg, card_id) {
            None => (card_model(&cfg, card_id).is_some(), false),
            Some(c) => (
                false,
                c.stale
                    || c.format < ladder::CAPS_FORMAT
                    || now_unix() - c.detected_at > STALE_AFTER_SECS,
            ),
        }
    };
    if missing {
        detect_card(app, card_id).await;
    } else if stale {
        spawn_detect(app, card_id);
    }
}

/// Detect one card's ladder and store it; whether it changed. A detection
/// that learns nothing keeps what the card had. One at a time per card.
pub async fn detect_card(app: &AppHandle, card_id: &str) -> bool {
    let claimed = DETECTING
        .lock()
        .unwrap()
        .get_or_insert_with(HashSet::new)
        .insert(card_id.to_string());
    if !claimed {
        return false;
    }
    let card = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        cfg.providers.iter().find(|p| p.id == card_id).map(|p| {
            let base_url = with_scheme(&p.base_url);
            CardSnapshot {
                id: p.id.clone(),
                provider_type: detection_type(&p.provider_type, &base_url),
                base_url,
                model: p.models.first().cloned().unwrap_or_default(),
            }
        })
    };
    let changed = match card {
        Some(card) => run_detection(app, &card).await,
        None => false,
    };
    if let Some(set) = DETECTING.lock().unwrap().as_mut() {
        set.remove(card_id);
    }
    let _ = app.emit(
        "provider://effort-detected",
        json!({ "provider_id": card_id, "changed": changed }),
    );
    changed
}

async fn run_detection(app: &AppHandle, card: &CardSnapshot) -> bool {
    let catalog = {
        let state = app.state::<AppState>();
        crate::openrouter::catalog::ensure_catalog_fresh(&state).await;
        let guard = state.openrouter_catalog.lock().unwrap();
        guard
            .as_ref()
            .map(|c| c.entries.clone())
            .unwrap_or_default()
    };
    let api_key = crate::config::providers::get_secret_async(&card.id).await;
    let mut detection = detect::detect(card, &catalog, api_key.as_deref()).await;
    if detection == Detection::Unknown
        && matches!(card.provider_type.as_str(), "custom_openai" | "ollama")
    {
        // Bacon's addition: a model served under a local file name is looked
        // up on HuggingFace by its name.
        if let Some(c) = hf_search::detect_by_name(&card.model).await {
            detection = Detection::Found(c);
        }
    }
    let found = match detection {
        Detection::Found(c) => c,
        Detection::Unknown => {
            tracing::info!(
                card = card.id,
                model = card.model,
                "reasoning levels not detected"
            );
            let state = app.state::<AppState>();
            let mut cfg = state.config.lock().unwrap();
            if let Some(c) = cfg.effort_caps.get_mut(&effort_key(&card.id, &card.model)) {
                if c.stale {
                    c.stale = false;
                    let _ = crate::config::save(&cfg);
                }
            }
            return false;
        }
    };
    tracing::info!(
        card = card.id,
        model = card.model,
        levels = ?found.levels,
        can_disable = found.can_disable,
        source = ?found.source,
        "detected reasoning levels"
    );
    let (changed, resync) = {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap();
        let key = effort_key(&card.id, &card.model);
        let prev = cfg.effort_caps.get(&key).cloned();
        let changed = prev.as_ref().map_or(true, |p| {
            p.levels != found.levels || p.can_disable != found.can_disable
        });
        let resync =
            prev.as_ref().and_then(|p| p.anthropic_thinking.clone()) != found.anthropic_thinking;
        cfg.effort_caps.insert(key, found);
        if let Err(e) = crate::config::save(&cfg) {
            tracing::warn!("failed to persist detected reasoning levels: {e}");
        }
        (changed, resync)
    };
    // The Anthropic wire mode rides on the provider row (`provider_body`).
    if resync {
        // Boxed: provider sync starts detections in turn, and a future that
        // (indirectly) contains itself needs a named, `Send` type.
        let app = app.clone();
        let sync: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> =
            Box::pin(async move {
                if let Err(e) = crate::bigtiny::providers::sync_all_providers(&app).await {
                    tracing::warn!("could not re-sync providers after effort detection: {e}");
                }
            });
        tauri::async_runtime::spawn(sync);
    }
    changed
}

pub fn spawn_detect(app: &AppHandle, card_id: &str) {
    let app = app.clone();
    let card_id = card_id.to_string();
    tauri::async_runtime::spawn(async move {
        detect_card(&app, &card_id).await;
    });
}

/// How a card is looked up. An `openai` card that does not point at OpenAI
/// is a self-hosted OpenAI-compatible server (llama.cpp, vLLM…): its levels
/// come from the server's chat template, as for `custom_openai` — the hosted
/// path would only consult OpenAI's catalog and find nothing.
fn detection_type(provider_type: &str, base_url: &str) -> String {
    if provider_type == "openai" && !base_url.to_ascii_lowercase().contains("api.openai.com") {
        "custom_openai".to_string()
    } else {
        provider_type.to_string()
    }
}

/// Cards may be saved without a scheme (`host:8081/v1`); the engine assumes
/// http, and so does detection.
fn with_scheme(base_url: &str) -> String {
    let trimmed = base_url.trim();
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    }
}

/// Detect every card (or only those without a ladder), one after another.
pub async fn detect_all(app: &AppHandle, only_missing: bool) {
    let ids: Vec<String> = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        cfg.providers
            .iter()
            .filter(|p| !only_missing || caps_for(&cfg, &p.id).is_none())
            .map(|p| p.id.clone())
            .collect()
    };
    for id in ids {
        detect_card(app, &id).await;
    }
}

/// [`detect_all`] for cards without a ladder, in the background. A plain fn
/// returning nothing, so provider sync (which calls it) and detection (which
/// may re-sync providers) do not form one recursive future type.
pub fn spawn_detect_missing(app: &AppHandle) {
    let app = app.clone();
    let task: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> =
        Box::pin(async move { detect_all(&app, true).await });
    tauri::async_runtime::spawn(task);
}

/// A model refused the level it was sent: its ladder is re-detected.
pub fn on_effort_rejected(app: &AppHandle, card_id: &str) {
    {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap();
        if let Some(model) = card_model(&cfg, card_id) {
            if let Some(c) = cfg.effort_caps.get_mut(&effort_key(card_id, &model)) {
                c.stale = true;
                let _ = crate::config::save(&cfg);
            }
        }
    }
    spawn_detect(app, card_id);
}

/// The Anthropic wire mode to put on a card's engine row, if detected.
pub fn anthropic_thinking_for(
    cfg: &Config,
    profile: &crate::config::providers::ProviderProfile,
) -> Option<String> {
    if profile.provider_type != "anthropic" {
        return None;
    }
    caps_for(cfg, &profile.id).and_then(|c| c.anthropic_thinking.clone())
}

// --------------------------------------------------------------- Settings

#[derive(Debug, Clone, Serialize)]
pub struct EffortOption {
    pub value: String,
    pub name: String,
    /// Level i of the ladder (lowest first) is i; Off is 0.
    pub stars: u8,
}

/// What Settings shows for one card's reasoning control.
#[derive(Debug, Clone, Serialize)]
pub struct CardEffort {
    /// Empty when the model has no control (or none was detected).
    pub options: Vec<EffortOption>,
    /// The level used when no particular one is chosen.
    pub default_value: Option<String>,
    /// "OpenRouter", "the provider", … ; None when not detected.
    pub source_label: Option<String>,
    pub detected: bool,
}

pub fn card_effort(cfg: &Config, card_id: &str) -> CardEffort {
    let Some(caps) = caps_for(cfg, card_id) else {
        return CardEffort {
            options: Vec::new(),
            default_value: None,
            source_label: None,
            detected: false,
        };
    };
    CardEffort {
        options: ladder::options(caps)
            .into_iter()
            .map(|o| EffortOption {
                value: o.value,
                name: o.name,
                stars: o.stars,
            })
            .collect(),
        default_value: ladder::default_level(&caps.levels),
        source_label: Some(caps.source.label().to_string()),
        detected: true,
    }
}

/// The reasoning levels a card's model offers (detected first if need be).
#[tauri::command]
pub async fn card_effort_options(app: AppHandle, card_id: String) -> Result<CardEffort, String> {
    ensure_caps(&app, &card_id).await;
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap();
    Ok(card_effort(&cfg, &card_id))
}

/// Look a card's levels up again (Settings → AI models).
#[tauri::command]
pub async fn redetect_effort(app: AppHandle, card_id: String) -> Result<CardEffort, String> {
    detect_card(&app, &card_id).await;
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap();
    Ok(card_effort(&cfg, &card_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::providers::ProviderProfile;
    use ladder::EffortSource;

    fn cfg_with(levels: &[&str], can_disable: bool) -> Config {
        let mut cfg = Config::default();
        cfg.providers.push(ProviderProfile {
            id: "c1".into(),
            name: "Card".into(),
            provider_type: "openrouter".into(),
            models: vec!["m".into()],
            ..ProviderProfile::default()
        });
        cfg.effort_caps.insert(
            effort_key("c1", "m"),
            EffortCaps {
                levels: levels.iter().map(|s| s.to_string()).collect(),
                can_disable,
                anthropic_thinking: None,
                source: EffortSource::OpenRouter,
                detected_at: 0,
                stale: false,
                format: ladder::CAPS_FORMAT,
            },
        );
        cfg
    }

    #[test]
    fn a_level_is_checked_against_the_cards_own_ladder() {
        let cfg = cfg_with(&["low", "medium", "high"], true);
        assert_eq!(level_for(&cfg, "c1", "high"), "high");
        assert_eq!(level_for(&cfg, "c1", "off"), "off");
        // Not offered: the nearest level it does take.
        assert_eq!(level_for(&cfg, "c1", "max"), "high");
        assert_eq!(level_for(&cfg, "c1", "minimal"), "low");
        // No choice: the ladder's default.
        assert_eq!(level_for(&cfg, "c1", ""), "medium");
    }

    #[test]
    fn a_model_without_control_gets_its_own_default() {
        let cfg = cfg_with(&[], false);
        assert_eq!(level_for(&cfg, "c1", "high"), "");
        let off_only = cfg_with(&["high", "xhigh"], false);
        assert_eq!(level_for(&off_only, "c1", "off"), "high");
    }

    #[test]
    fn a_self_hosted_openai_card_is_looked_up_like_one() {
        assert_eq!(
            detection_type("openai", &with_scheme("100.82.113.84:8081/v1")),
            "custom_openai"
        );
        assert_eq!(
            with_scheme("100.82.113.84:8081/v1"),
            "http://100.82.113.84:8081/v1"
        );
        assert_eq!(
            detection_type("openai", "https://api.openai.com/v1"),
            "openai"
        );
        assert_eq!(
            detection_type("openrouter", "https://openrouter.ai/api/v1"),
            "openrouter"
        );
    }

    #[test]
    fn an_undetected_card_passes_the_level_through() {
        let mut cfg = Config::default();
        cfg.providers.push(ProviderProfile {
            id: "c2".into(),
            models: vec!["x".into()],
            ..ProviderProfile::default()
        });
        assert_eq!(level_for(&cfg, "c2", "low"), "low");
        assert_eq!(level_for(&cfg, "c2", ""), "");
    }
}
