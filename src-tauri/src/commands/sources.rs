//! Source import commands. Extraction is deterministic and runs on the
//! blocking pool; the original file is kept under Bacon's data dir so the
//! read-only tools can reach it, and so an improved converter can read it
//! again.

use serde::Serialize;
use tauri::AppHandle;

use crate::db::chunks::{self, SourcePage};
use crate::db::sources;
use crate::import;

use super::pool;

#[derive(Debug, Clone, Serialize)]
pub struct ImportResult {
    pub title: String,
    pub status: String, // imported | updated | already | error
    pub source_id: Option<String>,
    pub message: Option<String>,
}

#[tauri::command]
pub async fn import_files(
    app: AppHandle,
    folder_id: String,
    paths: Vec<String>,
) -> Result<Vec<ImportResult>, String> {
    let pool = pool(&app)?;
    // A dropped directory contributes the supported documents beneath it.
    let (files, truncated) =
        tokio::task::spawn_blocking(move || import::expand_dropped_paths(&paths))
            .await
            .map_err(|e| format!("could not read the dropped items: {e}"))?;
    let mut results = Vec::new();
    for path in files {
        let res = import_one_file(&pool, &folder_id, &path.to_string_lossy()).await;
        if res.status == "imported" {
            if let Some(ref sid) = res.source_id {
                crate::commands::sorting::spawn_sort_source(app.clone(), sid.clone());
            }
        }
        results.push(res);
    }
    if truncated {
        results.push(ImportResult {
            title: "Dropped folder".to_string(),
            status: "error".to_string(),
            source_id: None,
            message: Some(format!(
                "only the first {} files were imported; drop the rest again",
                import::MAX_DROPPED_FILES
            )),
        });
    }
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    Ok(results)
}

/// Copy a file into Bacon's data dir as the kept original of `source_id`.
async fn keep_original(source_id: &str, from: &std::path::Path) {
    let Ok(dir) = import::sources_dir() else {
        return;
    };
    let file_name = from
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "original".to_string());
    let dest = dir.join(format!("{source_id}_{file_name}"));
    let from = from.to_path_buf();
    // Off the async runtime: the original may be large.
    let kept = tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not create the sources dir: {e}"))?;
        std::fs::copy(&from, &dest)
            .map(|_| ())
            .map_err(|e| format!("could not keep the original {}: {e}", from.display()))
    })
    .await
    .unwrap_or_else(|e| Err(format!("copy task panicked: {e}")));
    if let Err(e) = kept {
        tracing::warn!("{e}");
    }
}

/// Write bytes as the kept original of `source_id` under `file_name`.
async fn keep_bytes(source_id: &str, file_name: &str, bytes: Vec<u8>) {
    let Ok(dir) = import::sources_dir() else {
        return;
    };
    let dest = dir.join(format!("{source_id}_{file_name}"));
    let kept = tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not create the sources dir: {e}"))?;
        std::fs::write(&dest, bytes).map_err(|e| format!("could not keep the page: {e}"))
    })
    .await
    .unwrap_or_else(|e| Err(format!("write task panicked: {e}")));
    if let Err(e) = kept {
        tracing::warn!("{e}");
    }
}

/// Store a new source's converted text and stamp the converter version.
async fn store_text(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    pages: &[(Option<i64>, String)],
) -> Result<(), String> {
    chunks::reindex_source(pool, source_id, pages).await?;
    sources::set_extractor(pool, source_id, import::EXTRACTOR).await
}

/// Save harvested source metadata and apply deterministic `"import"` genre
/// when available (never for Vault items).
async fn record_imported_meta(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    meta_json: Option<&str>,
) {
    let Some(raw) = meta_json else {
        return;
    };
    if let Err(e) = sources::set_imported_meta(pool, source_id, Some(raw)).await {
        tracing::warn!("saving imported metadata for {source_id}: {e}");
        return;
    }
    if sources::in_vault(pool, source_id).await.unwrap_or(true) {
        return;
    }
    let Ok(meta) = serde_json::from_str::<import::SourceImportedMeta>(raw) else {
        return;
    };
    if let Some(mapped) = import::map_imported_meta(&meta) {
        let already_user = crate::db::taxonomy::get_classification(pool, "source", source_id)
            .await
            .ok()
            .flatten()
            .is_some_and(|c| c.set_by == "user");
        if !already_user {
            let _ = crate::db::taxonomy::set_genre(
                pool,
                "source",
                source_id,
                mapped.genre_id,
                Some(mapped.schema_type),
                mapped.main_entity_type,
                "import",
                0.95,
                "Matched imported document metadata.",
                false,
                None,
                None,
            )
            .await;
        }
    }
}

async fn import_one_file(pool: &sqlx::SqlitePool, folder_id: &str, path: &str) -> ImportResult {
    let src = std::path::Path::new(path);
    let title = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    let fail = |msg: String| ImportResult {
        title: title.clone(),
        status: "error".to_string(),
        source_id: None,
        message: Some(msg),
    };

    let fingerprint = match import::file_fingerprint(src) {
        Ok(fp) => fp,
        Err(e) => return fail(e),
    };
    let origin = src.to_string_lossy().into_owned();

    match sources::find_by_origin(pool, &origin, &fingerprint).await {
        Ok(Some(existing)) => {
            return ImportResult {
                title: existing.title,
                status: "already".to_string(),
                source_id: Some(existing.id),
                message: None,
            };
        }
        Ok(None) => {}
        Err(e) => return fail(e),
    }

    // Extract off the async runtime; kitty-doc isolates malformed-file panics.
    let owned = src.to_path_buf();
    let extracted = match tokio::task::spawn_blocking(move || import::extract_file(&owned)).await {
        Ok(Ok(text)) => text,
        Ok(Err(e)) => return fail(e),
        Err(e) => return fail(format!("extraction task panicked: {e}")),
    };

    // A changed file replaces its earlier import.
    if let Ok(Some(old)) = sources::find_by_origin_path(pool, &origin).await {
        let _ = delete_source_inner(pool, &old.id).await;
    }

    let source = match sources::create(
        pool,
        folder_id,
        &extracted.kind,
        &extracted.title,
        &origin,
        &fingerprint,
    )
    .await
    {
        Ok(s) => s,
        Err(e) => return fail(e),
    };

    // Keep the original inside Bacon's data dir (the read-only tool scope).
    keep_original(&source.id, src).await;

    if let Err(e) = store_text(pool, &source.id, &extracted.pages).await {
        return fail(e);
    }
    if let Err(e) = chunks::set_page_labels(pool, &source.id, &extracted.labels).await {
        tracing::warn!("printed page numbers for {}: {e}", source.id);
    }
    record_imported_meta(pool, &source.id, extracted.imported_meta.as_deref()).await;
    ImportResult {
        title: source.title.clone(),
        status: "imported".to_string(),
        source_id: Some(source.id),
        message: (!extracted.notes.is_empty()).then(|| extracted.notes.join("; ")),
    }
}

/// Is this response a document file rather than a web page? Returns the
/// extension to read it as.
fn document_ext(content_type: &str, url: &reqwest::Url) -> Option<String> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let by_mime = match mime.as_str() {
        "application/pdf" => Some("pdf"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.oasis.opendocument.text" => Some("odt"),
        "text/csv" => Some("csv"),
        "text/plain" => Some("txt"),
        "text/markdown" => Some("md"),
        "application/json" => Some("json"),
        m if m.starts_with("image/") => m
            .strip_prefix("image/")
            .map(|e| if e == "jpeg" { "jpg" } else { e })
            .filter(|e| import::IMAGE_EXTENSIONS.contains(e)),
        _ => None,
    };
    if let Some(e) = by_mime {
        return Some(e.to_string());
    }
    // A generic type: go by the address's file extension.
    if mime.is_empty() || mime == "application/octet-stream" {
        let ext = url
            .path()
            .rsplit('/')
            .next()
            .and_then(|f| f.rsplit_once('.'))
            .map(|(_, e)| e.to_ascii_lowercase())?;
        if import::SUPPORTED_EXTENSIONS.contains(&ext.as_str()) && !ext.starts_with("htm") {
            return Some(ext);
        }
    }
    None
}

/// A file name for a downloaded document: the address's last segment, with
/// the extension it is read as.
fn download_name(url: &reqwest::Url, ext: &str) -> String {
    let stem = url
        .path_segments()
        .and_then(|mut s| s.next_back().map(str::to_string))
        .filter(|s| !s.is_empty())
        .map(|s| {
            let decoded = percent_decode(&s);
            match decoded.rsplit_once('.') {
                Some((stem, _)) if !stem.is_empty() => stem.to_string(),
                _ => decoded,
            }
        })
        .unwrap_or_else(|| url.host_str().unwrap_or("download").to_string());
    let safe: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_.()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    format!("{}.{ext}", safe.trim())
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[tauri::command]
pub async fn import_web(
    app: AppHandle,
    folder_id: String,
    url: String,
) -> Result<ImportResult, String> {
    let pool = pool(&app)?;
    let url = url.trim().to_string();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("The URL must start with http:// or https://".to_string());
    }
    let resp = crate::util::http_client()
        .get(&url)
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| format!("could not fetch the page: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("the page answered {}", resp.status()));
    }
    let final_url = resp.url().clone();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let doc_ext = document_ext(&content_type, &final_url);
    // Read with a cap: a huge (or hostile) page must not exhaust memory.
    let cap = if doc_ext.is_some() {
        MAX_DOCUMENT_BYTES
    } else {
        MAX_PAGE_BYTES
    };
    let bytes = read_capped(resp, cap).await?;
    let fingerprint = import::sha256_hex(&bytes);

    if let Some(existing) = sources::find_by_origin(&pool, &url, &fingerprint).await? {
        return Ok(ImportResult {
            title: existing.title,
            status: "already".to_string(),
            source_id: Some(existing.id),
            message: None,
        });
    }

    // A PDF, Word file or picture at this address imports as that document.
    if let Some(ext) = doc_ext {
        return import_downloaded(
            &app,
            &pool,
            &folder_id,
            &url,
            &final_url,
            &ext,
            bytes,
            &fingerprint,
        )
        .await;
    }

    // HTML parsing is CPU work: off the async runtime.
    let page = bytes.clone();
    let base = final_url.clone();
    let (title, text, imported_meta) = tokio::task::spawn_blocking(move || {
        import::extract_web_with_meta(&page, &content_type, &base)
    })
    .await
    .map_err(|e| format!("could not read the page: {e}"))?;
    if text.trim().is_empty() {
        return Err("no readable text found on the page".to_string());
    }
    if let Some(old) = sources::find_by_origin_path(&pool, &url).await? {
        delete_source_inner(&pool, &old.id).await?;
    }
    let source = sources::create(&pool, &folder_id, "web", &title, &url, &fingerprint).await?;
    // The page as fetched, so a better converter can read it again.
    keep_bytes(&source.id, WEB_PAGE_FILE, bytes).await;
    store_text(&pool, &source.id, &[(None, text)]).await?;
    record_imported_meta(&pool, &source.id, imported_meta.as_deref()).await;
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    crate::commands::sorting::spawn_sort_source(app.clone(), source.id.clone());
    Ok(ImportResult {
        title: source.title.clone(),
        status: "imported".to_string(),
        source_id: Some(source.id),
        message: None,
    })
}

#[allow(clippy::too_many_arguments)]
async fn import_downloaded(
    app: &AppHandle,
    pool: &sqlx::SqlitePool,
    folder_id: &str,
    url: &str,
    final_url: &reqwest::Url,
    ext: &str,
    bytes: Vec<u8>,
    fingerprint: &str,
) -> Result<ImportResult, String> {
    let name = download_name(final_url, ext);
    // Extract from a private temporary copy, then keep it as the original.
    let tmp = tempfile_in_sources(&name)?;
    let tmp_path = tmp.clone();
    let data = bytes.clone();
    let extracted = tokio::task::spawn_blocking(move || {
        std::fs::write(&tmp_path, &data)
            .map_err(|e| format!("could not save the download: {e}"))?;
        import::extract_file(&tmp_path)
    })
    .await
    .map_err(|e| format!("extraction task panicked: {e}"))?;
    let _ = std::fs::remove_file(&tmp);
    let extracted = extracted?;
    if let Some(old) = sources::find_by_origin_path(pool, url).await? {
        delete_source_inner(pool, &old.id).await?;
    }
    let source = sources::create(
        pool,
        folder_id,
        &extracted.kind,
        &extracted.title,
        url,
        fingerprint,
    )
    .await?;
    keep_bytes(&source.id, &name, bytes).await;
    store_text(pool, &source.id, &extracted.pages).await?;
    chunks::set_page_labels(pool, &source.id, &extracted.labels).await?;
    record_imported_meta(pool, &source.id, extracted.imported_meta.as_deref()).await;
    crate::bigtiny::embeddings::spawn_index_sweep(app);
    crate::commands::sorting::spawn_sort_source(app.clone(), source.id.clone());
    Ok(ImportResult {
        title: source.title.clone(),
        status: "imported".to_string(),
        source_id: Some(source.id),
        message: (!extracted.notes.is_empty()).then(|| extracted.notes.join("; ")),
    })
}

/// A path for a temporary download inside Bacon's data dir.
fn tempfile_in_sources(name: &str) -> Result<std::path::PathBuf, String> {
    let dir = import::sources_dir()?.join("tmp");
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create a temp dir: {e}"))?;
    Ok(dir.join(format!("{}_{name}", crate::db::new_id("dl"))))
}

#[tauri::command]
pub async fn import_text(
    app: AppHandle,
    folder_id: String,
    title: String,
    text: String,
) -> Result<ImportResult, String> {
    let pool = pool(&app)?;
    if text.trim().is_empty() {
        return Err("Nothing to import".to_string());
    }
    let title = if title.trim().is_empty() {
        "Pasted text".to_string()
    } else {
        title.trim().to_string()
    };
    let fingerprint = import::sha256_hex(text.as_bytes());
    let origin = format!("pasted:{}", &fingerprint[..16]);
    if let Some(existing) = sources::find_by_origin(&pool, &origin, &fingerprint).await? {
        return Ok(ImportResult {
            title: existing.title,
            status: "already".to_string(),
            source_id: Some(existing.id),
            message: None,
        });
    }
    let source = sources::create(&pool, &folder_id, "text", &title, &origin, &fingerprint).await?;
    store_text(&pool, &source.id, &[(None, text)]).await?;
    let meta = import::SourceImportedMeta {
        file_kind: Some("text".to_string()),
        ..Default::default()
    }
    .to_json_string();
    record_imported_meta(&pool, &source.id, meta.as_deref()).await;
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    crate::commands::sorting::spawn_sort_source(app.clone(), source.id.clone());
    Ok(ImportResult {
        title: source.title.clone(),
        status: "imported".to_string(),
        source_id: Some(source.id),
        message: None,
    })
}

#[tauri::command]
pub async fn list_sources(
    app: AppHandle,
    folder_id: Option<String>,
    tag_id: Option<String>,
) -> Result<Vec<sources::Source>, String> {
    let pool = pool(&app)?;
    match tag_id {
        Some(tag) => sources::list_by_tag(&pool, &tag).await,
        None => sources::list(&pool, folder_id.as_deref()).await,
    }
}

#[tauri::command]
pub async fn get_source(app: AppHandle, id: String) -> Result<sources::Source, String> {
    sources::get(&pool(&app)?, &id).await
}

#[tauri::command]
pub async fn source_text(app: AppHandle, id: String) -> Result<String, String> {
    sources::text(&pool(&app)?, &id).await
}

/// How many pages of a source wait to be read with vision (scanned PDF
/// pages; a picture not read yet counts as one).
#[tauri::command]
pub async fn source_vision_pending(app: AppHandle, id: String) -> Result<usize, String> {
    let pool = pool(&app)?;
    let source = sources::get(&pool, &id).await?;
    let pages = sources::pages(&pool, &id).await?;
    Ok(match source.kind.as_str() {
        "image" => usize::from(!pages.iter().any(|(_, _, by)| by == "vision")),
        "pdf" => pages
            .iter()
            .filter(|(_, text, by)| by == "text" && import::pdf::needs_vision(text))
            .count(),
        _ => 0,
    })
}

/// A picture source's image, as a `data:` URL for the viewer (the webview
/// never reads files itself). Large pictures are scaled down for display.
#[tauri::command]
pub async fn source_image(app: AppHandle, id: String) -> Result<String, String> {
    let source = sources::get(&pool(&app)?, &id).await?;
    if source.kind != "image" {
        return Err("This source is not a picture".to_string());
    }
    let path = kept_original(&source).ok_or("The original picture is not available")?;
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("could not read the picture: {e}"))?;
        let (mime, data) = kitty_doc::tools::image::prepare_for_vision(&bytes, 2400)?;
        use base64::Engine;
        Ok(format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(data)
        ))
    })
    .await
    .map_err(|e| format!("image task panicked: {e}"))?
}

#[tauri::command]
pub async fn move_source(
    app: AppHandle,
    id: String,
    folder_id: String,
) -> Result<sources::Source, String> {
    sources::move_to_folder(&pool(&app)?, &id, &folder_id).await
}

#[tauri::command]
pub async fn delete_source(app: AppHandle, id: String) -> Result<(), String> {
    delete_source_inner(&pool(&app)?, &id).await
}

/// The user's notes on a source's passages.
#[tauri::command]
pub async fn list_source_notes(
    app: AppHandle,
    source_id: String,
) -> Result<Vec<crate::db::source_notes::SourceNote>, String> {
    crate::db::source_notes::list(&pool(&app)?, &source_id).await
}

/// A note on the passage `start..end` (UTF-8 bytes of the source's text).
#[tauri::command]
pub async fn add_source_note(
    app: AppHandle,
    source_id: String,
    start: i64,
    end: i64,
    quote: String,
    body: String,
) -> Result<crate::db::source_notes::SourceNote, String> {
    crate::db::source_notes::add(&pool(&app)?, &source_id, start, end, &quote, &body).await
}

#[tauri::command]
pub async fn update_source_note(app: AppHandle, id: String, body: String) -> Result<(), String> {
    crate::db::source_notes::update(&pool(&app)?, &id, &body).await
}

#[tauri::command]
pub async fn delete_source_note(app: AppHandle, id: String) -> Result<(), String> {
    crate::db::source_notes::delete(&pool(&app)?, &id).await
}

/// Turn an imported source into an editable note in the same folder, with the
/// same title and its text as the body. The file it was imported from is not
/// touched; Bacon's kept copy of it goes with the source.
#[tauri::command]
pub async fn convert_source_to_note(app: AppHandle, id: String) -> Result<String, String> {
    let pool = pool(&app)?;
    let note_id = sources::convert_to_note(&pool, &id).await?;
    remove_kept_originals(&id).await;
    if let Err(e) = chunks::reindex_note(&pool, &note_id).await {
        tracing::warn!("reindex {note_id}: {e}");
    }
    crate::bigtiny::embeddings::spawn_index_sweep(&app);
    Ok(note_id)
}

async fn delete_source_inner(pool: &sqlx::SqlitePool, id: &str) -> Result<(), String> {
    sources::delete(pool, id).await?;
    remove_kept_originals(id).await;
    Ok(())
}

/// Remove kept originals belonging to a source (best-effort, off the async
/// runtime).
async fn remove_kept_originals(id: &str) {
    if let Ok(dir) = import::sources_dir() {
        let prefix = format!("{id}_");
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().starts_with(&prefix) {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
        })
        .await;
    }
}

/// The name a web source's fetched page is kept under.
const WEB_PAGE_FILE: &str = "page.html";

/// Where Bacon kept a source's original: `{id}_{file name}` in the sources
/// dir (any file of the source's, for a download whose name is not known
/// here). `None` when it is not there.
pub fn kept_original(source: &sources::Source) -> Option<std::path::PathBuf> {
    let dir = import::sources_dir().ok()?;
    let prefix = format!("{}_", source.id);
    let named = std::path::Path::new(&source.origin)
        .file_name()
        .map(|n| dir.join(format!("{prefix}{}", n.to_string_lossy())))
        .filter(|p| p.is_file());
    named.or_else(|| {
        std::fs::read_dir(&dir).ok()?.flatten().find_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.starts_with(&prefix) && e.path().is_file()).then(|| e.path())
        })
    })
}

/// Convert one source again from its kept original, keeping pages already
/// read with vision. `Ok(false)` when there is nothing to read it from.
async fn reextract_one(pool: &sqlx::SqlitePool, source: &sources::Source) -> Result<bool, String> {
    let Some(original) = kept_original(source) else {
        return Ok(false);
    };
    let mut labels: Vec<(i64, String)> = Vec::new();
    let imported_meta_json: Option<String>;
    let pages = match source.kind.as_str() {
        // Pasted text has no file; a web page is read as HTML at its address.
        "web" => {
            let base = reqwest::Url::parse(&source.origin).map_err(|e| e.to_string())?;
            let (_, text, meta) = tokio::task::spawn_blocking(move || {
                let bytes = std::fs::read(&original).map_err(|e| e.to_string())?;
                Ok::<_, String>(import::extract_web_with_meta(&bytes, "", &base))
            })
            .await
            .map_err(|e| e.to_string())??;
            imported_meta_json = meta;
            vec![(None, text)]
        }
        _ => {
            let extracted = tokio::task::spawn_blocking(move || import::extract_file(&original))
                .await
                .map_err(|e| e.to_string())??;
            labels = extracted.labels;
            imported_meta_json = extracted.imported_meta;
            extracted.pages
        }
    };
    if pages.iter().all(|(_, t)| t.trim().is_empty()) && source.kind != "image" {
        return Ok(false); // keep what was extracted before
    }
    let vision = sources::vision_pages(pool, &source.id).await?;
    let stored: Vec<SourcePage> = pages
        .into_iter()
        .map(
            |(page, text)| match vision.iter().find(|(p, _)| Some(*p) == page) {
                Some((_, v)) => SourcePage {
                    page,
                    text: v.clone(),
                    read_by: "vision".to_string(),
                },
                None => SourcePage {
                    page,
                    text,
                    read_by: "text".to_string(),
                },
            },
        )
        .collect();
    let stored = if source.kind == "image" {
        // A picture's text exists only once vision read it.
        match sources::pages(pool, &source.id)
            .await?
            .into_iter()
            .find(|(_, _, by)| by == "vision")
        {
            Some((page, text, by)) => vec![SourcePage {
                page,
                text,
                read_by: by,
            }],
            None => stored,
        }
    } else {
        stored
    };
    chunks::store_source_pages(pool, &source.id, &stored).await?;
    chunks::set_page_labels(pool, &source.id, &labels).await?;
    record_imported_meta(pool, &source.id, imported_meta_json.as_deref()).await;
    Ok(true)
}

/// Sources converted by an older version of the importer are converted again
/// from the originals Bacon kept, so improvements reach what is already in
/// the library. Pages read with vision are kept. A source with no kept
/// original (pasted text, a web page imported before pages were kept) is left
/// as it is and marked, so it is not looked at again.
pub async fn reextract_stale_sources(pool: &sqlx::SqlitePool) -> Result<usize, String> {
    let mut redone = 0;
    for source in sources::stale_extractions(pool, import::EXTRACTOR).await? {
        match reextract_one(pool, &source).await {
            Ok(true) => redone += 1,
            Ok(false) => {}
            Err(e) => tracing::warn!("re-reading source {}: {e}", source.id),
        }
        sources::set_extractor(pool, &source.id, import::EXTRACTOR).await?;
    }
    Ok(redone)
}

/// Largest web page `import_web` reads.
const MAX_PAGE_BYTES: usize = 10 * 1024 * 1024;
/// Largest document (PDF, Word…) `import_web` downloads; the same cap the
/// PDF and spreadsheet readers apply to files.
const MAX_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;

/// The response body, refusing anything over `cap` bytes.
async fn read_capped(resp: reqwest::Response, cap: usize) -> Result<Vec<u8>, String> {
    use futures_util::StreamExt;
    if resp.content_length().is_some_and(|n| n as usize > cap) {
        return Err("the page is too large to import".to_string());
    }
    let mut body: Vec<u8> = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("could not read the page: {e}"))?;
        if body.len() + chunk.len() > cap {
            return Err("the page is too large to import".to_string());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_at_an_address_are_recognised() {
        let url = reqwest::Url::parse("https://x.org/papers/Propp%20Morphology.pdf").unwrap();
        assert_eq!(
            document_ext("application/pdf", &url).as_deref(),
            Some("pdf")
        );
        assert_eq!(
            document_ext("application/octet-stream", &url).as_deref(),
            Some("pdf")
        );
        assert_eq!(document_ext("text/html; charset=utf-8", &url), None);
        assert_eq!(download_name(&url, "pdf"), "Propp Morphology.pdf");
        let bare = reqwest::Url::parse("https://x.org/").unwrap();
        assert_eq!(download_name(&bare, "pdf"), "x.org.pdf");
    }
}
