//! Desktop: locate the shared BigTiny V2 daemon instead of owning one.
//!
//! Attach first, spawn only if nobody else has. A durable identity (the app
//! key). Never kill: lifetime is the daemon's own business via its idle-exit
//! timer, which will not fire while any app is mid-turn.

use std::path::PathBuf;

use bigtiny2_client::discovery::{attach_or_spawn, DiscoveryConfig};

use crate::state::DaemonHandle;

use super::bigtiny_app_key::ensure_app_key;
use super::bigtiny_env::SpawnSnapshot;

pub async fn locate(snap: &SpawnSnapshot) -> Result<DaemonHandle, String> {
    // Bacon does not supply the at-rest encryption key on desktop: V2 owns
    // it in its own data dir. Injecting a per-app key would make rows
    // unreadable depending on which app happened to spawn the daemon.
    let mut env = super::bigtiny_env::daemon_env("", "", snap);

    // The daemon links the LiteRT runtime DLLs; make sure the directories
    // they live in are on PATH so both static imports and libloading find
    // them (the exe's own directory first, then the dev binaries dir).
    let mut dll_dirs: Vec<String> = Vec::new();
    if let Some(dir) = std::path::Path::new(&snap.command).parent() {
        dll_dirs.push(dir.display().to_string());
    }
    let dev_binaries = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries");
    if dev_binaries.exists() {
        dll_dirs.push(dev_binaries.display().to_string());
    }
    if !dll_dirs.is_empty() {
        let existing = std::env::var("PATH").unwrap_or_default();
        let sep = if cfg!(windows) { ";" } else { ":" };
        env.push((
            "PATH".to_string(),
            format!("{}{sep}{existing}", dll_dirs.join(sep)),
        ));
    }

    tracing::info!(command = %snap.command, args = ?snap.args, "locating BigTiny V2");
    let located = attach_or_spawn(&DiscoveryConfig {
        daemon_binary: PathBuf::from(&snap.command),
        daemon_args: snap.args.clone(),
        min_api_version: bigtiny2_client::MIN_API_VERSION,
        env,
    })
    .await
    .map_err(|e| format!("could not reach BigTiny: {e}"))?;

    let key = ensure_app_key(&located.base_url, &located.handshake.registration_token).await?;

    tracing::info!(
        port = located.handshake.port,
        spawned = located.spawned_by_us,
        "attached to BigTiny V2"
    );

    Ok(DaemonHandle {
        port: Some(located.handshake.port),
        secret_key: Some(key),
        spawned_by_us: located.spawned_by_us,
        instance_id: Some(located.handshake.instance_id.clone()),
        daemon_version: Some(located.handshake.daemon_version.clone()),
    })
}
