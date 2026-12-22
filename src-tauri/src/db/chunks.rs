//! Chunking: notes and sources are split into passages that search and
//! citations address. Chunk ids are deterministic (`{owner}:{ordinal}`) so a
//! citation resolves to a stable row across reindexing.

use sqlx::SqlitePool;

/// Target passage size in characters; blocks merge up to this, and a block
/// larger than `MAX_CHUNK` is split.
const TARGET_CHUNK: usize = 1200;
const MAX_CHUNK: usize = 2000;

/// Split text into passages. Blank-line-separated blocks merge up to the
/// target; fenced code blocks stay whole unless oversized. Markdown structure
/// is preserved inside each chunk (the model sees real markdown).
pub fn chunk_text(text: &str) -> Vec<String> {
    let blocks = split_blocks(text);
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for block in blocks {
        if block.chars().count() > MAX_CHUNK {
            if !current.trim().is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            chunks.extend(split_oversized(&block));
            continue;
        }
        if !current.is_empty() && current.chars().count() + block.chars().count() + 2 > TARGET_CHUNK
        {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(&block);
    }
    if !current.trim().is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Blank-line-separated blocks, with fenced code kept as one block.
fn split_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut in_fence = false;
    let mut fence_marker = String::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let fence = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if let Some(marker) = fence {
            if !in_fence {
                if !current.trim().is_empty() {
                    blocks.push(std::mem::take(&mut current));
                }
                in_fence = true;
                fence_marker = marker.to_string();
                current.push_str(line);
                current.push('\n');
                continue;
            } else if trimmed.starts_with(&fence_marker) {
                current.push_str(line);
                blocks.push(std::mem::take(&mut current));
                in_fence = false;
                continue;
            }
        }
        if !in_fence && line.trim().is_empty() {
            if !current.trim().is_empty() {
                blocks.push(std::mem::take(&mut current));
            }
            continue;
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(line);
    }
    if !current.trim().is_empty() {
        blocks.push(current);
    }
    blocks
}

/// Is this block a GFM pipe table (a header row, then a delimiter row)?
fn is_table(lines: &[&str]) -> bool {
    lines.len() >= 2
        && lines[0].trim_start().starts_with('|')
        && lines[1].trim().trim_matches('|').split('|').all(|c| {
            let c = c.trim().trim_matches(':');
            c.len() >= 3 && c.chars().all(|ch| ch == '-')
        })
}

/// Cut one over-long line into pieces of at most `max` characters, at a
/// space where there is one in the second half of the piece.
fn cut_line(line: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while rest.chars().count() > max {
        let hard = rest
            .char_indices()
            .nth(max)
            .map(|(i, _)| i)
            .unwrap_or(rest.len());
        let half = rest
            .char_indices()
            .nth(max / 2)
            .map(|(i, _)| i)
            .unwrap_or(0);
        let cut = rest[..hard]
            .rfind(char::is_whitespace)
            .filter(|&i| i >= half)
            .unwrap_or(hard);
        out.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// Pack lines into pieces of at most `budget` characters each.
fn pack(lines: &[&str], budget: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in lines {
        for part in cut_line(line, budget) {
            if !current.is_empty() && current.chars().count() + part.chars().count() + 1 > budget {
                out.push(std::mem::take(&mut current));
            }
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(&part);
        }
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out
}

/// Split a block larger than `MAX_CHUNK` so each piece still reads on its
/// own: a table's pieces each repeat its header rows, a fenced block's
/// pieces are each fenced, and other text breaks between lines (or, inside
/// one long line, at a space).
fn split_oversized(block: &str) -> Vec<String> {
    let lines: Vec<&str> = block.lines().collect();
    if is_table(&lines) {
        let header = format!("{}\n{}", lines[0], lines[1]);
        let budget = MAX_CHUNK
            .saturating_sub(header.chars().count() + 1)
            .max(200);
        return pack(&lines[2..], budget)
            .into_iter()
            .map(|rows| format!("{header}\n{rows}"))
            .collect();
    }
    let first = lines.first().map(|l| l.trim_start()).unwrap_or("");
    let fence = if first.starts_with("```") {
        Some("```")
    } else if first.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    };
    if let Some(marker) = fence {
        let closed = lines.len() >= 2 && lines[lines.len() - 1].trim_start().starts_with(marker);
        let open = lines[0];
        let close = if closed {
            lines[lines.len() - 1]
        } else {
            marker
        };
        let inner = &lines[1..if closed { lines.len() - 1 } else { lines.len() }];
        let budget = MAX_CHUNK
            .saturating_sub(open.chars().count() + close.chars().count() + 2)
            .max(200);
        return pack(inner, budget)
            .into_iter()
            .map(|body| format!("{open}\n{body}\n{close}"))
            .collect();
    }
    pack(&lines, MAX_CHUNK)
}

/// Bring a note's chunks up to its current body. Passages that did not change
/// keep their rows and vectors; the indexer embeds the rest afterwards.
pub async fn reindex_note(pool: &SqlitePool, note_id: &str) -> Result<usize, String> {
    // A vault note is never indexed (what is not indexed cannot be retrieved,
    // searched or sent to a model); anything left over is removed. Decided
    // from the folder alone, so a locked note needs no key to be skipped.
    let folder: Option<String> = sqlx::query_scalar("SELECT folder_id FROM notes WHERE id = ?")
        .bind(note_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    if folder.as_deref() == Some(super::VAULT) {
        sqlx::query("DELETE FROM chunks WHERE note_id = ?")
            .bind(note_id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(0);
    }
    let note = super::notes::get(pool, note_id).await?;
    let chunks = chunk_text(&note.body_md);
    replace_chunks(
        pool,
        &format!("note:{note_id}"),
        Some(note_id),
        None,
        &chunks,
        None,
    )
    .await
}

/// One page of a source's converted text (`page` is `None` for formats
/// without pages). `read_by` is `text` or `vision`.
#[derive(Debug, Clone, PartialEq)]
pub struct SourcePage {
    pub page: Option<i64>,
    pub text: String,
    pub read_by: String,
}

/// Record the page numbers printed on a source's pages (`(page, "402")`).
pub async fn set_page_labels(
    pool: &SqlitePool,
    source_id: &str,
    labels: &[(i64, String)],
) -> Result<(), String> {
    for (page, label) in labels {
        sqlx::query("UPDATE source_pages SET label = ? WHERE source_id = ? AND page = ?")
            .bind(label)
            .bind(source_id)
            .bind(page)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Store a source's text read from the file, page by page (`page = None`
/// when the format has none), and cut its chunks from it.
pub async fn reindex_source(
    pool: &SqlitePool,
    source_id: &str,
    pages: &[(Option<i64>, String)],
) -> Result<usize, String> {
    let pages: Vec<SourcePage> = pages
        .iter()
        .map(|(page, text)| SourcePage {
            page: *page,
            text: text.clone(),
            read_by: "text".to_string(),
        })
        .collect();
    store_source_pages(pool, source_id, &pages).await
}

/// Replace a source's stored pages and its chunks in one transaction. The
/// pages are what the viewer shows; the chunks are derived from them.
pub async fn store_source_pages(
    pool: &SqlitePool,
    source_id: &str,
    pages: &[SourcePage],
) -> Result<usize, String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM chunks WHERE source_id = ?")
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM source_pages WHERE source_id = ?")
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    let mut ordinal = 0usize;
    for (seq, page) in pages.iter().enumerate() {
        sqlx::query(
            "INSERT INTO source_pages (source_id, seq, page, text, read_by) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(source_id)
        .bind(seq as i64)
        .bind(page.page)
        .bind(&page.text)
        .bind(&page.read_by)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        for piece in chunk_text(&page.text) {
            sqlx::query(
                "INSERT INTO chunks (id, source_id, ordinal, text, page, read_by)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(format!("source:{source_id}:{ordinal}"))
            .bind(source_id)
            .bind(ordinal as i64)
            .bind(&piece)
            .bind(page.page)
            .bind(&page.read_by)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            ordinal += 1;
        }
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(ordinal)
}

async fn replace_chunks(
    pool: &SqlitePool,
    _key: &str,
    note_id: Option<&str>,
    source_id: Option<&str>,
    chunks: &[String],
    page: Option<i64>,
) -> Result<usize, String> {
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    let mut old: Vec<(i64, String, String)> = Vec::new();
    if let Some(id) = note_id {
        old = sqlx::query_as(
            "SELECT ordinal, id, text FROM chunks WHERE note_id = ? ORDER BY ordinal",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        // Re-checked inside the transaction (which already holds the write
        // lock): the note may have moved into the vault since the caller read
        // it, and a vault note must never be chunked.
        let folder: Option<String> = sqlx::query_scalar("SELECT folder_id FROM notes WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        if folder.is_none() || folder.as_deref() == Some(super::VAULT) {
            sqlx::query("DELETE FROM chunks WHERE note_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            tx.commit().await.map_err(|e| e.to_string())?;
            return Ok(0);
        }
    }
    // Most saves touch one passage: the others stay as they are. A passage
    // that only moved (one was added above it) takes its vectors along.
    let same = |ordinal: i64, text: &str| {
        usize::try_from(ordinal)
            .ok()
            .and_then(|i| chunks.get(i))
            .is_some_and(|new| new == text)
    };
    let kept: std::collections::HashSet<i64> = old
        .iter()
        .filter(|(ordinal, _, text)| same(*ordinal, text))
        .map(|(ordinal, _, _)| *ordinal)
        .collect();
    type StoredVector = (String, i64, Vec<u8>);
    let mut moved: std::collections::HashMap<String, Vec<StoredVector>> = Default::default();
    for (ordinal, id, text) in &old {
        if kept.contains(ordinal) {
            continue;
        }
        if chunks.contains(text) {
            let vectors: Vec<StoredVector> =
                sqlx::query_as("SELECT model, dims, vector FROM chunk_vectors WHERE chunk_id = ?")
                    .bind(id)
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
            moved.insert(text.clone(), vectors);
        }
        sqlx::query("DELETE FROM chunks WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    for (ordinal, text) in chunks.iter().enumerate() {
        if kept.contains(&(ordinal as i64)) {
            continue;
        }
        let id = match (note_id, source_id) {
            (Some(n), _) => format!("note:{n}:{ordinal}"),
            (_, Some(s)) => format!("source:{s}:{ordinal}"),
            _ => return Err("chunk owner missing".to_string()),
        };
        sqlx::query(
            "INSERT INTO chunks (id, note_id, source_id, ordinal, text, page, read_by)
             VALUES (?, ?, ?, ?, ?, ?, 'text')",
        )
        .bind(&id)
        .bind(note_id)
        .bind(source_id)
        .bind(ordinal as i64)
        .bind(text)
        .bind(page)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        for (model, dims, vector) in moved.get(text).into_iter().flatten() {
            sqlx::query(
                "INSERT INTO chunk_vectors (chunk_id, model, dims, vector) VALUES (?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(model)
            .bind(dims)
            .bind(vector)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    super::vectors::changed();
    Ok(chunks.len())
}

/// Replace one source page's chunks with vision-read text, marked
/// `read_by = 'vision'` so citations to it say so. Used after a vision
/// provider transcribes an image-only page. The chunk id is deterministic
/// per (source, page) so re-reading replaces rather than duplicates.
pub async fn replace_page_with_vision(
    pool: &SqlitePool,
    source_id: &str,
    page: i64,
    text: &str,
) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE source_pages SET text = ?, read_by = 'vision' WHERE source_id = ? AND page = ?",
    )
    .bind(text)
    .bind(source_id)
    .bind(page)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM chunks WHERE source_id = ? AND page = ?")
        .bind(source_id)
        .bind(page)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    let pieces = chunk_text(text);
    for (i, piece) in pieces.iter().enumerate() {
        sqlx::query(
            "INSERT INTO chunks (id, source_id, ordinal, text, page, read_by)
             VALUES (?, ?, ?, ?, ?, 'vision')",
        )
        .bind(format!("source:{source_id}:p{page}:v{i}"))
        .bind(source_id)
        .bind(page * 1000 + i as i64)
        .bind(piece)
        .bind(page)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool};

    #[test]
    fn oversized_tables_repeat_their_header() {
        let mut table = String::from("| Name | Year |\n| --- | --- |\n");
        for i in 0..200 {
            table.push_str(&format!("| Person number {i} | {} |\n", 1900 + i));
        }
        let chunks = chunk_text(&table);
        assert!(chunks.len() > 1);
        for c in &chunks {
            assert!(c.starts_with("| Name | Year |\n| --- | --- |\n"), "{c}");
            assert!(c.chars().count() <= MAX_CHUNK);
        }
    }

    #[test]
    fn long_lines_split_at_a_space_and_fences_stay_fenced() {
        let para = "folklore ".repeat(400);
        for c in chunk_text(&para) {
            assert!(c.split_whitespace().all(|w| w == "folklore"), "{c:?}");
        }
        let code = format!("```rust\n{}```", "let x = 1;\n".repeat(300));
        for c in chunk_text(&code) {
            assert!(c.starts_with("```rust\n") && c.ends_with("\n```"), "{c}");
        }
    }

    #[tokio::test]
    async fn the_viewer_shows_stored_pages_not_rejoined_chunks() {
        let pool = test_pool().await;
        let folder = crate::db::folders::create_folder(&pool, "F", None)
            .await
            .unwrap();
        let source = crate::db::sources::create(&pool, &folder.id, "word", "S", "o", "f")
            .await
            .unwrap();
        // One paragraph longer than a chunk: it must come back unbroken.
        let long = "word ".repeat(700).trim_end().to_string();
        reindex_source(&pool, &source.id, &[(None, long.clone())])
            .await
            .unwrap();
        assert_eq!(
            crate::db::sources::text(&pool, &source.id).await.unwrap(),
            long
        );
    }

    #[test]
    fn short_text_is_one_chunk() {
        assert_eq!(chunk_text("hello world"), vec!["hello world"]);
        assert!(chunk_text("").is_empty());
        assert!(chunk_text("   \n  ").is_empty());
    }

    #[test]
    fn paragraphs_merge_up_to_the_target() {
        let para = "word ".repeat(100); // 500 chars
        let text = format!("{para}\n\n{para}\n\n{para}");
        let chunks = chunk_text(&text);
        assert_eq!(chunks.len(), 2); // 500+500 fits, third starts a new chunk
    }

    #[test]
    fn fenced_code_stays_whole() {
        let text = "before\n\n```rust\nfn a() {}\nfn b() {}\n```\n\nafter";
        let chunks = chunk_text(text);
        assert!(chunks
            .iter()
            .any(|c| c.contains("```rust") && c.contains("fn b()")));
    }

    #[test]
    fn oversized_blocks_are_split() {
        let long = "x".repeat(5000);
        let chunks = chunk_text(&long);
        assert!(chunks.len() >= 3);
        assert!(chunks.iter().all(|c| c.chars().count() <= MAX_CHUNK));
    }

    #[tokio::test]
    async fn reindex_is_idempotent_and_updates_fts() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("the quick brown fox"))
            .await
            .unwrap();
        assert_eq!(reindex_note(&pool, &note.id).await.unwrap(), 1);
        assert_eq!(reindex_note(&pool, &note.id).await.unwrap(), 1);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM chunks WHERE note_id = ?")
            .bind(&note.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let hits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'fox'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(hits, 1);

        notes::update(&pool, &note.id, None, Some("completely different"))
            .await
            .unwrap();
        reindex_note(&pool, &note.id).await.unwrap();
        let hits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'fox'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(hits, 0);
    }

    #[tokio::test]
    async fn a_note_moved_into_the_vault_mid_reindex_is_not_chunked() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::move_note(&pool, &note.id, crate::db::VAULT)
            .await
            .unwrap();
        // The body was read before the move; the write happens after it.
        let n = replace_chunks(
            &pool,
            "",
            Some(&note.id),
            None,
            &["secret text".to_string()],
            None,
        )
        .await
        .unwrap();
        assert_eq!(n, 0);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM chunks WHERE note_id = ?")
            .bind(&note.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn a_vision_read_page_keeps_its_place_in_reading_order() {
        let pool = test_pool().await;
        let folder = crate::db::folders::create_folder(&pool, "F", None)
            .await
            .unwrap();
        let source = crate::db::sources::create(&pool, &folder.id, "pdf", "S", "o", "f")
            .await
            .unwrap();
        let pages = vec![
            (Some(1), "page one".to_string()),
            (Some(2), String::new()),
            (Some(3), "page three".to_string()),
        ];
        reindex_source(&pool, &source.id, &pages).await.unwrap();
        replace_page_with_vision(&pool, &source.id, 2, "page two")
            .await
            .unwrap();
        let text = crate::db::sources::text(&pool, &source.id).await.unwrap();
        let (one, two, three) = (
            text.find("page one").unwrap(),
            text.find("page two").unwrap(),
            text.find("page three").unwrap(),
        );
        assert!(one < two && two < three, "{text}");
    }

    #[tokio::test]
    async fn an_edit_keeps_the_vectors_of_the_passages_it_did_not_touch() {
        use crate::db::vectors;
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let para = |word: &str| vec![word; 200].join(" ");
        let body = [para("alpha"), para("bravo"), para("delta")].join("\n\n");
        notes::update(&pool, &note.id, None, Some(&body))
            .await
            .unwrap();
        assert_eq!(reindex_note(&pool, &note.id).await.unwrap(), 3);
        let missing = vectors::chunks_missing_vectors(&pool, "m", 10)
            .await
            .unwrap();
        let made: Vec<Vec<f32>> = (0..3).map(|i| vec![i as f32, 1.0]).collect();
        vectors::store_batch(&pool, &missing, &made, "m", 2)
            .await
            .unwrap();

        // One passage goes in above the last, and the first changes.
        let body = [para("ALPHA"), para("bravo"), para("charlie"), para("delta")].join("\n\n");
        notes::update(&pool, &note.id, None, Some(&body))
            .await
            .unwrap();
        assert_eq!(reindex_note(&pool, &note.id).await.unwrap(), 4);
        let missing: Vec<String> = vectors::chunks_missing_vectors(&pool, "m", 10)
            .await
            .unwrap()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(missing, [para("ALPHA"), para("charlie")]);
        // The last passage moved from 2 to 3 and took its own vector along.
        let stored = vectors::vectors_for_model(&pool, "m").await.unwrap();
        let last = stored
            .iter()
            .find(|(id, _)| id.ends_with(":3"))
            .expect("the moved passage");
        assert_eq!(last.1, [2.0, 1.0]);
        // The keyword index follows the rows.
        let hits = crate::db::search::keyword(&pool, "charlie", None, 5)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
    }
}
