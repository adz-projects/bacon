//! Small engine-process helpers shared by both hosts.

/// A per-launch registration token (Android's in-process host mints its own;
/// desktop reads the shared handshake's).
#[cfg(target_os = "android")]
pub fn generate_secret() -> String {
    use rand::Rng;
    let bytes: [u8; 16] = rand::thread_rng().gen();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `GET /api/health` — the one route open without a key.
pub async fn probe_health(client: &reqwest::Client, port: u16) -> bool {
    client
        .get(format!("http://127.0.0.1:{port}/api/health"))
        .timeout(std::time::Duration::from_secs(3))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}
