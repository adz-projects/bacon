//! The spawn-time environment both hosts pass to the engine.
//!
//! **The first app to spawn decides the daemon's configuration.** These
//! variables apply only when Bacon is the process that started the daemon;
//! attaching inherits whoever spawned it. Per-app differences therefore go
//! through `/api/apps/me/*` routes, never through this map — in particular
//! the memory-plugin toggles are deliberately absent.

use crate::config::Config;

#[derive(Debug, Clone, PartialEq)]
pub struct SpawnSnapshot {
    pub command: String,
    pub args: Vec<String>,
}

impl SpawnSnapshot {
    pub fn from_config(cfg: &Config) -> Self {
        let (default_command, default_args) = crate::config::default_bigtiny_launch();
        let command = cfg
            .bigtiny_command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or(default_command);
        let args = cfg.bigtiny_args.clone().unwrap_or(default_args);
        Self { command, args }
    }
}

/// The env pairs for a spawn (desktop) or for our own process (Android).
/// Empty secret/encryption-key values are dropped: a present-but-empty
/// `BIGTINY_ENCRYPTION_KEY` is malformed and the daemon refuses to start.
pub fn daemon_env(
    secret: &str,
    encryption_key: &str,
    _snap: &SpawnSnapshot,
) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if !secret.is_empty() {
        env.push(("BIGTINY_SECRET".to_string(), secret.to_string()));
    }
    if !encryption_key.is_empty() {
        env.push((
            "BIGTINY_ENCRYPTION_KEY".to_string(),
            encryption_key.to_string(),
        ));
    }
    #[cfg(target_os = "android")]
    {
        // The tool plugins' home: one process hosts exactly one app on
        // Android, so the process-global variable is app-scoped there.
        if let Ok(dir) = crate::config::config_dir() {
            env.push((
                "KITTY_PLUGIN_HOME".to_string(),
                dir.to_string_lossy().into_owned(),
            ));
        }
    }

    // Local embeddings, spawn-time only: the engine loads the model named
    // here when it starts. An empty path means "no local embeddings" — the
    // engine degrades to 503 on /api/embeddings, which Bacon treats as the
    // normal keyword-only state. The .litertlm bundle carries its own
    // tokenizer; the runtime DLLs are bundled beside the daemon.
    let embed_model = crate::models::embedding_model_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let b = |v: bool| if v { "true" } else { "false" }.to_string();
    env.extend([
        (
            "BIGTINY_LITERT__ENABLED".to_string(),
            b(!embed_model.is_empty()),
        ),
        (
            "BIGTINY_LITERT__LIB_PATH".to_string(),
            if cfg!(target_os = "android") {
                "libLiteRt.so".to_string()
            } else {
                "libLiteRt.dll".to_string()
            },
        ),
        ("BIGTINY_LITERT__EMBED_MODEL_PATH".to_string(), embed_model),
        ("BIGTINY_LITERT__TOKENIZER_PATH".to_string(), String::new()),
        (
            "BIGTINY_LITERT__EMBED_LIB_PATH".to_string(),
            if cfg!(target_os = "android") {
                "liblitert-lm.so".to_string()
            } else {
                "litert-lm-embed.dll".to_string()
            },
        ),
        (
            "BIGTINY_LITERT__SUMMARIZER_MODEL_PATH".to_string(),
            String::new(),
        ),
    ]);
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_secret_and_key_are_dropped() {
        let snap = SpawnSnapshot {
            command: "x".into(),
            args: vec![],
        };
        let env = daemon_env("", "", &snap);
        assert!(!env.iter().any(|(k, _)| k == "BIGTINY_SECRET"));
        assert!(!env.iter().any(|(k, _)| k == "BIGTINY_ENCRYPTION_KEY"));
        let env = daemon_env("tok", "", &snap);
        assert!(env.iter().any(|(k, v)| k == "BIGTINY_SECRET" && v == "tok"));
    }

    #[test]
    fn config_override_wins_over_the_default() {
        let cfg = Config {
            bigtiny_command: Some("custom-daemon".into()),
            bigtiny_args: Some(vec!["--flag".into()]),
            ..Config::default()
        };
        let snap = SpawnSnapshot::from_config(&cfg);
        assert_eq!(snap.command, "custom-daemon");
        assert_eq!(snap.args, vec!["--flag"]);
    }
}
