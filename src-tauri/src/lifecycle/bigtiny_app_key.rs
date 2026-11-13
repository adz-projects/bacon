//! Bacon's durable BigTiny V2 identity, shared by both hosts.
//!
//! Register once as app `bacon` with the handshake's launch-scoped
//! registration token; the issued key outlives both processes (it lives in
//! the daemon's `apps.key_hash`). A lost key is reclaimed, not re-registered.

pub const APP_ID: &str = "bacon";
const DISPLAY_NAME: &str = "Bacon";

/// Where the issued app key is kept between launches. The account name is
/// scoped by Bacon's own secret-store service, so it cannot collide with
/// Kitty's entry of the same name.
pub(crate) const KEY_CREDENTIAL: &str = "bigtiny-v2-app-key";

pub async fn ensure_app_key(base_url: &str, registration_token: &str) -> Result<String, String> {
    // A *checked* read: a transient store failure must not be mistaken for
    // "never registered" and turn a keystore hiccup into a pointless reclaim.
    let stored = bounded(read_stored_key(), "read").await?;
    let key = obtain_key(base_url, registration_token, stored.clone()).await?;
    if stored.as_deref() != Some(key.as_str()) {
        bounded(store_key(&key), "write").await?;
    }
    Ok(key)
}

async fn obtain_key(
    base_url: &str,
    registration_token: &str,
    stored: Option<String>,
) -> Result<String, String> {
    if let Some(existing) = stored {
        match key_is_accepted(base_url, &existing).await {
            Some(true) | None => return Ok(existing),
            Some(false) => {
                tracing::warn!("the engine no longer accepts Bacon's stored key; recovering it")
            }
        }
    }

    use bigtiny2_client::{BigTinyClient, ClientError};
    let issued =
        match BigTinyClient::register(base_url, registration_token, APP_ID, DISPLAY_NAME).await {
            Ok(issued) => issued,
            Err(ClientError::AlreadyRegistered(_)) => {
                tracing::info!("Bacon is registered but its key is lost; reclaiming it");
                BigTinyClient::reclaim(base_url, registration_token, APP_ID)
                    .await
                    .map_err(|e| match e {
                        ClientError::AppInUse(_) => "Another copy of Bacon is using this engine \
                         right now. Close it, or wait two minutes and restart Bacon."
                            .to_string(),
                        other => format!("could not recover Bacon's engine identity: {other}"),
                    })?
            }
            Err(e) => return Err(format!("could not register Bacon with the engine: {e}")),
        };
    Ok(issued.api_key)
}

async fn key_is_accepted(base_url: &str, key: &str) -> Option<bool> {
    let resp = crate::util::engine_http_client()
        .get(format!("{base_url}/api/apps/me"))
        .header("X-API-Key", key)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .ok()?;
    match resp.status() {
        s if s.is_success() => Some(true),
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => Some(false),
        _ => None,
    }
}

const STORE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

async fn bounded<T>(
    fut: impl std::future::Future<Output = Result<T, String>>,
    what: &str,
) -> Result<T, String> {
    tokio::time::timeout(STORE_TIMEOUT, fut)
        .await
        .map_err(|_| {
            format!(
                "the credential store did not answer within {}s during the app-key {what}; \
                 BigTiny cannot be reached without it",
                STORE_TIMEOUT.as_secs()
            )
        })?
}

#[cfg(any(windows, target_os = "android"))]
async fn read_stored_key() -> Result<Option<String>, String> {
    crate::config::providers::get_secret_checked(KEY_CREDENTIAL).await
}

#[cfg(any(windows, target_os = "android"))]
async fn store_key(key: &str) -> Result<(), String> {
    crate::config::providers::set_secret_async(KEY_CREDENTIAL, key).await
}

#[cfg(not(any(windows, target_os = "android")))]
fn key_file() -> Option<std::path::PathBuf> {
    crate::config::config_dir()
        .ok()
        .map(|d| d.join("bigtiny-app-key"))
}

#[cfg(not(any(windows, target_os = "android")))]
async fn read_stored_key() -> Result<Option<String>, String> {
    let Some(path) = key_file() else {
        return Ok(None);
    };
    match std::fs::read_to_string(&path) {
        Ok(s) => Ok(Some(s.trim().to_string()).filter(|k| !k.is_empty())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(not(any(windows, target_os = "android")))]
async fn store_key(key: &str) -> Result<(), String> {
    let path = key_file().ok_or("no data directory for the app key")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&path, key).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_accepted_stored_key_is_kept() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("GET", "/api/apps/me")
            .match_header("X-API-Key", "old")
            .with_body(r#"{"app_id":"bacon"}"#)
            .create_async()
            .await;
        let key = obtain_key(&server.url(), "tok", Some("old".into())).await;
        assert_eq!(key.as_deref(), Ok("old"));
    }

    #[tokio::test]
    async fn a_lost_key_is_reclaimed() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("POST", "/api/apps/register")
            .with_status(409)
            .create_async()
            .await;
        server
            .mock("POST", "/api/apps/reclaim")
            .match_header("X-Registration-Token", "tok")
            .with_body(r#"{"app_id":"bacon","api_key":"fresh"}"#)
            .create_async()
            .await;
        let key = obtain_key(&server.url(), "tok", None).await;
        assert_eq!(key.as_deref(), Ok("fresh"));
    }

    #[tokio::test]
    async fn a_rejected_stored_key_is_replaced() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("GET", "/api/apps/me")
            .with_status(401)
            .create_async()
            .await;
        server
            .mock("POST", "/api/apps/register")
            .with_body(r#"{"app_id":"bacon","api_key":"new"}"#)
            .create_async()
            .await;
        let key = obtain_key(&server.url(), "tok", Some("stale".into())).await;
        assert_eq!(key.as_deref(), Ok("new"));
    }

    #[tokio::test]
    async fn a_reclaim_refused_while_in_use_says_what_to_do() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("POST", "/api/apps/register")
            .with_status(409)
            .create_async()
            .await;
        server
            .mock("POST", "/api/apps/reclaim")
            .with_status(409)
            .create_async()
            .await;
        let err = obtain_key(&server.url(), "tok", None).await.unwrap_err();
        assert!(err.contains("Another copy of Bacon"), "{err}");
    }
}
