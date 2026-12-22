//! Thin HTTP client for the BigTiny daemon: base URL + `X-API-Key` header +
//! JSON helpers with user-safe error mapping.

use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// For non-stream calls whose normal duration is minutes: embedding batches
/// on a cold model, specialist runs. Still bounded — a wedged daemon must
/// not hang a caller forever.
const LONG_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone)]
pub struct BigTinyClient {
    http: reqwest::Client,
    base: String,
    secret: Option<String>,
}

pub fn ensure_client(app: &AppHandle) -> Result<BigTinyClient, String> {
    let state = app.state::<AppState>();
    let handle = state.bigtiny.lock().unwrap_or_else(|e| e.into_inner());
    let port = handle.port.ok_or("The engine isn't running yet.")?;
    Ok(BigTinyClient::new(
        format!("http://127.0.0.1:{port}"),
        handle.secret_key.clone(),
    ))
}

impl BigTinyClient {
    pub fn new(base: impl Into<String>, secret: Option<String>) -> Self {
        Self {
            http: crate::util::engine_http_client(),
            base: base.into(),
            secret,
        }
    }

    pub fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.base_request(method, path)
            .timeout(DEFAULT_REQUEST_TIMEOUT)
    }

    /// No total timeout — for SSE streams, whose duration is bounded by an
    /// idle-only deadline instead.
    pub fn request_stream(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.base_request(method, path)
    }

    pub fn request_long(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.base_request(method, path)
            .timeout(LONG_REQUEST_TIMEOUT)
    }

    fn base_request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut req = self.http.request(method, format!("{}{path}", self.base));
        if let Some(secret) = &self.secret {
            req = req.header("X-API-Key", secret);
        }
        req
    }

    pub async fn get_json(&self, path: &str) -> Result<Value, String> {
        json_response(self.request(reqwest::Method::GET, path).send().await).await
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        json_response(
            self.request(reqwest::Method::POST, path)
                .json(body)
                .send()
                .await,
        )
        .await
    }

    /// [`post_json`] through [`Self::request_long`] — specialist runs can
    /// take minutes on a cold model.
    pub async fn post_json_long(&self, path: &str, body: &Value) -> Result<Value, String> {
        json_response(
            self.request_long(reqwest::Method::POST, path)
                .json(body)
                .send()
                .await,
        )
        .await
    }

    pub async fn patch_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        json_response(
            self.request(reqwest::Method::PATCH, path)
                .json(body)
                .send()
                .await,
        )
        .await
    }

    pub async fn put_json(&self, path: &str, body: &Value) -> Result<Value, String> {
        json_response(
            self.request(reqwest::Method::PUT, path)
                .json(body)
                .send()
                .await,
        )
        .await
    }

    pub async fn delete(&self, path: &str) -> Result<Value, String> {
        json_response(self.request(reqwest::Method::DELETE, path).send().await).await
    }
}

async fn json_response(result: Result<reqwest::Response, reqwest::Error>) -> Result<Value, String> {
    let resp = result.map_err(|e| format!("Could not reach Bacon's engine: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Bacon's engine answered {status}: {body}"));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| format!("Bacon's engine sent an unreadable answer: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sends_the_app_key_and_decodes_json() {
        let mut server = mockito::Server::new_async().await;
        let mock = server
            .mock("GET", "/api/health")
            .match_header("X-API-Key", "k123")
            .with_body(r#"{"status":"ok"}"#)
            .create_async()
            .await;
        let client = BigTinyClient::new(server.url(), Some("k123".into()));
        let v = client.get_json("/api/health").await.unwrap();
        assert_eq!(v["status"], "ok");
        mock.assert_async().await;
    }

    #[tokio::test]
    async fn an_http_error_carries_its_status() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("DELETE", "/api/providers/p1")
            .with_status(404)
            .with_body(r#"{"error":"not found"}"#)
            .create_async()
            .await;
        let client = BigTinyClient::new(server.url(), None);
        let err = client.delete("/api/providers/p1").await.unwrap_err();
        assert!(err.contains("404"), "{err}");
    }
}
