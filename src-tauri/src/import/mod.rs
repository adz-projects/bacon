//! Source import: deterministic extraction in Bacon's own Rust (spec: no
//! model in the extraction path). Every format becomes markdown that keeps
//! the document's structure — headings, lists, tables, emphasis, links,
//! footnotes — and shows anything that is not markup as written: Word,
//! OpenDocument and PowerPoint through kitty-doc's converters, PDF through
//! kitty-doc's text layer plus `pdf` (paragraphs, headers, bookmarks), HTML
//! files and web pages through `html`, spreadsheets and the plain-text
//! families through `text`. Pasted text is kept as typed.

pub mod html;
pub mod pdf;
pub mod pdf_layout;
pub mod text;

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The converter version stamped on each source. When it changes, sources
/// whose original Bacon kept are converted again at startup.
pub const EXTRACTOR: &str = "bacon-3";

/// Structured metadata hints persisted in `sources.imported_meta_json` for
/// deterministic genre mapping and display without re-reading raw files.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SourceImportedMeta {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schema_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub og_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation_doi: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation_journal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

impl SourceImportedMeta {
    pub fn from_html(
        meta: html::ExtractedHtmlMeta,
        kind: Option<&str>,
        origin: Option<&str>,
    ) -> Self {
        Self {
            schema_types: meta.schema_types,
            og_type: meta.og_type,
            citation_doi: meta.citation_doi,
            citation_journal: meta.citation_journal,
            file_kind: kind.map(str::to_string),
            origin: origin.map(str::to_string),
        }
    }

    pub fn to_json_string(&self) -> Option<String> {
        if self.schema_types.is_empty()
            && self.og_type.is_none()
            && self.citation_doi.is_none()
            && self.citation_journal.is_none()
            && self.file_kind.is_none()
            && self.origin.is_none()
        {
            return None;
        }
        serde_json::to_string(self).ok()
    }
}

/// Deterministically map `SourceImportedMeta` to a Bacon genre + schema type
/// using `bacon_taxonomy::metadata`. Order of precedence:
/// 1. JSON-LD `@type` / `mainEntity.@type` (ignoring generic `WebPage` when a richer type or hint exists)
/// 2. Citation DOI / journal meta (scholarly research article)
/// 3. OpenGraph `og:type`
/// 4. File kind / extension (`from_source_kind`)
pub fn map_imported_meta(
    meta: &SourceImportedMeta,
) -> Option<bacon_taxonomy::metadata::MappedClassification> {
    use bacon_taxonomy::metadata;
    // Prefer specific schema.org types over generic WebPage if present
    for ty in &meta.schema_types {
        if ty.eq_ignore_ascii_case("WebPage") {
            continue;
        }
        if let Some(m) = metadata::from_schema_type(ty) {
            return Some(m);
        }
    }
    if meta.citation_doi.is_some() || meta.citation_journal.is_some() {
        if let Some(m) = metadata::from_crossref_type("journal-article") {
            return Some(m);
        }
    }
    if let Some(og) = meta.og_type.as_deref() {
        if let Some(m) = metadata::from_opengraph(og) {
            return Some(m);
        }
    }
    for ty in &meta.schema_types {
        if let Some(m) = metadata::from_schema_type(ty) {
            return Some(m);
        }
    }
    if let (Some(kind), Some(origin)) = (meta.file_kind.as_deref(), meta.origin.as_deref()) {
        if let Some(m) = metadata::from_source_kind(kind, origin) {
            return Some(m);
        }
    }
    None
}

/// Extracted content ready for storing. `pages` carries 1-based page (or
/// slide) numbers for paginated formats, `None` otherwise. `notes` are
/// things the user should know about the import (scanned pages).
pub struct ImportedText {
    pub kind: String,
    pub title: String,
    pub pages: Vec<(Option<i64>, String)>,
    pub notes: Vec<String>,
    /// Page numbers printed on the pages, `(page, "402")` (PDF only).
    pub labels: Vec<(i64, String)>,
    /// Serialized `SourceImportedMeta` JSON when metadata hints exist.
    pub imported_meta: Option<String>,
}

pub fn sources_dir() -> Result<PathBuf, String> {
    Ok(crate::config::config_dir()?.join("sources"))
}

/// (len, mtime) fingerprint of a file on disk — the same identity the
/// extraction cache uses, so a touched-but-unchanged file re-imports cheaply
/// and a changed one is detected.
pub fn file_fingerprint(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Ok(format!("{}:{mtime}", meta.len()))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Extensions `extract_file` understands (kept in step with its match; a test
/// enforces it). Used to filter the contents of a dropped directory.
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "pdf", "docx", "odt", "pptx", "html", "htm", "xhtml", "xlsx", "xlsm", "xls", "ods", "txt",
    "text", "md", "markdown", "rst", "csv", "tsv", "json", "jsonl", "ndjson", "xml", "yaml", "yml",
    "toml", "ini", "log", "srt", "vtt", "png", "jpg", "jpeg", "gif", "webp", "bmp",
];

/// Picture files: imported with no text, read with vision on request.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// A directory dropped in one go never imports more than this many files.
pub const MAX_DROPPED_FILES: usize = 500;

fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Expand dropped paths into the files to import. A file is kept as given (an
/// unsupported one then reports its own error); a directory contributes every
/// supported document beneath it, in a stable order, skipping hidden entries
/// and symlinks. Returns the files plus whether the cap truncated the list.
pub fn expand_dropped_paths(paths: &[String]) -> (Vec<PathBuf>, bool) {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut truncated = false;

    fn push(out: &mut Vec<PathBuf>, truncated: &mut bool, path: PathBuf) {
        if out.contains(&path) {
            return;
        }
        if out.len() >= MAX_DROPPED_FILES {
            *truncated = true;
        } else {
            out.push(path);
        }
    }

    fn walk(dir: &Path, out: &mut Vec<PathBuf>, truncated: &mut bool) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = read.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                walk(&path, out, truncated);
            } else if kind.is_file() && is_supported(&path) {
                push(out, truncated, path);
            }
        }
    }

    for raw in paths {
        let path = PathBuf::from(raw);
        if path.is_dir() {
            walk(&path, &mut out, &mut truncated);
        } else {
            push(&mut out, &mut truncated, path);
        }
    }
    (out, truncated)
}

fn scan_note(image_only: usize, failed: usize, total: usize) -> Option<String> {
    let pages = |n: usize| {
        if n == 1 {
            "1 page".to_string()
        } else {
            format!("{n} pages")
        }
    };
    match (image_only, failed) {
        (0, 0) => None,
        (n, 0) if n == total => Some(
            "every page is a scan with no text layer; open it and choose Read with vision"
                .to_string(),
        ),
        (n, 0) => Some(format!(
            "{} of {total} are scans with no text layer; open it and choose Read with vision",
            pages(n)
        )),
        (0, f) => Some(format!(
            "the text of {} could not be extracted; open it and choose Read with vision",
            pages(f)
        )),
        (n, f) => Some(format!(
            "{} are scans and {} could not be extracted; open it and choose Read with vision",
            pages(n),
            pages(f)
        )),
    }
}

/// Extract a document by extension. Runs on the blocking pool (the caller
/// wraps this in spawn_blocking); kitty-doc isolates per-page panics.
pub fn extract_file(path: &Path) -> Result<ImportedText, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let title = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled".to_string());
    let origin_str = path.to_string_lossy().into_owned();
    let one = |kind: &str, md: String| ImportedText {
        kind: kind.to_string(),
        title: title.clone(),
        pages: vec![(None, md)],
        notes: Vec::new(),
        labels: Vec::new(),
        imported_meta: SourceImportedMeta {
            file_kind: Some(kind.to_string()),
            origin: Some(origin_str.clone()),
            ..Default::default()
        }
        .to_json_string(),
    };
    match ext.as_str() {
        "pdf" => {
            let pages = kitty_doc::tools::pdf::extract_pdf_pages(path)?;
            let outline = kitty_doc::tools::pdf::extract_pdf_outline(path).unwrap_or_default();
            let total = pages.len();
            // Where the lines sit; the plain-text path is the fallback.
            let converted = match kitty_doc::tools::pdf_layout::extract_pdf_layout(path) {
                Ok(layout) => pdf_layout::convert(pages, layout, &outline),
                Err(e) => {
                    tracing::warn!("PDF layout unavailable, reading plain text: {e}");
                    pdf::convert(pages, &outline)
                }
            };
            let notes = scan_note(converted.image_only.len(), converted.failed.len(), total)
                .into_iter()
                .collect();
            Ok(ImportedText {
                kind: "pdf".to_string(),
                title,
                pages: converted.pages,
                notes,
                labels: converted.labels,
                imported_meta: SourceImportedMeta {
                    file_kind: Some("pdf".to_string()),
                    origin: Some(origin_str),
                    ..Default::default()
                }
                .to_json_string(),
            })
        }
        "docx" => {
            let doc = kitty_doc::docx::markdown::docx_to_markdown(path)
                .map_err(|e| format!("could not read the Word document: {e:?}"))?;
            Ok(one("word", doc.markdown))
        }
        "odt" => {
            let doc = kitty_doc::office::odt::odt_to_markdown(path)?;
            Ok(one("document", doc.markdown))
        }
        "pptx" => {
            let deck = kitty_doc::office::pptx::pptx_to_markdown(path)?;
            Ok(ImportedText {
                kind: "slides".to_string(),
                title,
                pages: deck
                    .slides
                    .into_iter()
                    .map(|(n, md)| (Some(n as i64), md))
                    .collect(),
                notes: Vec::new(),
                labels: Vec::new(),
                imported_meta: SourceImportedMeta {
                    file_kind: Some("pptx".to_string()),
                    origin: Some(origin_str),
                    ..Default::default()
                }
                .to_json_string(),
            })
        }
        "html" | "htm" | "xhtml" => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let (_, md, html_meta) = html::to_markdown_with_meta(&html::decode(&bytes, None), None);
            Ok(ImportedText {
                kind: "html".to_string(),
                title,
                pages: vec![(None, md)],
                notes: Vec::new(),
                labels: Vec::new(),
                imported_meta: SourceImportedMeta::from_html(
                    html_meta,
                    Some("html"),
                    Some(&origin_str),
                )
                .to_json_string(),
            })
        }
        "xlsx" | "xlsm" | "xls" | "ods" => {
            let sheets = kitty_doc::tools::excel::extract_excel_sheets(path)?;
            Ok(one("excel", text::sheets(&sheets)))
        }
        "txt" | "text" | "md" | "markdown" | "rst" | "csv" | "tsv" | "json" | "jsonl"
        | "ndjson" | "xml" | "yaml" | "yml" | "toml" | "ini" | "log" | "srt" | "vtt" => {
            let raw = kitty_doc::extract::extract_document_text(path)?;
            Ok(one("text", text::convert(&ext, &raw)))
        }
        e if IMAGE_EXTENSIONS.contains(&e) => {
            if !path.is_file() {
                return Err(format!("{}: file not found", path.display()));
            }
            Ok(one("image", String::new()))
        }
        "" => Err(format!("no file extension on {}", path.display())),
        "doc" => Err(
            "old Word documents (.doc) cannot be read; save it as .docx in Word and import that"
                .to_string(),
        ),
        "ppt" => Err(
            "old PowerPoint files (.ppt) cannot be read; save it as .pptx and import that"
                .to_string(),
        ),
        other => Err(format!("unsupported document type: .{other}")),
    }
}

/// A web page's title and markdown. `base` resolves its relative links.
#[cfg(test)]
pub fn extract_web(bytes: &[u8], content_type: &str, base: &reqwest::Url) -> (String, String) {
    let (title, md, _) = extract_web_with_meta(bytes, content_type, base);
    (title, md)
}

/// A web page's title, markdown, and serialized `SourceImportedMeta` JSON.
pub fn extract_web_with_meta(
    bytes: &[u8],
    content_type: &str,
    base: &reqwest::Url,
) -> (String, String, Option<String>) {
    let html_text = html::decode(bytes, html::header_charset(content_type).as_deref());
    let (title, md, html_meta) = html::to_markdown_with_meta(&html_text, Some(base));
    let meta =
        SourceImportedMeta::from_html(html_meta, Some("web"), Some(base.as_str())).to_json_string();
    (title.unwrap_or_else(|| "Web page".to_string()), md, meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_pages_keep_the_article_and_drop_chrome() {
        let html = br#"<html><head><title>Test Page</title></head><body>
            <nav>Menu Home About</nav>
            <article><h1>Heading</h1><p>First paragraph.</p><p>Second paragraph.</p></article>
            <footer>Copyright</footer></body></html>"#;
        let base = reqwest::Url::parse("https://example.org/").unwrap();
        let (title, text) = extract_web(html, "text/html", &base);
        assert_eq!(title, "Test Page");
        assert!(text.contains("# Heading"));
        assert!(text.contains("First paragraph."));
        assert!(!text.contains("Menu Home About"));
        assert!(!text.contains("Copyright"));
    }

    #[test]
    fn scan_notes_name_the_pages() {
        assert_eq!(scan_note(0, 0, 5), None);
        assert!(scan_note(2, 0, 5).unwrap().starts_with("2 pages of 5"));
        assert!(scan_note(5, 0, 5).unwrap().starts_with("every page"));
    }

    #[test]
    fn fingerprints_change_with_size() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.txt");
        std::fs::write(&p, "one").unwrap();
        let fp1 = file_fingerprint(&p).unwrap();
        std::fs::write(&p, "two three").unwrap();
        let fp2 = file_fingerprint(&p).unwrap();
        assert_ne!(fp1, fp2);
    }

    #[test]
    fn every_supported_extension_is_handled_by_extract_file() {
        for ext in SUPPORTED_EXTENSIONS {
            if let Err(err) = extract_file(Path::new(&format!("missing.{ext}"))) {
                assert!(!err.contains("unsupported document type"), "{ext}: {err}");
            }
        }
    }

    #[test]
    fn dropped_directories_expand_to_supported_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("docs");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("b.txt"), "b").unwrap();
        std::fs::write(root.join("a.PDF"), "a").unwrap();
        std::fs::write(root.join("skip.zip"), "z").unwrap();
        std::fs::write(root.join("sub").join("c.md"), "c").unwrap();
        std::fs::write(root.join(".hidden").join("d.txt"), "d").unwrap();
        let loose = dir.path().join("loose.zip");
        std::fs::write(&loose, "x").unwrap();

        let dropped = vec![
            root.to_string_lossy().into_owned(),
            // The same file twice (directly and via the directory) imports once.
            root.join("b.txt").to_string_lossy().into_owned(),
            loose.to_string_lossy().into_owned(),
        ];
        let (files, truncated) = expand_dropped_paths(&dropped);
        assert!(!truncated);
        let names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        // A directory's own files are listed in name order, then its
        // subdirectories' files; an explicit unsupported file is kept so it
        // reports its own error.
        assert_eq!(names, vec!["a.PDF", "b.txt", "c.md", "loose.zip"]);
    }

    #[test]
    fn unsupported_types_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.zip");
        std::fs::write(&p, "x").unwrap();
        assert!(extract_file(&p).is_err());
    }

    /// Diagnostic, not a check: convert every supported file under
    /// `BACON_PROBE_DIR` and write each one's markdown (as the viewer would
    /// show it) to `BACON_PROBE_OUT`, with a one-line summary per file.
    /// `cargo test --lib -- --ignored probe_real_documents --nocapture`
    #[test]
    #[ignore]
    fn probe_real_documents() {
        let (Ok(dir), Ok(out)) = (
            std::env::var("BACON_PROBE_DIR"),
            std::env::var("BACON_PROBE_OUT"),
        ) else {
            return;
        };
        std::fs::create_dir_all(&out).unwrap();
        let (files, _) = expand_dropped_paths(&[dir]);
        for path in files {
            let started = std::time::Instant::now();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.to_lowercase().ends_with(".pdf") {
                let cols = pdf_layout::two_column_pages(&path);
                if !cols.is_empty() {
                    println!("COLS {name} | {cols:?}");
                }
            }
            match extract_file(&path) {
                Ok(doc) => {
                    let body: Vec<String> = doc
                        .pages
                        .iter()
                        .map(|(page, text)| match page {
                            Some(p) => {
                                let printed = doc
                                    .labels
                                    .iter()
                                    .find(|(n, _)| n == p)
                                    .map(|(_, l)| format!(" (p. {l})"))
                                    .unwrap_or_default();
                                format!(
                                    "{}{printed}\n\n{}",
                                    crate::db::sources::page_marker(&doc.kind, *p),
                                    text
                                )
                            }
                            None => text.clone(),
                        })
                        .collect();
                    let md = body.join("\n\n");
                    let chunks: usize = doc
                        .pages
                        .iter()
                        .map(|(_, t)| crate::db::chunks::chunk_text(t).len())
                        .sum();
                    println!(
                        "OK   {name} | {} | {} pages | {} labels | {} chars | {chunks} chunks | {} ms | {}",
                        doc.kind,
                        doc.pages.len(),
                        doc.labels.len(),
                        md.chars().count(),
                        started.elapsed().as_millis(),
                        doc.notes.join("; ")
                    );
                    std::fs::write(std::path::Path::new(&out).join(format!("{name}.md")), md)
                        .unwrap();
                }
                Err(e) => println!("ERR  {name} | {e}"),
            }
        }
    }
}
