//! The single managed state object. Everything reads/writes through it.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use serde::Serialize;

use crate::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StackStatus {
    Starting,
    Ok,
    BackendDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupPhase {
    SpawningBackend,
    Ready,
}

/// A handle to the engine Bacon is talking to. There is deliberately no child
/// process handle and no `owned` flag: on desktop the daemon is a shared
/// machine resource Bacon must never kill, and on Android it lives inside
/// this process. Teardown is therefore always a no-op.
#[derive(Debug, Clone, Default)]
pub struct DaemonHandle {
    pub port: Option<u16>,
    pub secret_key: Option<String>,
    pub spawned_by_us: bool,
    pub instance_id: Option<String>,
    pub daemon_version: Option<String>,
}

/// A tool call the engine paused for approval that Bacon has already answered
/// (kept until the engine reports it resolved) so a re-sync or reconnect does
/// not answer one twice.
#[derive(Debug, Clone, Serialize)]
pub struct PendingApproval {
    pub action_id: String,
    pub session_id: String,
    pub tool_name: String,
    pub tool_args: serde_json::Value,
}

/// Progress of a model download, emitted on `models://progress`.
#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgress {
    pub download_id: String,
    pub model: String,
    pub received: u64,
    pub total: Option<u64>,
    pub done: bool,
    pub error: Option<String>,
}

pub struct ActiveDownload {
    pub progress: DownloadProgress,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub struct AppState {
    pub config: Mutex<Config>,
    pub config_recovered: bool,
    pub stack_status: Mutex<StackStatus>,
    pub startup_error: Mutex<Option<String>>,
    pub startup_phase: Mutex<StartupPhase>,
    pub bigtiny: Mutex<DaemonHandle>,
    pub spawn_snapshot: Mutex<Option<crate::lifecycle::bigtiny_env::SpawnSnapshot>>,
    pub restart_in_progress: AtomicBool,
    pub app_events_started: AtomicBool,
    pub pending_approvals: Mutex<HashMap<String, PendingApproval>>,
    /// Pauses currently waiting for a human decision in the HITL approval card.
    pub awaiting_approvals: Mutex<HashMap<String, crate::approvals::ApprovalPrompt>>,
    /// Live `cartridge_progress` forwarders keyed by engine cartridge `run_id`.
    pub cartridge_watchers:
        Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<serde_json::Value>>>,
    /// The embedding model the engine last reported (None = unavailable).
    pub embedding_model: Mutex<Option<String>>,
    pub indexing: AtomicBool,
    pub downloads: Mutex<HashMap<String, ActiveDownload>>,
    pub db: std::sync::OnceLock<sqlx::SqlitePool>,
    /// OpenRouter's model catalog (reasoning levels for `crate::effort`),
    /// loaded from its disk cache and refreshed when stale.
    pub openrouter_catalog: Mutex<Option<crate::openrouter::catalog::OpenRouterCatalog>>,
    /// The spellchecker's loaded dictionary (locale + personal words), built
    /// on first use; None until then or after a locale change.
    pub spell: tokio::sync::Mutex<Option<std::sync::Arc<crate::spellcheck::Engine>>>,
}

impl AppState {
    pub fn new(config: Config, config_recovered: bool) -> Self {
        Self {
            config: Mutex::new(config),
            config_recovered,
            stack_status: Mutex::new(StackStatus::Starting),
            startup_error: Mutex::new(None),
            startup_phase: Mutex::new(StartupPhase::SpawningBackend),
            bigtiny: Mutex::new(DaemonHandle::default()),
            spawn_snapshot: Mutex::new(None),
            restart_in_progress: AtomicBool::new(false),
            app_events_started: AtomicBool::new(false),
            pending_approvals: Mutex::new(HashMap::new()),
            awaiting_approvals: Mutex::new(HashMap::new()),
            cartridge_watchers: Mutex::new(HashMap::new()),
            embedding_model: Mutex::new(None),
            indexing: AtomicBool::new(false),
            downloads: Mutex::new(HashMap::new()),
            db: std::sync::OnceLock::new(),
            openrouter_catalog: Mutex::new(crate::openrouter::catalog::load_disk_cache()),
            spell: tokio::sync::Mutex::new(None),
        }
    }

    pub fn set_status(&self, status: StackStatus) {
        *self.stack_status.lock().unwrap_or_else(|e| e.into_inner()) = status;
    }

    pub fn status(&self) -> StackStatus {
        *self.stack_status.lock().unwrap_or_else(|e| e.into_inner())
    }
}
