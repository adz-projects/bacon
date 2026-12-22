//! Vision reading (phase 8): render the PDF pages that have no usable text
//! (scans, and fonts with no character map) and transcribe them with a
//! vision-capable provider, or read a picture source; the text is stored as
//! `read_by='vision'` pages and chunks. Also drafts alt text for images flagged by the pre-export check.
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

/// The markers kitty-doc puts on a page with no usable text layer, and on a
/// page whose font has no character map (also readable from its pixels).
const IMAGE_ONLY_MARKER: &str = "[No text layer:";
const FAILED_MARKER: &str = "[This page has text that could not be extracted";

const TRANSCRIBE: &str = "Transcribe all text visible on this page exactly, preserving reading \
     order. Output only the transcribed text, with no commentary or description.";
const TRANSCRIBE_PICTURE: &str = "Transcribe all text visible in this picture exactly, \
     preserving reading order. If it has no text, describe what it shows in one or two plain \
     sentences instead. Output only the transcription or description, with no other commentary.";

#[derive(Debug, Clone, Serialize)]
pub struct VisionResult {
    pub pages_read: usize,
    pub pages_failed: usize,
    /// Pages that needed vision when this run started.
    pub image_only_pages: usize,
    /// Pages still waiting after it (beyond the cap, or failed).
    pub remaining: usize,
}

/// Find the kept original file for a source (`sources_dir/{id}_*`).
fn original_file(source_id: &str) -> Result<std::path::PathBuf, String> {
    let dir = crate::import::sources_dir()?;
    let prefix = format!("{source_id}_");
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_file() {
            return Ok(entry.path());
        }
    }
    Err("The original file for this source is not available".to_string())
}

fn require_vision_provider(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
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

/// One transcription turn on its own session.
async fn transcribe(
    app: &AppHandle,
    client: &crate::bigtiny::client::BigTinyClient,
    prompt: &str,
    mime: &str,
    data: &[u8],
) -> Option<String> {
    let session = chat::create_session(client, "bacon-vision").await.ok()?;
    let outcome = failover::send_turn(
        app,
        client,
        &session,
        chat::image_body(prompt, &[(mime.to_string(), base64_encode(data))]),
        crate::config::ModelUse::Organize,
        crate::approvals::ToolScope::Library,
        |_| {},
    )
    .await;
    chat::delete_session(client, &session).await;
    match outcome {
        Ok(o) if o.error.is_none() && !o.text.trim().is_empty() => Some(o.text.trim().to_string()),
        _ => None,
    }
}

/// The pages of a PDF source still waiting for vision, in page order: from
/// its stored pages, or (imported before pages were stored) from kitty-doc.
async fn pending_pdf_pages(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    path: &std::path::Path,
) -> Result<Vec<u32>, String> {
    let stored = sources::pages(pool, source_id).await?;
    if !stored.is_empty() {
        return Ok(stored
            .iter()
            .filter(|(_, text, by)| by == "text" && crate::import::pdf::needs_vision(text))
            .filter_map(|(page, _, _)| page.map(|p| p as u32))
            .collect());
    }
    let owned = path.to_path_buf();
    let page_texts =
        tokio::task::spawn_blocking(move || kitty_doc::tools::pdf::extract_pdf_pages(&owned))
            .await
            .map_err(|e| format!("extraction task panicked: {e}"))??;
    let read: Vec<i64> = sources::vision_pages(pool, source_id)
        .await?
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    Ok(page_texts
        .iter()
        .filter(|(_, text)| text.contains(IMAGE_ONLY_MARKER) || text.contains(FAILED_MARKER))
        .map(|(page, _)| *page)
        .filter(|p| !read.contains(&(*p as i64)))
        .collect())
}

/// Read a picture source with a vision provider: its text, or a short
/// description when it has none.
async fn read_picture(
    app: &AppHandle,
    pool: &sqlx::SqlitePool,
    source_id: &str,
    path: std::path::PathBuf,
) -> Result<VisionResult, String> {
    let client = crate::bigtiny::client::ensure_client(app)?;
    let (mime, data) = tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        kitty_doc::tools::image::prepare_for_vision(&bytes, 2000)
    })
    .await
    .map_err(|e| format!("image task panicked: {e}"))??;
    let mut result = VisionResult {
        pages_read: 0,
        pages_failed: 0,
        image_only_pages: 1,
        remaining: 0,
    };
    match transcribe(app, &client, TRANSCRIBE_PICTURE, &mime, &data).await {
        Some(text) => {
            chunks::store_source_pages(
                pool,
                source_id,
                &[chunks::SourcePage {
                    page: None,
                    text: kitty_doc::markdown::escape_text(&text),
                    read_by: "vision".to_string(),
                }],
            )
            .await?;
            result.pages_read = 1;
        }
        None => {
            result.pages_failed = 1;
            result.remaining = 1;
        }
    }
    crate::bigtiny::embeddings::spawn_index_sweep(app);
    Ok(result)
}

/// Read the pages of a source that have no usable text with a vision
/// provider: a PDF's scanned pages (and pages whose font has no character
/// map), up to `page_cap` per run, in page order wherever they are in the
/// document; or a picture source's image. Pages with a text layer are left
/// alone. Run it again to read the next pages.
#[tauri::command]
pub async fn read_source_vision(
    app: AppHandle,
    source_id: String,
    page_cap: usize,
) -> Result<VisionResult, String> {
    require_vision_provider(&app)?;
    let pool = pool(&app)?;
    let source = sources::get(&pool, &source_id).await?;
    let path = original_file(&source_id)?;
    match source.kind.as_str() {
        "pdf" => {}
        "image" => return read_picture(&app, &pool, &source_id, path).await,
        _ => return Err("Vision reading applies to PDF and picture sources".to_string()),
    }
    let client = crate::bigtiny::client::ensure_client(&app)?;
    let cap = page_cap.clamp(1, 50);

    let pending = pending_pdf_pages(&pool, &source_id, &path).await?;
    let mut result = VisionResult {
        pages_read: 0,
        pages_failed: 0,
        image_only_pages: pending.len(),
        remaining: pending.len(),
    };
    if pending.is_empty() {
        return Ok(result);
    }
    let batch: Vec<u32> = pending.iter().copied().take(cap).collect();
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let wanted = batch.clone();
    let rendered = tokio::task::spawn_blocking(move || {
        kitty_doc::pdf_render::render_pdf_page_list(&bytes, 1.5, &wanted)
    })
    .await
    .map_err(|e| format!("render task panicked: {e}"))?;
    result.pages_failed += rendered.failures.iter().filter(|f| f.page > 0).count();

    for page in rendered.pages {
        match transcribe(&app, &client, TRANSCRIBE, "image/png", &page.png).await {
            Some(text) => {
                let text = kitty_doc::markdown::escape_text(&text);
                if chunks::replace_page_with_vision(&pool, &source_id, page.page as i64, &text)
                    .await
                    .is_ok()
                {
                    result.pages_read += 1;
                } else {
                    result.pages_failed += 1;
                }
            }
            None => result.pages_failed += 1,
        }
    }
    result.remaining = pending.len() - result.pages_read;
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
    let path = match crate::images::file_name(&src) {
        Some(name) => crate::images::dir()?.join(name),
        None => resolve_image(&src)?,
    };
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
