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

use std::path::PathBuf;

/// EmbeddingGemma 2 as a LiteRT-LM bundle (model + tokenizer in one file),
/// Apache 2.0 — no licence gate, no Hugging Face token. Same file Kitty's
/// engine loads, so vectors are comparable across the two apps.
pub const EMBEDDING_REPO: &str = "litert-community/embeddinggemma-2-text-270m-litert-lm";
pub const EMBEDDING_FILE: &str = "embeddinggemma-2-text-270m.litertlm";

pub fn models_dir() -> Result<PathBuf, String> {
    Ok(crate::config::config_dir()?.join("models"))
}

/// Kitty's models dirs, as read-only fallbacks: Kitty keeps models in the
/// non-roaming local app data (`%LOCALAPPDATA%/Kitty/models`); older builds
/// used the roaming config dir.
fn kitty_models_dirs() -> Vec<PathBuf> {
    [dirs::data_local_dir(), dirs::config_dir()]
        .into_iter()
        .flatten()
        .map(|base| base.join("Kitty").join("models"))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// The EmbeddingGemma 2 file Bacon uses, and whether it is Bacon's own copy
/// (which it may remove) or another app's, used read-only.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddingModel {
    pub path: PathBuf,
    pub own: bool,
}

/// EmbeddingGemma 2, from Bacon's own models dir, else a copy Kitty already
/// downloaded (so it is never downloaded twice). Bacon uses no other model.
pub fn embedding_model() -> Option<EmbeddingModel> {
    let own = models_dir().ok().map(|d| vec![d]).unwrap_or_default();
    find_embedding_model(&own, &kitty_models_dirs())
}

/// `embedding_model` over explicit directories (testable).
pub fn find_embedding_model(own: &[PathBuf], others: &[PathBuf]) -> Option<EmbeddingModel> {
    let in_dir = |dir: &PathBuf| Some(dir.join(EMBEDDING_FILE)).filter(|p| p.is_file());
    own.iter()
        .find_map(in_dir)
        .map(|path| EmbeddingModel { path, own: true })
        .or_else(|| {
            others
                .iter()
                .find_map(in_dir)
                .map(|path| EmbeddingModel { path, own: false })
        })
}

/// The embedding model file, if one is on disk anywhere Bacon looks.
pub fn embedding_model_path() -> Option<PathBuf> {
    embedding_model().map(|m| m.path)
}

/// A `.part` fragment of the embedding model in Bacon's own dir.
pub fn partial_embedding() -> Option<download::PartialDownload> {
    let dir = models_dir().ok()?;
    download::partial_downloads(&dir)
        .into_iter()
        .find(|p| p.file == EMBEDDING_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeddinggemma_2_is_found_in_bacons_dir_first_then_kittys() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("bacon");
        let kitty = dir.path().join("kitty");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&kitty).unwrap();
        let find =
            || find_embedding_model(std::slice::from_ref(&own), std::slice::from_ref(&kitty));
        assert_eq!(find(), None);

        // Kitty's older EmbeddingGemma 1 is not used.
        std::fs::write(
            kitty.join("embeddinggemma-300M_seq256_mixed-precision.tflite"),
            b"x",
        )
        .unwrap();
        std::fs::write(kitty.join("tokenizer.json"), b"{}").unwrap();
        assert_eq!(find(), None);

        std::fs::write(kitty.join(EMBEDDING_FILE), b"x").unwrap();
        assert_eq!(
            find(),
            Some(EmbeddingModel {
                path: kitty.join(EMBEDDING_FILE),
                own: false
            })
        );
        std::fs::write(own.join(EMBEDDING_FILE), b"x").unwrap();
        assert_eq!(
            find(),
            Some(EmbeddingModel {
                path: own.join(EMBEDDING_FILE),
                own: true
            })
        );
    }
}
