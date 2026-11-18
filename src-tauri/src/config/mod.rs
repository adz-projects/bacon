//! App config: `%APPDATA%/Bacon/config.json` on Windows, the app-private data
//! dir on Android. Settings only — never secrets (those live in the secret
//! store, see `config::providers`).
//!
//! Every save is atomic (tmp file + rename) and fires `config://changed` so
//! every window rebases. Writes go through `patched` (RFC 7396 merge patch
//! where an explicit `null` clears a field), never a whole-config snapshot.

pub mod providers;

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::config::providers::ProviderProfile;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FilingConfig {
    /// Below this confidence the note stays in To Be Filed and the decision
    /// is recorded (filing rule 3).
    pub confidence_threshold: f32,
    /// Cap on model-added tags per note (filing rule 4).
    pub max_new_tags: u32,
}

impl Default for FilingConfig {
    fn default() -> Self {
        Self {
            confidence_threshold: 0.7,
            max_new_tags: 3,
        }
    }
}

/// The optional decision model: a small classifier (Liquid d1 and compatible)
/// that answers quick yes/no questions. Bacon asks it which folder a new note
/// belongs in. Off, unset or unreachable, filing falls back to the provider
/// model. The API key (hosted endpoints) lives in the secret store.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DecisionModelSettings {
    pub enabled: bool,
    /// `systemone` (a self-hosted server root) or `systemone-url` (a hosted
    /// endpoint used as given, with a bearer key and a model id).
    pub dialect: String,
    pub url: String,
    pub model: Option<String>,
}

impl Default for DecisionModelSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            dialect: "systemone".to_string(),
            url: String::new(),
            model: None,
        }
    }
}

impl DecisionModelSettings {
    /// Switched on and pointing somewhere.
    pub fn configured(&self) -> bool {
        self.enabled && !self.url.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The provider cards, **in rank order**: the first is tried first, and when
    /// it does not answer the next takes over, and so on. `active_provider_id`
    /// is always the first (see `normalize_ranking`).
    pub providers: Vec<ProviderProfile>,
    pub active_provider_id: Option<String>,
    pub needs_default_provider: bool,
    /// How long a provider may stay silent before the next one is tried, when
    /// more than one is set up.
    pub provider_timeout_secs: u32,
    /// How the vault locks itself: minutes without use (0 = only when asked).
    pub vault_autolock_minutes: u32,
    /// `dark` | `light` | `system`.
    pub theme: String,
    /// Ask-everything shortcut, rebindable (spec: default Ctrl+K).
    pub ask_shortcut: String,
    /// Keyboard shortcuts the user has changed, action id → `Ctrl+Shift+X`
    /// style (an empty value means the default). Ask-everything keeps its own
    /// field above. The action list lives in the frontend's hotkey registry.
    pub hotkeys: std::collections::BTreeMap<String, String>,
    /// Where the formatting ribbon sits: `bottom` (floating pill, default) or
    /// `top` (attached bar).
    pub ribbon_position: String,
    pub decision_model: DecisionModelSettings,
    /// Bibliography style the Cite action formats in: `apa` | `mla` | `chicago`.
    pub citation_style: String,
    /// The model (card) and reasoning effort each interactive AI use starts
    /// from (Settings → AI models). Auto-filing and the other background work
    /// keep to the ranked cards.
    pub ai_defaults: AiDefaults,
    /// Detected reasoning ladders, by card + model (`crate::effort`).
    pub effort_caps: std::collections::BTreeMap<String, crate::effort::EffortCaps>,
    /// Before `ai_defaults`: the comment effort. Read once and moved over.
    #[serde(skip_serializing)]
    pub comment_effort: Option<String>,
    /// Engine launch override (Advanced settings). `None` = bundled binary,
    /// then the dev fallback.
    pub bigtiny_command: Option<String>,
    pub bigtiny_args: Option<Vec<String>>,
    pub setup_completed: bool,
    /// The read-only kitty-tools MCP row (Advanced settings toggle).
    pub kitty_tools_enabled: bool,
    /// The kitty-web MCP row (web search and page reading), offered only to
    /// comment threads and partner mode (Advanced settings toggle).
    pub web_tools_enabled: bool,
    /// Ids of the user's own MCP servers whose tools comment threads and
    /// partner mode may use (Settings → MCP servers). Never offered to Ask,
    /// folder chat, filing or vision.
    pub partner_mcp_servers: Vec<String>,
    /// A file or folder path the user names in a chat turn becomes readable
    /// (read-only) for that conversation (Advanced settings toggle).
    pub grant_mentioned_paths: bool,
    pub filing: FilingConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            active_provider_id: None,
            needs_default_provider: true,
            provider_timeout_secs: DEFAULT_PROVIDER_TIMEOUT_SECS,
            vault_autolock_minutes: 15,
            theme: "dark".to_string(),
            ask_shortcut: "Ctrl+K".to_string(),
            hotkeys: std::collections::BTreeMap::new(),
            ribbon_position: "bottom".to_string(),
            decision_model: DecisionModelSettings::default(),
            citation_style: "apa".to_string(),
            ai_defaults: AiDefaults::default(),
            effort_caps: std::collections::BTreeMap::new(),
            comment_effort: None,
            bigtiny_command: None,
            bigtiny_args: None,
            setup_completed: false,
            kitty_tools_enabled: true,
            web_tools_enabled: true,
            partner_mcp_servers: Vec::new(),
            grant_mentioned_paths: true,
            filing: FilingConfig::default(),
        }
    }
}

pub const DEFAULT_PROVIDER_TIMEOUT_SECS: u32 = 45;

/// The card and effort one AI use starts from. `provider_id: None` = the
/// first-ranked card; `effort: None` = the card's ladder default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UseDefault {
    pub provider_id: Option<String>,
    pub effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiDefaults {
    pub comments: UseDefault,
    pub partner: UseDefault,
    /// Ask everything and folder chat.
    pub ask: UseDefault,
}

impl Default for AiDefaults {
    fn default() -> Self {
        Self {
            // Comments are quick exchanges: low effort unless changed.
            comments: UseDefault {
                provider_id: None,
                effort: Some("low".to_string()),
            },
            partner: UseDefault::default(),
            ask: UseDefault::default(),
        }
    }
}

impl UseDefault {
    /// The effort to pin for a turn (`""` = the ladder's default).
    pub fn effort_wanted(&self) -> String {
        self.effort.clone().unwrap_or_default()
    }
}

impl Config {
    /// Settings saved before `ai_defaults` existed: the comment effort moves
    /// over (`default` meant the model's own, now the ladder default).
    pub fn migrate_legacy(&mut self) {
        if let Some(old) = self.comment_effort.take() {
            let old = old.trim().to_string();
            self.ai_defaults.comments.effort = (!old.is_empty() && old != "default").then_some(old);
        }
        // A default card that was deleted falls back to the ranking.
        let ids: Vec<String> = self.providers.iter().map(|p| p.id.clone()).collect();
        for use_ in [
            &mut self.ai_defaults.comments,
            &mut self.ai_defaults.partner,
            &mut self.ai_defaults.ask,
        ] {
            if use_
                .provider_id
                .as_ref()
                .is_some_and(|id| !ids.contains(id))
            {
                use_.provider_id = None;
            }
        }
    }

    /// Keep the ranking and the default in step: the default provider is the
    /// first-ranked one. A config from before ranking existed may have a
    /// default further down the list; it moves to the top, so nothing changes
    /// for anyone who has one provider or already used the first.
    pub fn normalize_ranking(&mut self) {
        let Some(id) = self.active_provider_id.clone() else {
            return;
        };
        if let Some(at) = self.providers.iter().position(|p| p.id == id) {
            if at > 0 {
                let card = self.providers.remove(at);
                self.providers.insert(0, card);
            }
        }
    }

    /// The silence allowed before failing over to the next provider.
    pub fn provider_timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.provider_timeout_secs.clamp(5, 600)))
    }
}

/// Set once on Android from the Tauri-provided app data dir; desktop resolves
/// through `dirs::config_dir()`.
static APP_DIRS: OnceLock<PathBuf> = OnceLock::new();

#[cfg(target_os = "android")]
pub fn init_app_dir(dir: PathBuf) {
    let _ = APP_DIRS.set(dir);
}

pub fn app_base_dir() -> Result<PathBuf, String> {
    if let Some(dir) = APP_DIRS.get() {
        return Ok(dir.clone());
    }
    dirs::config_dir().ok_or_else(|| "no config directory available".to_string())
}

pub fn config_dir() -> Result<PathBuf, String> {
    Ok(app_base_dir()?.join("Bacon"))
}

/// The notes database lives beside the config (spec: `%APPDATA%/Bacon/bacon.db`).
pub fn db_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("bacon.db"))
}

pub fn config_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("config.json"))
}

/// Load with recovery: a corrupt file is backed up to `config.json.corrupt-<ts>`
/// and defaults are used, so a bad write can never brick startup.
pub fn load_with_recovery() -> (Config, bool) {
    let Ok(path) = config_path() else {
        return (Config::default(), false);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Config>(&text) {
            Ok(mut cfg) => {
                cfg.normalize_ranking();
                cfg.migrate_legacy();
                (cfg, false)
            }
            Err(e) => {
                tracing::warn!("config.json is corrupt ({e}); backing it up and using defaults");
                let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
                let backup = path.with_file_name(format!("config.json.corrupt-{stamp}"));
                let _ = std::fs::rename(&path, backup);
                (Config::default(), true)
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), false),
        Err(e) => {
            tracing::warn!("could not read config.json ({e}); using defaults");
            (Config::default(), false)
        }
    }
}

static SAVE_LOCK: Mutex<()> = Mutex::new(());

type SavedHook = Box<dyn Fn() + Send + Sync>;
static ON_SAVED: OnceLock<SavedHook> = OnceLock::new();

/// Register the callback fired after every successful save (lib.rs wires it
/// to emit `config://changed`).
pub fn on_saved(hook: impl Fn() + Send + Sync + 'static) {
    let _ = ON_SAVED.set(Box::new(hook));
}

pub fn save(cfg: &Config) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap();
    let path = config_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut file =
            std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(hook) = ON_SAVED.get() {
        hook();
    }
    Ok(())
}

/// RFC 7396 merge patch, except an explicit `null` *sets* null (clears an
/// optional setting) rather than reverting it to the default.
pub fn merge_patch(target: &mut serde_json::Value, patch: &serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(t), serde_json::Value::Object(p)) => {
            for (key, value) in p {
                merge_patch(
                    t.entry(key.clone()).or_insert(serde_json::Value::Null),
                    value,
                );
            }
        }
        (t, p) => *t = p.clone(),
    }
}

/// Apply a merge patch to the current config and return the result.
pub fn patched(current: &Config, patch: &serde_json::Value) -> Result<Config, String> {
    let mut value = serde_json::to_value(current).map_err(|e| e.to_string())?;
    merge_patch(&mut value, patch);
    serde_json::from_value(value).map_err(|e| format!("invalid settings: {e}"))
}

/// The daemon launch pair to use when Bacon is the first app to spawn one.
/// Order: the `src-tauri/binaries` copy (dev — the LiteRT DLLs sit beside
/// it), the bundled binary next to the executable (release), then `cargo run`
/// against the Kitty checkout. A real binary takes no arguments; only the
/// cargo fallback carries the manifest args.
///
/// The binaries-dir copy is checked FIRST on purpose: `tauri dev` also drops
/// the externalBin exe next to the debug executable, but without its DLLs —
/// spawning that copy dies instantly with STATUS_DLL_NOT_FOUND.
pub fn default_bigtiny_launch() -> (String, Vec<String>) {
    // Dev builds only: a release must run the engine shipped beside it, never
    // one from the source checkout it was built in.
    if cfg!(debug_assertions) {
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join("bigtiny2-daemon-x86_64-pc-windows-msvc.exe");
        if dev.exists() {
            return (dev.to_string_lossy().into_owned(), Vec::new());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("bigtiny2-daemon.exe");
            if bundled.exists() {
                return (bundled.to_string_lossy().into_owned(), Vec::new());
            }
        }
    }
    let manifest =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Kitty/BigTinyV2/daemon/Cargo.toml");
    (
        "cargo".to_string(),
        vec![
            "run".to_string(),
            "--manifest-path".to_string(),
            manifest.to_string_lossy().into_owned(),
            "--bin".to_string(),
            "bigtiny2-daemon".to_string(),
            "--".to_string(),
        ],
    )
}

/// The bundled kitty-tools executable for the read-only MCP row (dev falls
/// back to the copy in `src-tauri/binaries`).
pub fn bundled_kitty_tools_path() -> Option<PathBuf> {
    bundled_tool_path("kitty-tools")
}

/// The bundled kitty-web executable for the web MCP row.
pub fn bundled_kitty_web_path() -> Option<PathBuf> {
    bundled_tool_path("kitty-web")
}

/// A bundled sidecar beside the app exe (dev falls back to the copy in
/// `src-tauri/binaries`).
fn bundled_tool_path(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join(format!("{name}.exe"));
            if bundled.exists() {
                return Some(bundled);
            }
        }
    }
    if !cfg!(debug_assertions) {
        return None;
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(format!("{name}-x86_64-pc-windows-msvc.exe"));
    dev.exists().then_some(dev)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_patch_sets_only_named_fields() {
        let mut cfg = json!({"theme": "dark", "ask_shortcut": "Ctrl+K"});
        merge_patch(&mut cfg, &json!({"theme": "light"}));
        assert_eq!(cfg["theme"], "light");
        assert_eq!(cfg["ask_shortcut"], "Ctrl+K");
    }

    #[test]
    fn explicit_null_clears_a_field() {
        let mut cfg = json!({"active_provider_id": "p1"});
        merge_patch(&mut cfg, &json!({"active_provider_id": null}));
        assert!(cfg["active_provider_id"].is_null());
    }

    #[test]
    fn the_new_settings_have_safe_defaults_and_patch_cleanly() {
        let cfg = Config::default();
        assert_eq!(cfg.ribbon_position, "bottom");
        assert!(cfg.hotkeys.is_empty());
        assert!(!cfg.decision_model.configured());
        let out = patched(
            &cfg,
            &json!({
                "ribbon_position": "top",
                "hotkeys": {"bold": "Ctrl+Alt+B"},
                "decision_model": {"enabled": true, "url": "http://box:8080"}
            }),
        )
        .unwrap();
        assert_eq!(out.ribbon_position, "top");
        assert_eq!(
            out.hotkeys.get("bold").map(String::as_str),
            Some("Ctrl+Alt+B")
        );
        assert!(out.decision_model.configured());
        // Patching one hotkey leaves the others; a url alone is not enough to be on.
        let again = patched(&out, &json!({"hotkeys": {"italic": "Ctrl+Alt+I"}})).unwrap();
        assert_eq!(again.hotkeys.len(), 2);
        let off = patched(&again, &json!({"decision_model": {"enabled": false}})).unwrap();
        assert!(!off.decision_model.configured());
        assert_eq!(off.decision_model.url, "http://box:8080");
    }

    #[test]
    fn patched_round_trips_through_config() {
        let cfg = Config::default();
        let out = patched(
            &cfg,
            &json!({"theme": "light", "filing": {"max_new_tags": 5}}),
        )
        .unwrap();
        assert_eq!(out.theme, "light");
        assert_eq!(out.filing.max_new_tags, 5);
        assert_eq!(out.filing.confidence_threshold, 0.7);
    }

    #[test]
    fn unknown_fields_are_dropped_not_fatal() {
        let cfg: Config = serde_json::from_value(json!({"retired_setting": 1})).unwrap();
        assert_eq!(cfg.theme, "dark");
    }
}
