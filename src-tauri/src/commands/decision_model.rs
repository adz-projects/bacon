//! Settings → Helper models → Decision model.
//!
//! The settings themselves (on/off, dialect, endpoint, model) are ordinary
//! config, saved through `patch_config`. Only the API key of a hosted endpoint
//! is a secret: it lives in the secret store, never in `config.json`. Testing
//! an endpoint asks it one harmless question directly, so it measures the same
//! path filing will use.

use crate::config::providers::{delete_secret, get_secret_async, set_secret_async};
use crate::decider::{Decider, ProbeResult};

/// Secret-store id of the decision model's API key.
pub const DECISION_MODEL_KEY: &str = "decision-model";

/// Whether a key is stored, so the form can say "key set" without revealing it.
#[tauri::command]
pub async fn get_decision_model_key_set() -> bool {
    get_secret_async(DECISION_MODEL_KEY).await.is_some()
}

/// `Some(key)` stores it, `Some("")` clears it, `None` leaves it as it is.
#[tauri::command]
pub async fn set_decision_model_key(api_key: Option<String>) -> Result<(), String> {
    match api_key {
        Some(k) if !k.trim().is_empty() => set_secret_async(DECISION_MODEL_KEY, k.trim())
            .await
            .map_err(|e| {
                tracing::warn!("could not store the decision-model key: {e}");
                "Could not store the key securely.".to_string()
            }),
        Some(_) => {
            delete_secret(DECISION_MODEL_KEY);
            Ok(())
        }
        None => Ok(()),
    }
}

/// Try an endpoint without saving it. `api_key` of `None` uses the stored key.
#[tauri::command]
pub async fn test_decision_model(
    dialect: String,
    url: String,
    api_key: Option<String>,
    model: Option<String>,
) -> Result<ProbeResult, String> {
    let key = match api_key {
        Some(k) if !k.trim().is_empty() => Some(k),
        _ => get_secret_async(DECISION_MODEL_KEY).await,
    };
    let Some(decider) = Decider::new(&dialect, &url, key, model) else {
        return Ok(ProbeResult {
            ok: false,
            rtt_ms: None,
            error: Some("Enter an endpoint address first.".to_string()),
        });
    };
    Ok(decider.probe().await)
}
