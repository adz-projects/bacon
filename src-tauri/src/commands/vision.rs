//! Vision reading (phase 8): render image-only PDF pages and transcribe them
//! with a vision-capable provider, storing the text as `read_by='vision'`
//! chunks. Also drafts alt text for images flagged by the pre-export check.
//!
//! Deterministic extraction stays in kitty-doc; the model is only used for
//! the genuinely visual step (reading pixels), and every vision chunk is
//! labelled so citations to it say so.

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::bigtiny::{chat, failover};
use crate::db::{chunks, sources};
use crate::state::AppState;

use super::pool;

/// The marker kitty-doc puts on a page with no usable text layer.
const IMAGE_ONLY_MARKER: &str = "[No text layer:";

#[derive(Debug, Clone, Serialize)]
pub struct VisionResult {
    pub pages_read: usize,
    pub pages_failed: usize,
    pub image_only_pages: usize,
}

/// Find the kept original file for a source (`sources_dir/{id}_*`).
fn original_file(source_id: &str) -> Result<std::path::PathBuf, String> {
    let dir = crate::import::sources_dir()?;
    let prefix = format!("{source_id}_");
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            return Ok(entry.path());
        }
    }
    Err("The original file for this source is not available".to_string())
}

/// Reading images runs on the tagging and organizing model, which is always
/// one that reads images.
fn require_vision_provider(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap();
    if cfg.providers.is_empty() {
        return Err(
            "No provider is set; reading images needs one (Settings → Providers)".to_string(),
        );
    }
    match &cfg.ai_defaults.organize.model {
        Some(m) if cfg.model_available(m) => Ok(()),
        _ => Err(
            "Choose a model for tagging and organizing (Settings → AI models); it reads images too"
                .to_string(),
        ),
    }
}

/// Read the image-only pages of a PDF source with a vision provider, up to
/// `page_cap` pages. Pages that already have a text layer are left alone.
#[tauri::command]
pub async fn read_source_vision(
    app: AppHandle,
    source_id: String,
    page_cap: usize,
) -> Result<VisionResult, String> {
    require_vision_provider(&app)?;
    let pool = pool(&app)?;
    let source = sources::get(&pool, &source_id).await?;
    if source.kind != "pdf" {
        return Err("Vision reading applies to PDF sources".to_string());
    }
    let path = original_file(&source_id)?;
    let client = crate::bigtiny::client::ensure_client(&app)?;
    let cap = page_cap.clamp(1, 50);

    // Which pages have no text layer? Extract first (cheap, cached).
    let owned = path.clone();
    let page_texts =
        tokio::task::spawn_blocking(move || kitty_doc::tools::pdf::extract_pdf_pages(&owned))
            .await
            .map_err(|e| format!("extraction task panicked: {e}"))??;
    let image_only: Vec<u32> = page_texts
        .iter()
        .filter(|(_, text)| text.contains(IMAGE_ONLY_MARKER))
        .map(|(page, _)| *page)
        .collect();
    if image_only.is_empty() {
        return Ok(VisionResult {
            pages_read: 0,
            pages_failed: 0,
            image_only_pages: 0,
        });
    }

    // Render the PDF (pure Rust, panic-isolated per page).
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let max_page = *image_only.iter().max().unwrap_or(&1) as usize;
    let rendered = tokio::task::spawn_blocking(move || {
        kitty_doc::pdf_render::render_pdf_bytes(&bytes, 1.5, max_page.min(cap * 2))
    })
    .await
    .map_err(|e| format!("render task panicked: {e}"))?;

    let mut result = VisionResult {
        pages_read: 0,
        pages_failed: 0,
        image_only_pages: image_only.len(),
    };
    let mut processed = 0usize;
    for page in rendered.pages {
        if processed >= cap {
            break;
        }
        if !image_only.contains(&page.page) {
            continue;
        }
        processed += 1;
        let b64 = base64_encode(&page.png);
        let session = match chat::create_session(&client, "bacon-vision").await {
            Ok(s) => s,
            Err(_) => {
                result.pages_failed += 1;
                continue;
            }
        };
        let outcome = failover::send_turn(
            &app,
            &client,
            &session,
            chat::image_body(
                "Transcribe all text visible on this page exactly, preserving reading order. \
                 Output only the transcribed text, with no commentary or description.",
                &[("image/png".to_string(), b64)],
            ),
            crate::config::ModelUse::Organize,
            crate::approvals::ToolScope::Library,
            |_| {},
        )
        .await;
        chat::delete_session(&client, &session).await;
        match outcome {
            Ok(o) if o.error.is_none() && !o.text.trim().is_empty() => {
                if chunks::replace_page_with_vision(
                    &pool,
                    &source_id,
                    page.page as i64,
                    o.text.trim(),
                )
                .await
                .is_ok()
                {
                    result.pages_read += 1;
                } else {
                    result.pages_failed += 1;
                }
            }
            _ => result.pages_failed += 1,
        }
    }
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    Ok(result)
}

#[derive(Debug, Clone, Serialize)]
pub struct AltDraft {
    pub alt: String,
}

/// Draft alt text for one image (the pre-export check offers this; the user
/// approves before it touches the note). `src` is the markdown image target.
#[tauri::command]
pub async fn draft_alt_text(app: AppHandle, src: String) -> Result<AltDraft, String> {
    require_vision_provider(&app)?;
    let path = resolve_image(&src)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        return Err("Unsupported image format for alt text".to_string());
    };
    let client = crate::bigtiny::client::ensure_client(&app)?;
    let session = chat::create_session(&client, "bacon-alt").await?;
    let outcome = failover::send_turn(
        &app,
        &client,
        &session,
        chat::image_body(
            "Write concise alt text for this image: one sentence describing what it shows, \
             for a screen reader. Output only the alt text, no quotes or preamble.",
            &[(mime.to_string(), base64_encode(&bytes))],
        ),
        crate::config::ModelUse::Organize,
        crate::approvals::ToolScope::Library,
        |_| {},
    )
    .await;
    chat::delete_session(&client, &session).await;
    let outcome = outcome?;
    if let Some(err) = outcome.error {
        return Err(err);
    }
    Ok(AltDraft {
        alt: outcome.text.trim().to_string(),
    })
}

/// The image a markdown target names, which must be one of the kept originals
/// in the data dir: a note's text (which a tool or an import may have written)
/// must not be able to send an arbitrary file on this computer to a provider.
fn resolve_image(src: &str) -> Result<std::path::PathBuf, String> {
    let dir = crate::import::sources_dir()?;
    let p = std::path::Path::new(src);
    let candidate = if p.is_absolute() {
        p.to_path_buf()
    } else {
        dir.join(p)
    };
    if !crate::approvals::within(&candidate.to_string_lossy(), &dir) {
        return Err(format!(
            "Alt text can only be drafted for images kept in Bacon’s sources (“{src}”)"
        ));
    }
    if candidate.is_file() {
        // Symlinks inside the sources dir must not lead out of it either.
        let real = candidate.canonicalize().map_err(|e| e.to_string())?;
        let real_dir = dir.canonicalize().map_err(|e| e.to_string())?;
        if real.starts_with(&real_dir) {
            return Ok(real);
        }
    }
    Err(format!("Could not find the image “{src}”"))
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}
