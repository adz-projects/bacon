//! Secret storage — never plaintext on disk.
//!
//! Two backends behind one API: Windows Credential Manager (`keyring`,
//! service `bacon`) and Android's AndroidKeyStore-backed store
//! (`crate::android::secrets`). `keyring` has no Android backend and silently
//! degrades to an in-memory mock there, so it is kept out of that target's
//! dependency graph entirely and every entry point here dispatches.
//!
//! The dispatch is per-function so the absent-vs-failed distinction that
//! `classify_read_result` protects holds on both platforms.

#[cfg(target_os = "android")]
use crate::android::secrets as android_secrets;

#[cfg(not(target_os = "android"))]
const KEYRING_SERVICE: &str = "bacon";

#[cfg(not(target_os = "android"))]
fn entry(id: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, id)
}

pub fn set_secret(id: &str, secret: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android_secrets::set(id, secret)
    }
    #[cfg(not(target_os = "android"))]
    {
        entry(id)
            .and_then(|e| e.set_password(secret))
            .map_err(|e| format!("could not store secret: {e}"))
    }
}

/// Off the async runtime's worker thread: Credential Manager access is
/// synchronous OS IPC.
pub async fn set_secret_async(id: &str, secret: &str) -> Result<(), String> {
    let id = id.to_string();
    let secret = secret.to_string();
    tokio::task::spawn_blocking(move || set_secret(&id, &secret))
        .await
        .map_err(|e| format!("keyring write task panicked: {e}"))?
}

pub fn get_secret(id: &str) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        android_secrets::get(id).ok().flatten()
    }
    #[cfg(not(target_os = "android"))]
    {
        entry(id).ok().and_then(|e| e.get_password().ok())
    }
}

pub async fn get_secret_async(id: &str) -> Option<String> {
    let id = id.to_string();
    tokio::task::spawn_blocking(move || get_secret(&id))
        .await
        .ok()
        .flatten()
}

/// Distinguishes "no entry stored" (`Ok(None)`) from "the read itself failed"
/// (`Err`). A transiently unavailable store must never look like "never
/// configured" — that collapse is what silently drops secrets elsewhere.
pub async fn get_secret_checked(id: &str) -> Result<Option<String>, String> {
    let owned_id = id.to_string();
    let result = tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "android")]
        {
            android_secrets::get(&owned_id)
        }
        #[cfg(not(target_os = "android"))]
        {
            let entry = entry(&owned_id).map_err(|e| format!("keyring entry error: {e}"))?;
            classify_read_result(entry.get_password())
        }
    })
    .await;

    match result {
        Ok(inner) => inner,
        Err(join_err) => Err(format!("keyring read task panicked: {join_err}")),
    }
}

#[cfg(not(target_os = "android"))]
fn classify_read_result(result: keyring::Result<String>) -> Result<Option<String>, String> {
    match result {
        Ok(secret) => Ok(Some(secret)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("keyring read error: {e}")),
    }
}

pub fn delete_secret(id: &str) {
    #[cfg(target_os = "android")]
    {
        android_secrets::delete(id);
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Ok(e) = entry(id) {
            let _ = e.delete_credential();
        }
    }
}

/// `delete_secret` off the async runtime's worker thread (Credential Manager
/// IPC; on Android a plugin call that must come from a blocking context).
pub async fn delete_secret_async(id: &str) {
    let id = id.to_string();
    if let Err(e) = tokio::task::spawn_blocking(move || delete_secret(&id)).await {
        tracing::warn!("keyring delete task panicked: {e}");
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn a_confirmed_absent_entry_classifies_as_ok_none() {
        assert_eq!(classify_read_result(Err(keyring::Error::NoEntry)), Ok(None));
    }

    #[test]
    fn a_successful_read_classifies_as_ok_some() {
        assert_eq!(
            classify_read_result(Ok("s3cr3t".to_string())),
            Ok(Some("s3cr3t".to_string()))
        );
    }

    #[test]
    fn a_platform_failure_classifies_as_err_not_ok_none() {
        let err = keyring::Error::PlatformFailure(Box::new(std::io::Error::other(
            "credential manager busy",
        )));
        assert!(classify_read_result(Err(err)).is_err());
    }

    #[test]
    fn no_storage_access_classifies_as_err_not_ok_none() {
        let err = keyring::Error::NoStorageAccess(Box::new(std::io::Error::other("locked")));
        assert!(classify_read_result(Err(err)).is_err());
    }
}
