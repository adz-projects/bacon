//! Connection testing and model listing for providers: one cheap, authenticated probe per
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
            // Every switched-on model must still be pulled.
            let pulled = discover_ollama(&base).await?;
            if let Some(gone) = profile.enabled_models().find(|m| !pulled.contains(m)) {
                return Err(format!("Ollama is up but does not have the model {gone}"));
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

fn with_https(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.contains("://") {
        base.to_string()
    } else {
        format!("https://{base}")
    }
}

/// List the models a provider offers, for its model checklist: Anthropic's
/// `/v1/models`, Ollama's `/api/tags`, else the OpenAI-compatible `/models`.
/// Never fabricates entries.
pub async fn discover_models(
    provider_type: &str,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut models = match provider_type {
        "anthropic" => discover_anthropic(base_url, key).await?,
        "ollama" => discover_ollama(base_url).await?,
        _ => discover_openai(base_url, key).await?,
    };
    models.sort();
    models.dedup();
    Ok(models)
}

async fn discover_anthropic(base_url: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let key = key
        .filter(|k| !k.is_empty())
        .ok_or("Anthropic needs an API key to list its models")?;
    let resp = crate::util::http_client()
        .get(format!("{}/v1/models?limit=1000", with_https(base_url)))
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| endpoint::humanize(&e))?;
    match resp.status().as_u16() {
        200 => {}
        401 | 403 => return Err("Anthropic rejected the API key".to_string()),
        code => return Err(format!("Anthropic answered {code}")),
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(ids_of(&body["data"], "id"))
}

async fn discover_ollama(base_url: &str) -> Result<Vec<String>, String> {
    let base = base_url.trim().trim_end_matches('/');
    let base = if base.contains("://") {
        base.to_string()
    } else {
        format!("http://{base}")
    };
    let resp = crate::util::http_client()
        .get(format!("{base}/api/tags"))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| endpoint::humanize(&e))?;
    if !resp.status().is_success() {
        return Err(format!("Ollama answered {}", resp.status()));
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(ids_of(&body["models"], "name"))
}

fn ids_of(list: &serde_json::Value, field: &str) -> Vec<String> {
    list.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m[field].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

async fn discover_openai(base_url: &str, key: Option<&str>) -> Result<Vec<String>, String> {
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
                return Ok(ids_of(&body["data"], "id"));
            }
            Ok(resp) => attempts.push((base, format!("it answered {}", resp.status()))),
            Err(e) => attempts.push((base, endpoint::humanize(&e))),
        }
    }
    Err(endpoint::unreachable_message(&attempts))
}
