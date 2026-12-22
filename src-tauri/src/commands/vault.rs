//! The vault's settings and lock. What the vault *guarantees* (no model ever
//! reads it) is enforced where each model-facing path lives; this is the part
//! the user operates: encrypt or not, unlock, lock, change the password.
//!
//! Every change fires `vault://changed`, so the notes list, an open vault note
//! and Settings all re-read the state. The key lives only in memory
//! (`crate::vault`), and a timer locks the vault after a period of no use.

use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;
use crate::vault::{self, Status};

use super::pool;

/// Give every window a moment to save an open vault note: once the key is gone
/// its last words could not be sealed.
async fn before_locking(app: &AppHandle) {
    let _ = app.emit("vault://locking", ());
    tokio::time::sleep(Duration::from_millis(600)).await;
}

fn announce(app: &AppHandle) {
    let _ = app.emit("vault://changed", ());
}

#[tauri::command]
pub async fn vault_status(app: AppHandle) -> Result<Status, String> {
    vault::status(&pool(&app)?).await
}

/// Encrypt the vault under a new password. Whatever is in it is sealed now.
#[tauri::command]
pub async fn vault_enable_encryption(app: AppHandle, password: String) -> Result<Status, String> {
    let pool = pool(&app)?;
    vault::enable_encryption(&pool, &password).await?;
    crate::db::forget_backups();
    announce(&app);
    vault::status(&pool).await
}

/// Decrypt the vault for good (the password is required). Its notes stay in
/// the vault, still hidden from every model.
#[tauri::command]
pub async fn vault_disable_encryption(app: AppHandle, password: String) -> Result<Status, String> {
    let pool = pool(&app)?;
    vault::disable_encryption(&pool, &password).await?;
    announce(&app);
    vault::status(&pool).await
}

#[tauri::command]
pub async fn vault_change_password(
    app: AppHandle,
    old_password: String,
    new_password: String,
) -> Result<Status, String> {
    let pool = pool(&app)?;
    vault::change_password(&pool, &old_password, &new_password).await?;
    announce(&app);
    vault::status(&pool).await
}

#[tauri::command]
pub async fn vault_unlock(app: AppHandle, password: String) -> Result<Status, String> {
    let pool = pool(&app)?;
    vault::unlock(&pool, &password).await?;
    announce(&app);
    vault::status(&pool).await
}

#[tauri::command]
pub async fn vault_lock(app: AppHandle) -> Result<Status, String> {
    let pool = pool(&app)?;
    before_locking(&app).await;
    vault::lock();
    announce(&app);
    vault::status(&pool).await
}

/// Lock the vault after `vault_autolock_minutes` without use. Checked every
/// few seconds; the setting is read each time, so a change applies at once.
pub fn spawn_autolock(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(15));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let minutes = app
                .state::<AppState>()
                .config
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .vault_autolock_minutes;
            let after = Duration::from_secs(u64::from(minutes) * 60);
            if minutes == 0 || !vault::is_idle(after) {
                continue;
            }
            // Text still unsaved is saved now — which counts as use, so a
            // vault someone is typing in stays open.
            before_locking(&app).await;
            if vault::lock_if_idle(after) {
                tracing::info!("the vault locked itself after {minutes} idle minutes");
                announce(&app);
            }
        }
    });
}
