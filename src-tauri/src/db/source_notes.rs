//! The user's notes on passages of an imported source. The source stays
//! read-only; a note sits beside the passage it is about (offsets are UTF-8
//! bytes into the source's text, plus the quoted text to re-find it by).
//! These are the user's own words: they are never indexed or sent to a model.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct SourceNote {
    pub id: String,
    pub source_id: String,
    pub anchor_start: i64,
    pub anchor_end: i64,
    pub anchor_quote: String,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
}

type Row = (String, String, i64, i64, String, String, String, String);

fn from_row(r: Row) -> SourceNote {
    SourceNote {
        id: r.0,
        source_id: r.1,
        anchor_start: r.2,
        anchor_end: r.3,
        anchor_quote: r.4,
        body: r.5,
        created_at: r.6,
        updated_at: r.7,
    }
}

const SELECT: &str = "SELECT id, source_id, anchor_start, anchor_end, anchor_quote, body, created_at, updated_at FROM source_notes";

pub async fn list(pool: &SqlitePool, source_id: &str) -> Result<Vec<SourceNote>, String> {
    let rows = sqlx::query_as::<_, Row>(&format!(
        "{SELECT} WHERE source_id = ? ORDER BY anchor_start, created_at"
    ))
    .bind(source_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(from_row).collect())
}

pub async fn add(
    pool: &SqlitePool,
    source_id: &str,
    start: i64,
    end: i64,
    quote: &str,
    body: &str,
) -> Result<SourceNote, String> {
    if quote.is_empty() || start < 0 || end <= start || end - start != quote.len() as i64 {
        return Err("Select some text to add a note to".to_string());
    }
    super::sources::get(pool, source_id).await?;
    let stamp = now();
    let note = SourceNote {
        id: new_id("snote"),
        source_id: source_id.to_string(),
        anchor_start: start,
        anchor_end: end,
        anchor_quote: quote.to_string(),
        body: body.to_string(),
        created_at: stamp.clone(),
        updated_at: stamp,
    };
    sqlx::query(
        "INSERT INTO source_notes (id, source_id, anchor_start, anchor_end, anchor_quote, body, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&note.id)
    .bind(&note.source_id)
    .bind(note.anchor_start)
    .bind(note.anchor_end)
    .bind(&note.anchor_quote)
    .bind(&note.body)
    .bind(&note.created_at)
    .bind(&note.updated_at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(note)
}

pub async fn update(pool: &SqlitePool, id: &str, body: &str) -> Result<(), String> {
    let done = sqlx::query("UPDATE source_notes SET body = ?, updated_at = ? WHERE id = ?")
        .bind(body)
        .bind(now())
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    if done.rows_affected() == 0 {
        return Err("That note no longer exists".to_string());
    }
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM source_notes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The notes as markdown, for when the source becomes an editable note: each
/// quoted passage followed by what the user wrote about it. Empty notes are
/// left out; `None` when there is nothing to add.
pub fn as_markdown(notes: &[SourceNote]) -> Option<String> {
    let parts: Vec<String> = notes
        .iter()
        .filter(|n| !n.body.trim().is_empty())
        .map(|n| {
            let quote: String = n
                .anchor_quote
                .lines()
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("{quote}\n\n{}", n.body.trim())
        })
        .collect();
    (!parts.is_empty()).then(|| format!("## My notes\n\n{}", parts.join("\n\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, sources, test_pool};

    async fn source(pool: &SqlitePool) -> sources::Source {
        let folder = folders::create_folder(pool, "F", None).await.unwrap();
        sources::create(pool, &folder.id, "html", "Page", "/tmp/p.html", "fp")
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn notes_on_a_source_are_added_edited_and_removed_with_it() {
        let pool = test_pool().await;
        let s = source(&pool).await;
        let n = add(&pool, &s.id, 6, 10, "beta", "").await.unwrap();
        update(&pool, &n.id, "my thought").await.unwrap();
        let listed = list(&pool, &s.id).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].body, "my thought");
        assert!(add(&pool, &s.id, 0, 9, "beta", "").await.is_err());
        sources::delete(&pool, &s.id).await.unwrap();
        assert!(list(&pool, &s.id).await.unwrap().is_empty());
    }

    #[test]
    fn notes_become_quoted_markdown() {
        let note = |quote: &str, body: &str| SourceNote {
            id: "n".into(),
            source_id: "s".into(),
            anchor_start: 0,
            anchor_end: 1,
            anchor_quote: quote.into(),
            body: body.into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        assert_eq!(as_markdown(&[note("x", "  ")]), None);
        assert_eq!(
            as_markdown(&[note("a\nb", "why"), note("c", "")]).unwrap(),
            "## My notes\n\n> a\n> b\n\nwhy"
        );
    }
}
