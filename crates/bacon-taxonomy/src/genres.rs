//! The 28 genres in five families, each tied to schema.org types.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GenreFamily {
    Writing,
    CommunicationAndTeaching,
    Practical,
    Notebook,
    LifeAdmin,
}

impl GenreFamily {
    pub fn label(self) -> &'static str {
        match self {
            GenreFamily::Writing => "Writing",
            GenreFamily::CommunicationAndTeaching => "Communication and teaching",
            GenreFamily::Practical => "Practical",
            GenreFamily::Notebook => "Notebook",
            GenreFamily::LifeAdmin => "Life admin",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GenreInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub definition: &'static str,
    pub default_schema_type: &'static str,
    pub allowed_schema_types: &'static [&'static str],
    pub main_entity_types: &'static [&'static str],
    pub is_local: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct GenreDef {
    pub id: &'static str,
    pub name: &'static str,
    pub family: GenreFamily,
    pub definition: &'static str,
    pub default_schema_type: &'static str,
    pub allowed_schema_types: &'static [&'static str],
    pub main_entity_types: &'static [&'static str],
    pub is_local: bool,
}

impl GenreDef {
    pub fn info(&self) -> GenreInfo {
        GenreInfo {
            id: self.id,
            name: self.name,
            family: self.family.label(),
            definition: self.definition,
            default_schema_type: self.default_schema_type,
            allowed_schema_types: self.allowed_schema_types,
            main_entity_types: self.main_entity_types,
            is_local: self.is_local,
        }
    }
}

pub const FALLBACK_GENRE_ID: &str = "note";

pub const GENRES: &[GenreDef] = &[
    // --- Writing (1-8) ---
    GenreDef {
        id: "op-ed",
        name: "Op-ed",
        family: GenreFamily::Writing,
        definition: "An opinion column or commentary taking a persuasive stand on a public or topical issue.",
        default_schema_type: "OpinionNewsArticle",
        allowed_schema_types: &["OpinionNewsArticle", "NewsArticle", "Article"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "essay-or-article",
        name: "Essay or article",
        family: GenreFamily::Writing,
        definition: "A non-academic essay, feature article, or long-form analytical piece written for general readers.",
        default_schema_type: "Article",
        allowed_schema_types: &["Article", "NewsArticle"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "blog-or-social-post",
        name: "Blog or social post",
        family: GenreFamily::Writing,
        definition: "A blog entry, newsletter post, thread, or forum contribution written for online publication.",
        default_schema_type: "BlogPosting",
        allowed_schema_types: &["SocialMediaPosting", "BlogPosting", "DiscussionForumPosting"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "research-article",
        name: "Research article",
        family: GenreFamily::Writing,
        definition: "An academic paper, preprint, or scholarly study with formal argument, evidence, or citations.",
        default_schema_type: "ScholarlyArticle",
        allowed_schema_types: &["ScholarlyArticle", "Article"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "report",
        name: "Report",
        family: GenreFamily::Writing,
        definition: "A formal investigation, policy brief, status update, or structured findings document.",
        default_schema_type: "Report",
        allowed_schema_types: &["Report", "Article"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "review",
        name: "Review",
        family: GenreFamily::Writing,
        definition: "A critical evaluation or personal review of a book, film, paper, product, or service.",
        default_schema_type: "Review",
        allowed_schema_types: &["Review", "CriticReview", "UserReview"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "book-chapter-or-thesis",
        name: "Book, chapter or thesis",
        family: GenreFamily::Writing,
        definition: "A book, book chapter, dissertation, thesis, or long-form book manuscript.",
        default_schema_type: "Book",
        allowed_schema_types: &["Book", "Chapter", "Thesis", "Manuscript"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "creative-writing",
        name: "Creative writing",
        family: GenreFamily::Writing,
        definition: "Fiction, poetry, drama, scripts, or literary prose written as creative expression.",
        default_schema_type: "ShortStory",
        allowed_schema_types: &["ShortStory", "Play", "CreativeWork"],
        main_entity_types: &[],
        is_local: true,
    },
    // --- Communication and teaching (9-11) ---
    GenreDef {
        id: "talk-or-presentation",
        name: "Talk or presentation",
        family: GenreFamily::CommunicationAndTeaching,
        definition: "Slide decks, lecture outlines, speaker notes, or scripted speeches and talks.",
        default_schema_type: "PresentationDigitalDocument",
        allowed_schema_types: &["PresentationDigitalDocument", "DigitalDocument"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "letter-or-email",
        name: "Letter or email",
        family: GenreFamily::CommunicationAndTeaching,
        definition: "Drafted or saved correspondence, emails, cover letters, or personal messages.",
        default_schema_type: "EmailMessage",
        allowed_schema_types: &["EmailMessage", "Message"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "teaching-material",
        name: "Teaching material",
        family: GenreFamily::CommunicationAndTeaching,
        definition: "Syllabi, lesson plans, assignments, quizzes, or course handouts designed for teaching.",
        default_schema_type: "LearningResource",
        allowed_schema_types: &["LearningResource", "Syllabus", "Quiz", "Course"],
        main_entity_types: &[],
        is_local: false,
    },
    // --- Practical (12-14) ---
    GenreDef {
        id: "recipe",
        name: "Recipe",
        family: GenreFamily::Practical,
        definition: "Cooking or baking instructions with ingredients, quantities, and preparation steps.",
        default_schema_type: "Recipe",
        allowed_schema_types: &["Recipe", "HowTo"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "how-to-or-guide",
        name: "How-to or guide",
        family: GenreFamily::Practical,
        definition: "Step-by-step instructions, tutorials, runbooks, or technical documentation and API references.",
        default_schema_type: "HowTo",
        allowed_schema_types: &["HowTo", "TechArticle", "APIReference"],
        main_entity_types: &[],
        is_local: false,
    },
    GenreDef {
        id: "code-snippet",
        name: "Code snippet",
        family: GenreFamily::Practical,
        definition: "Source code, scripts, configuration blocks, or command snippets kept primarily as code.",
        default_schema_type: "SoftwareSourceCode",
        allowed_schema_types: &["SoftwareSourceCode"],
        main_entity_types: &[],
        is_local: false,
    },
    // --- Notebook (15-19) ---
    GenreDef {
        id: "reading-notes-and-quotes",
        name: "Reading notes and quotes",
        family: GenreFamily::Notebook,
        definition: "Excerpts, highlights, annotations, or summaries captured from something you read.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument", "Quotation"],
        main_entity_types: &[],
        is_local: true,
    },
    GenreDef {
        id: "meeting-notes",
        name: "Meeting notes",
        family: GenreFamily::Notebook,
        definition: "Notes, minutes, attendees, decisions, or action items from a meeting or call.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &[],
        is_local: true,
    },
    GenreDef {
        id: "journal-entry",
        name: "Journal entry",
        family: GenreFamily::Notebook,
        definition: "Dated personal reflections, daily logs, or diary entries.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &[],
        is_local: true,
    },
    GenreDef {
        id: "list",
        name: "List",
        family: GenreFamily::Notebook,
        definition: "Checklists, inventories, reading lists, or collections of items with minimal prose.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["ItemList"],
        is_local: true,
    },
    GenreDef {
        id: "note",
        name: "Note",
        family: GenreFamily::Notebook,
        definition: "A general working note, rough idea, or grab-bag note when no narrower genre fits.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument", "DigitalDocument"],
        main_entity_types: &[],
        is_local: false,
    },
    // --- Life admin (20-28) ---
    GenreDef {
        id: "itinerary-or-trip-plan",
        name: "Itinerary or trip plan",
        family: GenreFamily::LifeAdmin,
        definition: "Travel plans, day-by-day itineraries, packing plans, or route details for a trip.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["Trip", "TouristTrip"],
        is_local: false,
    },
    GenreDef {
        id: "booking-or-ticket",
        name: "Booking or ticket",
        family: GenreFamily::LifeAdmin,
        definition: "Flight, hotel, restaurant, or event reservations, confirmation codes, and tickets.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["Reservation", "Ticket"],
        is_local: false,
    },
    GenreDef {
        id: "receipt-or-bill",
        name: "Receipt or bill",
        family: GenreFamily::LifeAdmin,
        definition: "Purchase receipts, order confirmations, invoices, or bills with amounts and due dates.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["Invoice", "Order"],
        is_local: false,
    },
    GenreDef {
        id: "quote-or-offer",
        name: "Quote or offer",
        family: GenreFamily::LifeAdmin,
        definition: "Price quotes, contractor estimates, vendor proposals, or commercial offers.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["Offer"],
        is_local: false,
    },
    GenreDef {
        id: "job-posting",
        name: "Job posting",
        family: GenreFamily::LifeAdmin,
        definition: "Job descriptions, role requirements, hiring postings, or position announcements.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["JobPosting"],
        is_local: false,
    },
    GenreDef {
        id: "glossary-term",
        name: "Glossary term",
        family: GenreFamily::LifeAdmin,
        definition: "Definitions of specialized terms, vocabulary entries, or reference glossary items.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["DefinedTerm"],
        is_local: false,
    },
    GenreDef {
        id: "contact-details",
        name: "Contact details",
        family: GenreFamily::LifeAdmin,
        definition: "People or organization contact records with phone numbers, addresses, or emails.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["ContactPoint"],
        is_local: false,
    },
    GenreDef {
        id: "schedule-or-routine",
        name: "Schedule or routine",
        family: GenreFamily::LifeAdmin,
        definition: "Recurring schedules, timetables, office hours, or weekly routines.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["Schedule"],
        is_local: false,
    },
    GenreDef {
        id: "grant-or-funding",
        name: "Grant or funding",
        family: GenreFamily::LifeAdmin,
        definition: "Grant calls, fellowship applications, funding opportunities, or award details.",
        default_schema_type: "NoteDigitalDocument",
        allowed_schema_types: &["NoteDigitalDocument"],
        main_entity_types: &["Grant", "MonetaryGrant"],
        is_local: false,
    },
];

pub fn find_genre(id_or_name: &str) -> Option<&'static GenreDef> {
    let needle = id_or_name.trim();
    GENRES
        .iter()
        .find(|g| g.id.eq_ignore_ascii_case(needle) || g.name.eq_ignore_ascii_case(needle))
}

/// Validate and normalize `(genre_id, schema_type, main_entity_type)` from a model
/// or caller. Unknown genre falls back to `note`; unknown schema/entity type
/// falls back to the genre's default.
pub fn normalize_classification(
    genre_id: &str,
    schema_type: Option<&str>,
    main_entity_type: Option<&str>,
) -> (&'static GenreDef, &'static str, Option<&'static str>) {
    let genre = find_genre(genre_id)
        .unwrap_or_else(|| find_genre(FALLBACK_GENRE_ID).expect("fallback genre exists"));

    let resolved_schema = schema_type
        .map(str::trim)
        .and_then(|s| {
            genre
                .allowed_schema_types
                .iter()
                .copied()
                .find(|allowed| allowed.eq_ignore_ascii_case(s))
        })
        .unwrap_or(genre.default_schema_type);

    let resolved_entity = if genre.main_entity_types.is_empty() {
        None
    } else {
        main_entity_type
            .map(str::trim)
            .and_then(|e| {
                genre
                    .main_entity_types
                    .iter()
                    .copied()
                    .find(|allowed| allowed.eq_ignore_ascii_case(e))
            })
            .or_else(|| genre.main_entity_types.first().copied())
    };

    (genre, resolved_schema, resolved_entity)
}
