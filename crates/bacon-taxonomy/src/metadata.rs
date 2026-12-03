//! Deterministic metadata mappers (JSON-LD, OpenGraph, Crossref/DOI, file
//! kinds) and genre-word subject rejection.

use crate::genres::{find_genre, GENRES};
use crate::schema_org;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedClassification {
    pub genre_id: &'static str,
    pub schema_type: &'static str,
    pub main_entity_type: Option<&'static str>,
}

/// Map a schema.org `@type` (from JSON-LD or imported metadata) to the best
/// matching Bacon genre, schema type, and optional main entity type.
pub fn from_schema_type(raw: &str) -> Option<MappedClassification> {
    let clean = raw
        .trim()
        .rsplit('/')
        .next()
        .unwrap_or(raw)
        .trim_start_matches("schema:");
    let canonical = schema_org::find_type(clean)?.name;

    // 1. Check main-entity genres first (Trip, Invoice, JobPosting, etc.)
    for g in GENRES {
        if let Some(&entity) = g
            .main_entity_types
            .iter()
            .find(|e| e.eq_ignore_ascii_case(canonical))
        {
            return Some(MappedClassification {
                genre_id: g.id,
                schema_type: g.default_schema_type,
                main_entity_type: Some(entity),
            });
        }
    }

    // 2. Exact match on a genre's allowed document schema types (most specific first)
    let mut best: Option<(&'static str, &'static str, usize)> = None;
    for g in GENRES {
        for &allowed in g.allowed_schema_types {
            if allowed.eq_ignore_ascii_case(canonical) {
                let depth = schema_org::ancestors(allowed).len();
                if best.is_none_or(|(_, _, d)| depth > d) {
                    best = Some((g.id, allowed, depth));
                }
            }
        }
    }
    if let Some((genre_id, schema_type, _)) = best {
        return Some(MappedClassification {
            genre_id,
            schema_type,
            main_entity_type: None,
        });
    }

    // 3. Walk ancestors up the schema.org tree for a supported type.
    for anc in schema_org::ancestors(canonical).into_iter().skip(1) {
        if anc == "Thing" || anc == "CreativeWork" || anc == "Intangible" {
            continue;
        }
        if let Some(mapped) = from_schema_type(anc) {
            return Some(mapped);
        }
    }
    None
}

/// Map OpenGraph `og:type` values to a genre and schema type.
pub fn from_opengraph(og_type: &str) -> Option<MappedClassification> {
    let lower = og_type.trim().to_ascii_lowercase();
    let base = lower.split('.').next().unwrap_or(&lower);
    match base {
        "article" => Some(MappedClassification {
            genre_id: "essay-or-article",
            schema_type: "Article",
            main_entity_type: None,
        }),
        "book" => Some(MappedClassification {
            genre_id: "book-chapter-or-thesis",
            schema_type: "Book",
            main_entity_type: None,
        }),
        _ => None,
    }
}

/// Map Crossref / DOI publication types to a genre and schema type.
pub fn from_crossref_type(cr_type: &str) -> Option<MappedClassification> {
    match cr_type.trim().to_ascii_lowercase().as_str() {
        "journal-article" | "proceedings-article" | "posted-content" => {
            Some(MappedClassification {
                genre_id: "research-article",
                schema_type: "ScholarlyArticle",
                main_entity_type: None,
            })
        }
        "book" | "monograph" | "edited-book" => Some(MappedClassification {
            genre_id: "book-chapter-or-thesis",
            schema_type: "Book",
            main_entity_type: None,
        }),
        "book-chapter" | "book-section" => Some(MappedClassification {
            genre_id: "book-chapter-or-thesis",
            schema_type: "Chapter",
            main_entity_type: None,
        }),
        "dissertation" => Some(MappedClassification {
            genre_id: "book-chapter-or-thesis",
            schema_type: "Thesis",
            main_entity_type: None,
        }),
        "report" | "report-component" => Some(MappedClassification {
            genre_id: "report",
            schema_type: "Report",
            main_entity_type: None,
        }),
        "peer-review" => Some(MappedClassification {
            genre_id: "review",
            schema_type: "CriticReview",
            main_entity_type: None,
        }),
        "grant" => Some(MappedClassification {
            genre_id: "grant-or-funding",
            schema_type: "NoteDigitalDocument",
            main_entity_type: Some("Grant"),
        }),
        _ => None,
    }
}

/// Deterministic genre hints from an imported source's kind and origin path/URL.
pub fn from_source_kind(kind: &str, origin: &str) -> Option<MappedClassification> {
    let ext = origin
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if kind.eq_ignore_ascii_case("pptx") || ext == "pptx" || ext == "ppt" {
        return Some(MappedClassification {
            genre_id: "talk-or-presentation",
            schema_type: "PresentationDigitalDocument",
            main_entity_type: None,
        });
    }
    if matches!(
        ext.as_str(),
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "hpp"
            | "cs" | "rb" | "php" | "sh" | "ps1" | "sql" | "toml" | "yaml" | "yml"
    ) {
        return Some(MappedClassification {
            genre_id: "code-snippet",
            schema_type: "SoftwareSourceCode",
            main_entity_type: None,
        });
    }
    if ext == "eml" {
        return Some(MappedClassification {
            genre_id: "letter-or-email",
            schema_type: "EmailMessage",
            main_entity_type: None,
        });
    }
    None
}

const GENRE_SYNONYMS: &[&str] = &[
    "op-ed", "op-eds", "oped", "opeds", "opinion", "essay", "essays", "article", "articles",
    "blog", "blogs", "blog post", "blog posts", "social post", "post", "posts",
    "research article", "research paper", "paper", "papers", "report", "reports",
    "review", "reviews", "book", "books", "chapter", "chapters", "thesis", "theses",
    "manuscript", "creative writing", "story", "short story", "poem", "poems", "poetry",
    "talk", "talks", "presentation", "presentations", "slides", "letter", "letters",
    "email", "emails", "teaching material", "syllabus", "quiz", "course", "recipe", "recipes",
    "how-to", "howto", "guide", "guides", "tutorial", "tutorials", "code", "code snippet",
    "snippet", "snippets", "reading notes", "reading note", "quotes", "quote", "meeting notes", "meeting note", "meeting",
    "journal", "journal entry", "journal entries", "diary", "list", "lists", "checklist", "note", "notes",
    "itinerary", "trip plan", "booking", "ticket", "receipt", "bill", "invoice", "offer",
    "job posting", "glossary", "glossary term", "contact", "contacts", "contact details",
    "schedule", "routine", "grant", "funding",
];

/// Whether `phrase` is a bare genre word rather than a topic/subject.
pub fn is_genre_word(phrase: &str) -> bool {
    let norm: String = phrase
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if norm.is_empty() {
        return false;
    }
    if find_genre(&norm).is_some() {
        return true;
    }
    GENRE_SYNONYMS.contains(&norm.as_str())
}

/// Suggest whether an existing folder name hints at a genre (for migration).
pub fn folder_genre_hint(folder_name: &str) -> Option<&'static str> {
    let norm = folder_name.trim().to_ascii_lowercase();
    if let Some(g) = find_genre(&norm) {
        return Some(g.id);
    }
    match norm.as_str() {
        "op-eds" | "opeds" => Some("op-ed"),
        "essays" | "articles" => Some("essay-or-article"),
        "blog" | "blog posts" | "posts" => Some("blog-or-social-post"),
        "papers" | "research papers" | "research articles" => Some("research-article"),
        "reports" => Some("report"),
        "reviews" => Some("review"),
        "books" | "book" | "chapters" | "thesis" | "manuscripts" => Some("book-chapter-or-thesis"),
        "fiction" | "stories" | "poetry" | "poems" => Some("creative-writing"),
        "talks" | "presentations" | "slides" => Some("talk-or-presentation"),
        "letters" | "emails" | "correspondence" => Some("letter-or-email"),
        "teaching" | "syllabi" | "courses" => Some("teaching-material"),
        "recipes" | "cooking" => Some("recipe"),
        "guides" | "how-to" | "tutorials" => Some("how-to-or-guide"),
        "code" | "snippets" => Some("code-snippet"),
        "reading notes" | "quotes" => Some("reading-notes-and-quotes"),
        "meetings" => Some("meeting-notes"),
        "journal" | "diary" => Some("journal-entry"),
        "lists" => Some("list"),
        "trips" | "travel" | "itineraries" => Some("itinerary-or-trip-plan"),
        "bookings" | "tickets" => Some("booking-or-ticket"),
        "receipts" | "bills" | "invoices" => Some("receipt-or-bill"),
        "offers" => Some("quote-or-offer"),
        "jobs" | "job postings" => Some("job-posting"),
        "glossary" => Some("glossary-term"),
        "contacts" => Some("contact-details"),
        "schedules" | "routines" => Some("schedule-or-routine"),
        "grants" | "funding" => Some("grant-or-funding"),
        _ => None,
    }
}
