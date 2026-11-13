//! Android: host the engine in-process behind the same loopback HTTP
//! boundary. Android 10+ refuses to `exec()` a binary in app-writable
//! storage, so the daemon is linked, not spawned. Nothing above `lifecycle/`
//! knows the difference.

use crate::state::DaemonHandle;

use super::bigtiny_env::SpawnSnapshot;

pub async fn start(snap: &SpawnSnapshot) -> Result<DaemonHandle, String> {
    let registration_token = super::bigtiny_proc::generate_secret();

    // Same variables the desktop host passes as child-process env, applied
    // to our own process: the in-process MCP servers read the host
    // environment. Safe here because it happens during startup, before the
    // daemon task exists and before any MCP server connects.
    for (key, value) in super::bigtiny_env::daemon_env(&registration_token, "", snap) {
        std::env::set_var(key, value);
    }

    // The data dir must be named: bionic reports HOME as `/`, and the
    // daemon's fallback would die on a read-only filesystem. Per-app on
    // Android because each app hosts its own engine in its own sandbox.
    let data_dir = crate::config::config_dir()
        .map(|d| d.join("bigtiny-v2"))
        .map_err(|e| format!("no writable app directory for the BigTiny data dir: {e}"))?;
    std::env::set_var(bigtiny2::discovery::DATA_DIR_ENV, data_dir.as_os_str());

    let mut config = bigtiny2::config::BigTinyConfig::default();
    bigtiny2::env_contract::apply_env_overrides(&mut config);

    let db_path = data_dir.join("bigtiny.db").to_string_lossy().into_owned();

    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let options = bigtiny2::RunOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        db_path,
        secret: Some(registration_token.clone()),
        require_secret: true,
        data_dir: data_dir.to_string_lossy().into_owned(),
        encryption_key: Some(encryption_key(&data_dir).await?),
        ready_tx: Some(ready_tx),
        shutdown: None,
        idle_exit_mins: None,
    };

    tauri::async_runtime::spawn(async move {
        if let Err(e) = bigtiny2::run(config, options).await {
            tracing::error!("embedded BigTiny daemon exited with error: {e}");
        }
    });

    let addr = tokio::time::timeout(std::time::Duration::from_secs(30), ready_rx)
        .await
        .map_err(|_| "embedded BigTiny daemon did not bind within 30s".to_string())?
        .map_err(|_| "embedded BigTiny daemon stopped before binding".to_string())?;
    let port = addr.port();
    tracing::info!(port, "embedded BigTiny daemon listening");

    let client = crate::util::engine_http_client();
    for _ in 0..60 {
        if super::bigtiny_proc::probe_health(&client, port).await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }

    let base_url = format!("http://127.0.0.1:{port}");
    let app_key = super::bigtiny_app_key::ensure_app_key(&base_url, &registration_token).await?;

    Ok(DaemonHandle {
        port: Some(port),
        secret_key: Some(app_key),
        spawned_by_us: true,
        instance_id: None,
        daemon_version: None,
    })
}

const ENCRYPTION_KEY_ACCOUNT: &str = "bigtiny-v2-encryption-key";

/// The daemon's at-rest key, sealed in the AndroidKeyStore-backed store.
/// A fresh install generates 32 random bytes; an existing plaintext
/// `encryption.key` is adopted once and deleted.
async fn encryption_key(data_dir: &std::path::Path) -> Result<String, String> {
    if let Some(key) = crate::config::providers::get_secret_checked(ENCRYPTION_KEY_ACCOUNT).await? {
        if !key.is_empty() {
            return Ok(key);
        }
    }
    let plaintext = data_dir.join("encryption.key");
    if let Ok(existing) = std::fs::read_to_string(&plaintext) {
        let trimmed = existing.trim().to_string();
        if !trimmed.is_empty() {
            crate::config::providers::set_secret_async(ENCRYPTION_KEY_ACCOUNT, &trimmed).await?;
            let _ = std::fs::remove_file(&plaintext);
            return Ok(trimmed);
        }
    }
    use rand::Rng;
    let bytes: [u8; 32] = rand::thread_rng().gen();
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    crate::config::providers::set_secret_async(ENCRYPTION_KEY_ACCOUNT, &key).await?;
    Ok(key)
}
