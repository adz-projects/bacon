//! Bundled versioned schema.org type hierarchy.
//!
//! Ancestors are never stored in SQLite; queries expand a requested type into
//! its descendants at read time, so updating this tree never rewrites notes.

/// Bundled schema.org vocabulary version.
pub const SCHEMA_ORG_VERSION: &str = "28.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaTypeDef {
    pub name: &'static str,
    /// Direct parent in the bundled tree (`None` only for `Thing`).
    pub parent: Option<&'static str>,
    /// Types in schema.org pending vocabulary that may still be renamed.
    pub pending: bool,
}

pub const SCHEMA_TYPES: &[SchemaTypeDef] = &[
    SchemaTypeDef { name: "Thing", parent: None, pending: false },
    SchemaTypeDef { name: "CreativeWork", parent: Some("Thing"), pending: false },
    SchemaTypeDef { name: "Intangible", parent: Some("Thing"), pending: false },
    // Writing / Articles
    SchemaTypeDef { name: "Article", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "NewsArticle", parent: Some("Article"), pending: false },
    SchemaTypeDef { name: "OpinionNewsArticle", parent: Some("NewsArticle"), pending: true },
    SchemaTypeDef { name: "SocialMediaPosting", parent: Some("Article"), pending: false },
    SchemaTypeDef { name: "BlogPosting", parent: Some("SocialMediaPosting"), pending: false },
    SchemaTypeDef { name: "DiscussionForumPosting", parent: Some("SocialMediaPosting"), pending: false },
    SchemaTypeDef { name: "ScholarlyArticle", parent: Some("Article"), pending: false },
    SchemaTypeDef { name: "Report", parent: Some("Article"), pending: false },
    SchemaTypeDef { name: "TechArticle", parent: Some("Article"), pending: false },
    SchemaTypeDef { name: "APIReference", parent: Some("TechArticle"), pending: false },
    // Reviews
    SchemaTypeDef { name: "Review", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "CriticReview", parent: Some("Review"), pending: false },
    SchemaTypeDef { name: "UserReview", parent: Some("Review"), pending: false },
    // Long-form & creative
    SchemaTypeDef { name: "Book", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "Chapter", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "Thesis", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "Manuscript", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "ShortStory", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "Play", parent: Some("CreativeWork"), pending: false },
    // Digital documents & messages
    SchemaTypeDef { name: "DigitalDocument", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "PresentationDigitalDocument", parent: Some("DigitalDocument"), pending: false },
    SchemaTypeDef { name: "NoteDigitalDocument", parent: Some("DigitalDocument"), pending: false },
    SchemaTypeDef { name: "Message", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "EmailMessage", parent: Some("Message"), pending: false },
    // Teaching
    SchemaTypeDef { name: "LearningResource", parent: Some("CreativeWork"), pending: true },
    SchemaTypeDef { name: "Syllabus", parent: Some("LearningResource"), pending: true },
    SchemaTypeDef { name: "Quiz", parent: Some("LearningResource"), pending: true },
    SchemaTypeDef { name: "Course", parent: Some("LearningResource"), pending: false },
    // Practical
    SchemaTypeDef { name: "HowTo", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "Recipe", parent: Some("HowTo"), pending: false },
    SchemaTypeDef { name: "SoftwareSourceCode", parent: Some("CreativeWork"), pending: false },
    SchemaTypeDef { name: "Quotation", parent: Some("CreativeWork"), pending: true },
    // Main-entity intangible types
    SchemaTypeDef { name: "ItemList", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "Trip", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "TouristTrip", parent: Some("Trip"), pending: true },
    SchemaTypeDef { name: "Reservation", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "Ticket", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "Order", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "Invoice", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "Offer", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "JobPosting", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "DefinedTerm", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "ContactPoint", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "Schedule", parent: Some("Intangible"), pending: true },
    SchemaTypeDef { name: "Grant", parent: Some("Intangible"), pending: false },
    SchemaTypeDef { name: "MonetaryGrant", parent: Some("Grant"), pending: false },
];

/// Look up a type definition (case-insensitive, returning canonical casing).
pub fn find_type(name: &str) -> Option<SchemaTypeDef> {
    let trimmed = name.trim();
    SCHEMA_TYPES
        .iter()
        .copied()
        .find(|t| t.name.eq_ignore_ascii_case(trimmed))
}

pub fn is_known_type(name: &str) -> bool {
    find_type(name).is_some()
}

pub fn is_pending(name: &str) -> bool {
    find_type(name).is_some_and(|t| t.pending)
}

/// Inclusive ancestor chain from `type_name` up to `Thing`.
pub fn ancestors(type_name: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    let Some(mut cur) = find_type(type_name) else {
        return out;
    };
    out.push(cur.name);
    let mut guard = 0;
    while let Some(parent_name) = cur.parent {
        guard += 1;
        if guard > 32 {
            break;
        }
        let Some(parent) = find_type(parent_name) else {
            break;
        };
        out.push(parent.name);
        cur = parent;
    }
    out
}

/// Inclusive set of `type_name` and all of its subtypes in the bundled tree.
pub fn descendants(type_name: &str) -> Vec<&'static str> {
    let Some(root) = find_type(type_name) else {
        return Vec::new();
    };
    let mut out = vec![root.name];
    let mut idx = 0;
    while idx < out.len() {
        let parent = out[idx];
        for t in SCHEMA_TYPES {
            if t.parent == Some(parent) && !out.contains(&t.name) {
                out.push(t.name);
            }
        }
        idx += 1;
    }
    out
}

/// Whether `child` is `ancestor` itself or a subtype of `ancestor`.
pub fn is_subtype_of(child: &str, ancestor: &str) -> bool {
    let Some(target) = find_type(ancestor) else {
        return false;
    };
    ancestors(child).contains(&target.name)
}
