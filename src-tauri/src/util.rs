//! Small cross-cutting helpers.

use std::sync::OnceLock;

static HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

/// One process-wide `reqwest::Client` for calls to the internet (providers,
/// OpenRouter). A clone is a cheap `Arc` bump; building a fresh client throws
/// away TLS/connection-pool state.
pub fn http_client() -> reqwest::Client {
    HTTP_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("bacon-app")
                .build()
                .expect("reqwest client")
        })
        .clone()
}

static ENGINE_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

/// The client for calls to the engine on loopback. It never uses a proxy:
/// with `HTTP_PROXY`/`ALL_PROXY` set, requests to `127.0.0.1` would go to the
/// proxy and the engine would look down.
pub fn engine_http_client() -> reqwest::Client {
    ENGINE_HTTP_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("bacon-app")
                .no_proxy()
                .build()
                .expect("reqwest client")
        })
        .clone()
}
