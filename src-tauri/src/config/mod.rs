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
    /// Whether automatic genre & subject sorting runs on close/idle/import.
    #[serde(default = "default_true")]
    pub auto_sort: bool,
    /// Below this confidence the note stays in To Be Filed and the decision
    /// is recorded (filing rule 3).
    pub confidence_threshold: f32,
    /// Cap on model-added tags per note (filing rule 4).
    pub max_new_tags: u32,
}

impl Default for FilingConfig {
    fn default() -> Self {
        Self {
            auto_sort: true,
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
    /// Settings layout version. Files written before providers held many
    /// models read as 0 (a fresh config is [`CONFIG_SCHEMA`]); the startup
    /// migration (`crate::models::migrate`) brings them up.
    #[serde(default)]
    pub schema: u32,
    /// The providers (Settings → Providers), each with its models. Order is
    /// only display order: which model a use runs on is `ai_defaults`.
    pub providers: Vec<ProviderProfile>,
    /// The engine's app default (`PATCH /api/apps/me`): the provider of the
    /// Ask model. Every Bacon turn pins its own model, so this only matters
    /// to engine paths that pin nothing.
    pub active_provider_id: Option<String>,
    pub needs_default_provider: bool,
    /// How long a model may stay silent before its use's fallback model is
    /// tried (only when a fallback is set).
    pub provider_timeout_secs: u32,
    /// How the vault locks itself: minutes without use (0 = only when asked).
    pub vault_autolock_minutes: u32,
    /// `dark` | `light` | `system`.
    pub theme: String,
    /// The palette and page face: `classic` (serif, warm) | `modern`
    /// (Open Sans, monochrome) | `cli` (P39 phosphor, monospace). Both dark and light.
    #[serde(default = "default_theme_style")]
    pub theme_style: String,
    /// Note zoom (Appearance, Ctrl+= / Ctrl+- / Ctrl+0): scales the open
    /// note's text only, never the rest of the window. 0.5–2.0.
    #[serde(default = "default_zoom")]
    pub zoom: f64,
    /// Bacon's own spellchecker (desktop; Android keeps the keyboard's).
    #[serde(default = "default_true")]
    pub spellcheck_enabled: bool,
    /// The spelling dictionary: `en-US` | `en-GB`.
    #[serde(default = "default_spellcheck_locale")]
    pub spellcheck_locale: String,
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
    /// The model, reasoning effort and optional fallback model of each AI use
    /// (Settings → AI models).
    pub ai_defaults: AiDefaults,
    /// The model that summarizes the older part of a long chat (Settings → AI
    /// models). `None` = the engine's own order: a small local model when one
    /// is loaded (Kitty's), else the chat's own model.
    pub summary_model: Option<ModelRef>,
    /// Detected reasoning ladders, by provider + model (`crate::effort`).
    pub effort_caps: std::collections::BTreeMap<String, crate::effort::EffortCaps>,
    /// Discovered context windows (tokens), by provider + model
    /// (`crate::context_window`). A provider's own Context length wins.
    pub context_windows: std::collections::BTreeMap<String, u32>,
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
    /// The bacon-library MCP row: Ask everything, folder chat (its folder only),
    /// comment threads and partner mode may search the library themselves while
    /// they answer (Settings → MCP servers). Desktop only.
    pub library_tools_enabled: bool,
    /// Ids of the user's own MCP servers whose tools comment threads and
    /// partner mode may use (Settings → MCP servers). Never offered to Ask,
    /// folder chat, filing or vision.
    pub partner_mcp_servers: Vec<String>,
    /// A file or folder path the user names in a chat turn becomes readable
    /// (read-only) for that conversation (Advanced settings toggle).
    pub grant_mentioned_paths: bool,
    /// Tag marking notes to include as author context in Partner, Critique, and
    /// Comments (Settings → Style Calibration). Empty = off.
    pub author_context_tag: String,
    /// The note holding the user's style sheet (Settings → Style
    /// Calibration): built by a model from the tagged notes, then the user's
    /// to edit. `None` = no style sheet; the tagged notes calibrate alone.
    pub style_sheet_note_id: Option<String>,
    /// When the style sheet was last built (RFC 3339): edits recorded after
    /// it are "new" until the next Rebuild folds them in.
    pub style_sheet_built_at: Option<String>,
    /// While-you-type typography (Settings → Appearance), each on by default.
    /// The dash toggle governs only the `--` → em / digit-`-`-digit → en
    /// conversions; the escapes that keep markdown correct stay on regardless.
    #[serde(default = "default_true")]
    pub smart_quotes: bool,
    #[serde(default = "default_true")]
    pub smart_ellipses: bool,
    #[serde(default = "default_true")]
    pub smart_dashes: bool,
    pub filing: FilingConfig,
}

fn default_true() -> bool {
    true
}

fn default_theme_style() -> String {
    "classic".to_string()
}

fn default_zoom() -> f64 {
    1.0
}

fn default_spellcheck_locale() -> String {
    "en-US".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema: CONFIG_SCHEMA,
            providers: Vec::new(),
            active_provider_id: None,
            needs_default_provider: true,
            provider_timeout_secs: DEFAULT_PROVIDER_TIMEOUT_SECS,
            vault_autolock_minutes: 15,
            theme: "dark".to_string(),
            theme_style: "classic".to_string(),
            zoom: 1.0,
            spellcheck_enabled: true,
            spellcheck_locale: "en-US".to_string(),
            ask_shortcut: "Ctrl+K".to_string(),
            hotkeys: std::collections::BTreeMap::new(),
            ribbon_position: "bottom".to_string(),
            decision_model: DecisionModelSettings::default(),
            citation_style: "apa".to_string(),
            ai_defaults: AiDefaults::default(),
            summary_model: None,
            effort_caps: std::collections::BTreeMap::new(),
            context_windows: std::collections::BTreeMap::new(),
            comment_effort: None,
            bigtiny_command: None,
            bigtiny_args: None,
            setup_completed: false,
            kitty_tools_enabled: true,
            web_tools_enabled: true,
            library_tools_enabled: true,
            partner_mcp_servers: Vec::new(),
            grant_mentioned_paths: true,
            author_context_tag: "author-context".to_string(),
            style_sheet_note_id: None,
            style_sheet_built_at: None,
            smart_quotes: true,
            smart_ellipses: true,
            smart_dashes: true,
            filing: FilingConfig::default(),
        }
    }
}

pub const DEFAULT_PROVIDER_TIMEOUT_SECS: u32 = 45;

/// The current settings layout (see `Config::schema`).
pub const CONFIG_SCHEMA: u32 = 2;

/// One model at one provider.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider_id: String,
    pub model: String,
}

impl ModelRef {
    pub fn new(provider_id: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            model: model.into(),
        }
    }
}

/// A use's fallback: the model tried when the main one does not answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FallbackChoice {
    pub model: ModelRef,
    /// `None` = the model's ladder default.
    #[serde(default)]
    pub effort: Option<String>,
}

/// The model and effort one AI use runs on, and what takes over when that
/// model does not answer. `model: None` = not chosen yet (the use refuses to
/// run and says where to choose); `effort: None` = the ladder default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UseDefault {
    pub model: Option<ModelRef>,
    pub effort: Option<String>,
    pub fallback: Option<FallbackChoice>,
    /// Before providers held many models: the chosen card. Read once by the
    /// migration.
    #[serde(skip_serializing)]
    pub provider_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiDefaults {
    pub comments: UseDefault,
    pub partner: UseDefault,
    /// Ask everything and folder chat.
    pub ask: UseDefault,
    /// Tagging and organizing: filing, tagging, titles, and reading images
    /// (vision). Only image-reading models may be chosen.
    pub organize: UseDefault,
}

impl Default for AiDefaults {
    fn default() -> Self {
        Self {
            // Comments are quick exchanges: low effort unless changed.
            comments: UseDefault {
                effort: Some("low".to_string()),
                ..UseDefault::default()
            },
            partner: UseDefault::default(),
            ask: UseDefault::default(),
            organize: UseDefault::default(),
        }
    }
}

impl AiDefaults {
    pub fn get(&self, use_: ModelUse) -> &UseDefault {
        match use_ {
            ModelUse::Comments => &self.comments,
            ModelUse::Partner => &self.partner,
            ModelUse::Ask => &self.ask,
            ModelUse::Organize => &self.organize,
        }
    }

    pub fn get_mut(&mut self, use_: ModelUse) -> &mut UseDefault {
        match use_ {
            ModelUse::Comments => &mut self.comments,
            ModelUse::Partner => &mut self.partner,
            ModelUse::Ask => &mut self.ask,
            ModelUse::Organize => &mut self.organize,
        }
    }

    /// No use has a model yet (a fresh setup: the first provider fills them).
    pub fn none_chosen(&self) -> bool {
        ModelUse::ALL.iter().all(|u| self.get(*u).model.is_none())
    }
}

/// The four things a model is chosen for (Settings → AI models).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelUse {
    Comments,
    Partner,
    Ask,
    Organize,
}

impl ModelUse {
    pub const ALL: [ModelUse; 4] = [
        ModelUse::Comments,
        ModelUse::Partner,
        ModelUse::Ask,
        ModelUse::Organize,
    ];

    /// The card's name in Settings → AI models.
    pub fn label(self) -> &'static str {
        match self {
            ModelUse::Comments => "Comments",
            ModelUse::Partner => "Writing partner",
            ModelUse::Ask => "Ask everything and folder chat",
            ModelUse::Organize => "Tagging and organizing",
        }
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
        self.zoom = clamp_zoom(self.zoom);
        self.spellcheck_locale =
            crate::spellcheck::normalize_locale(&self.spellcheck_locale).to_string();
        self.drop_missing_models();
    }

    /// Whether `m` is a listed, switched-on model of an existing provider.
    pub fn model_available(&self, m: &ModelRef) -> bool {
        self.providers
            .iter()
            .any(|p| p.id == m.provider_id && p.is_enabled(&m.model))
    }

    /// A use whose model (or fallback) was removed or switched off forgets
    /// it; it is never silently replaced with another.
    pub fn drop_missing_models(&mut self) {
        if self.schema < CONFIG_SCHEMA {
            // The migration still has to read the old card choices.
            return;
        }
        for use_ in ModelUse::ALL {
            let d = self.ai_defaults.get(use_);
            let keep_main = d.model.as_ref().map_or(true, |m| self.model_available(m));
            let keep_fallback = d
                .fallback
                .as_ref()
                .map_or(true, |f| self.model_available(&f.model));
            let d = self.ai_defaults.get_mut(use_);
            if !keep_main {
                d.model = None;
            }
            if !keep_fallback {
                d.fallback = None;
            }
        }
        if self
            .summary_model
            .as_ref()
            .is_some_and(|m| !self.model_available(m))
        {
            self.summary_model = None;
        }
    }

    /// The engine's app default follows the Ask model's provider (else the
    /// first provider).
    pub fn refresh_app_default(&mut self) {
        self.active_provider_id = self
            .ai_defaults
            .ask
            .model
            .as_ref()
            .map(|m| m.provider_id.clone())
            .or_else(|| self.providers.first().map(|p| p.id.clone()));
        self.needs_default_provider = self.providers.is_empty();
    }

    /// The silence allowed before failing over to the next provider.
    pub fn provider_timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.provider_timeout_secs.clamp(5, 600)))
    }

    /// The tag name marking author-context notes, or `None` when disabled.
    pub fn effective_author_tag(&self) -> Option<&str> {
        let trimmed = self.author_context_tag.trim();
        (!trimmed.is_empty()).then_some(trimmed)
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
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    let mut cfg: Config =
        serde_json::from_value(value).map_err(|e| format!("invalid settings: {e}"))?;
    cfg.zoom = clamp_zoom(cfg.zoom);
    cfg.spellcheck_locale = crate::spellcheck::normalize_locale(&cfg.spellcheck_locale).to_string();
    Ok(cfg)
}

/// Zoom stays in 0.5–2.0; anything else (a hand-edited file, a stray patch)
/// falls back to the range, and a non-number to 1.0.
pub fn clamp_zoom(z: f64) -> f64 {
    if !z.is_finite() {
        return 1.0;
    }
    (z.clamp(0.5, 2.0) * 100.0).round() / 100.0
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
    fn a_summary_model_that_is_gone_is_forgotten() {
        let mut cfg = Config {
            providers: vec![providers::ProviderProfile {
                id: "p".to_string(),
                models: vec!["small".to_string()],
                ..Default::default()
            }],
            summary_model: Some(ModelRef::new("p", "small")),
            ..Config::default()
        };
        cfg.drop_missing_models();
        assert_eq!(cfg.summary_model, Some(ModelRef::new("p", "small")));
        cfg.providers[0].disabled_models = vec!["small".to_string()];
        cfg.drop_missing_models();
        assert_eq!(cfg.summary_model, None);
    }

    #[test]
    fn merge_patch_sets_only_named_fields() {
        let mut cfg = json!({"theme": "dark", "ask_shortcut": "Ctrl+K"});
        merge_patch(&mut cfg, &json!({"theme": "light"}));
        assert_eq!(cfg["theme"], "light");
        assert_eq!(cfg["ask_shortcut"], "Ctrl+K");
    }

    #[test]
    fn zoom_stays_in_range_whatever_the_patch_says() {
        let cfg = Config::default();
        assert_eq!(cfg.zoom, 1.0);
        assert_eq!(patched(&cfg, &json!({"zoom": 5.0})).unwrap().zoom, 2.0);
        assert_eq!(patched(&cfg, &json!({"zoom": 0.01})).unwrap().zoom, 0.5);
        assert_eq!(patched(&cfg, &json!({"zoom": 1.25})).unwrap().zoom, 1.25);
        assert_eq!(clamp_zoom(f64::NAN), 1.0);
        // An old file without the field reads as 1.0.
        let old: Config = serde_json::from_value(json!({"theme": "dark"})).unwrap();
        assert_eq!(old.zoom, 1.0);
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
        assert_eq!(cfg.author_context_tag, "author-context");
    }

    #[test]
    fn author_context_tag_defaults_and_patches() {
        let cfg = Config::default();
        assert_eq!(cfg.effective_author_tag(), Some("author-context"));
        let custom = patched(&cfg, &json!({"author_context_tag": "  voice-notes  "})).unwrap();
        assert_eq!(custom.effective_author_tag(), Some("voice-notes"));
        let disabled = patched(&cfg, &json!({"author_context_tag": "   "})).unwrap();
        assert_eq!(disabled.effective_author_tag(), None);
    }
}
