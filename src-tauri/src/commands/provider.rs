//! Provider card CRUD. Metadata in config, keys in the secret store, rows in
//! the engine — the three tiers stay in step through `sync_all_providers`.

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::config::providers::{self, get_secret_checked, set_secret_async, ProviderProfile};
use crate::config::{self, Config};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct ProviderView {
    #[serde(flatten)]
    pub profile: ProviderProfile,
    pub network_tier: providers::NetworkTier,
    pub requires_key: bool,
    pub has_secret: bool,
    pub active: bool,
}

async fn views(cfg: &Config) -> Vec<ProviderView> {
    let mut out = Vec::with_capacity(cfg.providers.len());
    for profile in &cfg.providers {
        let has_secret = get_secret_checked(&profile.id)
            .await
            .map(|s| s.is_some())
            .unwrap_or(false);
        out.push(ProviderView {
            network_tier: profile.network_tier(),
            requires_key: profile.requires_key(),
            has_secret,
            active: cfg.active_provider_id.as_deref() == Some(profile.id.as_str()),
            profile: profile.clone(),
        });
    }
    out
}

#[tauri::command]
pub async fn list_providers(app: AppHandle) -> Result<Vec<ProviderView>, String> {
    let cfg = app.state::<AppState>().config.lock().unwrap().clone();
    Ok(views(&cfg).await)
}

/// `secret`: `None` keeps the stored key, `Some("")` clears it, `Some(key)`
/// replaces it. The key never touches config.json.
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

    let state = app.state::<AppState>();
    let cfg = {
        let mut cfg = state.config.lock().unwrap();
        match cfg.providers.iter_mut().find(|p| p.id == profile.id) {
            Some(existing) => *existing = profile.clone(),
            None => cfg.providers.push(profile.clone()),
        }
        cfg.clone()
    };
    config::save(&cfg)?;
    if let Err(e) = crate::bigtiny::providers::sync_all_providers(&app).await {
        tracing::warn!("provider sync after upsert: {e}");
    }
    Ok(ProviderView {
        network_tier: profile.network_tier(),
        requires_key: profile.requires_key(),
        has_secret: get_secret_checked(&profile.id)
            .await
            .map(|s| s.is_some())
            .unwrap_or(false),
        active: cfg.active_provider_id.as_deref() == Some(profile.id.as_str()),
        profile,
    })
}

#[tauri::command]
pub async fn duplicate_provider(app: AppHandle, id: String) -> Result<ProviderView, String> {
    let state = app.state::<AppState>();
    let source = {
        let cfg = state.config.lock().unwrap();
        cfg.providers
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or("That provider does not exist")?
    };
    let mut copy = source.clone();
    copy.id = format!("prof_{}", chrono::Utc::now().timestamp_millis());
    copy.name = format!("{} (copy)", source.name);
    copy.created_at = crate::db::now();
    let source_secret = get_secret_checked(&source.id).await?;
    if let Some(key) = source_secret.clone() {
        set_secret_async(&copy.id, &key).await?;
    }
    let cfg = {
        let mut cfg = state.config.lock().unwrap();
        cfg.providers.push(copy.clone());
        cfg.clone()
    };
    config::save(&cfg)?;
    let _ = crate::bigtiny::providers::sync_all_providers(&app).await;
    Ok(ProviderView {
        network_tier: copy.network_tier(),
        requires_key: copy.requires_key(),
        has_secret: source_secret.is_some(),
        active: false,
        profile: copy,
    })
}

#[tauri::command]
pub async fn delete_provider(app: AppHandle, id: String) -> Result<(), String> {
    providers::delete_secret_async(&id).await;
    let state = app.state::<AppState>();
    let cfg = {
        let mut cfg = state.config.lock().unwrap();
        let index = cfg
            .providers
            .iter()
            .position(|p| p.id == id)
            .ok_or("That provider does not exist")?;
        cfg.providers.remove(index);
        if cfg.active_provider_id.as_deref() == Some(id.as_str()) {
            // The default is the top-ranked card, so the next-ranked one takes over.
            cfg.active_provider_id = cfg.providers.first().map(|p| p.id.clone());
            cfg.needs_default_provider = cfg.active_provider_id.is_none();
        }
        cfg.clone()
    };
    config::save(&cfg)?;
    crate::bigtiny::providers::sync_all_providers(&app).await
}

/// Set the ranking: `ids` is the new order, first tried first. Every card must
/// appear exactly once. The first becomes the default provider.
#[tauri::command]
pub async fn reorder_providers(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    let state = app.state::<AppState>();
    let cfg = {
        let mut cfg = state.config.lock().unwrap();
        cfg.providers = ranked_by(cfg.providers.clone(), &ids)?;
        cfg.active_provider_id = cfg.providers.first().map(|p| p.id.clone());
        cfg.needs_default_provider = cfg.active_provider_id.is_none();
        cfg.clone()
    };
    config::save(&cfg)?;
    crate::bigtiny::providers::sync_all_providers(&app).await
}

/// `cards` arranged in the order of `ids`. Refuses a list that drops, repeats
/// or invents a card, so a stale view of the list can never lose one.
fn ranked_by(cards: Vec<ProviderProfile>, ids: &[String]) -> Result<Vec<ProviderProfile>, String> {
    const CHANGED: &str = "The provider list changed; reopen Providers and try again";
    let mut remaining = cards;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let at = remaining
            .iter()
            .position(|p| &p.id == id)
            .ok_or_else(|| CHANGED.to_string())?;
        out.push(remaining.remove(at));
    }
    if !remaining.is_empty() {
        return Err(CHANGED.to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str) -> ProviderProfile {
        ProviderProfile {
            id: id.into(),
            ..Default::default()
        }
    }

    fn ids(cards: &[ProviderProfile]) -> Vec<&str> {
        cards.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn the_new_order_is_applied() {
        let order = ["c", "a", "b"].map(String::from);
        let ranked = ranked_by(vec![card("a"), card("b"), card("c")], &order).unwrap();
        assert_eq!(ids(&ranked), ["c", "a", "b"]);
    }

    #[test]
    fn a_list_that_drops_repeats_or_invents_a_card_is_refused() {
        let cards = || vec![card("a"), card("b")];
        assert!(ranked_by(cards(), &["a".to_string()]).is_err());
        assert!(ranked_by(cards(), &["a", "a", "b"].map(String::from)).is_err());
        assert!(ranked_by(cards(), &["a", "zzz"].map(String::from)).is_err());
    }
}

#[tauri::command]
pub async fn set_default_provider(app: AppHandle, id: String) -> Result<(), String> {
    let profile = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
        cfg.providers
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or("That provider does not exist")?
    };
    providers::test_connection(&profile).await?;
    let state = app.state::<AppState>();
    let cfg = {
        let mut cfg = state.config.lock().unwrap();
        cfg.active_provider_id = Some(id);
        cfg.needs_default_provider = false;
        // The default is the top-ranked card.
        cfg.normalize_ranking();
        cfg.clone()
    };
    config::save(&cfg)?;
    crate::bigtiny::providers::sync_all_providers(&app).await
}

#[tauri::command]
pub async fn test_provider_connection(app: AppHandle, id: String) -> Result<String, String> {
    let profile = {
        let state = app.state::<AppState>();
        let cfg = state.config.lock().unwrap();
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

#[tauri::command]
pub async fn discover_provider_models(
    app: AppHandle,
    base_url: String,
    provider_id: Option<String>,
) -> Result<Vec<String>, String> {
    let key = match provider_id {
        Some(id) => get_secret_checked(&id).await?,
        None => None,
    };
    let _ = app;
    providers::discover_models(&base_url, key.as_deref()).await
}
