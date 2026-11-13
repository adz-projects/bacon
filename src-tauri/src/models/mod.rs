//! The local embedding model on disk. "Do we have one?" is a filesystem
//! question; the engine loads it at spawn via the `BIGTINY_LITERT__*` env.
//!
//! Bacon keeps its own models dir but falls back to Kitty's read-only: a
//! user who already downloaded EmbeddingGemma for Kitty should not pay for
//! a second copy. Bacon never writes into Kitty's directory.

// Lifted verbatim from Kitty (resumable HF download, sha256, retry budget).
// The retry-budget and partial-management helpers are not all wired yet;
// they come with the download polish pass.
#[allow(dead_code)]
pub mod download;

use std::path::{Path, PathBuf};

/// EmbeddingGemma 2 as a LiteRT-LM bundle (model + tokenizer in one file),
/// Apache 2.0 — no licence gate, no Hugging Face token. Same file Kitty's
/// engine loads, so vectors are comparable across the two apps.
pub const EMBEDDING_REPO: &str = "litert-community/embeddinggemma-2-text-270m-litert-lm";
pub const EMBEDDING_FILE: &str = "embeddinggemma-2-text-270m.litertlm";

pub fn models_dir() -> Result<PathBuf, String> {
    Ok(crate::config::config_dir()?.join("models"))
}

/// Kitty's models dir, as a read-only fallback.
fn kitty_models_dir() -> Option<PathBuf> {
    let base = dirs::config_dir()?;
    let dir = base.join("Kitty").join("models");
    dir.is_dir().then_some(dir)
}

/// The embedding model file, if it is on disk in either location.
pub fn embedding_model_path() -> Option<PathBuf> {
    let own = models_dir().ok()?.join(EMBEDDING_FILE);
    if own.is_file() {
        return Some(own);
    }
    let fallback = kitty_models_dir()?.join(EMBEDDING_FILE);
    fallback.is_file().then_some(fallback)
}

pub fn embedding_model_ready() -> bool {
    embedding_model_path().is_some()
}

/// A `.part` fragment of the embedding model in Bacon's own dir.
pub fn partial_embedding() -> Option<download::PartialDownload> {
    let dir = models_dir().ok()?;
    download::partial_downloads(&dir)
        .into_iter()
        .find(|p| p.file == EMBEDDING_FILE)
}

/// Whether `path` is inside a directory (lexical, case-insensitive on
/// Windows) — used to tell own-dir downloads from the read-only fallback.
pub fn is_within(path: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s
        }
    };
    norm(path).starts_with(&norm(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containment_is_lexical_and_case_insensitive_on_windows() {
        let dir = Path::new("C:/Users/me/AppData/Roaming/Bacon/models");
        let file = dir.join(EMBEDDING_FILE);
        assert!(is_within(&file, dir));
        assert!(!is_within(Path::new("C:/elsewhere/model.litertlm"), dir));
    }
}
