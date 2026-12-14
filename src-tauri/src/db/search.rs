//! Retrieval is Bacon's: keyword (FTS5) plus vector search over notes and
//! sources, combined with reciprocal rank fusion. The chosen chunks go into
//! the model message with their stable ids; citations are those ids echoed
//! back (resolved in phase 6).

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::vectors;

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub chunk_id: String,
    pub note_id: Option<String>,
    pub source_id: Option<String>,
    pub title: String,
    pub folder_id: String,
    pub text: String,
    pub page: Option<i64>,
    pub read_by: String,
    pub score: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SearchFilters {
    pub genre_id: Option<String>,
    pub schema_type: Option<String>,
    pub subject_ids: Vec<String>,
}

impl SearchFilters {
    pub fn is_empty(&self) -> bool {
        self.genre_id
            .as_deref()
            .map_or(true, |s| s.trim().is_empty())
            && self
                .schema_type
                .as_deref()
                .map_or(true, |s| s.trim().is_empty())
            && self.subject_ids.is_empty()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResponse {
    pub hits: Vec<SearchHit>,
    /// False when the engine has no embedding model (503) — keyword results
    /// are still returned; this is a normal state, not an error.
    pub embedding_available: bool,
    pub embedding_model: Option<String>,
}

/// The folder and all its descendants.
pub async fn folder_subtree(pool: &SqlitePool, folder_id: &str) -> Result<Vec<String>, String> {
    let rows = sqlx::query_scalar::<_, String>(
        "WITH RECURSIVE subtree AS (
             SELECT id FROM folders WHERE id = ?
             UNION
             SELECT f.id FROM folders f JOIN subtree s ON f.parent_id = s.id
         )
         SELECT id FROM subtree",
    )
    .bind(folder_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows)
}

/// FTS5 wants quoted tokens; raw user input can contain match-syntax
/// characters that would error or silently change the query.
pub fn sanitize_query(query: &str) -> String {
    query
        .split_whitespace()
        .map(|token| {
            let cleaned: String = token.chars().filter(|c| *c != '"').collect();
            format!("\"{cleaned}\"")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

const STOPWORDS: &[&str] = &[
    "a", "about", "after", "all", "also", "am", "an", "and", "any", "are", "as", "at", "be",
    "been", "but", "by", "can", "could", "did", "do", "does", "for", "from", "had", "has", "have",
    "how", "i", "if", "in", "into", "is", "it", "its", "me", "my", "of", "on", "or", "our", "say",
    "she", "should", "so", "some", "tell", "than", "that", "the", "their", "them", "then", "there",
    "these", "they", "this", "to", "was", "we", "were", "what", "when", "where", "which", "who",
    "why", "will", "with", "would", "you", "your",
];

/// An FTS5 query for a natural-language question: significant words OR-ed
/// together, so a passage matching some of them still qualifies and bm25
/// ranks the ones matching most (and rarest) words first. The plain
/// `sanitize_query` AND-s every word — including "what" and "the" — which
/// returns nothing for a real question. Empty when nothing significant is left.
pub fn natural_query(query: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    query
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() > 1 && !STOPWORDS.contains(&w.as_str()))
        .filter(|w| seen.insert(w.clone()))
        .map(|w| format!("\"{w}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// Keyword hits, best first. `scope` restricts to a folder subtree. Every
/// word must match; when that finds nothing, any significant word may.
pub async fn keyword(
    pool: &SqlitePool,
    query: &str,
    scope: Option<&[String]>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let strict = sanitize_query(query);
    if strict.is_empty() {
        return Ok(Vec::new());
    }
    let hits = run_keyword(pool, &strict, scope, limit).await?;
    if !hits.is_empty() {
        return Ok(hits);
    }
    let loose = natural_query(query);
    if loose.is_empty() {
        return Ok(hits);
    }
    run_keyword(pool, &loose, scope, limit).await
}

/// Keyword retrieval for questions (ask, folder chat, comments): OR over the
/// significant words, best matches first.
pub async fn keyword_any(
    pool: &SqlitePool,
    query: &str,
    scope: Option<&[String]>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let loose = natural_query(query);
    if loose.is_empty() {
        return keyword(pool, query, scope, limit).await;
    }
    run_keyword(pool, &loose, scope, limit).await
}

async fn run_keyword(
    pool: &SqlitePool,
    match_query: &str,
    scope: Option<&[String]>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    // The scope filter runs after the SQL limit, so a scoped search reads
    // deeper to find enough in-scope hits.
    let fetch = if scope.is_some() {
        limit * 20
    } else {
        limit * 4
    };
    let rows = sqlx::query_as::<
        _,
        (
            String,
            Option<String>,
            Option<String>,
            String,
            Option<i64>,
            String,
            String,
            String,
            f64,
        ),
    >(
        "SELECT c.id, c.note_id, c.source_id, c.text, c.page, c.read_by,
                COALESCE(n.title, s.title, ''), COALESCE(n.folder_id, s.folder_id, ''),
                bm25(chunks_fts) AS rank
         FROM chunks_fts
         JOIN chunks c ON c.rowid = chunks_fts.rowid
         LEFT JOIN notes n ON n.id = c.note_id
         LEFT JOIN sources s ON s.id = c.source_id
         WHERE chunks_fts MATCH ? AND (n.id IS NULL OR n.folder_id <> 'vault')
         ORDER BY rank
         LIMIT ?",
    )
    .bind(match_query)
    .bind(fetch as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("search failed: {e}"))?;

    let mut hits = Vec::new();
    for (chunk_id, note_id, source_id, text, page, read_by, title, folder_id, _rank) in rows {
        if let Some(scope) = scope {
            if !scope.contains(&folder_id) {
                continue;
            }
        }
        hits.push(SearchHit {
            chunk_id,
            note_id,
            source_id,
            title,
            folder_id,
            text,
            page,
            read_by,
            score: 0.0,
            genre_id: None,
            genre_name: None,
            subjects: Vec::new(),
        });
        if hits.len() >= limit {
            break;
        }
    }
    Ok(hits)
}

/// Vector hits, best first, for one model. `scope` restricts to a folder
/// subtree. Brute-force cosine scan (v1).
pub async fn vector(
    pool: &SqlitePool,
    query_vector: &[f32],
    model: &str,
    scope: Option<&[String]>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let all = vectors::vectors_for_model(pool, model).await?;
    let mut scored: Vec<(f32, String)> = all
        .iter()
        .map(|(id, v)| (vectors::cosine(query_vector, v), id.clone()))
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    // Candidates are looked up in batches, best first, with the scope applied
    // as each batch comes back — so a small folder in a large library still
    // finds its in-scope hits instead of losing them to an early cut.
    let mut hits = Vec::new();
    let batch = if scope.is_some() {
        VECTOR_BATCH
    } else {
        limit * 4
    };
    for window in scored.chunks(batch.max(1)) {
        let ids: Vec<String> = window.iter().map(|(_, id)| id.clone()).collect();
        let mut rows = chunk_rows(pool, &ids).await?;
        for (score, chunk_id) in window {
            let Some(row) = rows.remove(chunk_id) else {
                continue;
            };
            if let Some(scope) = scope {
                if !scope.contains(&row.folder_id) {
                    continue;
                }
            }
            hits.push(SearchHit {
                score: *score,
                ..row
            });
            if hits.len() >= limit {
                return Ok(hits);
            }
        }
        if scope.is_none() {
            break;
        }
    }
    Ok(hits)
}

/// How many vector candidates a scoped search looks up per query.
const VECTOR_BATCH: usize = 256;

/// The first `limit` passages of one note or source, in reading order (page
/// first: a vision-read page's chunks carry their own ordinal scheme).
pub async fn chunks_of_item(
    pool: &SqlitePool,
    item_id: &str,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let ids = sqlx::query_scalar::<_, String>(
        "SELECT id FROM chunks WHERE note_id = ?1 OR source_id = ?1
         ORDER BY COALESCE(page, 0), ordinal LIMIT ?2",
    )
    .bind(item_id)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut rows = chunk_rows(pool, &ids).await?;
    Ok(ids.iter().filter_map(|id| rows.remove(id)).collect())
}

type ChunkRow = (
    String,
    Option<String>,
    Option<String>,
    String,
    Option<i64>,
    String,
    String,
    String,
);

/// The rows for a set of chunk ids, in one query. Chunks of a vault note are
/// never returned (they should not exist; this is the read-time backstop).
pub(crate) async fn chunk_rows(
    pool: &SqlitePool,
    chunk_ids: &[String],
) -> Result<std::collections::HashMap<String, SearchHit>, String> {
    let mut out = std::collections::HashMap::with_capacity(chunk_ids.len());
    for part in chunk_ids.chunks(500) {
        if part.is_empty() {
            continue;
        }
        let marks = vec!["?"; part.len()].join(", ");
        let sql = format!(
            "SELECT c.id, c.note_id, c.source_id, c.text, c.page, c.read_by,
                    COALESCE(n.title, s.title, ''), COALESCE(n.folder_id, s.folder_id, '')
             FROM chunks c
             LEFT JOIN notes n ON n.id = c.note_id
             LEFT JOIN sources s ON s.id = c.source_id
             WHERE c.id IN ({marks}) AND (n.id IS NULL OR n.folder_id <> '{}')",
            super::VAULT
        );
        let mut query = sqlx::query_as::<_, ChunkRow>(&sql);
        for id in part {
            query = query.bind(id);
        }
        let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
        for (chunk_id, note_id, source_id, text, page, read_by, title, folder_id) in rows {
            out.insert(
                chunk_id.clone(),
                SearchHit {
                    chunk_id,
                    note_id,
                    source_id,
                    title,
                    folder_id,
                    text,
                    page,
                    read_by,
                    score: 0.0,
                    genre_id: None,
                    genre_name: None,
                    subjects: Vec::new(),
                },
            );
        }
    }
    Ok(out)
}

/// Reciprocal rank fusion over the two ranked lists (k = 60). A chunk found
/// by both ranks above either alone.
pub fn fuse(
    keyword_hits: Vec<SearchHit>,
    vector_hits: Vec<SearchHit>,
    limit: usize,
) -> Vec<SearchHit> {
    const K: f32 = 60.0;
    let mut scores: std::collections::HashMap<String, f32> = std::collections::HashMap::new();
    let mut by_id: std::collections::HashMap<String, SearchHit> = std::collections::HashMap::new();
    for (rank, hit) in keyword_hits.into_iter().enumerate() {
        *scores.entry(hit.chunk_id.clone()).or_insert(0.0) += 1.0 / (K + rank as f32 + 1.0);
        by_id.entry(hit.chunk_id.clone()).or_insert(hit);
    }
    for (rank, hit) in vector_hits.into_iter().enumerate() {
        *scores.entry(hit.chunk_id.clone()).or_insert(0.0) += 1.0 / (K + rank as f32 + 1.0);
        by_id.entry(hit.chunk_id.clone()).or_insert(hit);
    }
    let mut fused: Vec<SearchHit> = by_id
        .into_values()
        .map(|mut hit| {
            hit.score = scores.get(&hit.chunk_id).copied().unwrap_or(0.0);
            hit
        })
        .collect();
    fused.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    fused.truncate(limit);
    fused
}

/// Attach genre and subject metadata onto hits and apply optional Genre /
/// ancestor-aware Schema.org type / Subject filters.
pub async fn enrich_and_filter_hits(
    pool: &SqlitePool,
    hits: Vec<SearchHit>,
    filters: Option<&SearchFilters>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let descendants: Option<Vec<&'static str>> = filters
        .and_then(|f| f.schema_type.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(bacon_taxonomy::descendants);
    let want_genre = filters
        .and_then(|f| f.genre_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let want_subjects: Vec<&str> = filters
        .map(|f| {
            f.subject_ids
                .iter()
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();

    let mut out = Vec::with_capacity(hits.len().min(limit));
    for mut hit in hits {
        let (item_kind, item_id) = match (&hit.note_id, &hit.source_id) {
            (Some(nid), _) => ("note", nid.as_str()),
            (_, Some(sid)) => ("source", sid.as_str()),
            _ => continue,
        };

        let tax = super::taxonomy::get_item_taxonomy(pool, item_kind, item_id).await?;
        let cls = tax.classification;
        if let Some(gid) = want_genre {
            if cls.as_ref().map_or(true, |c| c.genre_id != gid) {
                continue;
            }
        }
        if let Some(ref desc) = descendants {
            let matches_schema = cls.as_ref().is_some_and(|c| {
                desc.iter().any(|t| {
                    t.eq_ignore_ascii_case(&c.schema_type)
                        || c.main_entity_type
                            .as_deref()
                            .is_some_and(|me| t.eq_ignore_ascii_case(me))
                })
            });
            if !matches_schema {
                continue;
            }
        }
        if !want_subjects.is_empty() {
            let has_all = want_subjects.iter().all(|sid| {
                tax.subjects
                    .iter()
                    .any(|s| s.subject_id == *sid || s.name.eq_ignore_ascii_case(sid))
            });
            if !has_all {
                continue;
            }
        }

        if let Some(c) = cls {
            hit.genre_id = Some(c.genre_id);
            hit.genre_name = Some(c.genre_name);
        }
        hit.subjects = tax.subjects.into_iter().map(|s| s.name).collect();
        out.push(hit);
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{chunks, folders, notes, test_pool};

    fn hit(id: &str) -> SearchHit {
        SearchHit {
            chunk_id: id.to_string(),
            note_id: None,
            source_id: None,
            title: String::new(),
            folder_id: String::new(),
            text: String::new(),
            page: None,
            read_by: "text".to_string(),
            score: 0.0,
            genre_id: None,
            genre_name: None,
            subjects: Vec::new(),
        }
    }

    #[test]
    fn fusion_rewards_chunks_found_by_both() {
        let kw = vec![hit("a"), hit("b")];
        let vec = vec![hit("b"), hit("c")];
        let fused = fuse(kw, vec, 10);
        assert_eq!(fused[0].chunk_id, "b");
        assert_eq!(fused.len(), 3);
    }

    #[test]
    fn query_sanitization_neutralizes_fts_syntax() {
        assert_eq!(sanitize_query("fox OR dog"), "\"fox\" \"OR\" \"dog\"");
        assert_eq!(sanitize_query("a\"b"), "\"ab\"");
        assert_eq!(sanitize_query("  "), "");
    }

    #[tokio::test]
    async fn keyword_search_respects_folder_scope() {
        let pool = test_pool().await;
        let a = folders::create_folder(&pool, "A", None).await.unwrap();
        let b = folders::create_folder(&pool, "B", None).await.unwrap();
        let na = notes::create_note(&pool, Some(&a.id), "in a")
            .await
            .unwrap();
        let nb = notes::create_note(&pool, Some(&b.id), "in b")
            .await
            .unwrap();
        notes::update(&pool, &na.id, None, Some("zebra crossing"))
            .await
            .unwrap();
        notes::update(&pool, &nb.id, None, Some("zebra crossing"))
            .await
            .unwrap();
        chunks::reindex_note(&pool, &na.id).await.unwrap();
        chunks::reindex_note(&pool, &nb.id).await.unwrap();

        let all = keyword(&pool, "zebra", None, 10).await.unwrap();
        assert_eq!(all.len(), 2);
        let scoped = keyword(&pool, "zebra", Some(std::slice::from_ref(&a.id)), 10)
            .await
            .unwrap();
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].note_id.as_deref(), Some(na.id.as_str()));
    }

    #[test]
    fn natural_queries_drop_filler_words_and_or_the_rest() {
        assert_eq!(
            natural_query("What did we decide about the Budget meeting?"),
            "\"decide\" OR \"budget\" OR \"meeting\""
        );
        assert_eq!(natural_query("budget budget"), "\"budget\"");
        assert_eq!(natural_query("what is the"), "");
        // FTS syntax characters never survive into the query.
        assert_eq!(
            natural_query("fox\" NEAR(dog)"),
            "\"fox\" OR \"near\" OR \"dog\""
        );
    }

    #[tokio::test]
    async fn a_question_finds_passages_that_match_only_some_of_its_words() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Meeting notes")
            .await
            .unwrap();
        notes::update(
            &pool,
            &note.id,
            None,
            Some("We decided to move the budget review to Friday."),
        )
        .await
        .unwrap();
        chunks::reindex_note(&pool, &note.id).await.unwrap();

        // The strict AND search returns nothing for the whole question…
        let strict = run_keyword(
            &pool,
            &sanitize_query("what did we decide about the budget reviews"),
            None,
            10,
        )
        .await
        .unwrap();
        assert!(strict.is_empty());
        // …the question path finds it (and stems "reviews" to "review").
        let hits = keyword_any(
            &pool,
            "what did we decide about the budget reviews",
            None,
            10,
        )
        .await
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].note_id.as_deref(), Some(note.id.as_str()));
        // The plain search falls back to the loose form instead of coming back empty.
        let fallback = keyword(
            &pool,
            "what did we decide about the budget reviews",
            None,
            10,
        )
        .await
        .unwrap();
        assert_eq!(fallback.len(), 1);
    }

    #[tokio::test]
    async fn subtree_includes_descendants() {
        let pool = test_pool().await;
        let root = folders::create_folder(&pool, "Root", None).await.unwrap();
        let child = folders::create_folder(&pool, "Child", Some(&root.id))
            .await
            .unwrap();
        let grand = folders::create_folder(&pool, "Grand", Some(&child.id))
            .await
            .unwrap();
        let other = folders::create_folder(&pool, "Other", None).await.unwrap();
        let subtree = folder_subtree(&pool, &root.id).await.unwrap();
        assert!(subtree.contains(&root.id));
        assert!(subtree.contains(&child.id));
        assert!(subtree.contains(&grand.id));
        assert!(!subtree.contains(&other.id));
    }

    #[tokio::test]
    async fn vector_search_ranks_by_cosine() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let para_a = "alpha ".repeat(200);
        let para_b = "beta ".repeat(200);
        notes::update(
            &pool,
            &note.id,
            None,
            Some(&format!("{para_a}\n\n{para_b}")),
        )
        .await
        .unwrap();
        chunks::reindex_note(&pool, &note.id).await.unwrap();
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM chunks ORDER BY ordinal")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(ids.len(), 2);
        vectors::store_batch(&pool, &ids, &[vec![1.0, 0.0], vec![0.0, 1.0]], "m", 2)
            .await
            .unwrap();
        let hits = vector(&pool, &[0.9, 0.1], "m", None, 10).await.unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].chunk_id, ids[0]);
    }
}
