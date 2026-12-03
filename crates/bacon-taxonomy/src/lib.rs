//! Bundled 28-genre taxonomy and versioned schema.org type graph.

pub mod genres;
pub mod metadata;
pub mod schema_org;

pub use genres::{
    find_genre, normalize_classification, GenreDef, GenreFamily, GenreInfo, FALLBACK_GENRE_ID,
    GENRES,
};
pub use metadata::{
    folder_genre_hint, from_crossref_type, from_opengraph, from_schema_type, from_source_kind,
    is_genre_word, MappedClassification,
};
pub use schema_org::{
    ancestors, descendants, find_type, is_known_type, is_pending, is_subtype_of,
    SCHEMA_ORG_VERSION,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn exactly_28_unique_genres_with_valid_schema_types() {
        assert_eq!(GENRES.len(), 28);
        let mut ids = HashSet::new();
        for g in GENRES {
            assert!(ids.insert(g.id), "duplicate genre id {}", g.id);
            assert!(!g.definition.trim().is_empty());
            assert!(
                is_known_type(g.default_schema_type),
                "unknown default schema type {} on {}",
                g.default_schema_type,
                g.id
            );
            assert!(g.allowed_schema_types.contains(&g.default_schema_type));
            for &t in g.allowed_schema_types {
                assert!(is_known_type(t), "unknown allowed type {t}");
            }
            for &e in g.main_entity_types {
                assert!(is_known_type(e), "unknown entity type {e}");
            }
        }
    }

    #[test]
    fn schema_org_ancestor_and_descendant_chains_work() {
        let anc = ancestors("OpinionNewsArticle");
        assert_eq!(
            anc,
            vec!["OpinionNewsArticle", "NewsArticle", "Article", "CreativeWork", "Thing"]
        );
        assert!(is_subtype_of("OpinionNewsArticle", "Article"));
        assert!(is_subtype_of("ScholarlyArticle", "Article"));
        assert!(!is_subtype_of("Recipe", "Article"));
        assert!(is_pending("OpinionNewsArticle"));
        assert!(!is_pending("Article"));

        let article_desc = descendants("Article");
        assert!(article_desc.contains(&"OpinionNewsArticle"));
        assert!(article_desc.contains(&"ScholarlyArticle"));
        assert!(article_desc.contains(&"APIReference"));
        assert!(!article_desc.contains(&"Recipe"));
    }

    #[test]
    fn metadata_mappers_map_types_and_reject_genre_words() {
        let mapped = from_schema_type("https://schema.org/CriticReview").unwrap();
        assert_eq!(mapped.genre_id, "review");
        assert_eq!(mapped.schema_type, "CriticReview");
        assert_eq!(mapped.main_entity_type, None);

        let inv = from_schema_type("Invoice").unwrap();
        assert_eq!(inv.genre_id, "receipt-or-bill");
        assert_eq!(inv.schema_type, "NoteDigitalDocument");
        assert_eq!(inv.main_entity_type, Some("Invoice"));

        let cr = from_crossref_type("journal-article").unwrap();
        assert_eq!(cr.genre_id, "research-article");
        assert_eq!(cr.schema_type, "ScholarlyArticle");

        let og = from_opengraph("article").unwrap();
        assert_eq!(og.genre_id, "essay-or-article");

        assert!(is_genre_word("op-ed"));
        assert!(is_genre_word("Meeting Notes"));
        assert!(!is_genre_word("AI in education"));
    }

    #[test]
    fn normalization_falls_back_cleanly() {
        let (g, s, e) = normalize_classification("unknown-genre", Some("Bogus"), None);
        assert_eq!(g.id, "note");
        assert_eq!(s, "NoteDigitalDocument");
        assert_eq!(e, None);

        let (g, s, e) = normalize_classification("receipt-or-bill", None, Some("Order"));
        assert_eq!(g.id, "receipt-or-bill");
        assert_eq!(s, "NoteDigitalDocument");
        assert_eq!(e, Some("Order"));
    }
}
