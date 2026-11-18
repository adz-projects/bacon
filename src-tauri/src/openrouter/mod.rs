//! OpenRouter's public model catalog, copied from Kitty (`src-tauri/src/openrouter/catalog.rs`).
//! Bacon uses it only to learn which reasoning-effort levels a model takes
//! (`crate::effort::detect`); it never calls OpenRouter for inference.

#[allow(dead_code)]
pub mod catalog;
