//! Version history (spec rules 1–8):
//! 1. A version is saved BEFORE anything other than the user's own typing
//!    changes a note (restore here; suggestion/tool writes in later phases).
//! 2. The user's own edits become a version on close/idle — never per
//!    keystroke (`snapshot_if_changed` is idempotent while nothing changed).
//! 3. Restoring is itself a new version; history is only ever added to.
//! 4. Thinning: keep every version for 30 days, then one per day; versions
//!    saved before a suggestion or a tool write are never thinned.
//! 8. A named or pinned version (a milestone) is never thinned either.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{new_id, now};

/// Causes whose versions are protected from thinning (rule 4).
const PROTECTED_CAUSES: &[&str] = &["suggestion", "tool"];

#[derive(Debug, Clone, Serialize)]
pub struct Version {
    pub id: String,
    pub note_id: String,
    pub title: String,
    pub body_md: String,
    pub created_at: String,
    pub cause: String,
    /// A milestone's name (rule 8); null for an ordinary version.
    pub label: Option<String>,
    /// Pinned versions are never thinned (rule 8).
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VersionMeta {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub cause: String,
    pub label: Option<String>,
    pub pinned: bool,
}

/// Snapshot the note's current state if it differs from the latest version
/// (or no version exists yet). Returns the new version, or `None` when
/// nothing changed — this is what makes idle/close snapshots safe to call
/// repeatedly without producing one version per keystroke.
pub async fn snapshot_if_changed(
    pool: &SqlitePool,
    note_id: &str,
    cause: &str,
) -> Result<Option<Version>, String> {
    let note = super::notes::get(pool, note_id).await?;
    // An encrypted note keeps no history: old versions would be the text in
    // the clear (or need sealing of their own, and a locked vault could not
    // restore them anyway).
    if note.encrypted {
        return Ok(None);
    }
    let latest = latest(pool, note_id).await?;
    if let Some(v) = &latest {
        if v.title == note.title && v.body_md == note.body_md {
            return Ok(None);
        }
    }
    let version = Version {
        id: new_id("ver"),
        note_id: note_id.to_string(),
        title: note.title,
        body_md: note.body_md,
        created_at: now(),
        cause: cause.to_string(),
        label: None,
        pinned: false,
    };
    insert(pool, &version).await?;
    Ok(Some(version))
}

async fn insert(pool: &SqlitePool, v: &Version) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO note_versions (id, note_id, title, body_md, created_at, cause, label, pinned)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&v.id)
    .bind(&v.note_id)
    .bind(&v.title)
    .bind(&v.body_md)
    .bind(&v.created_at)
    .bind(&v.cause)
    .bind(&v.label)
    .bind(v.pinned)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn latest(pool: &SqlitePool, note_id: &str) -> Result<Option<Version>, String> {
    let row = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            bool,
        ),
    >(
        "SELECT id, note_id, title, body_md, created_at, cause, label, pinned FROM note_versions
         WHERE note_id = ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(note_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.map(|r| Version {
        id: r.0,
        note_id: r.1,
        title: r.2,
        body_md: r.3,
        created_at: r.4,
        cause: r.5,
        label: r.6,
        pinned: r.7,
    }))
}

pub async fn list(pool: &SqlitePool, note_id: &str) -> Result<Vec<VersionMeta>, String> {
    let rows = sqlx::query_as::<_, (String, String, String, String, Option<String>, bool)>(
        "SELECT id, title, created_at, cause, label, pinned FROM note_versions
         WHERE note_id = ? ORDER BY created_at DESC, rowid DESC",
    )
    .bind(note_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| VersionMeta {
            id: r.0,
            title: r.1,
            created_at: r.2,
            cause: r.3,
            label: r.4,
            pinned: r.5,
        })
        .collect())
}

pub async fn get(pool: &SqlitePool, version_id: &str) -> Result<Version, String> {
    let row = sqlx::query_as::<_, (String, String, String, String, String, String, Option<String>, bool)>(
        "SELECT id, note_id, title, body_md, created_at, cause, label, pinned FROM note_versions WHERE id = ?",
    )
    .bind(version_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    row.map(|r| Version {
        id: r.0,
        note_id: r.1,
        title: r.2,
        body_md: r.3,
        created_at: r.4,
        cause: r.5,
        label: r.6,
        pinned: r.7,
    })
    .ok_or_else(|| "That version does not exist".to_string())
}

async fn ensure_unencrypted(pool: &SqlitePool, version_id: &str) -> Result<(), String> {
    let encrypted = sqlx::query_scalar::<_, bool>(
        "SELECT n.encrypted FROM note_versions v
         JOIN notes n ON n.id = v.note_id
         WHERE v.id = ?",
    )
    .bind(version_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "That version does not exist".to_string())?;
    if encrypted {
        return Err("Encrypted vault notes keep no version history".to_string());
    }
    Ok(())
}

/// Name a version (an empty name clears it). Rule 8: a named version is a
/// milestone and is never thinned.
pub async fn set_label(
    pool: &SqlitePool,
    version_id: &str,
    label: Option<&str>,
) -> Result<(), String> {
    ensure_unencrypted(pool, version_id).await?;
    let label = label.map(str::trim).filter(|s| !s.is_empty());
    sqlx::query("UPDATE note_versions SET label = ? WHERE id = ?")
        .bind(label)
        .bind(version_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Pin or unpin a version. Rule 8: a pinned version is never thinned.
pub async fn set_pinned(pool: &SqlitePool, version_id: &str, pinned: bool) -> Result<(), String> {
    ensure_unencrypted(pool, version_id).await?;
    sqlx::query("UPDATE note_versions SET pinned = ? WHERE id = ?")
        .bind(pinned)
        .bind(version_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Save a milestone: the note's current state as a named, pinned version.
/// When nothing changed since the latest version, that one is named instead
/// — a milestone never duplicates an identical row. Encrypted vault notes
/// keep no history and refuse.
pub async fn save_milestone(
    pool: &SqlitePool,
    note_id: &str,
    label: &str,
) -> Result<VersionMeta, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("Give the milestone a name".to_string());
    }
    let note = super::notes::get(pool, note_id).await?;
    if note.encrypted {
        return Err("Encrypted vault notes keep no version history".to_string());
    }
    let version = match snapshot_if_changed(pool, note_id, "milestone").await? {
        Some(v) => v,
        None => latest(pool, note_id)
            .await?
            .ok_or("There is nothing to save yet")?,
    };
    set_label(pool, &version.id, Some(label)).await?;
    set_pinned(pool, &version.id, true).await?;
    Ok(VersionMeta {
        id: version.id,
        title: version.title,
        created_at: version.created_at,
        cause: version.cause,
        label: Some(label.to_string()),
        pinned: true,
    })
}

/// Restore an earlier version. Rule 1: the current state is snapshotted
/// first if it is not already preserved. Rule 3: the restored state is then
/// recorded as a new version, so the restore itself is part of the history
/// and nothing is ever rewritten.
pub async fn restore(
    pool: &SqlitePool,
    note_id: &str,
    version_id: &str,
) -> Result<super::notes::Note, String> {
    let version = get(pool, version_id).await?;
    if version.note_id != note_id {
        return Err("That version belongs to a different note".to_string());
    }
    let _guard = super::note_lock(note_id).await;
    snapshot_if_changed(pool, note_id, "restore").await?;
    let note =
        super::notes::update(pool, note_id, Some(&version.title), Some(&version.body_md)).await?;
    let restored = Version {
        id: new_id("ver"),
        note_id: note_id.to_string(),
        title: note.title.clone(),
        body_md: note.body_md.clone(),
        created_at: now(),
        cause: "restore".to_string(),
        label: None,
        pinned: false,
    };
    insert(pool, &restored).await?;
    // Rule 6: comments re-find their text in the restored body; one whose
    // text no longer exists is kept and marked detached.
    super::comments::refind_all(pool, note_id, &note.body_md).await?;
    Ok(note)
}

/// Rule 4 thinning. For each note: every version from the last 30 days is
/// kept; older ones collapse to the newest per calendar day; versions with
/// a protected cause, and named or pinned ones (rule 8), are never dropped.
/// Returns how many were removed.
pub async fn thin(
    pool: &SqlitePool,
    now_utc: chrono::DateTime<chrono::Utc>,
) -> Result<u64, String> {
    let rows = sqlx::query_as::<_, (String, String, String, String, Option<String>, bool)>(
        "SELECT id, note_id, created_at, cause, label, pinned FROM note_versions",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let cutoff = now_utc - chrono::Duration::days(30);
    let mut keep: std::collections::HashMap<(String, String), (String, String)> =
        std::collections::HashMap::new();
    let mut drop: Vec<String> = Vec::new();

    for (id, note_id, created_at, cause, label, pinned) in rows {
        if PROTECTED_CAUSES.contains(&cause.as_str()) || pinned || label.is_some() {
            continue;
        }
        let Ok(stamp) = chrono::DateTime::parse_from_rfc3339(&created_at) else {
            continue;
        };
        let stamp = stamp.with_timezone(&chrono::Utc);
        if stamp >= cutoff {
            continue;
        }
        let day = stamp.format("%Y-%m-%d").to_string();
        let key = (note_id, day);
        match keep.get(&key) {
            Some((_, kept_at)) if kept_at.as_str() > created_at.as_str() => {
                drop.push(id);
            }
            Some((kept_id, _)) => {
                drop.push(kept_id.clone());
                keep.insert(key, (id, created_at));
            }
            None => {
                keep.insert(key, (id, created_at));
            }
        }
    }

    // One transaction, batched: one commit instead of one per row, and a
    // crash cannot leave the thinning half done.
    if drop.is_empty() {
        return Ok(0);
    }
    let mut removed = 0u64;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for batch in drop.chunks(500) {
        let marks = vec!["?"; batch.len()].join(", ");
        let sql = format!("DELETE FROM note_versions WHERE id IN ({marks})");
        let mut query = sqlx::query(&sql);
        for id in batch {
            query = query.bind(id);
        }
        removed += query
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(removed)
}

/// Test seam: insert a version with an explicit timestamp.
#[cfg(test)]
async fn insert_at(
    pool: &SqlitePool,
    note_id: &str,
    body: &str,
    created_at: &str,
    cause: &str,
) -> String {
    let id = new_id("ver");
    sqlx::query(
        "INSERT INTO note_versions (id, note_id, title, body_md, created_at, cause)
         VALUES (?, ?, '', ?, ?, ?)",
    )
    .bind(&id)
    .bind(note_id)
    .bind(body)
    .bind(created_at)
    .bind(cause)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool};

    /// Rule 2: repeated idle/close snapshots with no change produce one
    /// version, not one per keystroke.
    #[tokio::test]
    async fn rule2_idle_snapshots_are_idempotent() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("first draft"))
            .await
            .unwrap();
        assert!(snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap()
            .is_some());
        for _ in 0..5 {
            assert!(snapshot_if_changed(&pool, &note.id, "edit")
                .await
                .unwrap()
                .is_none());
        }
        notes::update(&pool, &note.id, None, Some("second draft"))
            .await
            .unwrap();
        assert!(snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap()
            .is_some());
        assert_eq!(list(&pool, &note.id).await.unwrap().len(), 2);
    }

    /// Rule 1: before a restore changes the note, the current state is
    /// preserved as a version.
    #[tokio::test]
    async fn rule1_restore_snapshots_the_current_state_first() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("original"))
            .await
            .unwrap();
        let v1 = snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap()
            .unwrap();
        notes::update(&pool, &note.id, None, Some("current work"))
            .await
            .unwrap();

        restore(&pool, &note.id, &v1.id).await.unwrap();

        let history = list(&pool, &note.id).await.unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].cause, "restore");
        // The pre-restore state was preserved before the note changed.
        let pre_state = get(&pool, &history[1].id).await.unwrap();
        assert_eq!(pre_state.body_md, "current work");
        assert_eq!(pre_state.cause, "restore");
        let restored = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(restored.body_md, "original");
    }

    /// Rule 3: restoring adds to history; the restored content matches the
    /// chosen version and no earlier version is rewritten.
    #[tokio::test]
    async fn rule3_history_is_only_added_to() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("v1 body"))
            .await
            .unwrap();
        let v1 = snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap()
            .unwrap();
        notes::update(&pool, &note.id, None, Some("v2 body"))
            .await
            .unwrap();
        snapshot_if_changed(&pool, &note.id, "edit").await.unwrap();

        restore(&pool, &note.id, &v1.id).await.unwrap();
        let history = list(&pool, &note.id).await.unwrap();
        assert_eq!(history.len(), 3);
        let unchanged = get(&pool, &v1.id).await.unwrap();
        assert_eq!(unchanged.body_md, "v1 body");
    }

    /// Rule 4: older than 30 days collapses to one per day; recent versions
    /// and protected causes are never thinned.
    #[tokio::test]
    async fn rule4_thinning_keeps_30_days_then_one_per_day() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        let now_utc = chrono::Utc::now();
        let day = |days_ago: i64, hour: u32| {
            (now_utc - chrono::Duration::days(days_ago))
                .format("%Y-%m-%d")
                .to_string()
                + &format!("T{hour:02}:00:00+00:00")
        };

        // 40 days ago: three versions the same day -> keep the newest.
        let old_keep = insert_at(&pool, &note.id, "old-3", &day(40, 3), "edit").await;
        insert_at(&pool, &note.id, "old-1", &day(40, 1), "edit").await;
        insert_at(&pool, &note.id, "old-2", &day(40, 2), "edit").await;
        // Rule 8: a pinned version survives even when it is not the day's
        // newest, and so does a named one.
        let pinned_old = insert_at(&pool, &note.id, "pinned", &day(40, 0), "edit").await;
        set_pinned(&pool, &pinned_old, true).await.unwrap();
        let named_old = insert_at(&pool, &note.id, "named", &day(39, 0), "edit").await;
        set_label(&pool, &named_old, Some("Before the rewrite"))
            .await
            .unwrap();
        // 39 days ago: a protected version plus two ordinary ones.
        let protected = insert_at(&pool, &note.id, "tool-write", &day(39, 1), "tool").await;
        insert_at(&pool, &note.id, "s", &day(39, 2), "suggestion").await;
        insert_at(&pool, &note.id, "e", &day(39, 3), "edit").await;
        let keep39 = insert_at(&pool, &note.id, "e2", &day(39, 4), "edit").await;
        // Recent: all kept.
        let recent = insert_at(&pool, &note.id, "recent", &day(2, 1), "edit").await;

        let removed = thin(&pool, now_utc).await.unwrap();
        assert_eq!(removed, 3);

        let ids: Vec<String> = list(&pool, &note.id)
            .await
            .unwrap()
            .into_iter()
            .map(|v| v.id)
            .collect();
        for kept in [
            &old_keep,
            &pinned_old,
            &named_old,
            &protected,
            &keep39,
            &recent,
        ] {
            assert!(ids.contains(kept), "{kept} should survive");
        }
        assert_eq!(ids.len(), 7);
    }

    /// Rule 8: a milestone names and pins the note's current state.
    #[tokio::test]
    async fn a_milestone_names_and_pins_the_current_state() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("draft"))
            .await
            .unwrap();

        let meta = save_milestone(&pool, &note.id, "First complete draft")
            .await
            .unwrap();
        assert_eq!(meta.label.as_deref(), Some("First complete draft"));
        assert!(meta.pinned);
        assert_eq!(meta.cause, "milestone");

        let history = list(&pool, &note.id).await.unwrap();
        assert_eq!(history.len(), 1);
        let v = get(&pool, &meta.id).await.unwrap();
        assert_eq!(v.body_md, "draft");
        assert!(v.pinned);
    }

    /// With nothing changed since the latest version, the milestone names
    /// that one — it never duplicates an identical row.
    #[tokio::test]
    async fn a_milestone_on_an_unchanged_note_names_the_latest_version() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("draft"))
            .await
            .unwrap();
        let v = snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap()
            .unwrap();

        let meta = save_milestone(&pool, &note.id, "Done").await.unwrap();
        assert_eq!(meta.id, v.id);
        let history = list(&pool, &note.id).await.unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].label.as_deref(), Some("Done"));
        assert!(history[0].pinned);
    }

    #[tokio::test]
    async fn a_milestone_needs_a_name_and_labels_round_trip() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "n").await.unwrap();
        notes::update(&pool, &note.id, None, Some("draft"))
            .await
            .unwrap();
        assert!(save_milestone(&pool, &note.id, "   ").await.is_err());

        let v = snapshot_if_changed(&pool, &note.id, "edit")
            .await
            .unwrap()
            .unwrap();
        set_label(&pool, &v.id, Some("  A name  ")).await.unwrap();
        assert_eq!(
            get(&pool, &v.id).await.unwrap().label.as_deref(),
            Some("A name")
        );
        // An empty name clears it; the pin stays independent.
        set_pinned(&pool, &v.id, true).await.unwrap();
        set_label(&pool, &v.id, Some("")).await.unwrap();
        let v = get(&pool, &v.id).await.unwrap();
        assert_eq!(v.label, None);
        assert!(v.pinned);
        set_pinned(&pool, &v.id, false).await.unwrap();
        assert!(!get(&pool, &v.id).await.unwrap().pinned);
        assert!(set_label(&pool, "ver_missing", Some("x")).await.is_err());
        assert!(set_pinned(&pool, "ver_missing", true).await.is_err());

        // Rule 8: encrypted vault notes refuse milestones and labels/pins.
        let secret = notes::create_note(&pool, Some(crate::db::VAULT), "s")
            .await
            .unwrap();
        sqlx::query("UPDATE notes SET encrypted = 1 WHERE id = ?")
            .bind(&secret.id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(save_milestone(&pool, &secret.id, "Draft").await.is_err());
        let stray = insert_at(&pool, &secret.id, "x", "2026-01-01T00:00:00+00:00", "edit").await;
        assert!(set_label(&pool, &stray, Some("Draft")).await.is_err());
        assert!(set_pinned(&pool, &stray, true).await.is_err());
    }

    #[tokio::test]
    async fn a_version_from_another_note_cannot_be_restored() {
        let pool = test_pool().await;
        let a = notes::create_note(&pool, None, "a").await.unwrap();
        let b = notes::create_note(&pool, None, "b").await.unwrap();
        notes::update(&pool, &a.id, None, Some("x")).await.unwrap();
        let va = snapshot_if_changed(&pool, &a.id, "edit")
            .await
            .unwrap()
            .unwrap();
        assert!(restore(&pool, &b.id, &va.id).await.is_err());
    }
}
