//! Kotlin bridge [Android only]. The plugin class lives in
//! `gen/android/.../BaconPlugin.kt` (phase 9 scaffolds the project).

pub mod secrets;

use std::sync::OnceLock;

use tauri::{
    plugin::{PluginHandle, TauriPlugin},
    Runtime,
};

const PLUGIN_NAME: &str = "bacon-native";

static HANDLE: OnceLock<PluginHandle<tauri::Wry>> = OnceLock::new();

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::<R>::new(PLUGIN_NAME)
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.bacon.app", "BaconPlugin")?;
            let _ = HANDLE.set(handle);
            let _ = app;
            Ok(())
        })
        .build()
}

pub(crate) fn handle() -> Result<&'static PluginHandle<tauri::Wry>, String> {
    HANDLE
        .get()
        .ok_or_else(|| "the Android bridge is not initialized".to_string())
}

/// Run a command on the Kotlin plugin from a blocking context. Secret-touching
/// commands must be async at the Tauri boundary: a sync command touching the
/// keystore deadlocks Android's main looper.
pub(crate) fn run_mobile_plugin<T: serde::de::DeserializeOwned>(
    command: &str,
    payload: serde_json::Value,
) -> Result<T, String> {
    let handle = handle()?;
    handle
        .run_mobile_plugin::<T>(command, payload)
        .map_err(|e| format!("{command}: {e}"))
}
