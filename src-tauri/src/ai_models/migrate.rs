//! Settings from before providers held many models: every provider card had
//! exactly one model, ranked. Cards with the same type, address and key
//! become one provider holding all their models; each use keeps the model it
//! had (`None` meant the first-ranked card), the second-ranked card becomes
//! the fallback of the conversation uses, and tagging and organizing starts
//! on the first card when it reads images. Runs once, at startup, before the
//! engine is attached.

use std::collections::HashMap;

use tauri::{AppHandle, Manager};

use crate::config::providers::ProviderProfile;
use crate::config::{Config, FallbackChoice, ModelRef, ModelUse, CONFIG_SCHEMA};
use crate::state::AppState;

/// What the merge changed outside the config.
#[derive(Debug, Default, PartialEq)]
pub struct Merged {
    /// Old card id → the provider and model it became.
    pub remap: Vec<(String, ModelRef)>,
    /// Cards folded into another: their stored keys go.
    pub removed: Vec<String>,
}

fn same_address(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches('/').to_ascii_lowercase();
    norm(a) == norm(b)
}

/// The name a merged provider takes: the service's own.
fn provider_label(card: &ProviderProfile) -> String {
    match card.provider_type.as_str() {
        "anthropic" => "Anthropic",
        "openai" if super::single_company("openai", &card.base_url) => "OpenAI",
        "openrouter" => "OpenRouter",
        "fireworks" => "Fireworks",
        "deepinfra" => "DeepInfra",
        "ollama" => "Ollama",
        _ => return card.name.clone(),
    }
    .to_string()
}

/// Merge the old cards. `secret(id)`: `Some(key)` when the key could be
/// read (`Some(None)` = no key), `None` when reading failed — such a card is
/// never merged with another (two different keys must not become one).
pub fn merge(cfg: &mut Config, secret: impl Fn(&str) -> Option<Option<String>>) -> Merged {
    let mut out = Merged::default();
    if cfg.schema >= CONFIG_SCHEMA {
        return out;
    }
    let old = std::mem::take(&mut cfg.providers);
    let mut providers: Vec<(ProviderProfile, Option<Option<String>>, usize)> = Vec::new();
    for card in &old {
        let key = secret(&card.id);
        let model = card.models.first().cloned();
        let into = providers.iter().position(|(p, k, _)| {
            key.is_some()
                && *k == key
                && p.provider_type == card.provider_type
                && same_address(&p.base_url, &card.base_url)
        });
        let at = match into {
            Some(at) => {
                out.removed.push(card.id.clone());
                providers[at].2 += 1;
                at
            }
            None => {
                let mut fresh = card.clone();
                fresh.models.clear();
                fresh.disabled_models.clear();
                providers.push((fresh, key, 1));
                providers.len() - 1
            }
        };
        let target = &mut providers[at].0;
        if let Some(model) = model {
            if !target.models.contains(&model) {
                target.models.push(model.clone());
            }
            if card.supports_vision && !target.vision_models.contains(&model) {
                target.vision_models.push(model.clone());
            }
            out.remap
                .push((card.id.clone(), ModelRef::new(&target.id, model)));
        }
    }
    cfg.providers = providers
        .into_iter()
        .map(|(mut p, _, cards)| {
            if cards > 1 {
                p.name = provider_label(&p);
            }
            p
        })
        .collect();

    let ref_of = |id: &str| {
        out.remap
            .iter()
            .find(|(old, _)| old == id)
            .map(|(_, r)| r.clone())
    };
    let first = old.first().and_then(|c| ref_of(&c.id));
    let second = old.get(1).and_then(|c| ref_of(&c.id));
    for use_ in [ModelUse::Comments, ModelUse::Partner, ModelUse::Ask] {
        let d = cfg.ai_defaults.get_mut(use_);
        d.model = match d.provider_id.take() {
            Some(id) => ref_of(&id).or_else(|| first.clone()),
            None => first.clone(),
        };
        d.fallback = second
            .clone()
            .filter(|s| Some(s) != d.model.as_ref())
            .or_else(|| first.clone().filter(|f| Some(f) != d.model.as_ref()))
            .map(|model| FallbackChoice {
                model,
                effort: None,
            });
    }
    let first_reads_images = old
        .first()
        .is_some_and(|c| c.supports_vision || c.provider_type == "anthropic");
    cfg.ai_defaults.organize.model = first.filter(|_| first_reads_images);

    // Detected reasoning ladders follow their card into its provider.
    for (old_id, r) in &out.remap {
        let from = crate::effort::effort_key(old_id, &r.model);
        if let Some(caps) = cfg.effort_caps.remove(&from) {
            cfg.effort_caps
                .entry(crate::effort::effort_key(&r.provider_id, &r.model))
                .or_insert(caps);
        }
    }
    cfg.schema = CONFIG_SCHEMA;
    cfg.refresh_app_default();
    cfg.drop_missing_models();
    out
}

/// Run the migration if the settings need it: read the keys, merge, save,
/// then drop the keys of folded cards and point partner chats at the
/// provider + model their card became.
pub async fn run(app: &AppHandle) {
    let ids: Vec<String> = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        if cfg.schema >= CONFIG_SCHEMA {
            return;
        }
        cfg.providers.iter().map(|p| p.id.clone()).collect()
    };
    let mut keys: HashMap<String, Option<Option<String>>> = HashMap::new();
    for id in ids {
        let key = crate::config::providers::get_secret_checked(&id).await.ok();
        keys.insert(id, key);
    }
    let (merged, cfg) = {
        let state = app.state::<AppState>();
        let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        let merged = merge(&mut cfg, |id| keys.get(id).cloned().flatten());
        (merged, cfg.clone())
    };
    if let Err(e) = crate::config::save(&cfg) {
        tracing::warn!("could not save the migrated provider settings: {e}");
        return;
    }
    tracing::info!(
        providers = cfg.providers.len(),
        folded = merged.removed.len(),
        "provider cards became providers"
    );
    for id in &merged.removed {
        crate::config::providers::delete_secret_async(id).await;
    }
    if let Some(pool) = app.state::<AppState>().db.get() {
        for (old, r) in &merged.remap {
            if let Err(e) = crate::db::partners::remap_provider(pool, old, r).await {
                tracing::warn!("could not move partner chats off card {old}: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, kind: &str, base: &str, model: &str) -> ProviderProfile {
        ProviderProfile {
            id: id.into(),
            name: format!("card {id}"),
            provider_type: kind.into(),
            base_url: base.into(),
            models: vec![model.into()],
            ..ProviderProfile::default()
        }
    }

    fn legacy(cards: Vec<ProviderProfile>) -> Config {
        Config {
            schema: 0,
            providers: cards,
            ..Config::default()
        }
    }

    #[test]
    fn cards_with_the_same_address_and_key_become_one_provider() {
        let mut cfg = legacy(vec![
            card("a", "openrouter", "https://openrouter.ai/api/v1", "x/one"),
            card(
                "b",
                "anthropic",
                "https://api.anthropic.com",
                "claude-sonnet-5",
            ),
            card("c", "openrouter", "https://openrouter.ai/api/v1/", "y/two"),
            // Same address, different key: stays apart.
            card("d", "openrouter", "https://openrouter.ai/api/v1", "z/three"),
        ]);
        let keys: HashMap<&str, Option<Option<String>>> = [
            ("a", Some(Some("k1".to_string()))),
            ("b", Some(Some("k2".to_string()))),
            ("c", Some(Some("k1".to_string()))),
            ("d", Some(Some("k9".to_string()))),
        ]
        .into();
        let merged = merge(&mut cfg, |id| keys.get(id).cloned().flatten());
        let ids: Vec<&str> = cfg.providers.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "d"]);
        assert_eq!(cfg.providers[0].models, ["x/one", "y/two"]);
        assert_eq!(cfg.providers[0].name, "OpenRouter");
        assert_eq!(cfg.providers[1].name, "card b");
        assert_eq!(merged.removed, ["c"]);
        assert!(merged
            .remap
            .contains(&("c".to_string(), ModelRef::new("a", "y/two"))));
        assert_eq!(cfg.schema, CONFIG_SCHEMA);
    }

    #[test]
    fn an_unreadable_key_is_never_merged() {
        let mut cfg = legacy(vec![
            card("a", "openai", "https://api.openai.com/v1", "m1"),
            card("b", "openai", "https://api.openai.com/v1", "m2"),
        ]);
        merge(&mut cfg, |id| (id == "a").then_some(None));
        assert_eq!(cfg.providers.len(), 2);
    }

    #[test]
    fn each_use_keeps_its_model_and_the_second_card_becomes_the_fallback() {
        let mut first = card("a", "anthropic", "https://api.anthropic.com", "sonnet");
        first.supports_vision = true;
        let mut cfg = legacy(vec![
            first,
            card("b", "openrouter", "https://openrouter.ai/api/v1", "x/one"),
            card("c", "openrouter", "https://openrouter.ai/api/v1", "y/two"),
        ]);
        cfg.ai_defaults.partner.provider_id = Some("c".into());
        cfg.effort_caps.insert(
            crate::effort::effort_key("c", "y/two"),
            crate::effort::EffortCaps {
                levels: vec!["low".into()],
                can_disable: false,
                anthropic_thinking: None,
                source: crate::effort::ladder::EffortSource::OpenRouter,
                detected_at: 0,
                stale: false,
                format: crate::effort::ladder::CAPS_FORMAT,
            },
        );
        let key = Some(Some("k".to_string()));
        merge(&mut cfg, |_| key.clone());

        let a = ModelRef::new("a", "sonnet");
        let b = ModelRef::new("b", "x/one");
        let c_now = ModelRef::new("b", "y/two");
        let ai = &cfg.ai_defaults;
        assert_eq!(ai.comments.model.as_ref(), Some(&a));
        assert_eq!(ai.comments.fallback.as_ref().map(|f| &f.model), Some(&b));
        assert_eq!(ai.partner.model.as_ref(), Some(&c_now));
        assert_eq!(ai.partner.fallback.as_ref().map(|f| &f.model), Some(&b));
        assert_eq!(ai.ask.model.as_ref(), Some(&a));
        assert_eq!(ai.organize.model.as_ref(), Some(&a));
        assert_eq!(cfg.providers[0].vision_models, ["sonnet"]);
        assert_eq!(cfg.active_provider_id.as_deref(), Some("a"));
        // The ladder moved with the card.
        assert!(cfg
            .effort_caps
            .contains_key(&crate::effort::effort_key("b", "y/two")));
    }

    #[test]
    fn a_lone_card_has_no_fallback_and_organizing_needs_images() {
        let mut cfg = legacy(vec![card("a", "openrouter", "x", "m")]);
        merge(&mut cfg, |_| Some(None));
        assert!(cfg.ai_defaults.ask.fallback.is_none());
        assert!(cfg.ai_defaults.organize.model.is_none());
        assert_eq!(cfg.ai_defaults.ask.model, Some(ModelRef::new("a", "m")));
    }

    #[test]
    fn current_settings_are_left_alone() {
        let mut cfg = Config::default();
        cfg.providers.push(card("a", "openrouter", "x", "m"));
        assert_eq!(merge(&mut cfg, |_| Some(None)), Merged::default());
        assert!(cfg.ai_defaults.ask.model.is_none());
    }
}
