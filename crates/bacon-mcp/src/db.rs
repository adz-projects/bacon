//! Direct access to `bacon.db` (spec phase 10: a stdio executable that opens
//! the database directly). Read tools are read-only; write tools only create
//! or append — they never overwrite, move or delete. The database runs in WAL
//! with a busy timeout so this second process coexists with the running app.

use std::path::PathBuf;

use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

pub const GENERAL: &str = "general";
/// The vault: notes and sources no model may read. This server hands text to
/// a model, so it behaves as though the vault were not there — it never lists
/// it, searches it, reads from it, or writes to it, however ids come by.
pub const VAULT: &str = "vault";

/// `%APPDATA%/Bacon/bacon.db` on Windows; the app-private config dir elsewhere.
pub fn db_path() -> Result<PathBuf, String> {
    let base = dirs::config_dir().ok_or("no config directory available")?;
    Ok(base.join("Bacon").join("bacon.db"))
}

pub async fn open() -> Result<SqlitePool, String> {
    open_at(&db_path()?).await
}

pub async fn open_at(path: &std::path::Path) -> Result<SqlitePool, String> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(std::time::Duration::from_secs(5))
        .foreign_keys(true);
    SqlitePoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .map_err(|e| format!("could not open bacon.db: {e}"))
}

fn new_id(prefix: &str) -> String {
    use rand::Rng;
    let n: u64 = rand::thread_rng().gen();
    format!("{prefix}_{n:016x}")
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub chunk_id: String,
    pub note_id: Option<String>,
    pub source_id: Option<String>,
    pub title: String,
    pub text: String,
    pub page: Option<i64>,
    pub read_by: String,
    pub score: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<String>,
}

/// Words that say nothing about what is being looked for.
const COMMON: &[&str] = &[
    "a", "about", "an", "and", "any", "are", "as", "at", "be", "by", "did", "do", "does", "for",
    "from", "has", "have", "how", "i", "in", "is", "it", "me", "my", "of", "on", "or", "that",
    "the", "their", "this", "to", "was", "were", "what", "when", "where", "which", "who", "why",
    "with", "you", "your",
];

/// A folder and everything below it, as the JSON list the searches take. The
/// vault is no folder here, and neither is an id nothing has: a search that
/// asked for one folder must not quietly cover them all.
pub async fn folder_scope(pool: &SqlitePool, folder_id: &str) -> Result<String, String> {
    let ids: Vec<String> = sqlx::query_scalar(
        "WITH RECURSIVE subtree AS (
             SELECT id FROM folders WHERE id = ?1 AND id <> ?2
             UNION
             SELECT f.id FROM folders f JOIN subtree s ON f.parent_id = s.id WHERE f.id <> ?2
         )
         SELECT id FROM subtree",
    )
    .bind(folder_id)
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    if ids.is_empty() {
        return Err("folder not found".to_string());
    }
    serde_json::to_string(&ids).map_err(|e| e.to_string())
}

/// FTS5 keyword search over notes and sources, best first. Passages with
/// every word come first; when they do not fill `limit`, those with any of
/// its telling words follow. A model asks in phrases, and few passages hold
/// all of one. `scope` holds the search to some folders (`folder_scope`).
pub async fn search_keyword(
    pool: &SqlitePool,
    query: &str,
    scope: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    // Quoted tokens only, so user input cannot inject match syntax.
    let quoted = |words: Vec<&str>, join: &str| {
        words
            .into_iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(join)
    };
    let words: Vec<&str> = query
        .split(|c: char| c.is_whitespace() || c == '"')
        .filter(|w| !w.is_empty())
        .collect();
    let mut hits = match_keyword(pool, &quoted(words.clone(), " "), scope, limit).await?;
    let telling: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| w.chars().count() > 1 && !COMMON.contains(&w.to_lowercase().as_str()))
        .collect();
    if hits.len() < limit && words.len() > 1 && !telling.is_empty() {
        for hit in match_keyword(pool, &quoted(telling, " OR "), scope, limit).await? {
            if hits.len() == limit {
                break;
            }
            if !hits.iter().any(|h| h.chunk_id == hit.chunk_id) {
                hits.push(hit);
            }
        }
    }
    Ok(hits)
}

async fn match_keyword(
    pool: &SqlitePool,
    match_query: &str,
    scope: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    if match_query.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as::<_, (String, Option<String>, Option<String>, String, String, Option<i64>, String, f64)>(
        "SELECT c.id, c.note_id, c.source_id, COALESCE(n.title, s.title, ''), c.text, c.page, c.read_by, bm25(chunks_fts)
         FROM chunks_fts
         JOIN chunks c ON c.rowid = chunks_fts.rowid
         LEFT JOIN notes n ON n.id = c.note_id
         LEFT JOIN sources s ON s.id = c.source_id
         WHERE chunks_fts MATCH ?1
           AND COALESCE(n.folder_id, s.folder_id, '') <> ?2
           AND (?3 IS NULL
                OR COALESCE(n.folder_id, s.folder_id, '') IN (SELECT value FROM json_each(?3)))
         ORDER BY bm25(chunks_fts)
         LIMIT ?4",
    )
    .bind(match_query)
    .bind(VAULT)
    .bind(scope)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("search failed: {e}"))?;
    Ok(rows
        .into_iter()
        .map(|r| SearchHit {
            chunk_id: r.0,
            note_id: r.1,
            source_id: r.2,
            title: r.3,
            text: r.4,
            page: r.5,
            read_by: r.6,
            score: r.7,
            genre: None,
            schema_type: None,
            subjects: Vec::new(),
        })
        .collect())
}

async fn item_classification(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
) -> Result<Option<(String, String, Option<String>)>, String> {
    sqlx::query_as::<_, (String, String, Option<String>)>(
        "SELECT genre_id, schema_type, main_entity_type
         FROM item_classifications WHERE item_kind = ? AND item_id = ?",
    )
    .bind(kind)
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())
}

async fn item_subjects(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
) -> Result<Vec<(String, String)>, String> {
    sqlx::query_as::<_, (String, String)>(
        "SELECT s.id, s.name
         FROM item_subjects isub
         JOIN subjects s ON s.id = isub.subject_id
         WHERE isub.item_kind = ? AND isub.item_id = ?
         ORDER BY isub.is_primary DESC, isub.assigned_at ASC, s.name COLLATE NOCASE",
    )
    .bind(kind)
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

fn genre_label(id: &str) -> String {
    bacon_taxonomy::find_genre(id)
        .map(|g| g.name.to_string())
        .unwrap_or_else(|| id.to_string())
}

/// Attach genre, schema type, and subjects onto search hits and apply optional
/// `genre`, ancestor-aware `schema_type`, and `subject` filters.
pub async fn enrich_and_filter_hits(
    pool: &SqlitePool,
    hits: Vec<SearchHit>,
    genre: Option<&str>,
    schema_type: Option<&str>,
    subject: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let want_genre = genre.map(str::trim).filter(|s| !s.is_empty());
    let schema_descendants = schema_type
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(bacon_taxonomy::descendants);
    let want_subject = subject.map(str::trim).filter(|s| !s.is_empty());
    let resolved_subject_id: Option<String> = if let Some(q) = want_subject {
        sqlx::query_scalar::<_, String>(
            "SELECT s.id FROM subjects s
             LEFT JOIN subject_aliases a ON a.subject_id = s.id
             WHERE s.id = ?1 OR s.name = ?1 COLLATE NOCASE OR a.alias = ?1 COLLATE NOCASE
             LIMIT 1",
        )
        .bind(q)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
    } else {
        None
    };

    // If a subject filter was requested and does not match any known subject/alias, no hit qualifies.
    if want_subject.is_some() && resolved_subject_id.is_none() {
        return Ok(Vec::new());
    }

    if hits.is_empty() {
        return Ok(Vec::new());
    }

    // Batch-load classifications and subjects for all unique items in `hits`.
    let mut item_ids: Vec<String> = hits
        .iter()
        .filter_map(|h| h.note_id.as_ref().or(h.source_id.as_ref()).cloned())
        .collect();
    item_ids.sort();
    item_ids.dedup();

    let mut cls_map: std::collections::HashMap<(String, String), (String, String, Option<String>)> =
        std::collections::HashMap::new();
    let mut subj_map: std::collections::HashMap<(String, String), Vec<(String, String)>> =
        std::collections::HashMap::new();

    if !item_ids.is_empty() {
        let placeholders = vec!["?"; item_ids.len()].join(", ");
        let cls_sql = format!(
            "SELECT item_kind, item_id, genre_id, schema_type, main_entity_type
             FROM item_classifications
             WHERE item_id IN ({placeholders})"
        );
        let mut q = sqlx::query_as::<_, (String, String, String, String, Option<String>)>(&cls_sql);
        for id in &item_ids {
            q = q.bind(id);
        }
        for (k, id, gid, st, me) in q.fetch_all(pool).await.map_err(|e| e.to_string())? {
            cls_map.insert((k, id), (gid, st, me));
        }

        let subj_sql = format!(
            "SELECT isub.item_kind, isub.item_id, s.id, s.name
             FROM item_subjects isub
             JOIN subjects s ON s.id = isub.subject_id
             WHERE isub.item_id IN ({placeholders})
             ORDER BY isub.is_primary DESC, isub.assigned_at ASC, s.name COLLATE NOCASE"
        );
        let mut sq = sqlx::query_as::<_, (String, String, String, String)>(&subj_sql);
        for id in &item_ids {
            sq = sq.bind(id);
        }
        for (k, id, sid, sname) in sq.fetch_all(pool).await.map_err(|e| e.to_string())? {
            subj_map.entry((k, id)).or_default().push((sid, sname));
        }
    }

    let mut out = Vec::with_capacity(hits.len().min(limit));
    for mut hit in hits {
        let (kind, id) = match (&hit.note_id, &hit.source_id) {
            (Some(nid), _) => ("note", nid.as_str()),
            (_, Some(sid)) => ("source", sid.as_str()),
            _ => continue,
        };
        let key = (kind.to_string(), id.to_string());
        let cls = cls_map.get(&key);
        let subjs = subj_map.get(&key);

        if let Some(g) = want_genre {
            let matches_genre = cls.is_some_and(|(gid, _, _)| {
                gid.eq_ignore_ascii_case(g) || genre_label(gid).eq_ignore_ascii_case(g)
            });
            if !matches_genre {
                continue;
            }
        }
        if let Some(ref desc) = schema_descendants {
            let matches_schema = cls.is_some_and(|(_, st, me)| {
                desc.iter().any(|t| {
                    t.eq_ignore_ascii_case(st)
                        || me.as_deref().is_some_and(|m| t.eq_ignore_ascii_case(m))
                })
            });
            if !matches_schema {
                continue;
            }
        }
        if let Some(ref target_sid) = resolved_subject_id {
            if !subjs.is_some_and(|v| v.iter().any(|(sid, _)| sid == target_sid)) {
                continue;
            }
        }

        if let Some((gid, st, _)) = cls {
            hit.genre = Some(genre_label(gid));
            hit.schema_type = Some(st.clone());
        }
        hit.subjects = subjs
            .map(|v| v.iter().map(|(_, name)| name.clone()).collect())
            .unwrap_or_default();
        out.push(hit);
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteView {
    pub id: String,
    pub title: String,
    pub body_md: String,
    pub folder_id: String,
    pub folder_name: String,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<String>,
    pub created_by: String,
    pub updated_at: String,
}

pub async fn read_note(pool: &SqlitePool, note_id: &str) -> Result<NoteView, String> {
    let row = sqlx::query_as::<_, (String, String, String, String, String, String, String)>(
        "SELECT n.id, n.title, n.body_md, n.folder_id, COALESCE(f.name, ''), n.created_by, n.updated_at
         FROM notes n LEFT JOIN folders f ON f.id = n.folder_id
         WHERE n.id = ? AND n.folder_id <> ?",
    )
    .bind(note_id)
    .bind(VAULT)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("note not found")?;
    let tags = sqlx::query_scalar::<_, String>(
        "SELECT t.name FROM tags t JOIN note_tags nt ON nt.tag_id = t.id WHERE nt.note_id = ? ORDER BY t.name",
    )
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let cls = item_classification(pool, "note", note_id).await?;
    let subjects = item_subjects(pool, "note", note_id)
        .await?
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    Ok(NoteView {
        id: row.0,
        title: row.1,
        body_md: row.2,
        folder_id: row.3,
        folder_name: row.4,
        tags,
        genre: cls.as_ref().map(|(gid, _, _)| genre_label(gid)),
        schema_type: cls.map(|(_, st, _)| st),
        subjects,
        created_by: row.5,
        updated_at: row.6,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct PassageView {
    pub chunk_id: String,
    pub note_id: Option<String>,
    pub source_id: Option<String>,
    pub title: String,
    pub text: String,
    pub page: Option<i64>,
    pub read_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<String>,
}

pub async fn read_passage(pool: &SqlitePool, chunk_id: &str) -> Result<PassageView, String> {
    let row = sqlx::query_as::<_, (String, Option<String>, Option<String>, String, String, Option<i64>, String)>(
        "SELECT c.id, c.note_id, c.source_id, COALESCE(n.title, s.title, ''), c.text, c.page, c.read_by
         FROM chunks c
         LEFT JOIN notes n ON n.id = c.note_id
         LEFT JOIN sources s ON s.id = c.source_id
         WHERE c.id = ? AND COALESCE(n.folder_id, s.folder_id, '') <> ?",
    )
    .bind(chunk_id)
    .bind(VAULT)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("passage not found")?;
    let (cls, subjects) = match (&row.1, &row.2) {
        (Some(nid), _) => (
            item_classification(pool, "note", nid).await?,
            item_subjects(pool, "note", nid)
                .await?
                .into_iter()
                .map(|(_, name)| name)
                .collect(),
        ),
        (_, Some(sid)) => (
            item_classification(pool, "source", sid).await?,
            item_subjects(pool, "source", sid)
                .await?
                .into_iter()
                .map(|(_, name)| name)
                .collect(),
        ),
        _ => (None, Vec::new()),
    };
    Ok(PassageView {
        chunk_id: row.0,
        note_id: row.1,
        source_id: row.2,
        title: row.3,
        text: row.4,
        page: row.5,
        read_by: row.6,
        genre: cls.as_ref().map(|(gid, _, _)| genre_label(gid)),
        schema_type: cls.map(|(_, st, _)| st),
        subjects,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderView {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub is_system: bool,
}

pub async fn list_folders(pool: &SqlitePool) -> Result<Vec<FolderView>, String> {
    let rows = sqlx::query_as::<_, (String, Option<String>, String, i64)>(
        "SELECT id, parent_id, name, is_system FROM folders WHERE id <> ?
         ORDER BY name COLLATE NOCASE",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| FolderView {
            id: r.0,
            parent_id: r.1,
            name: r.2,
            is_system: r.3 != 0,
        })
        .collect())
}

pub async fn list_tags(pool: &SqlitePool) -> Result<Vec<String>, String> {
    sqlx::query_scalar::<_, String>("SELECT name FROM tags ORDER BY name COLLATE NOCASE")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct GenreCountView {
    pub id: String,
    pub name: String,
    pub family: String,
    pub default_schema_type: String,
    pub count: i64,
}

pub async fn list_genres(pool: &SqlitePool) -> Result<Vec<GenreCountView>, String> {
    let rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT ic.genre_id, COUNT(*)
         FROM item_classifications ic
         LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
         LEFT JOIN sources s ON ic.item_kind = 'source' AND s.id = ic.item_id
         WHERE (ic.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
            OR (ic.item_kind = 'source' AND s.id IS NOT NULL AND s.folder_id <> ?)
         GROUP BY ic.genre_id",
    )
    .bind(VAULT)
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let counts: std::collections::HashMap<String, i64> = rows.into_iter().collect();
    Ok(bacon_taxonomy::GENRES
        .iter()
        .map(|g| GenreCountView {
            id: g.id.to_string(),
            name: g.name.to_string(),
            family: g.family.label().to_string(),
            default_schema_type: g.default_schema_type.to_string(),
            count: counts.get(g.id).copied().unwrap_or(0),
        })
        .collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct SubjectView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub count: i64,
}

pub async fn list_subjects(pool: &SqlitePool) -> Result<Vec<SubjectView>, String> {
    let rows = sqlx::query_as::<_, (String, String, String, i64)>(
        "SELECT s.id, s.name, s.description,
                (SELECT COUNT(*)
                 FROM item_subjects isub
                 LEFT JOIN notes n ON isub.item_kind = 'note' AND n.id = isub.item_id
                 LEFT JOIN sources src ON isub.item_kind = 'source' AND src.id = isub.item_id
                 WHERE isub.subject_id = s.id
                   AND ((isub.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
                     OR (isub.item_kind = 'source' AND src.id IS NOT NULL AND src.folder_id <> ?)))
         FROM subjects s
         ORDER BY s.updated_at DESC, s.name COLLATE NOCASE",
    )
    .bind(VAULT)
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| SubjectView {
            id: r.0,
            name: r.1,
            description: r.2,
            count: r.3,
        })
        .collect())
}

/// Create a note. Tool-created notes land in General with `created_by='tool'`
/// and `placed_by='default'`, and optionally record MCP-suggested genre and
/// up to 4 subjects (`set_by = 'model:mcp'`). Never overwrites anything.
pub async fn create_note(
    pool: &SqlitePool,
    title: &str,
    body: &str,
    suggested_genre: Option<&str>,
    suggested_subjects: &[String],
) -> Result<String, String> {
    let id = new_id("note");
    let stamp = now();
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO notes (id, folder_id, title, body_md, created_at, updated_at, placed_by, created_by)
         VALUES (?, ?, ?, ?, ?, ?, 'default', 'tool')",
    )
    .bind(&id)
    .bind(GENERAL)
    .bind(title)
    .bind(body)
    .bind(&stamp)
    .bind(&stamp)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    if let Some(raw_genre) = suggested_genre.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(genre) = bacon_taxonomy::GENRES.iter().find(|g| {
            g.id.eq_ignore_ascii_case(raw_genre) || g.name.eq_ignore_ascii_case(raw_genre)
        }) {
            let wc = format!("{title} {body}").split_whitespace().count() as i64;
            sqlx::query(
                "INSERT INTO item_classifications
                 (item_kind, item_id, genre_id, schema_type, main_entity_type, set_by, confidence,
                  reason, confirmed_at, needs_look, needs_look_reason, sorted_word_count,
                  sorted_fingerprint, updated_at)
                 VALUES ('note', ?, ?, ?, NULL, 'model:mcp', 0.7, 'Suggested via MCP when created.',
                         NULL, 0, NULL, ?, '', ?)",
            )
            .bind(&id)
            .bind(genre.id)
            .bind(genre.default_schema_type)
            .bind(wc)
            .bind(&stamp)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
    }

    let mut attached = 0usize;
    let mut seen_sids = std::collections::HashSet::new();
    for raw_sub in suggested_subjects {
        if attached >= 4 {
            break;
        }
        let clean = raw_sub.trim();
        if clean.is_empty() || bacon_taxonomy::metadata::is_genre_word(clean) {
            continue;
        }
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT s.id FROM subjects s
             LEFT JOIN subject_aliases a ON a.subject_id = s.id
             WHERE s.name = ?1 COLLATE NOCASE OR a.alias = ?1 COLLATE NOCASE
             LIMIT 1",
        )
        .bind(clean)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        let sid = match existing {
            Some(s) => s,
            None => {
                let s = new_id("subj");
                sqlx::query(
                    "INSERT INTO subjects (id, name, description, status, created_by, created_at, updated_at)
                     VALUES (?, ?, '', 'provisional', 'model', ?, ?)",
                )
                .bind(&s)
                .bind(clean)
                .bind(&stamp)
                .bind(&stamp)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                s
            }
        };
        if !seen_sids.insert(sid.clone()) {
            continue;
        }
        let is_primary = i64::from(attached == 0);
        sqlx::query(
            "INSERT INTO item_subjects
             (item_kind, item_id, subject_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at)
             VALUES ('note', ?, ?, ?, 'model:mcp', 0.7, 'Suggested via MCP when created.', NULL, ?)",
        )
        .bind(&id)
        .bind(&sid)
        .bind(is_primary)
        .bind(&stamp)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        attached += 1;
    }

    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(id)
}

/// Append to a note. A version of the current state is saved FIRST (cause
/// 'tool', version rule 1), then the text is appended. Never overwrites,
/// moves or deletes.
pub async fn append_note(pool: &SqlitePool, note_id: &str, text: &str) -> Result<(), String> {
    // Read and write in one IMMEDIATE transaction: Bacon saves the same note
    // from another process, and a read outside the transaction would let this
    // append overwrite an edit that landed in between.
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT title, body_md FROM notes WHERE id = ? AND folder_id <> ?",
    )
    .bind(note_id)
    .bind(VAULT)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("note not found")?;
    let (title, body) = row;

    sqlx::query(
        "INSERT INTO note_versions (id, note_id, title, body_md, created_at, cause)
         VALUES (?, ?, ?, ?, ?, 'tool')",
    )
    .bind(new_id("ver"))
    .bind(note_id)
    .bind(&title)
    .bind(&body)
    .bind(now())
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    let new_body = if body.trim().is_empty() {
        text.to_string()
    } else {
        format!("{body}\n\n{text}")
    };
    sqlx::query("UPDATE notes SET body_md = ?, updated_at = ? WHERE id = ?")
        .bind(&new_body)
        .bind(now())
        .bind(note_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Vectors for one model, for the engine-assisted vector search. `scope` as in
/// `search_keyword`.
pub async fn vectors_for_model(
    pool: &SqlitePool,
    model: &str,
    scope: Option<&str>,
) -> Result<Vec<(String, Vec<f32>)>, String> {
    let rows = sqlx::query_as::<_, (String, Vec<u8>)>(
        "SELECT chunk_id, vector FROM chunk_vectors WHERE model = ?1
           AND chunk_id NOT IN (
               SELECT c.id FROM chunks c
               LEFT JOIN notes n ON n.id = c.note_id
               LEFT JOIN sources s ON s.id = c.source_id
               WHERE n.folder_id = ?2 OR s.folder_id = ?2)
           AND (?3 IS NULL OR chunk_id IN (
               SELECT c.id FROM chunks c
               LEFT JOIN notes n ON n.id = c.note_id
               LEFT JOIN sources s ON s.id = c.source_id
               WHERE COALESCE(n.folder_id, s.folder_id, '')
                     IN (SELECT value FROM json_each(?3))))",
    )
    .bind(model)
    .bind(VAULT)
    .bind(scope)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, blob)| {
            let v = blob
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            (id, v)
        })
        .collect())
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_pool() -> SqlitePool {
        let options = SqliteConnectOptions::new()
            .filename(":memory:")
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE folders (id TEXT PRIMARY KEY, parent_id TEXT, name TEXT NOT NULL, is_system INTEGER NOT NULL DEFAULT 0);
             INSERT INTO folders VALUES ('general', NULL, 'General', 0);
             CREATE TABLE notes (id TEXT PRIMARY KEY, folder_id TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', body_md TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, updated_at TEXT NOT NULL, placed_by TEXT NOT NULL DEFAULT 'default', created_by TEXT NOT NULL DEFAULT 'user');
             CREATE TABLE note_versions (id TEXT PRIMARY KEY, note_id TEXT NOT NULL, title TEXT NOT NULL, body_md TEXT NOT NULL, created_at TEXT NOT NULL, cause TEXT NOT NULL);
             CREATE TABLE tags (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE);
             CREATE TABLE note_tags (note_id TEXT NOT NULL, tag_id TEXT NOT NULL, added_by TEXT NOT NULL DEFAULT 'user', PRIMARY KEY (note_id, tag_id));
             CREATE TABLE sources (id TEXT PRIMARY KEY, folder_id TEXT NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, origin TEXT NOT NULL, fingerprint TEXT NOT NULL, imported_at TEXT NOT NULL);
             CREATE TABLE chunks (id TEXT PRIMARY KEY, note_id TEXT, source_id TEXT, ordinal INTEGER NOT NULL, text TEXT NOT NULL, page INTEGER, read_by TEXT NOT NULL DEFAULT 'text');
             CREATE TABLE chunk_vectors (chunk_id TEXT NOT NULL, model TEXT NOT NULL, dims INTEGER NOT NULL, vector BLOB NOT NULL, PRIMARY KEY (chunk_id, model));
             CREATE TABLE subjects (id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'provisional', created_by TEXT NOT NULL DEFAULT 'model', created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
             CREATE TABLE subject_aliases (alias TEXT NOT NULL, subject_id TEXT NOT NULL REFERENCES subjects(id) ON DELETE CASCADE, created_at TEXT NOT NULL, PRIMARY KEY (alias COLLATE NOCASE));
             CREATE TABLE item_classifications (item_kind TEXT NOT NULL, item_id TEXT NOT NULL, genre_id TEXT NOT NULL, schema_type TEXT NOT NULL, main_entity_type TEXT, set_by TEXT NOT NULL, confidence REAL NOT NULL DEFAULT 1.0, reason TEXT NOT NULL DEFAULT '', confirmed_at TEXT, needs_look INTEGER NOT NULL DEFAULT 0, needs_look_reason TEXT, sorted_word_count INTEGER NOT NULL DEFAULT 0, sorted_fingerprint TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL, PRIMARY KEY (item_kind, item_id));
             CREATE TABLE item_subjects (item_kind TEXT NOT NULL, item_id TEXT NOT NULL, subject_id TEXT NOT NULL REFERENCES subjects(id) ON DELETE CASCADE, is_primary INTEGER NOT NULL DEFAULT 0, set_by TEXT NOT NULL, confidence REAL NOT NULL DEFAULT 1.0, reason TEXT NOT NULL DEFAULT '', confirmed_at TEXT, assigned_at TEXT NOT NULL, PRIMARY KEY (item_kind, item_id, subject_id));
             CREATE VIRTUAL TABLE chunks_fts USING fts5(text, content='chunks', content_rowid='rowid');
             CREATE TRIGGER chunks_ai AFTER INSERT ON chunks BEGIN INSERT INTO chunks_fts(rowid, text) VALUES (new.rowid, new.text); END;",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    #[tokio::test]
    async fn create_note_lands_in_general_with_suggested_taxonomy() {
        let pool = test_pool().await;
        let id = create_note(
            &pool,
            "From Kitty",
            "hello world",
            Some("research-article"),
            &["Optics".into(), "Essay".into()], // "Essay" is a genre word and must be rejected as a subject
        )
        .await
        .unwrap();
        let note = read_note(&pool, &id).await.unwrap();
        assert_eq!(note.folder_id, GENERAL);
        assert_eq!(note.created_by, "tool");
        assert_eq!(note.body_md, "hello world");
        assert_eq!(note.genre.as_deref(), Some("Research article"));
        assert_eq!(note.schema_type.as_deref(), Some("ScholarlyArticle"));
        assert_eq!(note.subjects, vec!["Optics".to_string()]);
    }

    #[tokio::test]
    async fn append_snapshots_a_tool_version_first() {
        let pool = test_pool().await;
        let id = create_note(&pool, "n", "original", None, &[])
            .await
            .unwrap();
        append_note(&pool, &id, "appended").await.unwrap();
        let note = read_note(&pool, &id).await.unwrap();
        assert_eq!(note.body_md, "original\n\nappended");
        let versions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM note_versions WHERE note_id = ? AND cause = 'tool'",
        )
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(versions, 1);
        let saved: String =
            sqlx::query_scalar("SELECT body_md FROM note_versions WHERE note_id = ?")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(saved, "original");
    }

    #[tokio::test]
    async fn keyword_search_and_schema_ancestor_filter_find_note_chunks() {
        let pool = test_pool().await;
        let id = create_note(
            &pool,
            "n",
            "",
            Some("research-article"),
            &["Quantum Optics".into()],
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO chunks (id, note_id, ordinal, text) VALUES (?, ?, 0, 'the quick brown fox')",
        )
        .bind(format!("note:{id}:0"))
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
        // A phrase finds what holds only some of its words; one that shares
        // nothing but common words finds nothing.
        for (query, found) in [
            ("what does the quick zebra do", 1),
            ("what about the zebra", 0),
            ("fox\" OR \"zebra", 1),
        ] {
            let hits = search_keyword(&pool, query, None, 10).await.unwrap();
            assert_eq!(hits.len(), found, "{query}");
        }
        let raw = search_keyword(&pool, "fox", None, 10).await.unwrap();
        // Ancestor filter "Article" matches child schema type "ScholarlyArticle"
        let hits = enrich_and_filter_hits(
            &pool,
            raw,
            None,
            Some("Article"),
            Some("Quantum Optics"),
            10,
        )
        .await
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].note_id.as_deref(), Some(id.as_str()));
        assert_eq!(hits[0].genre.as_deref(), Some("Research article"));
    }

    /// Whatever else is true of the data, nothing in the vault is reachable
    /// through this server: not by search, by note id, by passage id, by vector,
    /// in the folder/genre/subject counts, or as a place to append.
    #[tokio::test]
    async fn the_vault_is_invisible_to_every_tool() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO folders VALUES ('vault', NULL, 'Vault', 1)")
            .execute(&pool)
            .await
            .unwrap();
        let id = create_note(
            &pool,
            "Diary",
            "secret fox",
            Some("essay-or-article"),
            &["Private Topic".into()],
        )
        .await
        .unwrap();
        sqlx::query("UPDATE notes SET folder_id = 'vault' WHERE id = ?")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        // Even a chunk that should never exist stays hidden.
        let chunk = format!("note:{id}:0");
        sqlx::query(
            "INSERT INTO chunks (id, note_id, ordinal, text) VALUES (?, ?, 0, 'secret fox')",
        )
        .bind(&chunk)
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO chunk_vectors VALUES (?, 'm', 2, x'0000803f00000000')")
            .bind(&chunk)
            .execute(&pool)
            .await
            .unwrap();

        assert!(search_keyword(&pool, "fox", None, 10)
            .await
            .unwrap()
            .is_empty());
        // Nor when only some of the words match.
        assert!(search_keyword(&pool, "fox zebra", None, 10)
            .await
            .unwrap()
            .is_empty());
        assert!(read_note(&pool, &id).await.is_err());
        assert!(read_passage(&pool, &chunk).await.is_err());
        assert!(vectors_for_model(&pool, "m", None)
            .await
            .unwrap()
            .is_empty());
        assert!(append_note(&pool, &id, "more").await.is_err());
        assert!(folder_scope(&pool, VAULT).await.is_err());
        assert!(list_folders(&pool)
            .await
            .unwrap()
            .iter()
            .all(|f| f.id != VAULT));
        assert!(list_genres(&pool)
            .await
            .unwrap()
            .iter()
            .all(|g| g.count == 0));
        assert!(list_subjects(&pool)
            .await
            .unwrap()
            .iter()
            .all(|s| s.count == 0));
    }

    /// A search held to a folder covers it and what is below it, by words and
    /// by meaning, and never falls back to the whole library.
    #[tokio::test]
    async fn a_search_can_be_held_to_one_folder() {
        let pool = test_pool().await;
        for (id, parent) in [("top", None), ("sub", Some("top")), ("other", None)] {
            sqlx::query("INSERT INTO folders VALUES (?, ?, ?, 0)")
                .bind(id)
                .bind(parent)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        for folder in ["top", "sub", "other"] {
            let id = create_note(&pool, folder, "", None, &[]).await.unwrap();
            sqlx::query("UPDATE notes SET folder_id = ? WHERE id = ?")
                .bind(folder)
                .bind(&id)
                .execute(&pool)
                .await
                .unwrap();
            let chunk = format!("note:{id}:0");
            sqlx::query("INSERT INTO chunks (id, note_id, ordinal, text) VALUES (?, ?, 0, 'fox')")
                .bind(&chunk)
                .bind(&id)
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO chunk_vectors VALUES (?, 'm', 2, x'0000803f00000000')")
                .bind(&chunk)
                .execute(&pool)
                .await
                .unwrap();
        }
        for (folder, found) in [("top", 2), ("sub", 1), ("other", 1)] {
            let scope = folder_scope(&pool, folder).await.unwrap();
            let hits = search_keyword(&pool, "fox", Some(&scope), 10)
                .await
                .unwrap();
            assert_eq!(hits.len(), found, "{folder}");
            let vectors = vectors_for_model(&pool, "m", Some(&scope)).await.unwrap();
            assert_eq!(vectors.len(), found, "{folder}");
        }
        assert_eq!(
            search_keyword(&pool, "fox", None, 10).await.unwrap().len(),
            3
        );
        assert!(folder_scope(&pool, "gone").await.is_err());
    }

    #[test]
    fn cosine_ranks_identical_directions_first() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    }
}
