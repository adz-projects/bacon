//! Provider CRUD. Metadata in config, keys in the secret store, rows in the
//! engine — the three tiers stay in step through `sync_all_providers`.

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::ai_models::{self, defaults};
use crate::config::providers::{self, get_secret_checked, set_secret_async, ProviderProfile};
use crate::config::{self, Config, ModelUse};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct ProviderView {
    #[serde(flatten)]
    pub profile: ProviderProfile,
    pub network_tier: providers::NetworkTier,
    pub requires_key: bool,
    pub has_secret: bool,
}

async fn view(profile: &ProviderProfile) -> ProviderView {
    ProviderView {
        network_tier: profile.network_tier(),
        requires_key: profile.requires_key(),
        has_secret: get_secret_checked(&profile.id)
            .await
            .map(|s| s.is_some())
            .unwrap_or(false),
        profile: profile.clone(),
    }
}

#[tauri::command]
pub async fn list_providers(app: AppHandle) -> Result<Vec<ProviderView>, String> {
    let cfg = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut out = Vec::with_capacity(cfg.providers.len());
    for profile in &cfg.providers {
        out.push(view(profile).await);
    }
    Ok(out)
}

/// The settings after saving `profile`: switched-off models that are no
/// longer listed are forgotten, uses whose model went are cleared, and on the
/// very first provider every use gets a starting model.
fn with_provider(
    current: &Config,
    mut profile: ProviderProfile,
    picked: Option<defaults::Picked>,
) -> Config {
    let mut cfg = current.clone();
    profile
        .disabled_models
        .retain(|m| profile.models.contains(m));
    profile.vision_models.retain(|m| profile.models.contains(m));
    match cfg.providers.iter_mut().find(|p| p.id == profile.id) {
        Some(existing) => *existing = profile,
        None => cfg.providers.push(profile),
    }
    if let Some(picked) = picked.filter(|_| cfg.ai_defaults.none_chosen()) {
        for use_ in [ModelUse::Comments, ModelUse::Partner, ModelUse::Ask] {
            cfg.ai_defaults.get_mut(use_).model = picked.main.clone();
        }
        cfg.ai_defaults.organize.model = picked.organize;
    }
    cfg.drop_missing_models();
    cfg.refresh_app_default();
    cfg
}

/// `secret`: `None` keeps the stored key, `Some("")` clears it, `Some(key)`
/// replaces it. The key never touches config.json. A provider saved without a
/// model list has its models fetched first.
#[tauri::command]
pub async fn upsert_provider(
    app: AppHandle,
    mut profile: ProviderProfile,
    secret: Option<String>,
) -> Result<ProviderView, String> {
    if profile.name.trim().is_empty() {
        return Err("The provider needs a name".to_string());
    }
    if profile.base_url.trim().is_empty() {
        return Err("The provider needs a base URL".to_string());
    }
    if profile.id.is_empty() {
        profile.id = format!("prof_{}", chrono::Utc::now().timestamp_millis());
        profile.created_at = crate::db::now();
    }
    match secret.as_deref() {
        Some("") => providers::delete_secret_async(&profile.id).await,
        Some(key) => set_secret_async(&profile.id, key).await?,
        None => {}
    }
    if profile.models.is_empty() {
        let key = get_secret_checked(&profile.id).await?;
        profile.models =
            providers::discover_models(&profile.provider_type, &profile.base_url, key.as_deref())
                .await
                .map_err(|e| format!("Bacon could not list this provider's models: {e}"))?;
    }
    if profile.enabled_models().next().is_none() {
        return Err("Switch on at least one model".to_string());
    }

    // The first provider: pick each use's starting model from its models.
    let first = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ai_defaults
        .none_chosen();
    let picked = if first {
        let catalog = ai_models::catalog(&app).await;
        let models = ai_models::provider_models(&profile, &catalog, ai_models::now_unix());
        Some(defaults::pick(
            &profile.provider_type,
            &profile.base_url,
            &models,
            ai_models::now_unix(),
        ))
    } else {
        None
    };

    let state = app.state::<AppState>();
    let cfg = {
        let mut current = state.config.lock().unwrap_or_else(|e| e.into_inner());
        *current = with_provider(&current, profile.clone(), picked);
        current.clone()
    };
    config::save(&cfg)?;
    if let Err(e) = crate::bigtiny::providers::sync_all_providers(&app).await {
        tracing::warn!("provider sync after upsert: {e}");
    }
    Ok(view(&profile).await)
}

#[tauri::command]
pub async fn delete_provider(app: AppHandle, id: String) -> Result<(), String> {
    providers::delete_secret_async(&id).await;
    let state = app.state::<AppState>();
    let cfg = {
        let mut cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        let index = cfg
            .providers
            .iter()
            .position(|p| p.id == id)
            .ok_or("That provider does not exist")?;
        cfg.providers.remove(index);
        cfg.effort_caps
            .retain(|key, _| !key.starts_with(&format!("{id}\u{0}")));
        cfg.drop_missing_models();
        cfg.refresh_app_default();
        cfg.clone()
    };
    config::save(&cfg)?;
    crate::bigtiny::providers::sync_all_providers(&app).await
}

#[tauri::command]
pub async fn test_provider_connection(app: AppHandle, id: String) -> Result<String, String> {
    let profile = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.providers
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or("That provider does not exist")?
    };
    providers::test_connection(&profile).await
}

#[tauri::command]
pub async fn test_provider_draft(
    profile: ProviderProfile,
    secret: Option<String>,
) -> Result<String, String> {
    let key = match secret {
        Some(k) if !k.is_empty() => Some(k),
        _ => get_secret_checked(&profile.id).await?,
    };
    providers::test_connection_with_key(&profile, key.as_deref()).await
}

/// The models a provider lists (Settings → Providers → Fetch models). The
/// key typed into the form wins over the stored one.
#[tauri::command]
pub async fn discover_provider_models(
    provider_type: String,
    base_url: String,
    provider_id: Option<String>,
    secret: Option<String>,
) -> Result<Vec<String>, String> {
    let key = match (secret.filter(|s| !s.is_empty()), provider_id) {
        (Some(typed), _) => Some(typed),
        (None, Some(id)) => get_secret_checked(&id).await?,
        (None, None) => None,
    };
    providers::discover_models(&provider_type, &base_url, key.as_deref()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ModelRef;

    fn provider(id: &str, models: &[&str]) -> ProviderProfile {
        ProviderProfile {
            id: id.into(),
            name: id.into(),
            provider_type: "openrouter".into(),
            base_url: "x".into(),
            models: models.iter().map(|m| m.to_string()).collect(),
            ..ProviderProfile::default()
        }
    }

    fn picked(main: &str, organize: &str) -> defaults::Picked {
        defaults::Picked {
            main: Some(ModelRef::new("a", main)),
            organize: Some(ModelRef::new("a", organize)),
        }
    }

    #[test]
    fn the_first_provider_fills_every_use_and_no_fallback() {
        let cfg = with_provider(
            &Config::default(),
            provider("a", &["big", "small"]),
            Some(picked("big", "small")),
        );
        let ai = &cfg.ai_defaults;
        for m in [&ai.comments.model, &ai.partner.model, &ai.ask.model] {
            assert_eq!(m.as_ref(), Some(&ModelRef::new("a", "big")));
        }
        assert_eq!(ai.organize.model, Some(ModelRef::new("a", "small")));
        assert!(ai.ask.fallback.is_none());
        // Comments keep their low effort.
        assert_eq!(ai.comments.effort.as_deref(), Some("low"));
        assert_eq!(cfg.active_provider_id.as_deref(), Some("a"));
        assert!(!cfg.needs_default_provider);
    }

    #[test]
    fn a_later_provider_never_overrides_the_choices() {
        let cfg = with_provider(
            &Config::default(),
            provider("a", &["big", "small"]),
            Some(picked("big", "small")),
        );
        let next = with_provider(
            &cfg,
            provider("b", &["other"]),
            Some(defaults::Picked {
                main: Some(ModelRef::new("b", "other")),
                organize: None,
            }),
        );
        assert_eq!(next.ai_defaults.ask.model, Some(ModelRef::new("a", "big")));
    }

    #[test]
    fn switching_a_chosen_model_off_clears_that_use() {
        let cfg = with_provider(
            &Config::default(),
            provider("a", &["big", "small"]),
            Some(picked("big", "small")),
        );
        let mut edited = provider("a", &["big", "small"]);
        edited.disabled_models = vec!["small".into(), "unlisted".into()];
        let next = with_provider(&cfg, edited, None);
        assert!(next.ai_defaults.organize.model.is_none());
        assert_eq!(next.ai_defaults.ask.model, Some(ModelRef::new("a", "big")));
        // Marks for models no longer listed are not kept.
        assert_eq!(next.providers[0].disabled_models, ["small"]);
    }
}
