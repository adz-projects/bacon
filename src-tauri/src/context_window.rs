//! Discovering and remembering each model's context window, so the engine
//! knows it (ported from Kitty's `bigtiny/context_window.rs` and the lookups
//! in its `commands/provider.rs`).
//!
//! The engine reads a provider row's `context_length` for its wrap-up valve
//! and compaction, and to size a self-hosted model's default reply cap (half
//! the window, at most 32k). Without it the daemon assumes 64k - on a 192k
//! llama-server that withdraws tools and compacts long before the window is
//! full, and Bacon's prompts (the whole note, the library passages, a
//! critique's guides) are large.
//!
//! Resolution order, highest first:
//!   1. The provider's own Context length (Settings → Providers): the user
//!      typed it, so it wins and discovery never overwrites it.
//!   2. The remembered value for this provider + model (`config.context_windows`).
//!   3. Live discovery, in the background after provider sync, for the models
//!      in use: a llama-server's `/props`, Ollama's `/api/show`, a
//!      self-hosted `/v1/models` listing, else the OpenRouter catalog.
//!   4. Nothing: the engine keeps its own default.

use tauri::{AppHandle, Manager};

use crate::config::providers::ProviderProfile;
use crate::config::Config;
use crate::state::AppState;

/// A plausible context window. Outside this range it is a misparse, not a
/// model: below 1k no chat is possible, and above 10M is past any shipping
/// model by an order of magnitude.
fn plausible(n: u32) -> Option<u32> {
    (1_024..=10_000_000).contains(&n).then_some(n)
}

fn key(provider_id: &str, model: &str) -> String {
    crate::effort::effort_key(provider_id, model)
}

/// The window to send for `model` on `profile`, if known.
pub fn window_for(cfg: &Config, profile: &ProviderProfile, model: &str) -> Option<u32> {
    profile
        .context_length
        .or_else(|| cfg.context_windows.get(&key(&profile.id, model)).copied())
}

/// A llama-server's `/props`. The window the server was started with (`n_ctx`,
/// top level on some builds, under `default_generation_settings` on others)
/// comes before `n_ctx_train`, which is only what the model was trained for:
/// a server built with a smaller `--ctx-size` cannot use the trained length.
fn from_props(json: &serde_json::Value) -> Option<u32> {
    [
        json.get("n_ctx"),
        json.get("default_generation_settings")
            .and_then(|d| d.get("n_ctx")),
        json.get("n_ctx_train"),
    ]
    .into_iter()
    .flatten()
    .find_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
}

/// An OpenAI-compatible `/v1/models` listing with a non-standard
/// `context_length` per entry (LM Studio and others).
fn from_models_list(json: &serde_json::Value, model: &str) -> Option<u32> {
    json.get("data")?.as_array()?.iter().find_map(|entry| {
        if entry.get("id").and_then(|v| v.as_str()) != Some(model) {
            return None;
        }
        entry
            .get("context_length")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok())
    })
}

/// Ollama's `/api/show`: `model_info` carries `<arch>.context_length`.
fn from_show(json: &serde_json::Value) -> Option<u32> {
    json.get("model_info")?
        .as_object()?
        .iter()
        .find(|(k, _)| k.ends_with(".context_length"))
        .and_then(|(_, v)| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
}

async fn get_json(url: String) -> Option<serde_json::Value> {
    let resp = crate::util::http_client()
        .get(url)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    resp.json().await.ok()
}

/// Live lookup for one provider + model. Best-effort throughout: an
/// undiscoverable window is not a failure, it just leaves the engine on its
/// default.
async fn discover(app: &AppHandle, profile: &ProviderProfile, model: &str) -> Option<u32> {
    if model.trim().is_empty() {
        return None;
    }
    // The server root, as the engine is given it (scheme added, `/v1` off).
    let (_, root) = crate::bigtiny::providers::bigtiny_provider_target(profile);
    let found = match profile.provider_type.as_str() {
        // The endpoint knows its own build: no catalog can stand in for a
        // self-hosted server's `--ctx-size`.
        "ollama" => {
            let resp = crate::util::http_client()
                .post(format!("{root}/api/show"))
                .json(&serde_json::json!({ "model": model }))
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
                .ok()?;
            from_show(&resp.json().await.ok()?)
        }
        "custom_openai" => match get_json(format!("{root}/props"))
            .await
            .and_then(|j| from_props(&j))
        {
            Some(n) => Some(n),
            None => get_json(format!("{root}/v1/models"))
                .await
                .and_then(|j| from_models_list(&j, model)),
        },
        // Hosted providers: the OpenRouter catalog Bacon already keeps.
        _ => {
            let catalog = crate::ai_models::catalog(app).await;
            crate::openrouter::catalog::match_in_catalog(model, &catalog)
                .and_then(|e| e.context_length)
        }
    };
    found.and_then(plausible)
}

/// The models in use whose window is neither set by the user nor remembered.
fn missing(cfg: &Config) -> Vec<(ProviderProfile, String)> {
    crate::effort::models_in_use(cfg)
        .into_iter()
        .filter_map(|m| {
            let profile = cfg.providers.iter().find(|p| p.id == m.provider_id)?;
            (window_for(cfg, profile, &m.model).is_none()).then(|| (profile.clone(), m.model))
        })
        .collect()
}

/// Look up the windows still missing, remember what was found, and sync the
/// providers again when anything new was learned (so the engine rows carry
/// it). Nothing new = no sync, so sync → detect → sync stops after one round.
async fn detect_missing(app: &AppHandle) {
    let todo = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        missing(&cfg)
    };
    let mut learned = false;
    for (profile, model) in todo {
        let Some(window) = discover(app, &profile, &model).await else {
            continue;
        };
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        let k = key(&profile.id, &model);
        if cfg.context_windows.get(&k) != Some(&window) {
            cfg.context_windows.insert(k, window);
            if let Err(e) = crate::config::save(&cfg) {
                tracing::warn!("could not save a discovered context window: {e}");
            }
            learned = true;
        }
    }
    if learned {
        if let Err(e) = crate::bigtiny::providers::sync_all_providers(app).await {
            tracing::warn!("could not send discovered context windows to the engine: {e}");
        }
    }
}

/// [`detect_missing`] in the background. A plain fn returning nothing, so
/// provider sync (which calls it) and detection (which may re-sync) do not
/// form one recursive future type.
pub fn spawn_detect_missing(app: &AppHandle) {
    let app = app.clone();
    let task: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> =
        Box::pin(async move { detect_missing(&app).await });
    tauri::async_runtime::spawn(task);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_servers_own_window_comes_before_the_trained_one() {
        // A llama-server started with --ctx-size 192000 on a 256k model.
        let props = json!({
            "n_ctx_train": 262144,
            "default_generation_settings": { "n_ctx": 192000 }
        });
        assert_eq!(from_props(&props), Some(192_000));
        assert_eq!(from_props(&json!({ "n_ctx": 32768 })), Some(32_768));
        assert_eq!(from_props(&json!({ "n_ctx_train": 8192 })), Some(8_192));
        assert_eq!(from_props(&json!({ "build_info": "b1" })), None);
    }

    #[test]
    fn listings_and_ollama_shapes_are_read() {
        let list = json!({ "data": [
            { "id": "other", "context_length": 4096 },
            { "id": "qwen", "context_length": 65536 }
        ]});
        assert_eq!(from_models_list(&list, "qwen"), Some(65_536));
        assert_eq!(from_models_list(&list, "missing"), None);
        let show = json!({ "model_info": {
            "general.architecture": "llama",
            "llama.context_length": 131072
        }});
        assert_eq!(from_show(&show), Some(131_072));
        assert_eq!(from_show(&json!({})), None);
    }

    #[test]
    fn implausible_windows_are_rejected() {
        assert_eq!(plausible(512), None);
        assert_eq!(plausible(20_000_000), None);
        assert_eq!(plausible(192_000), Some(192_000));
    }

    fn profile(id: &str, context_length: Option<u32>) -> ProviderProfile {
        ProviderProfile {
            id: id.into(),
            provider_type: "custom_openai".into(),
            base_url: "box:8081/v1".into(),
            models: vec!["qwen".into()],
            context_length,
            ..ProviderProfile::default()
        }
    }

    #[test]
    fn the_users_own_context_length_wins_and_nothing_is_looked_up_for_it() {
        let mut cfg = Config {
            providers: vec![profile("p", Some(50_000))],
            ..Config::default()
        };
        cfg.context_windows.insert(key("p", "qwen"), 192_000);
        assert_eq!(window_for(&cfg, &cfg.providers[0], "qwen"), Some(50_000));

        cfg.providers[0].context_length = None;
        assert_eq!(window_for(&cfg, &cfg.providers[0], "qwen"), Some(192_000));
        // The same model on another provider is another server.
        cfg.providers.push(profile("q", None));
        assert_eq!(window_for(&cfg, &cfg.providers[1], "qwen"), None);
    }

    #[test]
    fn only_models_in_use_without_a_window_are_looked_up() {
        let mut cfg = Config {
            providers: vec![profile("p", None)],
            ..Config::default()
        };
        let m = crate::config::ModelRef {
            provider_id: "p".into(),
            model: "qwen".into(),
        };
        cfg.ai_defaults.partner.model = Some(m);
        assert_eq!(missing(&cfg).len(), 1);
        cfg.context_windows.insert(key("p", "qwen"), 192_000);
        assert!(missing(&cfg).is_empty());
    }
}
