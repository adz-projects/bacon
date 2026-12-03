//! Sources: imported documents indexed alongside notes. The original file
//! is kept under Bacon's data dir (the read-only tool scope); the converted
//! text lives in `source_pages`, and the chunks are cut from it.
//! `fingerprint` detects a changed file on re-import.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub id: String,
    pub folder_id: String,
    pub kind: String,
    pub title: String,
    pub origin: String,
    pub fingerprint: String,
    pub imported_at: String,
}

type Row = (String, String, String, String, String, String, String);

fn from_row(r: Row) -> Source {
    Source {
        id: r.0,
        folder_id: r.1,
        kind: r.2,
        title: r.3,
        origin: r.4,
        fingerprint: r.5,
        imported_at: r.6,
    }
}

const SELECT: &str =
    "SELECT id, folder_id, kind, title, origin, fingerprint, imported_at FROM sources";

pub async fn create(
    pool: &SqlitePool,
    folder_id: &str,
    kind: &str,
    title: &str,
    origin: &str,
    fingerprint: &str,
) -> Result<Source, String> {
    super::refuse_vault(Some(folder_id))?;
    let source = Source {
        id: new_id("src"),
        folder_id: folder_id.to_string(),
        kind: kind.to_string(),
        title: title.to_string(),
        origin: origin.to_string(),
        fingerprint: fingerprint.to_string(),
        imported_at: now(),
    };
    sqlx::query(
        "INSERT INTO sources (id, folder_id, kind, title, origin, fingerprint, imported_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&source.id)
    .bind(&source.folder_id)
    .bind(&source.kind)
    .bind(&source.title)
    .bind(&source.origin)
    .bind(&source.fingerprint)
    .bind(&source.imported_at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(source)
}

pub async fn list(pool: &SqlitePool, folder_id: Option<&str>) -> Result<Vec<Source>, String> {
    let sql = match folder_id {
        Some(_) => format!("{SELECT} WHERE folder_id = ? ORDER BY imported_at DESC"),
        None => format!("{SELECT} ORDER BY imported_at DESC"),
    };
    let mut query = sqlx::query_as::<_, Row>(&sql);
    if let Some(id) = folder_id {
        query = query.bind(id);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(from_row).collect())
}

/// The sources carrying a tag, newest first.
pub async fn list_by_tag(pool: &SqlitePool, tag_id: &str) -> Result<Vec<Source>, String> {
    let rows = sqlx::query_as::<_, Row>(&format!(
        "{SELECT} WHERE id IN (SELECT source_id FROM source_tags WHERE tag_id = ?)
         ORDER BY imported_at DESC"
    ))
    .bind(tag_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(from_row).collect())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Source, String> {
    let row = sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    row.map(from_row)
        .ok_or_else(|| "That source does not exist".to_string())
}

pub async fn in_vault(pool: &SqlitePool, id: &str) -> Result<bool, String> {
    let folder: Option<String> = sqlx::query_scalar("SELECT folder_id FROM sources WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(folder.as_deref() == Some(super::VAULT))
}

/// A source with the same origin and fingerprint already exists.
pub async fn find_by_origin(
    pool: &SqlitePool,
    origin: &str,
    fingerprint: &str,
) -> Result<Option<Source>, String> {
    let row = sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE origin = ? AND fingerprint = ?"))
        .bind(origin)
        .bind(fingerprint)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(row.map(from_row))
}

/// Any source with this origin, regardless of fingerprint (re-import of a
/// changed file replaces it).
pub async fn find_by_origin_path(
    pool: &SqlitePool,
    origin: &str,
) -> Result<Option<Source>, String> {
    let row = sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE origin = ?"))
        .bind(origin)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(row.map(from_row))
}

/// Re-home a source in another folder. The extracted text, chunks and kept
/// original are folder-independent, so only the row changes.
pub async fn move_to_folder(
    pool: &SqlitePool,
    id: &str,
    folder_id: &str,
) -> Result<Source, String> {
    super::refuse_vault(Some(folder_id))?;
    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM folders WHERE id = ?")
        .bind(folder_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Err("That folder does not exist".to_string());
    }
    let result = sqlx::query("UPDATE sources SET folder_id = ? WHERE id = ?")
        .bind(folder_id)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    if result.rows_affected() == 0 {
        return Err("That source does not exist".to_string());
    }
    get(pool, id).await
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM item_classifications WHERE item_kind = 'source' AND item_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM item_subjects WHERE item_kind = 'source' AND item_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM pending_tasks WHERE target_id IN (?, ?)")
        .bind(id)
        .bind(format!("source:{id}"))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM sources WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Record imported metadata hints (JSON-LD / OpenGraph / DOI / file kind).
pub async fn set_imported_meta(
    pool: &SqlitePool,
    id: &str,
    meta_json: Option<&str>,
) -> Result<(), String> {
    sqlx::query("UPDATE sources SET imported_meta_json = ? WHERE id = ?")
        .bind(meta_json)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn get_imported_meta(pool: &SqlitePool, id: &str) -> Result<Option<String>, String> {
    sqlx::query_scalar::<_, Option<String>>("SELECT imported_meta_json FROM sources WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())
        .map(|opt| opt.flatten())
}

/// Make an imported source an ordinary, editable note, in the same place: the
/// same folder and title, its extracted text as the body. The source (and its
/// chunks) go in the same transaction, so the text is never in the library
/// twice. A source waiting in General stays default-placed as a note. Returns the
/// new note's id; the caller indexes it and removes the kept original.
pub async fn convert_to_note(pool: &SqlitePool, id: &str) -> Result<String, String> {
    let source = get(pool, id).await?;
    let mut body = text(pool, id).await?;
    // The user's notes on the source come along, after the text.
    if let Some(notes) =
        super::source_notes::as_markdown(&super::source_notes::list(pool, id).await?)
    {
        body = format!("{}\n\n{notes}", body.trim_end());
    }
    let note_id = super::new_id("note");
    let stamp = super::now();
    let placed_by = if source.folder_id == super::GENERAL {
        "default"
    } else {
        "user"
    };
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO notes (id, folder_id, title, body_md, created_at, updated_at, placed_by, created_by, encrypted)
         VALUES (?, ?, ?, ?, ?, ?, ?, 'user', 0)",
    )
    .bind(&note_id)
    .bind(&source.folder_id)
    .bind(&source.title)
    .bind(&body)
    .bind(&stamp)
    .bind(&stamp)
    .bind(placed_by)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    // The source's tags, classification, and subjects stay with the text.
    sqlx::query(
        "INSERT INTO note_tags (note_id, tag_id, added_by)
         SELECT ?, tag_id, added_by FROM source_tags WHERE source_id = ?",
    )
    .bind(&note_id)
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE item_classifications SET item_kind = 'note', item_id = ?
         WHERE item_kind = 'source' AND item_id = ?",
    )
    .bind(&note_id)
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE item_subjects SET item_kind = 'note', item_id = ?
         WHERE item_kind = 'source' AND item_id = ?",
    )
    .bind(&note_id)
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM chunks WHERE source_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM sources WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    // The text as imported is the note's first version, so the edits that
    // follow can always be compared with (or rolled back to) the original.
    super::versions::snapshot_if_changed(pool, &note_id, "edit").await?;
    Ok(note_id)
}

/// Record which converter produced a source's stored text.
pub async fn set_extractor(pool: &SqlitePool, id: &str, extractor: &str) -> Result<(), String> {
    sqlx::query("UPDATE sources SET extractor = ? WHERE id = ?")
        .bind(extractor)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Sources whose text came from an older converter (or none recorded).
pub async fn stale_extractions(pool: &SqlitePool, current: &str) -> Result<Vec<Source>, String> {
    sqlx::query_as::<_, Row>(&format!(
        "{SELECT} WHERE extractor IS NULL OR extractor != ? ORDER BY imported_at"
    ))
    .bind(current)
    .fetch_all(pool)
    .await
    .map(|rows| rows.into_iter().map(from_row).collect())
    .map_err(|e| e.to_string())
}

/// Pages already read with vision, by page number (from the stored pages, or
/// a legacy source's chunks), so converting a source again keeps them.
pub async fn vision_pages(pool: &SqlitePool, id: &str) -> Result<Vec<(i64, String)>, String> {
    let stored = sqlx::query_as::<_, (i64, String)>(
        "SELECT page, text FROM source_pages
         WHERE source_id = ? AND read_by = 'vision' AND page IS NOT NULL ORDER BY page",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    if !stored.is_empty() {
        return Ok(stored);
    }
    let chunks = sqlx::query_as::<_, (i64, String)>(
        "SELECT page, text FROM chunks
         WHERE source_id = ? AND read_by = 'vision' AND page IS NOT NULL ORDER BY page, ordinal",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out: Vec<(i64, String)> = Vec::new();
    for (page, text) in chunks {
        match out.last_mut() {
            Some((p, t)) if *p == page => {
                t.push_str("\n\n");
                t.push_str(&text);
            }
            _ => out.push((page, text)),
        }
    }
    Ok(out)
}

/// The stored pages of a source, in order: `(page, text, read_by)`.
pub async fn pages(
    pool: &SqlitePool,
    id: &str,
) -> Result<Vec<(Option<i64>, String, String)>, String> {
    sqlx::query_as::<_, (Option<i64>, String, String)>(
        "SELECT page, text, read_by FROM source_pages WHERE source_id = ? ORDER BY seq",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// What a page of this kind of source is called in its marker line.
pub fn page_label(kind: &str) -> &'static str {
    match kind {
        "slides" => "Slide",
        _ => "Page",
    }
}

/// The marker line that opens a page in a source's text.
pub fn page_marker(kind: &str, page: i64) -> String {
    format!("--- {} {page} ---", page_label(kind))
}

/// The marker, naming the printed page number when it differs.
fn page_marker_labelled(kind: &str, page: i64, label: Option<&str>) -> String {
    match label {
        Some(l) if l != page.to_string() => {
            format!("--- {} {page} \u{b7} p. {l} ---", page_label(kind))
        }
        _ => page_marker(kind, page),
    }
}

/// The printed page numbers of the given `(source, page)` pairs.
pub async fn printed_pages(
    pool: &SqlitePool,
    pairs: &[(String, i64)],
) -> Result<std::collections::HashMap<(String, i64), String>, String> {
    let mut out = std::collections::HashMap::new();
    for (source, page) in pairs {
        if out.contains_key(&(source.clone(), *page)) {
            continue;
        }
        let label: Option<Option<String>> =
            sqlx::query_scalar("SELECT label FROM source_pages WHERE source_id = ? AND page = ?")
                .bind(source)
                .bind(page)
                .fetch_optional(pool)
                .await
                .map_err(|e| e.to_string())?;
        if let Some(Some(l)) = label {
            out.insert((source.clone(), *page), l);
        }
    }
    Ok(out)
}

/// A source's text as the viewer shows it: its stored pages in order, each
/// paginated page opened by its marker line. Sources imported before pages
/// were stored are rebuilt from their chunks.
pub async fn text(pool: &SqlitePool, id: &str) -> Result<String, String> {
    let kind: String = sqlx::query_scalar("SELECT kind FROM sources WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let pages = sqlx::query_as::<_, (Option<i64>, String, Option<String>)>(
        "SELECT page, text, label FROM source_pages WHERE source_id = ? ORDER BY seq",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    if !pages.is_empty() {
        let parts: Vec<String> = pages
            .into_iter()
            .map(|(page, text, label)| match page {
                Some(p) if text.trim().is_empty() => {
                    page_marker_labelled(&kind, p, label.as_deref())
                }
                Some(p) => format!(
                    "{}\n\n{}",
                    page_marker_labelled(&kind, p, label.as_deref()),
                    text.trim_end()
                ),
                None => text.trim_end().to_string(),
            })
            .filter(|t| !t.is_empty())
            .collect();
        return Ok(parts.join("\n\n"));
    }
    legacy_text(pool, id, &kind).await
}

async fn legacy_text(pool: &SqlitePool, id: &str, kind: &str) -> Result<String, String> {
    let rows = sqlx::query_as::<_, (Option<i64>, String)>(
        "SELECT page, text FROM chunks WHERE source_id = ? ORDER BY COALESCE(page, 0), ordinal",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut out = String::new();
    let mut last_page: Option<i64> = None;
    for (page, text) in rows {
        let mut text = text.as_str();
        if let Some(p) = page {
            if page != last_page {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                out.push_str(&page_marker(kind, p));
                out.push('\n');
                last_page = page;
            }
            // Old PDF chunks carried their own page line as well.
            if let Some(rest) = text.strip_prefix(&format!("--- Page {p} ---")) {
                text = rest.trim_start_matches(['\r', '\n']);
            }
        } else if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(text);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{chunks, folders, test_pool};

    #[tokio::test]
    async fn sources_crud_and_cascade() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "F", None).await.unwrap();
        let source = create(&pool, &folder.id, "pdf", "Paper", "/tmp/paper.pdf", "fp1")
            .await
            .unwrap();
        assert_eq!(list(&pool, Some(&folder.id)).await.unwrap().len(), 1);
        assert!(find_by_origin(&pool, "/tmp/paper.pdf", "fp1")
            .await
            .unwrap()
            .is_some());
        assert!(find_by_origin(&pool, "/tmp/paper.pdf", "fp2")
            .await
            .unwrap()
            .is_none());

        chunks::reindex_source(
            &pool,
            &source.id,
            &[
                (Some(1), "page one text".to_string()),
                (Some(2), "page two text".to_string()),
            ],
        )
        .await
        .unwrap();
        let text = text(&pool, &source.id).await.unwrap();
        assert!(text.contains("--- Page 1 ---"));
        assert!(text.contains("--- Page 2 ---"));

        let other = folders::create_folder(&pool, "G", None).await.unwrap();
        let moved = move_to_folder(&pool, &source.id, &other.id).await.unwrap();
        assert_eq!(moved.folder_id, other.id);
        assert!(list(&pool, Some(&folder.id)).await.unwrap().is_empty());
        assert!(move_to_folder(&pool, &source.id, "nope").await.is_err());
        assert!(move_to_folder(&pool, "nope", &other.id).await.is_err());

        delete(&pool, &source.id).await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM chunks WHERE source_id = ?")
            .bind(&source.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn a_source_becomes_an_editable_note_in_its_place() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "F", None).await.unwrap();
        let source = create(&pool, &folder.id, "pdf", "Paper", "/tmp/paper.pdf", "fp1")
            .await
            .unwrap();
        chunks::reindex_source(
            &pool,
            &source.id,
            &[
                (Some(1), "page one".to_string()),
                (Some(2), "page two".to_string()),
            ],
        )
        .await
        .unwrap();
        let note_id = convert_to_note(&pool, &source.id).await.unwrap();
        let note = crate::db::notes::get(&pool, &note_id).await.unwrap();
        assert_eq!(note.folder_id, folder.id);
        assert_eq!(note.title, "Paper");
        assert_eq!(note.placed_by, "user");
        assert!(note.body_md.contains("page one") && note.body_md.contains("page two"));
        assert!(get(&pool, &source.id).await.is_err());
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM chunks WHERE source_id = ?")
            .bind(&source.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
        // The imported text is kept as the first version.
        assert_eq!(
            crate::db::versions::list(&pool, &note_id)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn a_source_in_general_stays_default_placed_as_a_note() {
        let pool = test_pool().await;
        let source = create(
            &pool,
            crate::db::GENERAL,
            "html",
            "Page",
            "/tmp/p.html",
            "fp",
        )
        .await
        .unwrap();
        let note_id = convert_to_note(&pool, &source.id).await.unwrap();
        let note = crate::db::notes::get(&pool, &note_id).await.unwrap();
        assert_eq!(note.placed_by, "default");
    }

    #[tokio::test]
    async fn notes_on_a_source_come_along_when_it_becomes_editable() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "F", None).await.unwrap();
        let source = create(&pool, &folder.id, "html", "Page", "/tmp/p.html", "fp")
            .await
            .unwrap();
        chunks::reindex_source(&pool, &source.id, &[(None, "alpha beta".to_string())])
            .await
            .unwrap();
        crate::db::source_notes::add(&pool, &source.id, 6, 10, "beta", "worth checking")
            .await
            .unwrap();
        let note_id = convert_to_note(&pool, &source.id).await.unwrap();
        let note = crate::db::notes::get(&pool, &note_id).await.unwrap();
        assert!(note.body_md.starts_with("alpha beta"));
        assert!(note.body_md.contains("> beta\n\nworth checking"));
    }

    #[tokio::test]
    async fn a_tagged_source_is_listed_by_tag_and_its_note_keeps_the_tags() {
        let pool = test_pool().await;
        let source = create(
            &pool,
            crate::db::GENERAL,
            "html",
            "Page",
            "/tmp/p.html",
            "fp",
        )
        .await
        .unwrap();
        let tag = crate::db::tags::create_tag(&pool, "reading").await.unwrap();
        let target = crate::db::tags::TagTarget {
            kind: crate::db::tags::TargetKind::Source,
            id: source.id.clone(),
        };
        crate::db::tags::edit_targets(&pool, &[target], std::slice::from_ref(&tag.id), &[])
            .await
            .unwrap();
        let listed = list_by_tag(&pool, &tag.id).await.unwrap();
        assert_eq!(listed.len(), 1);
        let note_id = convert_to_note(&pool, &source.id).await.unwrap();
        let tags = crate::db::tags::for_note(&pool, &note_id).await.unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].id, tag.id);
        assert_eq!(crate::db::tags::list(&pool).await.unwrap().len(), 1);
    }
}
