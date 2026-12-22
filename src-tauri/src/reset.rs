//! Settings → Advanced → Danger zone: wiping Bacon's notes, or everything.
//!
//! A reset cannot delete the database while the app has it open, so it is
//! asked for and then carried out on the next start, before anything opens
//! the files: the request writes a marker and restarts the app, and
//! [`apply_pending`] (first thing in `run`) does the deleting.
//!
//! * **Database**: the notes database (notes, folders, tags, sources, comments,
//!   version history, filing log, vault) and the kept source originals.
//!   Settings, providers and keys stay.
//! * **Everything**: the above, plus settings and the keys Bacon stored for
//!   providers and the decision model. Downloaded models are kept (they are
//!   large and the same for everyone), and so is Bacon's registration with the
//!   shared engine — dropping that would orphan Bacon's identity there.

use std::path::Path;

const MARKER: &str = "reset.pending";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResetKind {
    Database,
    Everything,
}

impl ResetKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "database" => Some(Self::Database),
            "everything" => Some(Self::Everything),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Database => "database",
            Self::Everything => "everything",
        }
    }
}

/// Ask for a reset on the next start.
pub fn request(kind: ResetKind) -> Result<(), String> {
    let dir = crate::config::config_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(MARKER), kind.as_str()).map_err(|e| e.to_string())
}

/// Carry out a requested reset. Runs before the config is loaded or the
/// database opened. Failures are logged, never fatal: the app still starts.
pub fn apply_pending() {
    let Ok(dir) = crate::config::config_dir() else {
        return;
    };
    let marker = dir.join(MARKER);
    let Ok(text) = std::fs::read_to_string(&marker) else {
        return;
    };
    let _ = std::fs::remove_file(&marker);
    let Some(kind) = ResetKind::parse(&text) else {
        return;
    };
    tracing::warn!("resetting Bacon ({})", kind.as_str());
    if kind == ResetKind::Everything {
        forget_secrets(&dir);
    }
    for path in files_to_remove(&dir, kind) {
        let result = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(e) = result {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("reset could not remove {}: {e}", path.display());
            }
        }
    }
}

/// What a reset removes from the data dir.
fn files_to_remove(dir: &Path, kind: ResetKind) -> Vec<std::path::PathBuf> {
    let mut out: Vec<_> = [
        "bacon.db",
        "bacon.db-wal",
        "bacon.db-shm",
        "bacon.db-journal",
        "sources",
        crate::images::DIR,
        // Copies of the notes made before updates.
        crate::db::BACKUPS,
    ]
    .iter()
    .map(|n| dir.join(n))
    .collect();
    if kind == ResetKind::Everything {
        // Everything else Bacon keeps there (settings and their backups, the
        // document cache), except the downloaded models.
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if entry.file_name() != "models" && !out.contains(&path) {
                    out.push(path);
                }
            }
        }
    }
    out
}

/// The provider and decision-model keys in the OS secret store, read from the
/// settings before they are deleted.
fn forget_secrets(dir: &Path) {
    let ids: Vec<String> = std::fs::read_to_string(dir.join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|cfg| {
            cfg.get("providers")
                .and_then(|p| p.as_array())
                .map(|cards| {
                    cards
                        .iter()
                        .filter_map(|c| c.get("id").and_then(|v| v.as_str()).map(str::to_string))
                        .collect()
                })
        })
        .unwrap_or_default();
    for id in ids
        .iter()
        .map(String::as_str)
        .chain([crate::commands::decision_model::DECISION_MODEL_KEY])
    {
        crate::config::providers::delete_secret(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_reset_keeps_settings_and_models() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["bacon.db", "config.json"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        std::fs::create_dir_all(dir.path().join("models")).unwrap();
        let gone = files_to_remove(dir.path(), ResetKind::Database);
        assert!(gone.contains(&dir.path().join("bacon.db")));
        assert!(gone.contains(&dir.path().join("backups")));
        assert!(!gone.contains(&dir.path().join("config.json")));
        assert!(!gone.contains(&dir.path().join("models")));
    }

    #[test]
    fn a_full_reset_removes_everything_but_the_models() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["bacon.db", "config.json", "config.json.bak"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        std::fs::create_dir_all(dir.path().join("models")).unwrap();
        std::fs::create_dir_all(dir.path().join("cache")).unwrap();
        let gone = files_to_remove(dir.path(), ResetKind::Everything);
        for name in ["bacon.db", "config.json", "config.json.bak", "cache"] {
            assert!(gone.contains(&dir.path().join(name)), "{name}");
        }
        assert!(!gone.contains(&dir.path().join("models")));
    }

    #[test]
    fn only_known_kinds_are_accepted() {
        assert_eq!(ResetKind::parse("database\n"), Some(ResetKind::Database));
        assert_eq!(ResetKind::parse("everything"), Some(ResetKind::Everything));
        assert_eq!(ResetKind::parse("rm -rf"), None);
    }
}
