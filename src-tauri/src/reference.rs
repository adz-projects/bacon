//! Bibliographic lookups: turn a DOI, an ISBN or an author-and-title line
//! into structured metadata that the editor formats as a citation.
//!
//! Network access is the user's explicit request (they pressed Cite on a
//! selection) and goes to public bibliographic services only: Crossref and
//! DataCite for DOIs and articles, Open Library and Google Books for books.
//! The selected text is the only thing sent. The mapping from each service's
//! JSON to `Reference` is pure and tested against fixtures; formatting into a
//! style (APA, MLA, Chicago) happens in the frontend.

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Results taken from each service for a free-text search.
const PER_SOURCE: usize = 4;
const MAX_QUERY_CHARS: usize = 250;

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Person {
    pub family: String,
    /// Empty for an organisation (its name is in `family`).
    pub given: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Reference {
    /// `book`, `article`, `chapter` or `other`.
    pub kind: String,
    pub title: String,
    pub authors: Vec<Person>,
    pub editors: Vec<Person>,
    pub year: Option<String>,
    /// Journal, or the book a chapter is in.
    pub container_title: Option<String>,
    pub volume: Option<String>,
    pub issue: Option<String>,
    pub pages: Option<String>,
    pub publisher: Option<String>,
    pub edition: Option<String>,
    pub doi: Option<String>,
    pub url: Option<String>,
    pub isbn: Option<String>,
    /// Which service this came from, so the user can judge it.
    pub source: String,
}

// ------------------------------------------------------------- cleaning

/// Titles from some services carry markup (`<i>`, MathML) and entities.
pub fn clean_text(raw: &str) -> String {
    static TAGS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let tags = TAGS.get_or_init(|| regex::Regex::new(r"<[^>]*>").expect("static regex"));
    let no_tags = tags.replace_all(raw, "");
    no_tags
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn nonempty(s: &str) -> Option<String> {
    let t = clean_text(s);
    if t.is_empty() {
        None
    } else {
        Some(t)
    }
}

/// "Roald Dahl" → family Dahl, given Roald; "Dahl, Roald" likewise.
pub fn parse_person(name: &str) -> Person {
    let name = clean_text(name);
    if let Some((family, given)) = name.split_once(',') {
        return Person {
            family: family.trim().to_string(),
            given: given.trim().to_string(),
        };
    }
    let parts: Vec<&str> = name.split_whitespace().collect();
    match parts.len() {
        0 => Person::default(),
        1 => Person {
            family: parts[0].to_string(),
            given: String::new(),
        },
        n => {
            // A generational suffix belongs with the family name.
            let suffix = matches!(
                parts[n - 1].trim_end_matches('.').to_lowercase().as_str(),
                "jr" | "sr" | "ii" | "iii" | "iv"
            );
            let split = if suffix && n > 2 { n - 2 } else { n - 1 };
            Person {
                family: parts[split..].join(" "),
                given: parts[..split].join(" "),
            }
        }
    }
}

fn year_in(s: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re =
        RE.get_or_init(|| regex::Regex::new(r"\b(1[4-9]\d\d|20\d\d)\b").expect("static regex"));
    re.find(s).map(|m| m.as_str().to_string())
}

// ----------------------------------------------------------- validation

/// A DOI from whatever the user selected: `10.1038/nature14539`,
/// `doi:10.…`, or a `doi.org` link. Trailing sentence punctuation is dropped.
pub fn normalize_doi(input: &str) -> Option<String> {
    let t = input.trim();
    let lower = t.to_lowercase();
    let t = [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ]
    .iter()
    .find(|p| lower.starts_with(*p))
    .map(|p| t[p.len()..].trim())
    .unwrap_or(t);
    let t = t.trim_end_matches(['.', ',', ';', ')', ']']);
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"^10\.\d{4,9}/\S+$").expect("static regex"));
    re.is_match(t).then(|| t.to_string())
}

/// An ISBN-10 or ISBN-13 with a valid check digit, as bare digits.
pub fn normalize_isbn(input: &str) -> Option<String> {
    static PREFIX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    // "ISBN", "ISBN-13:", "ISBN10 "… The 10/13 only counts as a label when a
    // separator follows, so "ISBN 1043…" is not mistaken for "ISBN-10".
    let prefix =
        PREFIX.get_or_init(|| regex::Regex::new(r"^ISBN(?:-?1[03][:\s])?").expect("static regex"));
    let upper = input.trim().to_uppercase();
    let rest = prefix.replace(&upper, "");
    let t = rest.trim_start_matches([':', ' ', '-']);
    let digits: String = t.chars().filter(|c| !matches!(c, '-' | ' ')).collect();
    let valid = match digits.len() {
        10 => {
            let mut sum = 0u32;
            for (i, c) in digits.chars().enumerate() {
                let v = match c {
                    'X' if i == 9 => 10,
                    d if d.is_ascii_digit() => d.to_digit(10).unwrap(),
                    _ => return None,
                };
                sum += v * (10 - i as u32);
            }
            sum % 11 == 0
        }
        13 => {
            if !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let sum: u32 = digits
                .chars()
                .enumerate()
                .map(|(i, c)| c.to_digit(10).unwrap() * if i % 2 == 0 { 1 } else { 3 })
                .sum();
            sum % 10 == 0
        }
        _ => false,
    };
    valid.then_some(digits)
}

/// The text of an author-and-title line, as a search query: markdown markers,
/// list bullets and quotes removed, whitespace collapsed, length capped.
pub fn clean_query(text: &str) -> String {
    let stripped: String = text
        .trim()
        .trim_start_matches(['>', '-', '*', '+', ' '])
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`' | '[' | ']' | '"' | '“' | '”'))
        .collect();
    stripped
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_QUERY_CHARS)
        .collect()
}

// -------------------------------------------------------------- mapping

fn first_str(v: &Value, key: &str) -> Option<String> {
    match v.get(key)? {
        Value::Array(a) => a.first()?.as_str().and_then(nonempty),
        Value::String(s) => nonempty(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn crossref_people(v: &Value, key: &str) -> Vec<Person> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let family = p.get("family").and_then(Value::as_str).and_then(nonempty);
                    let given = p.get("given").and_then(Value::as_str).and_then(nonempty);
                    match (family, given) {
                        (Some(family), given) => Some(Person {
                            family,
                            given: given.unwrap_or_default(),
                        }),
                        // An organisation: just a name.
                        (None, _) => p
                            .get("name")
                            .and_then(Value::as_str)
                            .and_then(nonempty)
                            .map(|family| Person {
                                family,
                                given: String::new(),
                            }),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn crossref_year(v: &Value) -> Option<String> {
    for key in [
        "issued",
        "published-print",
        "published-online",
        "published",
        "created",
    ] {
        let year = v
            .get(key)
            .and_then(|d| d.get("date-parts"))
            .and_then(|p| p.get(0))
            .and_then(|p| p.get(0))
            .and_then(Value::as_i64);
        if let Some(y) = year {
            return Some(y.to_string());
        }
    }
    None
}

/// One Crossref work (from `/works/{doi}` or a search result).
pub fn from_crossref(item: &Value) -> Option<Reference> {
    let mut title = first_str(item, "title")?;
    if let Some(sub) = first_str(item, "subtitle") {
        if !title.to_lowercase().contains(&sub.to_lowercase()) {
            title = format!("{title}: {sub}");
        }
    }
    let kind = match item.get("type").and_then(Value::as_str).unwrap_or("") {
        "journal-article" | "proceedings-article" | "posted-content" | "magazine-article" => {
            "article"
        }
        "book" | "monograph" | "edited-book" | "reference-book" | "book-set" | "textbook" => "book",
        "book-chapter" | "book-section" | "reference-entry" => "chapter",
        _ => "other",
    };
    Some(Reference {
        kind: kind.to_string(),
        title,
        authors: crossref_people(item, "author"),
        editors: crossref_people(item, "editor"),
        year: crossref_year(item),
        container_title: first_str(item, "container-title"),
        volume: first_str(item, "volume"),
        issue: first_str(item, "issue"),
        pages: first_str(item, "page"),
        publisher: first_str(item, "publisher"),
        edition: first_str(item, "edition-number"),
        doi: first_str(item, "DOI"),
        url: first_str(item, "URL"),
        isbn: first_str(item, "ISBN").and_then(|i| normalize_isbn(&i)),
        source: "Crossref".to_string(),
    })
}

/// One DataCite record (`data.attributes`): datasets, software, reports and
/// the many DOIs that are not in Crossref.
pub fn from_datacite(attrs: &Value) -> Option<Reference> {
    let title = attrs
        .get("titles")
        .and_then(|t| t.get(0))
        .and_then(|t| t.get("title"))
        .and_then(Value::as_str)
        .and_then(nonempty)?;
    let authors = attrs
        .get("creators")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    let family = c
                        .get("familyName")
                        .and_then(Value::as_str)
                        .and_then(nonempty);
                    let given = c
                        .get("givenName")
                        .and_then(Value::as_str)
                        .and_then(nonempty);
                    match family {
                        Some(family) => Some(Person {
                            family,
                            given: given.unwrap_or_default(),
                        }),
                        None => c.get("name").and_then(Value::as_str).map(parse_person),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let publisher = match attrs.get("publisher") {
        Some(Value::String(s)) => nonempty(s),
        Some(obj) => obj.get("name").and_then(Value::as_str).and_then(nonempty),
        None => None,
    };
    let general = attrs
        .get("types")
        .and_then(|t| t.get("resourceTypeGeneral"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let kind = match general {
        "JournalArticle" | "ConferencePaper" | "Preprint" => "article",
        "Book" => "book",
        "BookChapter" => "chapter",
        _ => "other",
    };
    Some(Reference {
        kind: kind.to_string(),
        title,
        authors,
        year: attrs.get("publicationYear").and_then(|y| {
            y.as_i64()
                .map(|n| n.to_string())
                .or_else(|| y.as_str().map(String::from))
        }),
        publisher,
        doi: first_str(attrs, "doi"),
        url: first_str(attrs, "url"),
        source: "DataCite".to_string(),
        ..Reference::default()
    })
}

fn names(v: Option<&Value>, key: &str) -> Vec<Person> {
    v.and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|a| match a {
                    Value::String(s) => Some(parse_person(s)),
                    obj => obj.get(key).and_then(Value::as_str).map(parse_person),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Open Library's `api/books?jscmd=data` record for one ISBN.
pub fn from_openlibrary_book(data: &Value, isbn: &str) -> Option<Reference> {
    let mut title = first_str(data, "title")?;
    if let Some(sub) = first_str(data, "subtitle") {
        title = format!("{title}: {sub}");
    }
    Some(Reference {
        kind: "book".to_string(),
        title,
        authors: names(data.get("authors"), "name"),
        year: first_str(data, "publish_date").and_then(|d| year_in(&d)),
        publisher: data
            .get("publishers")
            .and_then(|p| p.get(0))
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .and_then(nonempty),
        isbn: Some(isbn.to_string()),
        url: first_str(data, "url"),
        source: "Open Library".to_string(),
        ..Reference::default()
    })
}

/// A Google Books volume (`items[n]`).
pub fn from_google_book(item: &Value, isbn: &str) -> Option<Reference> {
    let info = item.get("volumeInfo")?;
    let mut title = first_str(info, "title")?;
    if let Some(sub) = first_str(info, "subtitle") {
        title = format!("{title}: {sub}");
    }
    Some(Reference {
        kind: "book".to_string(),
        title,
        authors: names(info.get("authors"), "name"),
        year: first_str(info, "publishedDate").and_then(|d| year_in(&d)),
        publisher: first_str(info, "publisher"),
        isbn: Some(isbn.to_string()),
        url: first_str(info, "infoLink"),
        source: "Google Books".to_string(),
        ..Reference::default()
    })
}

/// A result from Open Library's search (`docs[n]`): the book as a work, so the
/// year is its first publication.
pub fn from_openlibrary_search(doc: &Value) -> Option<Reference> {
    let mut title = first_str(doc, "title")?;
    if let Some(sub) = first_str(doc, "subtitle") {
        title = format!("{title}: {sub}");
    }
    Some(Reference {
        kind: "book".to_string(),
        title,
        authors: names(doc.get("author_name"), "name"),
        year: doc
            .get("first_publish_year")
            .and_then(Value::as_i64)
            .map(|y| y.to_string()),
        publisher: first_str(doc, "publisher"),
        isbn: doc
            .get("isbn")
            .and_then(Value::as_array)
            .and_then(|l| l.iter().filter_map(Value::as_str).find_map(normalize_isbn)),
        url: first_str(doc, "key").map(|k| format!("https://openlibrary.org{k}")),
        source: "Open Library".to_string(),
        ..Reference::default()
    })
}

// -------------------------------------------------------------- network

/// GET a JSON document. `None` for 404 (the service has no such record).
async fn get_json(url: reqwest::Url) -> Result<Option<Value>, String> {
    let host = url.host_str().unwrap_or("the service").to_string();
    let resp = crate::util::http_client()
        .get(url)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("could not reach {host}: {e}"))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(format!("{host} answered {}", resp.status()));
    }
    resp.json::<Value>()
        .await
        .map(Some)
        .map_err(|e| format!("{host} sent something unreadable: {e}"))
}

fn url_with(base: &str, params: &[(&str, &str)]) -> Result<reqwest::Url, String> {
    reqwest::Url::parse_with_params(base, params).map_err(|e| e.to_string())
}

pub async fn lookup_doi(doi: &str) -> Result<Vec<Reference>, String> {
    let mut url = reqwest::Url::parse("https://api.crossref.org/").map_err(|e| e.to_string())?;
    url.set_path(&format!("works/{doi}"));
    if let Some(body) = get_json(url).await? {
        if let Some(r) = body.get("message").and_then(from_crossref) {
            return Ok(vec![r]);
        }
    }
    // Not a Crossref DOI: DataCite registers datasets, software, reports…
    let mut url = reqwest::Url::parse("https://api.datacite.org/").map_err(|e| e.to_string())?;
    url.set_path(&format!("dois/{doi}"));
    if let Some(body) = get_json(url).await? {
        if let Some(r) = body
            .get("data")
            .and_then(|d| d.get("attributes"))
            .and_then(from_datacite)
        {
            return Ok(vec![r]);
        }
    }
    Ok(Vec::new())
}

pub async fn lookup_isbn(isbn: &str) -> Result<Vec<Reference>, String> {
    let key = format!("ISBN:{isbn}");
    let url = url_with(
        "https://openlibrary.org/api/books",
        &[("bibkeys", &key), ("format", "json"), ("jscmd", "data")],
    )?;
    let open_library = get_json(url).await;
    if let Ok(Some(body)) = &open_library {
        if let Some(r) = body.get(&key).and_then(|d| from_openlibrary_book(d, isbn)) {
            return Ok(vec![r]);
        }
    }
    let q = format!("isbn:{isbn}");
    let url = url_with(
        "https://www.googleapis.com/books/v1/volumes",
        &[("q", &q), ("maxResults", "1")],
    )?;
    match get_json(url).await {
        Ok(Some(body)) => Ok(body
            .get("items")
            .and_then(|i| i.get(0))
            .and_then(|i| from_google_book(i, isbn))
            .into_iter()
            .collect()),
        // Both failing is an error; one failing and the other empty is "not found".
        Ok(None) => Ok(Vec::new()),
        Err(e) => match open_library {
            Err(_) => Err(e),
            Ok(_) => Ok(Vec::new()),
        },
    }
}

/// An author-and-title line: ask Crossref (articles, chapters, books) and Open
/// Library (books) together and let the user pick.
pub async fn search_text(query: &str) -> Result<Vec<Reference>, String> {
    let rows = PER_SOURCE.to_string();
    let crossref_url = url_with(
        "https://api.crossref.org/works",
        &[("query.bibliographic", query), ("rows", &rows)],
    )?;
    let books_url = url_with(
        "https://openlibrary.org/search.json",
        &[
            ("q", query),
            ("limit", &rows),
            (
                "fields",
                "key,title,subtitle,author_name,first_publish_year,publisher,isbn",
            ),
        ],
    )?;
    let (crossref, books_response) = tokio::join!(get_json(crossref_url), get_json(books_url));
    // Only an error if both services failed; one answering is enough.
    if let (Err(e), Err(_)) = (&crossref, &books_response) {
        return Err(e.clone());
    }

    let articles: Vec<Reference> = match &crossref {
        Ok(Some(body)) => body
            .get("message")
            .and_then(|m| m.get("items"))
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(from_crossref).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let books: Vec<Reference> = match &books_response {
        Ok(Some(body)) => body
            .get("docs")
            .and_then(Value::as_array)
            .map(|docs| docs.iter().filter_map(from_openlibrary_search).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    Ok(interleave(articles, books))
}

/// Alternate between two ranked lists so neither source crowds out the other.
fn interleave(a: Vec<Reference>, b: Vec<Reference>) -> Vec<Reference> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut a, mut b) = (a.into_iter(), b.into_iter());
    loop {
        match (a.next(), b.next()) {
            (None, None) => break,
            (x, y) => out.extend(x.into_iter().chain(y)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn markup_and_entities_are_cleaned_from_titles() {
        assert_eq!(
            clean_text("Deep <i>learning</i> &amp; more&nbsp; <mml:math>x</mml:math>"),
            "Deep learning & more x"
        );
    }

    #[test]
    fn people_are_split_into_family_and_given() {
        let p = parse_person("Roald Dahl");
        assert_eq!((p.family.as_str(), p.given.as_str()), ("Dahl", "Roald"));
        let p = parse_person("Dahl, Roald");
        assert_eq!((p.family.as_str(), p.given.as_str()), ("Dahl", "Roald"));
        let p = parse_person("Martin Luther King Jr.");
        assert_eq!(
            (p.family.as_str(), p.given.as_str()),
            ("King Jr.", "Martin Luther")
        );
        let p = parse_person("Plato");
        assert_eq!((p.family.as_str(), p.given.as_str()), ("Plato", ""));
    }

    #[test]
    fn dois_are_found_in_the_ways_people_write_them() {
        for input in [
            "10.1038/nature14539",
            "doi:10.1038/nature14539",
            "DOI: 10.1038/nature14539",
            "https://doi.org/10.1038/nature14539",
            "http://dx.doi.org/10.1038/nature14539.",
            "10.1038/nature14539)",
        ] {
            assert_eq!(
                normalize_doi(input).as_deref(),
                Some("10.1038/nature14539"),
                "{input}"
            );
        }
        assert_eq!(normalize_doi("not a doi"), None);
        assert_eq!(normalize_doi("10.12/short"), None);
    }

    #[test]
    fn isbns_must_have_a_valid_check_digit() {
        assert_eq!(
            normalize_isbn("9780140328721").as_deref(),
            Some("9780140328721")
        );
        assert_eq!(
            normalize_isbn("978-0-14-032872-1").as_deref(),
            Some("9780140328721")
        );
        assert_eq!(
            normalize_isbn("ISBN 978-0-14-032872-1").as_deref(),
            Some("9780140328721")
        );
        assert_eq!(
            normalize_isbn("ISBN-13: 978-0-14-032872-1").as_deref(),
            Some("9780140328721")
        );
        assert_eq!(normalize_isbn("0140328726").as_deref(), Some("0140328726"));
        assert_eq!(
            normalize_isbn("ISBN-10: 0-14-032872-6").as_deref(),
            Some("0140328726")
        );
        assert_eq!(normalize_isbn("080442957X").as_deref(), Some("080442957X"));
        // Wrong check digit, wrong length, letters.
        assert_eq!(normalize_isbn("9780140328722"), None);
        assert_eq!(normalize_isbn("12345"), None);
        assert_eq!(normalize_isbn("97801403287AB"), None);
    }

    #[test]
    fn queries_lose_markdown_but_keep_the_words() {
        assert_eq!(
            clean_query("  - *Smith, J.* (2020). _A Study of Things_ "),
            "Smith, J. (2020). A Study of Things"
        );
        assert_eq!(
            clean_query(&"x ".repeat(400)).chars().count(),
            MAX_QUERY_CHARS.min(399)
        );
    }

    #[test]
    fn a_crossref_article_maps_to_a_reference() {
        let item = json!({
            "type": "journal-article",
            "title": ["Deep <i>learning</i>"],
            "author": [
                {"given": "Yann", "family": "LeCun"},
                {"given": "Yoshua", "family": "Bengio"}
            ],
            "issued": {"date-parts": [[2015, 5, 28]]},
            "container-title": ["Nature"],
            "volume": "521", "issue": "7553", "page": "436-444",
            "publisher": "Springer", "DOI": "10.1038/nature14539",
            "URL": "https://doi.org/10.1038/nature14539"
        });
        let r = from_crossref(&item).unwrap();
        assert_eq!(r.kind, "article");
        assert_eq!(r.title, "Deep learning");
        assert_eq!(r.authors.len(), 2);
        assert_eq!(
            r.authors[0],
            Person {
                family: "LeCun".into(),
                given: "Yann".into()
            }
        );
        assert_eq!(r.year.as_deref(), Some("2015"));
        assert_eq!(r.container_title.as_deref(), Some("Nature"));
        assert_eq!(
            (r.volume.as_deref(), r.issue.as_deref(), r.pages.as_deref()),
            (Some("521"), Some("7553"), Some("436-444"))
        );
        assert_eq!(r.doi.as_deref(), Some("10.1038/nature14539"));
        assert_eq!(r.source, "Crossref");
    }

    #[test]
    fn a_crossref_book_with_a_subtitle_and_an_organisation_author() {
        let item = json!({
            "type": "book",
            "title": ["Guidelines"],
            "subtitle": ["For Careful People"],
            "author": [{"name": "World Health Organization"}],
            "published-print": {"date-parts": [[2019]]},
            "publisher": "WHO Press",
            "ISBN": ["978-0-14-032872-1"],
            "edition-number": "2"
        });
        let r = from_crossref(&item).unwrap();
        assert_eq!(r.kind, "book");
        assert_eq!(r.title, "Guidelines: For Careful People");
        assert_eq!(
            r.authors,
            vec![Person {
                family: "World Health Organization".into(),
                given: String::new()
            }]
        );
        assert_eq!(r.year.as_deref(), Some("2019"));
        assert_eq!(r.edition.as_deref(), Some("2"));
        assert_eq!(r.isbn.as_deref(), Some("9780140328721"));
        // No title, no reference.
        assert!(from_crossref(&json!({"type": "book"})).is_none());
    }

    #[test]
    fn open_library_and_google_books_records_map_to_books() {
        let ol = json!({
            "title": "Fantastic Mr. Fox",
            "authors": [{"name": "Roald Dahl"}],
            "publishers": [{"name": "Puffin"}],
            "publish_date": "October 1, 1988",
            "url": "http://openlibrary.org/books/OL7353617M"
        });
        let r = from_openlibrary_book(&ol, "9780140328721").unwrap();
        assert_eq!(r.kind, "book");
        assert_eq!(r.authors[0].family, "Dahl");
        assert_eq!(r.year.as_deref(), Some("1988"));
        assert_eq!(r.publisher.as_deref(), Some("Puffin"));
        assert_eq!(r.isbn.as_deref(), Some("9780140328721"));
        assert_eq!(r.source, "Open Library");

        let gb = json!({"volumeInfo": {
            "title": "Dune", "subtitle": "Book One", "authors": ["Frank Herbert"],
            "publisher": "Ace", "publishedDate": "1990-09", "infoLink": "https://books.google.com/x"
        }});
        let r = from_google_book(&gb, "9780441172719").unwrap();
        assert_eq!(r.title, "Dune: Book One");
        assert_eq!(r.year.as_deref(), Some("1990"));
        assert_eq!(r.source, "Google Books");
    }

    #[test]
    fn open_library_search_results_and_datacite_records_map() {
        let doc = json!({
            "key": "/works/OL1W", "title": "Dune", "author_name": ["Frank Herbert"],
            "first_publish_year": 1965, "publisher": ["Chilton"], "isbn": ["bad", "9780441172719"]
        });
        let r = from_openlibrary_search(&doc).unwrap();
        assert_eq!(r.year.as_deref(), Some("1965"));
        assert_eq!(r.isbn.as_deref(), Some("9780441172719"));
        assert_eq!(r.url.as_deref(), Some("https://openlibrary.org/works/OL1W"));

        let dc = json!({
            "doi": "10.5281/zenodo.1", "titles": [{"title": "A dataset"}],
            "creators": [{"givenName": "Ada", "familyName": "Lovelace"}, {"name": "The Lab"}],
            "publisher": {"name": "Zenodo"}, "publicationYear": 2021,
            "types": {"resourceTypeGeneral": "Dataset"}, "url": "https://zenodo.org/record/1"
        });
        let r = from_datacite(&dc).unwrap();
        assert_eq!(r.kind, "other");
        assert_eq!(r.authors.len(), 2);
        assert_eq!(r.publisher.as_deref(), Some("Zenodo"));
        assert_eq!(r.year.as_deref(), Some("2021"));
        assert_eq!(r.source, "DataCite");
    }

    /// Talks to the real services; run with `cargo test -- --ignored live_`.
    #[tokio::test]
    #[ignore = "needs the network"]
    async fn live_lookups_return_real_records() {
        let doi = lookup_doi("10.1038/nature14539").await.unwrap();
        assert_eq!(doi[0].title, "Deep learning");
        assert_eq!(doi[0].authors[0].family, "LeCun");
        assert_eq!(doi[0].container_title.as_deref(), Some("Nature"));

        let isbn = lookup_isbn("9780140328721").await.unwrap();
        assert_eq!(isbn[0].title, "Fantastic Mr. Fox");
        assert_eq!(isbn[0].authors[0].family, "Dahl");

        let article = search_text("LeCun Bengio Hinton Deep learning Nature 2015")
            .await
            .unwrap();
        assert!(
            article.iter().any(|r| r.title == "Deep learning"),
            "{article:?}"
        );
        let book = search_text("Frank Herbert Dune").await.unwrap();
        assert!(
            book.iter()
                .any(|r| r.kind == "book" && r.title.contains("Dune")),
            "{book:?}"
        );

        // An identifier nobody has registered is "nothing found", not an error.
        assert!(lookup_doi("10.9999/definitely-not-a-real-doi")
            .await
            .unwrap()
            .is_empty());
    }

    #[test]
    fn results_from_two_sources_alternate() {
        let r = |t: &str| Reference {
            title: t.to_string(),
            ..Reference::default()
        };
        let mixed = interleave(vec![r("a1"), r("a2"), r("a3")], vec![r("b1")]);
        let titles: Vec<_> = mixed.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(titles, ["a1", "b1", "a2", "a3"]);
    }
}
