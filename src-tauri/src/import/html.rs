//! HTML → markdown, one path for both imported `.html` files and web pages:
//! decode with the page's own charset, keep the main content (`<article>`,
//! `<main>`, else the body without its navigation, header, footer and
//! sidebars), convert it with `htmd` (headings, emphasis, lists, links,
//! tables, code), then make links absolute against the page's address and
//! turn pictures into placeholders (the viewer never fetches remote images).
//! Deterministic — no model in the path.

use std::sync::OnceLock;

use regex::Regex;
use scraper::{Html, Selector};

/// Tags that are never readable text.
const NEVER: &[&str] = &[
    "head", "style", "script", "noscript", "template", "link", "meta", "svg", "canvas", "iframe",
    "object", "embed", "button", "input", "select", "textarea",
];
/// Page furniture, left out when the whole body is converted.
const CHROME: &[&str] = &["nav", "header", "footer", "aside", "form"];

/// Decode an HTML document: a byte-order mark wins, then the HTTP header's
/// charset, then a `<meta charset>` in the first few kilobytes, then UTF-8
/// (windows-1252 when the bytes are not valid UTF-8).
pub fn decode(bytes: &[u8], header_charset: Option<&str>) -> String {
    if let Some((enc, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc
            .decode_without_bom_handling(&bytes[bom..])
            .0
            .into_owned();
    }
    let sniff = || {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
        static META: OnceLock<Regex> = OnceLock::new();
        let re = META.get_or_init(|| {
            Regex::new(r#"<meta[^>]+charset\s*=\s*["']?\s*([a-z0-9_\-:.]+)"#).expect("static regex")
        });
        re.captures(&head).map(|c| c[1].to_string())
    };
    let label = header_charset.map(str::to_string).or_else(sniff);
    if let Some(enc) = label.and_then(|l| encoding_rs::Encoding::for_label(l.trim().as_bytes())) {
        return enc.decode_without_bom_handling(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

/// The charset named in a `Content-Type` header value.
pub fn header_charset(content_type: &str) -> Option<String> {
    content_type.split(';').find_map(|p| {
        let (k, v) = p.split_once('=')?;
        (k.trim().eq_ignore_ascii_case("charset"))
            .then(|| v.trim().trim_matches(['"', '\'']).to_string())
    })
}

fn text_len(el: scraper::ElementRef) -> usize {
    el.text().map(|t| t.trim().len()).sum()
}

/// The page's `<title>`, else its first `<h1>`.
fn title_of(doc: &Html) -> Option<String> {
    for sel in ["title", "h1"] {
        let s = Selector::parse(sel).ok()?;
        if let Some(t) = doc.select(&s).next() {
            let t = t.text().collect::<String>();
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

/// The main content's HTML, and whether page chrome still needs stripping.
fn main_content(doc: &Html) -> (String, bool) {
    let body_len = Selector::parse("body")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(text_len)
        .unwrap_or(0);
    for candidate in ["article", "main", "[role=main]"] {
        let Ok(sel) = Selector::parse(candidate) else {
            continue;
        };
        // The largest one, and only if it holds a real share of the page (a
        // list page's article teasers are not its content).
        if let Some(best) = doc.select(&sel).max_by_key(|e| text_len(*e)) {
            let n = text_len(best);
            if n > 0 && n * 4 >= body_len {
                return (best.html(), false);
            }
        }
    }
    let body = Selector::parse("body")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|b| b.html())
        .unwrap_or_else(|| doc.root_element().html());
    (body, true)
}

fn absolute(url: &str, base: Option<&reqwest::Url>) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        return Some(url.to_string());
    }
    if url.starts_with('#') || lower.starts_with("javascript:") {
        return None;
    }
    base.and_then(|b| b.join(url).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .map(|u| u.to_string())
}

/// Pictures become placeholders; relative links become absolute (or plain
/// text when there is nothing to resolve them against).
fn fix_links(md: &str, base: Option<&reqwest::Url>) -> String {
    static IMAGE: OnceLock<Regex> = OnceLock::new();
    static LINK: OnceLock<Regex> = OnceLock::new();
    let image = IMAGE.get_or_init(|| {
        Regex::new(r#"!\[([^\]]*)\]\((?:[^()\s]|\([^()]*\))*(?:\s+"[^"]*")?\)"#)
            .expect("static regex")
    });
    let link = LINK.get_or_init(|| {
        Regex::new(r#"\[((?:[^\[\]]|\\\[|\\\])*)\]\(((?:[^()\s]|\([^()]*\))*)(?:\s+"[^"]*")?\)"#)
            .expect("static regex")
    });
    let md = image.replace_all(md, |c: &regex::Captures| {
        let alt = c[1].trim();
        if alt.is_empty() {
            "_\\[Image\\]_".to_string()
        } else {
            format!("_\\[Image: {alt}\\]_")
        }
    });
    link.replace_all(&md, |c: &regex::Captures| {
        let label = &c[1];
        match absolute(c[2].trim_matches(['<', '>']), base) {
            Some(url) if !label.trim().is_empty() => format!("[{label}]({url})"),
            _ => label.to_string(),
        }
    })
    .into_owned()
}

fn tidy(md: &str) -> String {
    // htmd leaves runs of blank lines where chrome was skipped.
    let mut out = String::with_capacity(md.len());
    let mut blank = 0;
    for line in md.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

/// Structured metadata hints harvested deterministically from HTML `<head>` /
/// JSON-LD without any AI model.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ExtractedHtmlMeta {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schema_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub og_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation_doi: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation_journal: Option<String>,
}

impl ExtractedHtmlMeta {
    pub fn is_empty(&self) -> bool {
        self.schema_types.is_empty()
            && self.og_type.is_none()
            && self.citation_doi.is_none()
            && self.citation_journal.is_none()
    }
}

fn push_unique_type(out: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    if !out.iter().any(|existing| existing.eq_ignore_ascii_case(trimmed)) {
        out.push(trimmed.to_string());
    }
}

fn collect_jsonld_types(val: &serde_json::Value, out: &mut Vec<String>) {
    match val {
        serde_json::Value::Array(items) => {
            for item in items {
                collect_jsonld_types(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(ty) = map.get("@type") {
                match ty {
                    serde_json::Value::String(s) => push_unique_type(out, s),
                    serde_json::Value::Array(arr) => {
                        for item in arr {
                            if let Some(s) = item.as_str() {
                                push_unique_type(out, s);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some(main_entity) = map.get("mainEntity") {
                collect_jsonld_types(main_entity, out);
            }
            if let Some(graph) = map.get("@graph") {
                collect_jsonld_types(graph, out);
            }
        }
        _ => {}
    }
}

fn meta_content(doc: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    doc.select(&sel).find_map(|el| {
        el.value()
            .attr("content")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

/// Extract deterministic JSON-LD `@type`/`mainEntity.@type`, OpenGraph
/// `og:type`, and Google Scholar / Highwire citation meta tags from parsed HTML.
pub fn extract_meta(doc: &Html) -> ExtractedHtmlMeta {
    let mut meta = ExtractedHtmlMeta::default();

    if let Ok(sel) = Selector::parse(r#"script[type="application/ld+json"]"#) {
        for script in doc.select(&sel) {
            let raw = script.text().collect::<String>();
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim()) {
                collect_jsonld_types(&val, &mut meta.schema_types);
            }
        }
    }

    meta.og_type = meta_content(doc, r#"meta[property="og:type"]"#)
        .or_else(|| meta_content(doc, r#"meta[name="og:type"]"#));
    meta.citation_doi = meta_content(doc, r#"meta[name="citation_doi"]"#);
    meta.citation_journal = meta_content(doc, r#"meta[name="citation_journal_title"]"#);
    meta
}

/// Convert an HTML document. `base` is the page's address (for web pages;
/// `None` for a local file, whose relative links lead nowhere in Bacon).
/// Returns the page's title (when it has one) and its markdown.
pub fn to_markdown(html: &str, base: Option<&reqwest::Url>) -> (Option<String>, String) {
    let (title, md, _) = to_markdown_with_meta(html, base);
    (title, md)
}

/// Convert an HTML document and extract structured metadata hints at the same time.
pub fn to_markdown_with_meta(
    html: &str,
    base: Option<&reqwest::Url>,
) -> (Option<String>, String, ExtractedHtmlMeta) {
    let doc = Html::parse_document(html);
    let title = title_of(&doc);
    let meta = extract_meta(&doc);
    let (content, strip_chrome) = main_content(&doc);
    let mut skip: Vec<&str> = NEVER.to_vec();
    if strip_chrome {
        skip.extend_from_slice(CHROME);
    }
    let md = htmd::HtmlToMarkdown::builder()
        .skip_tags(skip)
        .build()
        .convert(&content)
        .unwrap_or_default();
    (title, tidy(&fix_links(&md, base)), meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_article_with_its_structure() {
        let html = r##"<html><head><title>Test Page</title></head><body>
            <nav>Menu Home About</nav>
            <article><h1>Heading</h1><p>First <em>paragraph</em>.</p>
              <ul><li><p>One</p></li><li>Two</li></ul>
              <p>See <a href="/docs/x">the docs</a> and <a href="#top">top</a>.</p></article>
            <footer>Copyright</footer></body></html>"##;
        let base = reqwest::Url::parse("https://example.org/a/b").unwrap();
        let (title, md) = to_markdown(html, Some(&base));
        assert_eq!(title.as_deref(), Some("Test Page"));
        assert!(md.contains("# Heading"), "{md}");
        assert!(
            md.contains("_paragraph_") || md.contains("*paragraph*"),
            "{md}"
        );
        assert!(
            md.contains("[the docs](https://example.org/docs/x)"),
            "{md}"
        );
        assert!(md.contains("and top."), "{md}");
        // Nested blocks appear once.
        assert_eq!(md.matches("One").count(), 1, "{md}");
        assert!(!md.contains("Menu Home"), "{md}");
        assert!(!md.contains("Copyright"), "{md}");
    }

    #[test]
    fn body_fallback_drops_chrome_and_never_text() {
        let html = r#"<!doctype html><html><head><title>T</title>
            <style>:root { --ink: #111; }</style><script>var tracking = 1;</script></head>
            <body><header>Site</header><h2>Body heading</h2><p>Body text.</p>
            <img src="a.png" alt="A chart"><noscript>Enable JS</noscript></body></html>"#;
        let (_, md) = to_markdown(html, None);
        assert!(md.contains("## Body heading"), "{md}");
        assert!(md.contains("Body text."), "{md}");
        assert!(md.contains("_\\[Image: A chart\\]_"), "{md}");
        for leaked in ["--ink", "tracking", "Enable JS", "Site"] {
            assert!(!md.contains(leaked), "{leaked} leaked into: {md}");
        }
    }

    #[test]
    fn charsets_come_from_meta_or_header() {
        let latin = b"<html><head><meta charset=\"iso-8859-1\"></head><body>caf\xe9</body></html>";
        assert!(decode(latin, None).contains("café"));
        assert!(decode(b"caf\xe9", Some("windows-1252")).contains("café"));
        assert!(decode("café".as_bytes(), None).contains("café"));
        assert_eq!(
            header_charset("text/html; charset=\"Shift_JIS\"").as_deref(),
            Some("Shift_JIS")
        );
    }

    #[test]
    fn extracts_jsonld_opengraph_and_citation_meta() {
        let html = r#"<!doctype html><html><head>
            <title>Paper</title>
            <meta property="og:type" content="article">
            <meta name="citation_doi" content="10.1000/xyz123">
            <meta name="citation_journal_title" content="Journal of Testing">
            <script type="application/ld+json">
            {
                "@context": "https://schema.org",
                "@type": ["ScholarlyArticle", "WebPage"],
                "mainEntity": { "@type": "Dataset" }
            }
            </script>
        </head><body><article><p>Body text.</p></article></body></html>"#;
        let (_, md, meta) = to_markdown_with_meta(html, None);
        assert!(md.contains("Body text."));
        assert_eq!(
            meta.schema_types,
            vec![
                "ScholarlyArticle".to_string(),
                "WebPage".to_string(),
                "Dataset".to_string()
            ]
        );
        assert_eq!(meta.og_type.as_deref(), Some("article"));
        assert_eq!(meta.citation_doi.as_deref(), Some("10.1000/xyz123"));
        assert_eq!(
            meta.citation_journal.as_deref(),
            Some("Journal of Testing")
        );
    }
}
