//! Source import: deterministic extraction in Bacon's own Rust (spec: no
//! model in the extraction path). Files go through kitty-doc; web pages
//! through a compact article extractor; pasted text as-is.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Extracted content ready for chunking. `pages` carries 1-based page
/// numbers for paginated formats, `None` otherwise.
pub struct ImportedText {
    pub kind: String,
    pub title: String,
    pub pages: Vec<(Option<i64>, String)>,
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
    "pdf", "docx", "html", "htm", "xlsx", "xlsm", "xls", "ods", "txt", "text", "md", "markdown",
    "rst", "csv", "tsv", "json", "jsonl", "ndjson", "xml", "yaml", "yml", "toml", "ini", "log",
    "srt", "vtt",
];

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
    match ext.as_str() {
        "pdf" => {
            let pages = kitty_doc::tools::pdf::extract_pdf_pages(path)?;
            Ok(ImportedText {
                kind: "pdf".to_string(),
                title,
                pages: pages
                    .into_iter()
                    .map(|(page, text)| (Some(page as i64), text))
                    .collect(),
            })
        }
        "docx" => {
            let md = docx_to_markdown(path)?;
            Ok(ImportedText {
                kind: "word".to_string(),
                title,
                pages: vec![(None, md)],
            })
        }
        "html" | "htm" => {
            let html =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let md = html_to_markdown(&html);
            Ok(ImportedText {
                kind: "html".to_string(),
                title,
                pages: vec![(None, md)],
            })
        }
        "xlsx" | "xlsm" | "xls" | "ods" | "txt" | "text" | "md" | "markdown" | "rst" | "csv"
        | "tsv" | "json" | "jsonl" | "ndjson" | "xml" | "yaml" | "yml" | "toml" | "ini" | "log"
        | "srt" | "vtt" => {
            let text = kitty_doc::extract::extract_document_text(path)?;
            let kind = match ext.as_str() {
                "xlsx" | "xlsm" | "xls" | "ods" => "excel",
                _ => "text",
            };
            Ok(ImportedText {
                kind: kind.to_string(),
                title,
                pages: vec![(None, text)],
            })
        }
        "" => Err(format!("no file extension on {}", path.display())),
        other => Err(format!("unsupported document type: .{other}")),
    }
}

/// Convert a .docx to markdown, preserving headings and whole-paragraph
/// emphasis to the degree the reader exposes them.
fn docx_to_markdown(path: &Path) -> Result<String, String> {
    let paras = kitty_doc::docx::read_paragraphs(path).map_err(|e| format!("{e:?}"))?;
    let mut out = String::new();
    for p in paras {
        if let Some(level) = p.heading_level {
            let level = level.clamp(1, 6) as usize;
            out.push_str(&format!("{} {}\n\n", "#".repeat(level), p.text));
        } else if p.is_bold {
            out.push_str(&format!("**{}**\n\n", p.text));
        } else {
            out.push_str(&format!("{}\n\n", p.text));
        }
    }
    Ok(out.trim().to_string())
}

/// Convert HTML to markdown, preserving headings, emphasis, lists, links,
/// tables and code. The document head (title, styles, metadata) and anything
/// that is not readable text — scripts, styles, templates, inline graphics,
/// embedded frames — are left out.
pub fn html_to_markdown(html: &str) -> String {
    htmd::HtmlToMarkdown::builder()
        .skip_tags(vec![
            "head", "style", "script", "noscript", "template", "link", "meta", "svg", "canvas",
            "iframe", "object", "embed",
        ])
        .build()
        .convert(html)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Compact article extraction from HTML: prefer <article>/<main>, else the
/// densest block container; strip chrome tags; keep block structure.
/// Deterministic — no model in the path.
pub fn extract_web(html: &str) -> (String, String) {
    use scraper::{Html, Selector};

    let doc = Html::parse_document(html);
    let title = Selector::parse("title")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|el| el.text().collect::<String>().trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Web page".to_string());

    let block_sel = Selector::parse("p, h1, h2, h3, h4, h5, h6, li, pre, blockquote, td, th")
        .expect("static selector");
    let chrome = [
        "script", "style", "nav", "header", "footer", "aside", "noscript",
    ];

    let text_of = |el: scraper::ElementRef| -> String {
        let mut out: Vec<String> = Vec::new();
        for block in el.select(&block_sel) {
            let in_chrome = block
                .ancestors()
                .filter_map(scraper::ElementRef::wrap)
                .any(|a| chrome.contains(&a.value().name()));
            if in_chrome {
                continue;
            }
            let text: String = block.text().collect::<Vec<_>>().join(" ");
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                out.push(text);
            }
        }
        out.join("\n\n")
    };

    for candidate in ["article", "main", "[role=main]"] {
        if let Ok(sel) = Selector::parse(candidate) {
            let mut best = String::new();
            for el in doc.select(&sel) {
                let text = text_of(el);
                if text.len() > best.len() {
                    best = text;
                }
            }
            if !best.is_empty() {
                return (title, best);
            }
        }
    }

    // Fallback: the densest div/section, else the whole body.
    let mut best = String::new();
    if let Ok(sel) = Selector::parse("div, section, body") {
        for el in doc.select(&sel) {
            let text = text_of(el);
            if text.len() > best.len() {
                best = text;
            }
        }
    }
    if best.is_empty() {
        best = doc.root_element().text().collect::<Vec<_>>().join(" ");
    }
    (title, best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_extraction_prefers_article_and_keeps_blocks() {
        let html = r#"<html><head><title>Test Page</title></head><body>
            <nav>Menu Home About</nav>
            <article><h1>Heading</h1><p>First paragraph.</p><p>Second paragraph.</p></article>
            <footer>Copyright</footer></body></html>"#;
        let (title, text) = extract_web(html);
        assert_eq!(title, "Test Page");
        assert!(text.contains("First paragraph."));
        assert!(text.contains("Second paragraph."));
        assert!(!text.contains("Menu Home About"));
        assert!(!text.contains("Copyright"));
    }

    #[test]
    fn imported_html_leaves_out_the_head_styles_and_scripts() {
        let html = r#"<!doctype html><html><head><title>T</title>
            <meta charset="utf-8"><link rel="stylesheet" href="x.css">
            <style>@import url('https://fonts.example/css'); :root { --ink: #111; }</style>
            <script>var tracking = 1;</script></head>
            <body><style>.inline { color: red }</style><h1>Heading</h1><p>Body text.</p>
            <script>alert('x')</script><noscript>Enable JS</noscript></body></html>"#;
        let md = html_to_markdown(html);
        assert!(md.contains("Heading"));
        assert!(md.contains("Body text."));
        for leaked in [
            "@import",
            "--ink",
            "color: red",
            "tracking",
            "alert",
            "Enable JS",
        ] {
            assert!(!md.contains(leaked), "{leaked} leaked into: {md}");
        }
    }

    #[test]
    fn web_extraction_falls_back_to_densest_block() {
        let html = r#"<html><head><title>t</title></head><body>
            <div id="nav"><p>short</p></div>
            <div id="content"><p>This is the main content of the page, long enough to win.</p></div>
            </body></html>"#;
        let (_, text) = extract_web(html);
        assert!(text.contains("main content"));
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
}
