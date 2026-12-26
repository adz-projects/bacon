//! Keep the daemon's provider registry in step with Bacon's providers. One
//! engine row per provider; its `config.model` is only a default (every Bacon
//! turn pins its own model on its session). A deleted provider's row is
//! removed with its key; the app default (the Ask model) is set per-app via
//! `PATCH /api/apps/me` — never by touching another app's rows.

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::bigtiny::client::ensure_client;
use crate::config::providers::{get_secret_checked, ProviderProfile};
use crate::state::AppState;

/// Map a card onto BigTiny's `(provider_type, base_url)` pair. The engine's
/// OpenAI-compatible client appends `/v1/chat/completions` itself, so a base
/// URL already ending in `/v1` must be stripped.
pub(crate) fn bigtiny_provider_target(profile: &ProviderProfile) -> (String, String) {
    if profile.provider_type == "anthropic" {
        return ("anthropic".to_string(), normalize_scheme(&profile.base_url));
    }
    let base = normalize_scheme(&profile.base_url);
    let base = base.trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    ("openai_compat".to_string(), base.to_string())
}

/// Prepend `http://` to a scheme-less base URL: the daemon gets one URL and
/// cannot fan out https-then-http the way Bacon's own probe does.
fn normalize_scheme(base_url: &str) -> String {
    let trimmed = base_url.trim();
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    }
}

/// The model a provider's row names: the first model a use runs on there,
/// else its first switched-on model.
fn row_model(cfg: &crate::config::Config, profile: &ProviderProfile) -> Option<String> {
    crate::effort::models_in_use(cfg)
        .into_iter()
        .find(|m| m.provider_id == profile.id)
        .map(|m| m.model)
        .or_else(|| profile.enabled_models().next().cloned())
}

/// The context window the engine is told for a provider's row. It sizes a
/// chat's history from this whichever of the provider's models answers.
pub(crate) fn row_window(cfg: &crate::config::Config, profile: &ProviderProfile) -> Option<u32> {
    crate::context_window::window_for(cfg, profile, &row_model(cfg, profile)?)
}

/// A provider row's model, whether it reads images, its Anthropic thinking
/// mode and its context window.
type RowInfo = (Option<String>, bool, Option<String>, Option<u32>);

pub async fn sync_all_providers(app: &AppHandle) -> Result<(), String> {
    let catalog = crate::ai_models::cached_catalog(app);
    let (profiles, default, row_info) = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        // Per provider: its row model, whether any switched-on model reads
        // images, (Anthropic) the row model's thinking mode, and the row
        // model's context window (set or discovered).
        let info: Vec<RowInfo> = cfg
            .providers
            .iter()
            .map(|p| {
                let model = row_model(&cfg, p);
                let vision = p
                    .enabled_models()
                    .any(|m| crate::ai_models::describe(p, m, &catalog).vision);
                let thinking = model
                    .as_deref()
                    .and_then(|m| crate::effort::anthropic_thinking_for(&cfg, p, m));
                let window = row_window(&cfg, p);
                (model, vision, thinking, window)
            })
            .collect();
        let default = AppDefault {
            provider_id: cfg.active_provider_id.clone(),
            model: cfg
                .ai_defaults
                .ask
                .model
                .as_ref()
                .filter(|m| Some(&m.provider_id) == cfg.active_provider_id.as_ref())
                .map(|m| m.model.clone()),
        };
        (cfg.providers.clone(), default, info)
    };
    // Keys are read in parallel (each is a blocking Credential Manager
    // round-trip). A read that FAILED is not "no key": that card's PATCH
    // leaves the engine's stored key alone instead of clearing it.
    let keys =
        futures_util::future::join_all(profiles.iter().map(|p| get_secret_checked(&p.id))).await;
    let mut cards = Vec::with_capacity(profiles.len());
    for (rank, ((profile, key), (model, vision, thinking, window))) in
        profiles.iter().zip(keys).zip(row_info).enumerate()
    {
        let mut card = match key {
            Ok(api_key) => provider_body(profile, model.as_deref(), vision, api_key),
            Err(e) => {
                tracing::warn!("could not read the key for provider {}: {e}", profile.id);
                let mut card = provider_body(profile, model.as_deref(), vision, None);
                card.key_known = false;
                card
            }
        };
        // The engine's own tie-breaker (when nothing pins a provider): list
        // order, lower preferred.
        card.priority = rank as i64 + 1;
        card.config["anthropic_thinking"] = json!(thinking);
        // The user's Context length, else the discovered window: the engine
        // sizes compaction and a self-hosted model's reply cap from it.
        card.config["context_length"] = json!(window);
        cards.push(card);
    }
    let client = ensure_client(app)?;
    super::failover::forget_effort_rejections();
    let result = sync_cards(&client, &cards, &default).await;
    apply_summary_model(app, &client).await;
    // A newly chosen model gets its reasoning levels and its context window
    // looked up.
    crate::effort::spawn_detect_missing(app);
    crate::context_window::spawn_detect_missing(app);
    result
}

/// Tell the engine which model summarizes this app's long chats. It is this
/// app's own setting; without one the engine keeps its usual order. The engine
/// falls back to that order when the model does not answer, so a failure here
/// or there never stops a chat.
async fn apply_summary_model(app: &AppHandle, client: &super::client::BigTinyClient) {
    const ROUTE: &str = "/api/apps/me/summarizer-model";
    let chosen = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .summary_model
        .clone();
    let applied = match chosen {
        Some(m) => client.put_json(ROUTE, &summary_body(&m)).await,
        None => client.delete(ROUTE).await,
    };
    if let Err(e) = applied {
        tracing::warn!("could not set the summarizing model: {e}");
    }
}

fn summary_body(model: &crate::config::ModelRef) -> Value {
    json!({ "kind": "provider", "provider_id": model.provider_id, "model": model.model })
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProviderCard {
    pub id: String,
    pub name: String,
    pub provider_type: String,
    pub base_url: String,
    pub config: Value,
    pub api_key: Option<String>,
    /// False when the key could not be read: the engine's stored key is then
    /// left untouched rather than cleared.
    pub key_known: bool,
    /// List position, 1 = first. The engine's `fallback_priority`.
    pub priority: i64,
}

/// Bacon's app default in the engine: the Ask model.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct AppDefault {
    pub provider_id: Option<String>,
    pub model: Option<String>,
}

/// Every optional setting is present, `null` when unset: the daemon merges
/// `config` key by key, so an omitted key would leave a stale value behind.
pub(crate) fn provider_body(
    profile: &ProviderProfile,
    model: Option<&str>,
    vision: bool,
    api_key: Option<String>,
) -> ProviderCard {
    let (provider_type, base_url) = bigtiny_provider_target(profile);
    let config = json!({
        "model": model,
        // The wire `provider_type` column is DB-constrained to
        // openai_compat|anthropic; the granular dialect rides in the blob.
        "provider_dialect": profile.provider_type,
        "temperature": profile.temperature,
        "top_p": profile.top_p,
        "top_k": profile.top_k,
        "min_p": profile.min_p,
        "presence_penalty": profile.presence_penalty,
        "frequency_penalty": profile.frequency_penalty,
        "max_tokens": profile.max_tokens,
        "context_length": profile.context_length,
        "parallel_slots": profile.parallel_slots,
        "supports_tools": profile.tools_supported(),
        // `false` is what stops the engine sending pictures to a model that
        // cannot take them. Its older name, `supports_vision`, did nothing;
        // null clears it from rows written before.
        "vision": vision,
        "supports_vision": Value::Null,
        "hosted": crate::config::providers::is_hosted_endpoint(&base_url),
    });
    ProviderCard {
        id: profile.id.clone(),
        name: profile.name.clone(),
        provider_type,
        base_url,
        config,
        api_key,
        key_known: true,
        priority: 1,
    }
}

pub(crate) async fn sync_cards(
    client: &super::client::BigTinyClient,
    cards: &[ProviderCard],
    default: &AppDefault,
) -> Result<(), String> {
    let (rows, result) = upsert_rows(client, cards).await?;
    for stale in stale_rows(&rows, cards) {
        if let Err(e) = client.delete(&format!("/api/providers/{stale}")).await {
            tracing::warn!("could not remove provider {stale} from the engine: {e}");
        }
    }
    if let Some(id) = default
        .provider_id
        .as_deref()
        .filter(|id| cards.iter().any(|c| c.id == *id))
    {
        set_app_default(client, id, default.model.as_deref()).await;
    }
    result
}

async fn upsert_rows(
    client: &super::client::BigTinyClient,
    cards: &[ProviderCard],
) -> Result<(Vec<Value>, Result<(), String>), String> {
    let existing = client.get_json("/api/providers").await?;
    let rows: Vec<Value> = existing
        .get("providers")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default();
    let row_of = |id: &str| rows.iter().find(|r| r["id"].as_str() == Some(id));

    // Each card is its own row: they are synced side by side.
    let results = futures_util::future::join_all(cards.iter().map(|card| async move {
        let result = match row_of(&card.id) {
            // The wire type cannot be changed in place; replace the row.
            Some(row) if row["provider_type"].as_str() != Some(card.provider_type.as_str()) => {
                match client.delete(&format!("/api/providers/{}", card.id)).await {
                    Ok(_) => create_row(client, card).await,
                    Err(e) => Err(e),
                }
            }
            Some(_) => {
                let mut body = json!({
                    "name": card.name,
                    "base_url": card.base_url,
                    "config": card.config,
                    "fallback_priority": card.priority,
                });
                // Explicit null when there is confirmed to be no key; omitted
                // (leave the stored one alone) when the key could not be read.
                if card.key_known {
                    body["api_key"] = json!(card.api_key);
                }
                client
                    .patch_json(&format!("/api/providers/{}", card.id), &body)
                    .await
                    .map(|_| ())
            }
            None => create_row(client, card).await,
        };
        if let Err(e) = &result {
            tracing::warn!("could not sync provider {} to the engine: {e}", card.id);
        }
        result
    }))
    .await;
    let first_error = results.into_iter().find_map(Result::err);
    Ok((rows, first_error.map_or(Ok(()), Err)))
}

async fn create_row(
    client: &super::client::BigTinyClient,
    card: &ProviderCard,
) -> Result<(), String> {
    let mut body = json!({
        "id": card.id,
        "name": card.name,
        "provider_type": card.provider_type,
        "base_url": card.base_url,
        "fallback_priority": card.priority,
        "config": card.config,
    });
    if let Some(key) = &card.api_key {
        body["api_key"] = Value::String(key.clone());
    }
    client.post_json("/api/providers", &body).await.map(|_| ())
}

/// Only Bacon's own rows that no card accounts for — never another app's,
/// never a shared one.
fn stale_rows(rows: &[Value], cards: &[ProviderCard]) -> Vec<String> {
    rows.iter()
        .filter(|r| r["app_id"].as_str() == Some(crate::lifecycle::bigtiny_app_key::APP_ID))
        .filter_map(|r| r["id"].as_str())
        .filter(|id| !cards.iter().any(|c| c.id == *id))
        .map(str::to_string)
        .collect()
}

async fn set_app_default(
    client: &super::client::BigTinyClient,
    active_id: &str,
    model: Option<&str>,
) {
    if let Err(e) = client
        .patch_json(
            "/api/apps/me",
            &json!({ "default_provider_id": active_id, "default_model": model }),
        )
        .await
    {
        tracing::warn!("could not set Bacon's default provider to {active_id}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(provider_type: &str, base_url: &str) -> ProviderProfile {
        ProviderProfile {
            id: "p1".into(),
            name: "Test".into(),
            provider_type: provider_type.into(),
            base_url: base_url.into(),
            ..Default::default()
        }
    }

    #[test]
    fn every_optional_setting_is_sent_even_when_unset() {
        let mut p = profile("openrouter", "https://openrouter.ai/api/v1");
        p.models = vec!["a/b".into()];
        let card = provider_body(&p, Some("a/b"), false, None);
        let config = card.config.as_object().unwrap();
        for key in [
            "temperature",
            "top_p",
            "top_k",
            "min_p",
            "presence_penalty",
            "frequency_penalty",
            "max_tokens",
            "context_length",
            "parallel_slots",
        ] {
            assert!(config.contains_key(key), "{key} must be sent");
            assert!(config[key].is_null(), "{key} is unset");
        }
        assert_eq!(config["model"], "a/b");
        assert_eq!(config["supports_tools"], true);
        p.supports_tools = Some(false);
        assert_eq!(
            provider_body(&p, None, false, None).config["supports_tools"],
            false
        );
    }

    #[test]
    fn stale_rows_are_bacons_rows_without_a_card() {
        let rows = vec![
            json!({"id": "keep", "app_id": "bacon"}),
            json!({"id": "gone", "app_id": "bacon"}),
            json!({"id": "theirs", "app_id": "kitty"}),
            json!({"id": "shared", "app_id": null}),
        ];
        let cards = vec![provider_body(
            &ProviderProfile {
                id: "keep".into(),
                ..profile("anthropic", "x")
            },
            None,
            false,
            None,
        )];
        assert_eq!(stale_rows(&rows, &cards), ["gone"]);
    }

    #[tokio::test]
    async fn sync_brings_the_engine_in_line_with_the_cards() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("GET", "/api/providers")
            .with_body(
                json!({"providers": [
                    {"id": "old", "provider_type": "openai_compat", "app_id": "bacon"},
                    {"id": "edited", "provider_type": "openai_compat", "app_id": "bacon"},
                ]})
                .to_string(),
            )
            .create_async()
            .await;
        let patched = server
            .mock("PATCH", "/api/providers/edited")
            .match_body(mockito::Matcher::PartialJson(
                json!({"name": "Edited", "api_key": null}),
            ))
            .with_body("{}")
            .create_async()
            .await;
        let created = server
            .mock("POST", "/api/providers")
            .match_body(mockito::Matcher::PartialJson(
                json!({"id": "new", "api_key": "sk"}),
            ))
            .with_body(r#"{"id":"new"}"#)
            .create_async()
            .await;
        let removed = server
            .mock("DELETE", "/api/providers/old")
            .with_body("{}")
            .create_async()
            .await;
        let default = server
            .mock("PATCH", "/api/apps/me")
            .match_body(mockito::Matcher::Json(
                json!({"default_provider_id": "new", "default_model": "m"}),
            ))
            .with_body("{}")
            .create_async()
            .await;

        let edited = ProviderProfile {
            id: "edited".into(),
            name: "Edited".into(),
            ..profile("openrouter", "https://x")
        };
        let new = ProviderProfile {
            id: "new".into(),
            ..profile("custom_openai", "http://box:1")
        };
        let cards = vec![
            provider_body(&edited, None, false, None),
            provider_body(&new, Some("m"), false, Some("sk".into())),
        ];
        let client = crate::bigtiny::client::BigTinyClient::new(server.url(), None);
        let app_default = AppDefault {
            provider_id: Some("new".into()),
            model: Some("m".into()),
        };
        sync_cards(&client, &cards, &app_default).await.unwrap();

        patched.assert_async().await;
        created.assert_async().await;
        removed.assert_async().await;
        default.assert_async().await;
    }

    #[test]
    fn anthropic_maps_to_native_provider() {
        let (t, url) = bigtiny_provider_target(&profile("anthropic", "https://api.anthropic.com"));
        assert_eq!(t, "anthropic");
        assert_eq!(url, "https://api.anthropic.com");
    }

    #[test]
    fn openrouter_strips_trailing_v1() {
        let (t, url) =
            bigtiny_provider_target(&profile("openrouter", "https://openrouter.ai/api/v1"));
        assert_eq!(t, "openai_compat");
        assert_eq!(url, "https://openrouter.ai/api");
    }

    #[test]
    fn scheme_less_base_url_gets_http_prepended() {
        let (t, url) = bigtiny_provider_target(&profile("custom_openai", "192.168.1.199:8081"));
        assert_eq!(t, "openai_compat");
        assert_eq!(url, "http://192.168.1.199:8081");
    }
}
