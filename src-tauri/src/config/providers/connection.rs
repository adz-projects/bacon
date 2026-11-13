//! Connection testing for provider cards: one cheap, authenticated probe per
//! provider dialect, with errors said in words a user can act on.

use std::time::Duration;

use crate::config::providers::{endpoint, get_secret_async, ProviderProfile};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn test_connection(profile: &ProviderProfile) -> Result<String, String> {
    let key = get_secret_async(&profile.id).await;
    test_connection_with_key(profile, key.as_deref()).await
}

pub async fn test_connection_with_key(
    profile: &ProviderProfile,
    key: Option<&str>,
) -> Result<String, String> {
    let http = crate::util::http_client();
    match profile.provider_type.as_str() {
        "ollama" => {
            let base = profile.base_url.trim().trim_end_matches('/');
            let base = if base.contains("://") {
                base.to_string()
            } else {
                format!("http://{base}")
            };
            let resp = http
                .get(format!("{base}/api/version"))
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .map_err(|e| endpoint::humanize(&e))?;
            if !resp.status().is_success() {
                return Err(format!("Ollama answered {}", resp.status()));
            }
            if let Some(model) = profile.models.first() {
                let tags = http
                    .get(format!("{base}/api/tags"))
                    .timeout(PROBE_TIMEOUT)
                    .send()
                    .await
                    .map_err(|e| endpoint::humanize(&e))?;
                let body: serde_json::Value = tags.json().await.map_err(|e| e.to_string())?;
                let found = body["models"]
                    .as_array()
                    .map(|models| {
                        models
                            .iter()
                            .any(|m| m["name"].as_str() == Some(model.as_str()))
                    })
                    .unwrap_or(false);
                if !found {
                    return Err(format!("Ollama is up but does not have the model {model}"));
                }
            }
            Ok("Connected to Ollama".to_string())
        }
        "openrouter" => {
            let key = key
                .filter(|k| !k.is_empty())
                .ok_or("OpenRouter needs an API key")?;
            let resp = http
                .get("https://openrouter.ai/api/v1/credits")
                .bearer_auth(key)
                .timeout(PROBE_TIMEOUT)
                .send()
                .await
                .map_err(|e| endpoint::humanize(&e))?;
            match resp.status().as_u16() {
                200 => Ok("Connected to OpenRouter".to_string()),
                401 | 403 => Err("OpenRouter rejected the API key".to_string()),
                code => Err(format!("OpenRouter answered {code}")),
            }
        }
        "anthropic" => {
            let key = key
                .filter(|k| !k.is_empty())
                .ok_or("Anthropic needs an API key")?;
            let base = profile.base_url.trim().trim_end_matches('/');
            let base = if base.contains("://") {
                base.to_string()
            } else {
                format!("https://{base}")
            };
            let resp = http
                .get(format!("{base}/v1/models"))
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
                .timeout(PROBE_TIMEOUT)
                .send()
                .await
                .map_err(|e| endpoint::humanize(&e))?;
            match resp.status().as_u16() {
                200 => Ok("Connected to Anthropic".to_string()),
                401 | 403 => Err("Anthropic rejected the API key".to_string()),
                code => Err(format!("Anthropic answered {code}")),
            }
        }
        _ => {
            let candidates = endpoint::candidates(&profile.base_url);
            if candidates.is_empty() {
                return Err("no address to connect to".to_string());
            }
            let mut attempts: Vec<(String, String)> = Vec::new();
            for base in candidates {
                let mut req = http.get(format!("{base}/models")).timeout(PROBE_TIMEOUT);
                if let Some(key) = key.filter(|k| !k.is_empty()) {
                    req = req.bearer_auth(key);
                }
                match req.send().await {
                    Ok(resp) => {
                        let status = resp.status();
                        if status.is_success() {
                            return Ok(format!("Connected to {base}"));
                        }
                        if status.as_u16() == 401 || status.as_u16() == 403 {
                            return Err(format!("{base} rejected the API key"));
                        }
                        attempts.push((base, format!("it answered {status}")));
                    }
                    Err(e) => attempts.push((base, endpoint::humanize(&e))),
                }
            }
            Err(endpoint::unreachable_message(&attempts))
        }
    }
}

/// List the models an OpenAI-compatible endpoint advertises, for the model
/// picker. Never fabricates entries.
pub async fn discover_models(base_url: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let http = crate::util::http_client();
    let candidates = endpoint::candidates(base_url);
    let mut attempts: Vec<(String, String)> = Vec::new();
    for base in candidates {
        let mut req = http.get(format!("{base}/models")).timeout(PROBE_TIMEOUT);
        if let Some(key) = key.filter(|k| !k.is_empty()) {
            req = req.bearer_auth(key);
        }
        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
                let mut models: Vec<String> = body["data"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|m| m["id"].as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                models.sort();
                models.dedup();
                return Ok(models);
            }
            Ok(resp) => attempts.push((base, format!("it answered {}", resp.status()))),
            Err(e) => attempts.push((base, endpoint::humanize(&e))),
        }
    }
    Err(endpoint::unreachable_message(&attempts))
}
