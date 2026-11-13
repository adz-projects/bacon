//! AndroidKeyStore-backed secrets (AES-256-GCM under a non-exportable key).
//! `get` distinguishes absent (`Ok(None)`) from unreadable (`Err`) — the same
//! contract the desktop keyring facade keeps.

pub fn set(id: &str, secret: &str) -> Result<(), String> {
    super::run_mobile_plugin::<serde_json::Value>(
        "setSecret",
        serde_json::json!({ "id": id, "secret": secret }),
    )
    .map(|_| ())
}

pub fn get(id: &str) -> Result<Option<String>, String> {
    let answer: serde_json::Value =
        super::run_mobile_plugin("getSecret", serde_json::json!({ "id": id }))?;
    if answer.get("found").and_then(|v| v.as_bool()) == Some(true) {
        Ok(answer
            .get("secret")
            .and_then(|v| v.as_str())
            .map(str::to_string))
    } else {
        Ok(None)
    }
}

pub fn delete(id: &str) {
    let _ = super::run_mobile_plugin::<serde_json::Value>(
        "deleteSecret",
        serde_json::json!({ "id": id }),
    );
}
