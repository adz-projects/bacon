//! Notes. `title` is its own field; in the body `#` is Heading 1. A note
//! lives in exactly one folder; `placed_by` records who put it there, which
//! is what the filing rules key on.

use serde::Serialize;
use sqlx::SqlitePool;

use crate::vault;

use super::{new_id, now, GENERAL, VAULT};

/// What a locked note's title reads as in a list.
const LOCKED_TITLE: &str = "Locked note";

#[derive(Debug, Clone, Serialize)]
pub struct Note {
    pub id: String,
    pub folder_id: String,
    pub title: String,
    pub body_md: String,
    pub created_at: String,
    pub updated_at: String,
    pub placed_by: String,
    pub created_by: String,
    /// Stored sealed (a note in an encrypted vault); `title` and `body_md`
    /// here are the opened text.
    pub encrypted: bool,
    /// Marked by the user as a writing sample for Style Calibration.
    pub is_style_sample: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteSummary {
    pub id: String,
    pub folder_id: String,
    pub title: String,
    pub updated_at: String,
    pub placed_by: String,
    pub created_by: String,
    /// Encrypted and the vault is locked: the title is a placeholder.
    pub locked: bool,
}

type NoteRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
);

/// A row as stored; sealed text is opened with the vault key, so a locked
/// vault note is an error here (`vault::LOCKED`).
fn from_row(row: NoteRow) -> Result<Note, String> {
    let encrypted = row.8 != 0;
    let (title, body_md) = if encrypted {
        vault::with_key(|key| Ok((vault::open(key, &row.2)?, vault::open(key, &row.3)?)))?
    } else {
        (row.2, row.3)
    };
    Ok(Note {
        id: row.0,
        folder_id: row.1,
        title,
        body_md,
        created_at: row.4,
        updated_at: row.5,
        placed_by: row.6,
        created_by: row.7,
        encrypted,
        is_style_sample: row.9 != 0,
    })
}

const SELECT: &str = "SELECT id, folder_id, title, body_md, created_at, updated_at, placed_by, created_by, encrypted, is_style_sample FROM notes";

pub async fn list(
    pool: &SqlitePool,
    folder_id: Option<&str>,
    tag_id: Option<&str>,
) -> Result<Vec<NoteSummary>, String> {
    let mut sql = String::from(
        "SELECT n.id, n.folder_id, n.title, n.updated_at, n.placed_by, n.created_by, n.encrypted FROM notes n",
    );
    if tag_id.is_some() {
        sql.push_str(" JOIN note_tags nt ON nt.note_id = n.id");
    }
    sql.push_str(" WHERE 1=1");
    if folder_id.is_some() {
        sql.push_str(" AND n.folder_id = ?");
    } else {
        // "All notes" and tag views never show the vault: it is its own place,
        // opened on purpose.
        sql.push_str(&format!(" AND n.folder_id <> '{VAULT}'"));
    }
    if tag_id.is_some() {
        sql.push_str(" AND nt.tag_id = ?");
    }
    sql.push_str(" ORDER BY n.updated_at DESC");

    let mut query =
        sqlx::query_as::<_, (String, String, String, String, String, String, i64)>(&sql);
    if let Some(folder) = folder_id {
        query = query.bind(folder);
    }
    if let Some(tag) = tag_id {
        query = query.bind(tag);
    }
    let rows = query.fetch_all(pool).await.map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let sealed = r.6 != 0;
            // A sealed title opens only with the key; without it, a placeholder.
            let opened = sealed
                .then(|| vault::with_key(|key| vault::open(key, &r.2)).ok())
                .flatten();
            NoteSummary {
                id: r.0,
                folder_id: r.1,
                locked: sealed && opened.is_none(),
                title: match (sealed, opened) {
                    (false, _) => r.2,
                    (true, Some(title)) => title,
                    (true, None) => LOCKED_TITLE.to_string(),
                },
                updated_at: r.3,
                placed_by: r.4,
                created_by: r.5,
            }
        })
        .collect())
}

/// Every note in one folder, in full (opened, for an encrypted vault), in one
/// query. Newest first, like `list`.
pub async fn list_full(pool: &SqlitePool, folder_id: &str) -> Result<Vec<Note>, String> {
    let rows = sqlx::query_as::<_, NoteRow>(&format!(
        "{SELECT} WHERE folder_id = ? ORDER BY updated_at DESC"
    ))
    .bind(folder_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    rows.into_iter().map(from_row).collect()
}

/// A new note lands in `General` with `placed_by = 'default'` unless the
/// user creates it inside a specific folder.
pub async fn create_note(
    pool: &SqlitePool,
    folder_id: Option<&str>,
    title: &str,
) -> Result<Note, String> {
    let (folder, placed_by) = match folder_id {
        Some(id) => {
            let exists: Option<String> = sqlx::query_scalar("SELECT id FROM folders WHERE id = ?")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(|e| e.to_string())?;
            if exists.is_none() {
                return Err("That folder does not exist".to_string());
            }
            (id.to_string(), "user")
        }
        None => (GENERAL.to_string(), "default"),
    };
    let stamp = now();
    // A note made in an encrypted vault is stored sealed from the start.
    let sealed = folder == VAULT && vault::is_encrypted(pool).await?;
    let note = Note {
        id: new_id("note"),
        folder_id: folder,
        title: title.to_string(),
        body_md: String::new(),
        created_at: stamp.clone(),
        updated_at: stamp,
        placed_by: placed_by.to_string(),
        created_by: "user".to_string(),
        encrypted: sealed,
        is_style_sample: false,
    };
    let (stored_title, stored_body) = if sealed {
        vault::with_key(|key| Ok((vault::seal(key, &note.title)?, vault::seal(key, "")?)))?
    } else {
        (note.title.clone(), note.body_md.clone())
    };
    sqlx::query(
        "INSERT INTO notes (id, folder_id, title, body_md, created_at, updated_at, placed_by, created_by, encrypted, is_style_sample)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0)",
    )
    .bind(&note.id)
    .bind(&note.folder_id)
    .bind(stored_title)
    .bind(stored_body)
    .bind(&note.created_at)
    .bind(&note.updated_at)
    .bind(&note.placed_by)
    .bind(&note.created_by)
    .bind(i64::from(sealed))
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(note)
}

/// Whether the note is in the vault. Needs no key, so it can be asked of a
/// locked note — this is the check every model-facing path makes first.
pub async fn in_vault(pool: &SqlitePool, id: &str) -> Result<bool, String> {
    let folder: Option<String> = sqlx::query_scalar("SELECT folder_id FROM notes WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(folder.as_deref() == Some(VAULT))
}

async fn get_row(pool: &SqlitePool, id: &str) -> Result<NoteRow, String> {
    sqlx::query_as::<_, NoteRow>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That note does not exist".to_string())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Note, String> {
    from_row(get_row(pool, id).await?)
}

/// Save the user's typing. Deliberately does NOT create a version — versions
/// are snapshotted on close/idle (version rule 2), never per keystroke.
pub async fn update(
    pool: &SqlitePool,
    id: &str,
    title: Option<&str>,
    body_md: Option<&str>,
) -> Result<Note, String> {
    match write(pool, id, title, body_md, None).await? {
        Saved::Written(note) | Saved::ChangedSince(note) => Ok(note),
    }
}

/// What a checked save came to.
pub enum Saved {
    Written(Note),
    /// The stored text was not what the edit grew from: nothing was written;
    /// this is the note as it is.
    ChangedSince(Note),
}

/// Save an edit that grew from `base` (title, body), only while the note still
/// says that. The check and the write share one transaction, so a writer in
/// another window or process can never be overwritten unseen.
pub async fn update_from(
    pool: &SqlitePool,
    id: &str,
    title: &str,
    body_md: &str,
    base: (&str, &str),
) -> Result<Saved, String> {
    write(pool, id, Some(title), Some(body_md), Some(base)).await
}

async fn write(
    pool: &SqlitePool,
    id: &str,
    title: Option<&str>,
    body_md: Option<&str>,
    base: Option<(&str, &str)>,
) -> Result<Saved, String> {
    // Read and write in one IMMEDIATE transaction: the bacon-mcp process
    // appends to notes too, and a read-modify-write split across two
    // transactions loses whichever write lands first.
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    let row = sqlx::query_as::<_, NoteRow>(&format!("{SELECT} WHERE id = ?"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That note does not exist".to_string())?;
    let current = from_row(row)?;
    if base.is_some_and(|(t, b)| t != current.title || b != current.body_md) {
        return Ok(Saved::ChangedSince(current));
    }
    let title = title.unwrap_or(&current.title);
    let body = body_md.unwrap_or(&current.body_md);
    let (stored_title, stored_body) = if current.encrypted {
        vault::with_key(|key| Ok((vault::seal(key, title)?, vault::seal(key, body)?)))?
    } else {
        (title.to_string(), body.to_string())
    };
    sqlx::query("UPDATE notes SET title = ?, body_md = ?, updated_at = ? WHERE id = ?")
        .bind(stored_title)
        .bind(stored_body)
        .bind(now())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    get(pool, id).await.map(Saved::Written)
}

/// A hand move is the user's placement: the model may never move it again
/// (filing rule 1).
///
/// Into the vault a note leaves everything a model could reach: its chunks and
/// vectors, its filing decisions, and (when the vault is encrypted) its
/// version history are removed, and it is sealed. Out of the vault it is
/// opened again; the caller re-indexes it.
pub const STYLE_SHEET_KEY: &str = "style_sheet_note_id";

pub async fn style_sheet_note_id(pool: &SqlitePool) -> Result<Option<String>, String> {
    sqlx::query_scalar::<_, String>("SELECT value FROM app_state WHERE key = ?")
        .bind(STYLE_SHEET_KEY)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())
        .map(|opt| opt.filter(|s| !s.trim().is_empty()))
}

pub async fn is_style_sheet(pool: &SqlitePool, id: &str) -> Result<bool, String> {
    Ok(style_sheet_note_id(pool).await?.as_deref() == Some(id))
}

/// Mirror `config.style_sheet_note_id` into `app_state`, lock the style sheet
/// note into `General` (when outside the vault), and strip any genre/subject
/// classifications or queued sorts from it.
pub async fn sync_style_sheet_note(pool: &SqlitePool, note_id: Option<&str>) -> Result<(), String> {
    let clean = note_id.map(str::trim).filter(|s| !s.is_empty());
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    match clean {
        Some(id) => {
            sqlx::query(
                "INSERT INTO app_state (key, value) VALUES (?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(STYLE_SHEET_KEY)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;

            sqlx::query(
                "DELETE FROM item_classifications WHERE item_kind = 'note' AND item_id = ?",
            )
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            sqlx::query("DELETE FROM item_subjects WHERE item_kind = 'note' AND item_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            sqlx::query("DELETE FROM pending_tasks WHERE target_id IN (?, ?)")
                .bind(id)
                .bind(format!("note:{id}"))
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            sqlx::query(
                "UPDATE notes
                 SET folder_id = ?, placed_by = 'user', is_style_sample = 0
                 WHERE id = ? AND folder_id <> ?",
            )
            .bind(GENERAL)
            .bind(id)
            .bind(VAULT)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        }
        None => {
            sqlx::query("DELETE FROM app_state WHERE key = ?")
                .bind(STYLE_SHEET_KEY)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn move_note(pool: &SqlitePool, id: &str, folder_id: &str) -> Result<Note, String> {
    move_note_with_placer(pool, id, folder_id, "user").await
}

pub async fn move_note_with_placer(
    pool: &SqlitePool,
    id: &str,
    folder_id: &str,
    placed_by: &str,
) -> Result<Note, String> {
    if folder_id != GENERAL && is_style_sheet(pool, id).await? {
        return Err("The style sheet stays in General".to_string());
    }
    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM folders WHERE id = ?")
        .bind(folder_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Err("That folder does not exist".to_string());
    }
    // Opening the note first means a locked vault note cannot be moved out.
    let current = get(pool, id).await?;
    let entering = folder_id == VAULT && current.folder_id != VAULT;
    let leaving = current.folder_id == VAULT && folder_id != VAULT;

    // Asked before the transaction starts: a one-connection pool would wait
    // forever for the connection the transaction holds.
    let seal_it = entering && vault::is_encrypted(pool).await?;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    if entering || leaving {
        let (stored_title, stored_body) = if seal_it {
            vault::with_key(|key| {
                Ok((
                    vault::seal(key, &current.title)?,
                    vault::seal(key, &current.body_md)?,
                ))
            })?
        } else {
            (current.title.clone(), current.body_md.clone())
        };
        sqlx::query("UPDATE notes SET title = ?, body_md = ?, encrypted = ? WHERE id = ?")
            .bind(stored_title)
            .bind(stored_body)
            .bind(i64::from(seal_it))
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        if entering {
            let mut purge = vec![
                "DELETE FROM chunks WHERE note_id = ?",
                "DELETE FROM filing_decisions WHERE note_id = ?",
                // Tag names and subjects show in the sidebar for everyone looking at the screen.
                "DELETE FROM note_tags WHERE note_id = ?",
                "DELETE FROM item_classifications WHERE item_kind = 'note' AND item_id = ?",
                "DELETE FROM item_subjects WHERE item_kind = 'note' AND item_id = ?",
                "UPDATE notes SET is_style_sample = 0 WHERE id = ?",
            ];
            if seal_it {
                purge.push("DELETE FROM note_versions WHERE note_id = ?");
            }
            for sql in purge {
                sqlx::query(sql)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            sqlx::query("DELETE FROM pending_tasks WHERE target_id IN (?, ?)")
                .bind(id)
                .bind(format!("note:{id}"))
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    sqlx::query("UPDATE notes SET folder_id = ?, placed_by = ?, updated_at = ? WHERE id = ?")
        .bind(folder_id)
        .bind(placed_by)
        .bind(now())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    if entering {
        super::tags::prune_orphans(pool).await?;
    }
    get(pool, id).await
}

/// Mark or unmark a note as a writing sample for Style Calibration. Vault
/// notes can never be style samples.
pub async fn set_style_sample(
    pool: &SqlitePool,
    id: &str,
    is_sample: bool,
) -> Result<Note, String> {
    if is_sample && in_vault(pool, id).await? {
        return Err("Vault notes cannot be used for style calibration".to_string());
    }
    if is_sample && is_style_sheet(pool, id).await? {
        return Err("The style sheet cannot be marked as a writing sample".to_string());
    }
    let res = sqlx::query("UPDATE notes SET is_style_sample = ? WHERE id = ?")
        .bind(i64::from(is_sample))
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    if res.rows_affected() == 0 {
        return Err("That note does not exist".to_string());
    }
    get(pool, id).await
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM item_classifications WHERE item_kind = 'note' AND item_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM item_subjects WHERE item_kind = 'note' AND item_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM pending_tasks WHERE target_id IN (?, ?)")
        .bind(id)
        .bind(format!("note:{id}"))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM notes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM app_state WHERE key = ? AND value = ?")
        .bind(LAST_NOTE_KEY)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM app_state WHERE key = ? AND value = ?")
        .bind(STYLE_SHEET_KEY)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM app_state WHERE key = ?")
        .bind(position_key(id))
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    // Deleting a note can orphan its tags; tags exist only to label notes.
    super::tags::prune_orphans(pool).await?;
    Ok(())
}

/// Where the user was reading in a note (a UTF-8 byte offset of the text at
/// the top of the page), so it opens there again. UI state only.
fn position_key(note_id: &str) -> String {
    format!("note_pos:{note_id}")
}

pub async fn set_position(pool: &SqlitePool, note_id: &str, offset: i64) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO app_state (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(position_key(note_id))
    .bind(offset.max(0).to_string())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn get_position(pool: &SqlitePool, note_id: &str) -> Result<Option<i64>, String> {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM app_state WHERE key = ?")
        .bind(position_key(note_id))
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(value.and_then(|v| v.parse().ok()))
}

const LAST_NOTE_KEY: &str = "last_note_id";

pub async fn set_last_note_id(pool: &SqlitePool, note_id: Option<&str>) -> Result<(), String> {
    match note_id {
        Some(id) => {
            sqlx::query(
                "INSERT INTO app_state (key, value) VALUES (?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(LAST_NOTE_KEY)
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
        None => {
            sqlx::query("DELETE FROM app_state WHERE key = ?")
                .bind(LAST_NOTE_KEY)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The last note the user was working on, provided it still exists.
pub async fn get_last_note_id(pool: &SqlitePool) -> Result<Option<String>, String> {
    sqlx::query_scalar(
        "SELECT a.value FROM app_state a
         JOIN notes n ON n.id = a.value
         WHERE a.key = ?",
    )
    .bind(LAST_NOTE_KEY)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, test_pool, versions};

    #[tokio::test]
    async fn a_reading_position_is_kept_and_goes_with_the_note() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "Long").await.unwrap();
        assert_eq!(get_position(&pool, &note.id).await.unwrap(), None);
        set_position(&pool, &note.id, 120).await.unwrap();
        set_position(&pool, &note.id, 340).await.unwrap();
        assert_eq!(get_position(&pool, &note.id).await.unwrap(), Some(340));
        delete(&pool, &note.id).await.unwrap();
        assert_eq!(get_position(&pool, &note.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_save_never_overwrites_a_change_it_did_not_see() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "T").await.unwrap();
        let saved = update_from(&pool, &note.id, "T", "one", ("T", ""))
            .await
            .unwrap();
        assert!(matches!(saved, Saved::Written(n) if n.body_md == "one"));
        // Another writer appends; an edit grown from "one" must not land.
        update(&pool, &note.id, None, Some("one\n\ntool"))
            .await
            .unwrap();
        let stale = update_from(&pool, &note.id, "T", "one two", ("T", "one"))
            .await
            .unwrap();
        assert!(matches!(stale, Saved::ChangedSince(n) if n.body_md == "one\n\ntool"));
        let now = get(&pool, &note.id).await.unwrap();
        assert_eq!(now.body_md, "one\n\ntool");
    }

    #[tokio::test]
    async fn a_new_note_defaults_to_general() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "Untitled").await.unwrap();
        assert_eq!(note.folder_id, GENERAL);
        assert_eq!(note.placed_by, "default");
        assert_eq!(note.created_by, "user");
    }

    #[tokio::test]
    async fn a_note_created_in_a_folder_is_the_users_placement() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = create_note(&pool, Some(&folder.id), "n").await.unwrap();
        assert_eq!(note.placed_by, "user");
    }

    #[tokio::test]
    async fn a_hand_move_marks_the_note_user_placed() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = create_note(&pool, None, "n").await.unwrap();
        let moved = move_note(&pool, &note.id, &folder.id).await.unwrap();
        assert_eq!(moved.placed_by, "user");
        assert_eq!(moved.folder_id, folder.id);
    }

    #[tokio::test]
    async fn typing_does_not_create_versions() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "n").await.unwrap();
        for i in 0..10 {
            update(&pool, &note.id, None, Some(&format!("body {i}")))
                .await
                .unwrap();
        }
        assert!(versions::list(&pool, &note.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn deleting_a_note_cascades_versions_and_tags() {
        let pool = test_pool().await;
        let note = create_note(&pool, None, "n").await.unwrap();
        update(&pool, &note.id, None, Some("body")).await.unwrap();
        versions::snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap();
        let tag = crate::db::tags::create_tag(&pool, "t").await.unwrap();
        crate::db::tags::set_note_tags(&pool, &note.id, &[tag.id], "user")
            .await
            .unwrap();
        delete(&pool, &note.id).await.unwrap();
        assert!(versions::list(&pool, &note.id).await.unwrap().is_empty());
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM note_tags WHERE note_id = ?")
            .bind(&note.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn last_note_id_tracks_existing_notes_and_clears_on_delete() {
        let pool = test_pool().await;
        assert_eq!(get_last_note_id(&pool).await.unwrap(), None);

        let a = create_note(&pool, None, "A").await.unwrap();
        let b = create_note(&pool, None, "B").await.unwrap();
        set_last_note_id(&pool, Some(&a.id)).await.unwrap();
        assert_eq!(
            get_last_note_id(&pool).await.unwrap().as_deref(),
            Some(a.id.as_str())
        );

        set_last_note_id(&pool, Some(&b.id)).await.unwrap();
        assert_eq!(
            get_last_note_id(&pool).await.unwrap().as_deref(),
            Some(b.id.as_str())
        );

        delete(&pool, &b.id).await.unwrap();
        assert_eq!(get_last_note_id(&pool).await.unwrap(), None);

        set_last_note_id(&pool, Some("missing")).await.unwrap();
        assert_eq!(get_last_note_id(&pool).await.unwrap(), None);
    }

    #[tokio::test]
    async fn style_sheet_is_locked_in_general_and_excluded_from_taxonomy() {
        let pool = test_pool().await;
        let other = crate::db::folders::create_folder(&pool, "Projects", None)
            .await
            .unwrap();
        let sheet = create_note(&pool, Some(&other.id), "Style sheet")
            .await
            .unwrap();
        let subj = crate::db::subjects::create_or_get(&pool, "Writing", "", "established", "user")
            .await
            .unwrap();
        crate::db::taxonomy::set_genre(
            &pool,
            "note",
            &sheet.id,
            "note",
            None,
            None,
            "user",
            1.0,
            "test",
            false,
            Some(60),
            Some("fp"),
        )
        .await
        .unwrap();
        crate::db::taxonomy::add_subject(
            &pool, "note", &sheet.id, &subj.id, true, "user", 1.0, "u",
        )
        .await
        .unwrap();

        sync_style_sheet_note(&pool, Some(&sheet.id)).await.unwrap();

        // Moved back to General and stripped of genre/subjects.
        assert_eq!(get(&pool, &sheet.id).await.unwrap().folder_id, GENERAL);
        assert!(
            crate::db::taxonomy::get_classification(&pool, "note", &sheet.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            crate::db::taxonomy::get_item_subjects(&pool, "note", &sheet.id)
                .await
                .unwrap()
                .is_empty()
        );

        // Cannot be moved out of General or assigned a genre/subject.
        assert!(move_note(&pool, &sheet.id, &other.id).await.is_err());
        assert!(crate::db::taxonomy::set_genre(
            &pool,
            "note",
            &sheet.id,
            "note",
            None,
            None,
            "user",
            1.0,
            "test",
            false,
            Some(60),
            Some("fp"),
        )
        .await
        .is_err());
        assert!(crate::db::taxonomy::add_subject(
            &pool, "note", &sheet.id, &subj.id, true, "user", 1.0, "u",
        )
        .await
        .is_err());
    }
}
