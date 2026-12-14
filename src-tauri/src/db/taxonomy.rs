//! Item taxonomy: 1 genre + schema type (+ optional main entity type) and
//! up to 4 subjects (1 starred primary) per note or source, plus sidebar trees,
//! combined filters, and saveable smart views. Vault notes are excluded from
//! every read and write.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::{new_id, notes, now, sources, subjects, VAULT};

pub const MAX_SUBJECTS_PER_ITEM: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemClassification {
    pub item_kind: String,
    pub item_id: String,
    pub genre_id: String,
    pub genre_name: String,
    pub schema_type: String,
    pub main_entity_type: Option<String>,
    pub set_by: String,
    pub confidence: f32,
    pub reason: String,
    pub confirmed_at: Option<String>,
    pub needs_look: bool,
    pub needs_look_reason: Option<String>,
    pub sorted_word_count: i64,
    pub sorted_fingerprint: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemSubjectView {
    pub subject_id: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub is_primary: bool,
    pub set_by: String,
    pub confidence: f32,
    pub reason: String,
    pub confirmed_at: Option<String>,
    pub assigned_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemTaxonomy {
    pub classification: Option<ItemClassification>,
    pub subjects: Vec<ItemSubjectView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidebarChildCount {
    pub id: String,
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidebarGenre {
    pub id: String,
    pub name: String,
    pub family: String,
    pub count: i64,
    pub latest_at: String,
    pub subjects: Vec<SidebarChildCount>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidebarSubject {
    pub id: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub count: i64,
    pub latest_at: String,
    pub genres: Vec<SidebarChildCount>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidebarTaxonomy {
    pub needs_look_count: i64,
    pub genres: Vec<SidebarGenre>,
    pub subjects: Vec<SidebarSubject>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemFilter {
    pub genre_id: Option<String>,
    pub schema_type: Option<String>,
    pub subject_ids: Vec<String>,
    pub folder_id: Option<String>,
    pub needs_look: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FilteredNote {
    #[serde(flatten)]
    pub summary: notes::NoteSummary,
    pub genre_id: Option<String>,
    pub genre_name: Option<String>,
    pub primary_subject: Option<String>,
    pub needs_look: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FilteredSource {
    #[serde(flatten)]
    pub source: sources::Source,
    pub genre_id: Option<String>,
    pub genre_name: Option<String>,
    pub primary_subject: Option<String>,
    pub needs_look: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FilteredItems {
    pub notes: Vec<FilteredNote>,
    pub sources: Vec<FilteredSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartView {
    pub id: String,
    pub name: String,
    pub filter: ItemFilter,
    pub created_at: String,
}

fn genre_name(genre_id: &str) -> String {
    bacon_taxonomy::find_genre(genre_id)
        .map(|g| g.name.to_string())
        .unwrap_or_else(|| "Note".to_string())
}

async fn item_in_vault(pool: &SqlitePool, kind: &str, id: &str) -> Result<bool, String> {
    match kind {
        "note" => notes::in_vault(pool, id).await,
        "source" => sources::in_vault(pool, id).await,
        _ => Ok(false),
    }
}

/// Refuse any taxonomy read/write on a Vault item or the writing-partner style sheet.
async fn ensure_not_vault(pool: &SqlitePool, kind: &str, id: &str) -> Result<(), String> {
    if item_in_vault(pool, kind, id).await? {
        return Err("Vault items are never sorted or tagged".to_string());
    }
    if kind == "note" && notes::is_style_sheet(pool, id).await? {
        return Err("The style sheet is excluded from genres and subjects".to_string());
    }
    Ok(())
}

pub async fn get_classification(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
) -> Result<Option<ItemClassification>, String> {
    if item_in_vault(pool, kind, id).await?
        || (kind == "note" && notes::is_style_sheet(pool, id).await?)
    {
        return Ok(None);
    }
    let row = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            f64,
            String,
            Option<String>,
            i64,
            Option<String>,
            i64,
            String,
            String,
        ),
    >(
        "SELECT item_kind, item_id, genre_id, schema_type, main_entity_type, set_by, confidence,
                reason, confirmed_at, needs_look, needs_look_reason, sorted_word_count,
                sorted_fingerprint, updated_at
         FROM item_classifications
         WHERE item_kind = ? AND item_id = ?",
    )
    .bind(kind)
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.map(|r| ItemClassification {
        genre_name: genre_name(&r.2),
        item_kind: r.0,
        item_id: r.1,
        genre_id: r.2,
        schema_type: r.3,
        main_entity_type: r.4,
        set_by: r.5,
        confidence: r.6 as f32,
        reason: r.7,
        confirmed_at: r.8,
        needs_look: r.9 != 0,
        needs_look_reason: r.10,
        sorted_word_count: r.11,
        sorted_fingerprint: r.12,
        updated_at: r.13,
    }))
}

pub async fn get_item_subjects(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
) -> Result<Vec<ItemSubjectView>, String> {
    if item_in_vault(pool, kind, id).await?
        || (kind == "note" && notes::is_style_sheet(pool, id).await?)
    {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            i64,
            String,
            f64,
            String,
            Option<String>,
            String,
        ),
    >(
        "SELECT s.id, s.name, s.description, s.status, isub.is_primary, isub.set_by,
                isub.confidence, isub.reason, isub.confirmed_at, isub.assigned_at
         FROM item_subjects isub
         JOIN subjects s ON s.id = isub.subject_id
         WHERE isub.item_kind = ? AND isub.item_id = ?
         ORDER BY isub.is_primary DESC, isub.assigned_at ASC, s.name COLLATE NOCASE",
    )
    .bind(kind)
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| ItemSubjectView {
            subject_id: r.0,
            name: r.1,
            description: r.2,
            status: r.3,
            is_primary: r.4 != 0,
            set_by: r.5,
            confidence: r.6 as f32,
            reason: r.7,
            confirmed_at: r.8,
            assigned_at: r.9,
        })
        .collect())
}

pub async fn get_item_taxonomy(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
) -> Result<ItemTaxonomy, String> {
    let classification = get_classification(pool, kind, id).await?;
    let subjects = get_item_subjects(pool, kind, id).await?;
    Ok(ItemTaxonomy {
        classification,
        subjects,
    })
}

/// Set or update an item's genre + schema type (+ main entity type).
#[allow(clippy::too_many_arguments)]
pub async fn set_genre(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
    genre_id: &str,
    schema_type: Option<&str>,
    main_entity_type: Option<&str>,
    set_by: &str,
    confidence: f32,
    reason: &str,
    unsure_genre: bool,
    word_count: Option<i64>,
    fingerprint: Option<&str>,
) -> Result<ItemClassification, String> {
    ensure_not_vault(pool, kind, id).await?;
    let (genre, resolved_schema, resolved_entity) =
        bacon_taxonomy::normalize_classification(genre_id, schema_type, main_entity_type);
    let stamp = now();
    let existing = get_classification(pool, kind, id).await?;
    let subj_count = get_item_subjects(pool, kind, id).await?.len();
    let wc = word_count
        .or_else(|| existing.as_ref().map(|e| e.sorted_word_count))
        .unwrap_or(0);
    let fp = fingerprint
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|e| e.sorted_fingerprint.clone()))
        .unwrap_or_default();
    let confirmed_at = if set_by == "user" {
        Some(stamp.clone())
    } else if existing.as_ref().is_some_and(|e| e.genre_id == genre.id) {
        existing.as_ref().and_then(|e| e.confirmed_at.clone())
    } else {
        None
    };

    let (needs_look, needs_look_reason) =
        compute_needs_look(set_by != "user" && unsure_genre, subj_count == 0, wc >= 50);

    sqlx::query(
        "INSERT INTO item_classifications
         (item_kind, item_id, genre_id, schema_type, main_entity_type, set_by, confidence, reason,
          confirmed_at, needs_look, needs_look_reason, sorted_word_count, sorted_fingerprint, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(item_kind, item_id) DO UPDATE SET
           genre_id = excluded.genre_id,
           schema_type = excluded.schema_type,
           main_entity_type = excluded.main_entity_type,
           set_by = excluded.set_by,
           confidence = excluded.confidence,
           reason = excluded.reason,
           confirmed_at = excluded.confirmed_at,
           needs_look = excluded.needs_look,
           needs_look_reason = excluded.needs_look_reason,
           sorted_word_count = excluded.sorted_word_count,
           sorted_fingerprint = excluded.sorted_fingerprint,
           updated_at = excluded.updated_at",
    )
    .bind(kind)
    .bind(id)
    .bind(genre.id)
    .bind(resolved_schema)
    .bind(resolved_entity)
    .bind(set_by)
    .bind(confidence as f64)
    .bind(reason.trim())
    .bind(&confirmed_at)
    .bind(i64::from(needs_look))
    .bind(&needs_look_reason)
    .bind(wc)
    .bind(&fp)
    .bind(&stamp)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    get_classification(pool, kind, id)
        .await?
        .ok_or_else(|| "Classification could not be read".to_string())
}

fn compute_needs_look(
    unsure_genre: bool,
    no_subjects: bool,
    eligible: bool,
) -> (bool, Option<String>) {
    if !eligible {
        return (false, None);
    }
    match (unsure_genre, no_subjects) {
        (true, true) => (true, Some("both".to_string())),
        (true, false) => (true, Some("unsure_genre".to_string())),
        (false, true) => (true, Some("no_subject".to_string())),
        (false, false) => (false, None),
    }
}

/// Recompute `needs_look` after subjects change.
pub async fn recompute_needs_look(pool: &SqlitePool, kind: &str, id: &str) -> Result<(), String> {
    let Some(cls) = get_classification(pool, kind, id).await? else {
        return Ok(());
    };
    let unsure_genre = cls.set_by != "user"
        && matches!(
            cls.needs_look_reason.as_deref(),
            Some("unsure_genre") | Some("both")
        );
    let subj_count = get_item_subjects(pool, kind, id).await?.len();
    let (nl, reason) =
        compute_needs_look(unsure_genre, subj_count == 0, cls.sorted_word_count >= 50);
    sqlx::query(
        "UPDATE item_classifications SET needs_look = ?, needs_look_reason = ?
         WHERE item_kind = ? AND item_id = ?",
    )
    .bind(i64::from(nl))
    .bind(reason)
    .bind(kind)
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Attach a subject to an item. Respects the cap of 4 subjects per item,
/// guarantees 1 primary when any exist, and promotes provisional subjects.
#[allow(clippy::too_many_arguments)]
pub async fn add_subject(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
    subject_id: &str,
    is_primary: bool,
    set_by: &str,
    confidence: f32,
    reason: &str,
) -> Result<(), String> {
    ensure_not_vault(pool, kind, id).await?;
    let _ = subjects::get(pool, subject_id).await?;
    let current = get_item_subjects(pool, kind, id).await?;
    let already = current.iter().find(|s| s.subject_id == subject_id);
    if already.is_none() && current.len() >= MAX_SUBJECTS_PER_ITEM {
        return Err(format!(
            "An item can carry at most {MAX_SUBJECTS_PER_ITEM} subjects — remove one first"
        ));
    }

    let make_primary = is_primary || (current.is_empty() && already.is_none());
    let stamp = now();
    let confirmed_at = if set_by == "user" {
        Some(stamp.clone())
    } else {
        None
    };

    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    if make_primary {
        sqlx::query("UPDATE item_subjects SET is_primary = 0 WHERE item_kind = ? AND item_id = ?")
            .bind(kind)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    sqlx::query(
        "INSERT INTO item_subjects
         (item_kind, item_id, subject_id, is_primary, set_by, confidence, reason, confirmed_at, assigned_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(item_kind, item_id, subject_id) DO UPDATE SET
           is_primary = CASE WHEN excluded.is_primary = 1 THEN 1 ELSE item_subjects.is_primary END,
           set_by = CASE WHEN excluded.set_by = 'user' THEN 'user' ELSE item_subjects.set_by END,
           confirmed_at = COALESCE(excluded.confirmed_at, item_subjects.confirmed_at)",
    )
    .bind(kind)
    .bind(id)
    .bind(subject_id)
    .bind(i64::from(make_primary))
    .bind(set_by)
    .bind(confidence as f64)
    .bind(reason.trim())
    .bind(&confirmed_at)
    .bind(&stamp)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;

    if set_by == "user" {
        subjects::set_established(pool, subject_id).await?;
    } else {
        subjects::maybe_promote(pool, subject_id).await?;
    }
    recompute_needs_look(pool, kind, id).await?;
    Ok(())
}

pub async fn remove_subject(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
    subject_id: &str,
) -> Result<(), String> {
    ensure_not_vault(pool, kind, id).await?;
    sqlx::query("DELETE FROM item_subjects WHERE item_kind = ? AND item_id = ? AND subject_id = ?")
        .bind(kind)
        .bind(id)
        .bind(subject_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

    // If the removed subject was primary, star the first remaining subject.
    let remaining = get_item_subjects(pool, kind, id).await?;
    if !remaining.is_empty() && !remaining.iter().any(|s| s.is_primary) {
        sqlx::query(
            "UPDATE item_subjects SET is_primary = 1
             WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
        )
        .bind(kind)
        .bind(id)
        .bind(&remaining[0].subject_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    recompute_needs_look(pool, kind, id).await?;
    Ok(())
}

pub async fn set_primary_subject(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
    subject_id: &str,
) -> Result<(), String> {
    ensure_not_vault(pool, kind, id).await?;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("UPDATE item_subjects SET is_primary = 0 WHERE item_kind = ? AND item_id = ?")
        .bind(kind)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    let res = sqlx::query(
        "UPDATE item_subjects SET is_primary = 1
         WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
    )
    .bind(kind)
    .bind(id)
    .bind(subject_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    if res.rows_affected() == 0 {
        return Err("That subject is not assigned to this item".to_string());
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// User confirms a model-set genre and/or subject(s): boosts precedent weight,
/// promotes any provisional subjects to established, and clears Needs a look
/// for confirmed unsure genres.
pub async fn confirm_item(
    pool: &SqlitePool,
    kind: &str,
    id: &str,
    subject_id: Option<&str>,
) -> Result<(), String> {
    ensure_not_vault(pool, kind, id).await?;
    let stamp = now();
    match subject_id {
        Some(sid) => {
            sqlx::query(
                "UPDATE item_subjects SET confirmed_at = ?
                 WHERE item_kind = ? AND item_id = ? AND subject_id = ?",
            )
            .bind(&stamp)
            .bind(kind)
            .bind(id)
            .bind(sid)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
            subjects::set_established(pool, sid).await?;
        }
        None => {
            sqlx::query(
                "UPDATE item_classifications SET confirmed_at = ?,
                 needs_look_reason = CASE WHEN needs_look_reason = 'both' THEN 'no_subject'
                                          WHEN needs_look_reason = 'unsure_genre' THEN NULL
                                          ELSE needs_look_reason END,
                 needs_look = CASE WHEN needs_look_reason = 'both' THEN 1
                                   WHEN needs_look_reason = 'unsure_genre' THEN 0
                                   ELSE needs_look END
                 WHERE item_kind = ? AND item_id = ?",
            )
            .bind(&stamp)
            .bind(kind)
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Summary for the 3-mode sidebar (`Genre`, `Subject`, `Folders`).
/// Empty genres are hidden. All subjects are shown together (no Emerging split).
pub async fn sidebar_summary(pool: &SqlitePool) -> Result<SidebarTaxonomy, String> {
    let needs_look_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM item_classifications ic
         LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
         LEFT JOIN sources s ON ic.item_kind = 'source' AND s.id = ic.item_id
         WHERE ic.needs_look = 1
           AND ic.sorted_word_count >= 50
           AND ((ic.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
             OR (ic.item_kind = 'source' AND s.id IS NOT NULL AND s.folder_id <> ?))",
    )
    .bind(VAULT)
    .bind(VAULT)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;

    // Every non-vault item with a classification (note or source).
    let class_rows = sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT ic.item_kind, ic.item_id, ic.genre_id, COALESCE(n.updated_at, s.imported_at, ic.updated_at)
         FROM item_classifications ic
         LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
         LEFT JOIN sources s ON ic.item_kind = 'source' AND s.id = ic.item_id
         WHERE (ic.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
            OR (ic.item_kind = 'source' AND s.id IS NOT NULL)",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut item_genre: HashMap<(String, String), String> = HashMap::new();
    let mut genre_counts: HashMap<String, i64> = HashMap::new();
    let mut genre_latest: HashMap<String, String> = HashMap::new();
    for (kind, id, gid, ts) in class_rows {
        item_genre.insert((kind, id), gid.clone());
        *genre_counts.entry(gid.clone()).or_insert(0) += 1;
        genre_latest
            .entry(gid)
            .and_modify(|cur| {
                if ts > *cur {
                    *cur = ts.clone();
                }
            })
            .or_insert(ts);
    }

    let all_subjects = subjects::list(pool).await?;
    let subj_by_id: HashMap<String, &subjects::Subject> =
        all_subjects.iter().map(|s| (s.id.clone(), s)).collect();

    let sub_rows = sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT isub.item_kind, isub.item_id, isub.subject_id,
                COALESCE(n.updated_at, s.imported_at, isub.assigned_at)
         FROM item_subjects isub
         LEFT JOIN notes n ON isub.item_kind = 'note' AND n.id = isub.item_id
         LEFT JOIN sources s ON isub.item_kind = 'source' AND s.id = isub.item_id
         WHERE (isub.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
            OR (isub.item_kind = 'source' AND s.id IS NOT NULL)",
    )
    .bind(VAULT)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut subj_counts: HashMap<String, i64> = HashMap::new();
    let mut subj_latest: HashMap<String, String> = HashMap::new();
    let mut genre_subj_counts: HashMap<(String, String), i64> = HashMap::new();
    for (kind, id, sid, ts) in sub_rows {
        *subj_counts.entry(sid.clone()).or_insert(0) += 1;
        subj_latest
            .entry(sid.clone())
            .and_modify(|cur| {
                if ts > *cur {
                    *cur = ts.clone();
                }
            })
            .or_insert(ts);
        if let Some(gid) = item_genre.get(&(kind, id)) {
            *genre_subj_counts.entry((gid.clone(), sid)).or_insert(0) += 1;
        }
    }

    let mut by_genre: HashMap<String, Vec<(String, i64)>> = HashMap::new();
    let mut by_subject: HashMap<String, Vec<(String, i64)>> = HashMap::new();
    for ((gid, sid), count) in genre_subj_counts {
        by_genre
            .entry(gid.clone())
            .or_default()
            .push((sid.clone(), count));
        by_subject.entry(sid).or_default().push((gid, count));
    }

    let mut genres: Vec<SidebarGenre> = genre_counts
        .into_iter()
        .filter(|(_, c)| *c > 0)
        .map(|(gid, count)| {
            let def = bacon_taxonomy::find_genre(&gid);
            let mut child_subjects: Vec<SidebarChildCount> = by_genre
                .remove(&gid)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(sid, c)| {
                    subj_by_id.get(&sid).map(|s| SidebarChildCount {
                        id: sid,
                        name: s.name.clone(),
                        count: c,
                    })
                })
                .collect();
            child_subjects.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
            SidebarGenre {
                name: def
                    .map(|g| g.name.to_string())
                    .unwrap_or_else(|| gid.clone()),
                family: def
                    .map(|g| g.family.label().to_string())
                    .unwrap_or_default(),
                latest_at: genre_latest.remove(&gid).unwrap_or_default(),
                id: gid,
                count,
                subjects: child_subjects,
            }
        })
        .collect();
    genres.sort_by(|a, b| {
        b.latest_at
            .cmp(&a.latest_at)
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut subjects_out: Vec<SidebarSubject> = all_subjects
        .iter()
        .map(|s| {
            let count = subj_counts.get(&s.id).copied().unwrap_or(0);
            let latest_at = subj_latest
                .get(&s.id)
                .cloned()
                .unwrap_or_else(|| s.updated_at.clone());
            let mut child_genres: Vec<SidebarChildCount> = by_subject
                .remove(&s.id)
                .unwrap_or_default()
                .into_iter()
                .map(|(gid, c)| SidebarChildCount {
                    name: genre_name(&gid),
                    id: gid,
                    count: c,
                })
                .collect();
            child_genres.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
            SidebarSubject {
                id: s.id.clone(),
                name: s.name.clone(),
                description: s.description.clone(),
                status: s.status.clone(),
                count,
                latest_at,
                genres: child_genres,
            }
        })
        .collect();
    subjects_out.sort_by(|a, b| {
        b.latest_at
            .cmp(&a.latest_at)
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(SidebarTaxonomy {
        needs_look_count,
        genres,
        subjects: subjects_out,
    })
}

/// Combined filter query over notes and sources. Never exposes the Vault unless
/// `filter.folder_id == Some("vault")` explicitly.
pub async fn list_filtered_items(
    pool: &SqlitePool,
    filter: &ItemFilter,
) -> Result<FilteredItems, String> {
    let schema_descendants: Option<Vec<&'static str>> = filter
        .schema_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(bacon_taxonomy::descendants);

    // Load notes (re-using notes::list for Vault sealing/title handling).
    let base_notes = notes::list(pool, filter.folder_id.as_deref(), None).await?;
    let base_sources = if filter.folder_id.as_deref() == Some(VAULT) {
        Vec::new()
    } else {
        sources::list(pool, filter.folder_id.as_deref()).await?
    };

    // Load classifications & subjects scoped to the active folder (skipping
    // entirely for Vault or when there are no candidate items).
    let mut cls_map: HashMap<(String, String), (String, String, bool)> = HashMap::new();
    let mut item_subj_ids: HashMap<(String, String), HashSet<String>> = HashMap::new();
    let mut item_primary_subj: HashMap<(String, String), String> = HashMap::new();

    if filter.folder_id.as_deref() != Some(VAULT)
        && (!base_notes.is_empty() || !base_sources.is_empty())
    {
        let class_rows: Vec<(String, String, String, String, i64)> =
            if let Some(fid) = filter.folder_id.as_deref() {
                sqlx::query_as(
                    "SELECT ic.item_kind, ic.item_id, ic.genre_id, ic.schema_type, ic.needs_look
                     FROM item_classifications ic
                     LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
                     LEFT JOIN sources s ON ic.item_kind = 'source' AND s.id = ic.item_id
                     WHERE (ic.item_kind = 'note' AND n.folder_id = ?)
                        OR (ic.item_kind = 'source' AND s.folder_id = ?)",
                )
                .bind(fid)
                .bind(fid)
                .fetch_all(pool)
                .await
                .map_err(|e| e.to_string())?
            } else {
                sqlx::query_as(
                    "SELECT ic.item_kind, ic.item_id, ic.genre_id, ic.schema_type, ic.needs_look
                     FROM item_classifications ic
                     LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
                     LEFT JOIN sources s ON ic.item_kind = 'source' AND s.id = ic.item_id
                     WHERE (ic.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
                        OR (ic.item_kind = 'source' AND s.id IS NOT NULL AND s.folder_id <> ?)",
                )
                .bind(VAULT)
                .bind(VAULT)
                .fetch_all(pool)
                .await
                .map_err(|e| e.to_string())?
            };
        for (k, id, gid, st, nl) in class_rows {
            cls_map.insert((k, id), (gid, st, nl != 0));
        }

        let subj_rows: Vec<(String, String, String, String, i64)> =
            if let Some(fid) = filter.folder_id.as_deref() {
                sqlx::query_as(
                    "SELECT isub.item_kind, isub.item_id, isub.subject_id, s.name, isub.is_primary
                     FROM item_subjects isub
                     JOIN subjects s ON s.id = isub.subject_id
                     LEFT JOIN notes n ON isub.item_kind = 'note' AND n.id = isub.item_id
                     LEFT JOIN sources src ON isub.item_kind = 'source' AND src.id = isub.item_id
                     WHERE (isub.item_kind = 'note' AND n.folder_id = ?)
                        OR (isub.item_kind = 'source' AND src.folder_id = ?)
                     ORDER BY isub.is_primary DESC, isub.assigned_at ASC",
                )
                .bind(fid)
                .bind(fid)
                .fetch_all(pool)
                .await
                .map_err(|e| e.to_string())?
            } else {
                sqlx::query_as(
                    "SELECT isub.item_kind, isub.item_id, isub.subject_id, s.name, isub.is_primary
                     FROM item_subjects isub
                     JOIN subjects s ON s.id = isub.subject_id
                     LEFT JOIN notes n ON isub.item_kind = 'note' AND n.id = isub.item_id
                     LEFT JOIN sources src ON isub.item_kind = 'source' AND src.id = isub.item_id
                     WHERE (isub.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
                        OR (isub.item_kind = 'source' AND src.id IS NOT NULL AND src.folder_id <> ?)
                     ORDER BY isub.is_primary DESC, isub.assigned_at ASC",
                )
                .bind(VAULT)
                .bind(VAULT)
                .fetch_all(pool)
                .await
                .map_err(|e| e.to_string())?
            };
        for (k, id, sid, sname, is_pri) in subj_rows {
            item_subj_ids
                .entry((k.clone(), id.clone()))
                .or_default()
                .insert(sid);
            if is_pri != 0 {
                item_primary_subj.insert((k, id), sname);
            }
        }
    }

    let matches = |kind: &str, id: &str| -> bool {
        let key = (kind.to_string(), id.to_string());
        let cls = cls_map.get(&key);
        if let Some(gid) = filter.genre_id.as_deref() {
            if cls.map(|c| c.0.as_str()) != Some(gid) {
                return false;
            }
        }
        if let Some(allowed_schemas) = &schema_descendants {
            let Some((_, st, _)) = cls else {
                return false;
            };
            if !allowed_schemas.iter().any(|a| a.eq_ignore_ascii_case(st)) {
                return false;
            }
        }
        if filter.needs_look && !cls.is_some_and(|c| c.2) {
            return false;
        }
        if !filter.subject_ids.is_empty() {
            let Some(held) = item_subj_ids.get(&key) else {
                return false;
            };
            if !filter.subject_ids.iter().all(|sid| held.contains(sid)) {
                return false;
            }
        }
        true
    };

    let notes_out = base_notes
        .into_iter()
        .filter(|n| matches("note", &n.id))
        .map(|summary| {
            let key = ("note".to_string(), summary.id.clone());
            let cls = cls_map.get(&key);
            FilteredNote {
                genre_id: cls.map(|c| c.0.clone()),
                genre_name: cls.map(|c| genre_name(&c.0)),
                primary_subject: item_primary_subj.get(&key).cloned(),
                needs_look: cls.is_some_and(|c| c.2),
                summary,
            }
        })
        .collect();

    let sources_out = base_sources
        .into_iter()
        .filter(|s| matches("source", &s.id))
        .map(|source| {
            let key = ("source".to_string(), source.id.clone());
            let cls = cls_map.get(&key);
            FilteredSource {
                genre_id: cls.map(|c| c.0.clone()),
                genre_name: cls.map(|c| genre_name(&c.0)),
                primary_subject: item_primary_subj.get(&key).cloned(),
                needs_look: cls.is_some_and(|c| c.2),
                source,
            }
        })
        .collect();

    Ok(FilteredItems {
        notes: notes_out,
        sources: sources_out,
    })
}

// ------------------------------------------------------------------ smart views

pub async fn list_smart_views(pool: &SqlitePool) -> Result<Vec<SmartView>, String> {
    let rows = sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT id, name, filter_json, created_at FROM smart_views ORDER BY name COLLATE NOCASE",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, name, json, created_at)| SmartView {
            id,
            name,
            filter: serde_json::from_str(&json).unwrap_or_default(),
            created_at,
        })
        .collect())
}

pub async fn create_smart_view(
    pool: &SqlitePool,
    name: &str,
    filter: &ItemFilter,
) -> Result<SmartView, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A smart view needs a name".to_string());
    }
    let view = SmartView {
        id: new_id("sview"),
        name: name.to_string(),
        filter: filter.clone(),
        created_at: now(),
    };
    sqlx::query("INSERT INTO smart_views (id, name, filter_json, created_at) VALUES (?, ?, ?, ?)")
        .bind(&view.id)
        .bind(&view.name)
        .bind(serde_json::to_string(&view.filter).map_err(|e| e.to_string())?)
        .bind(&view.created_at)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(view)
}

pub async fn delete_smart_view(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM smart_views WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, notes, subjects, test_pool, VAULT};

    #[tokio::test]
    async fn vault_notes_are_excluded_from_taxonomy_queries_and_writes() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Draft").await.unwrap();
        let subj = subjects::create_or_get(&pool, "Policy", "", "established", "user")
            .await
            .unwrap();
        set_genre(
            &pool,
            "note",
            &note.id,
            "op-ed",
            None,
            None,
            "user",
            1.0,
            "manual",
            false,
            Some(120),
            None,
        )
        .await
        .unwrap();
        add_subject(
            &pool, "note", &note.id, &subj.id, true, "user", 1.0, "manual",
        )
        .await
        .unwrap();

        notes::move_note(&pool, &note.id, VAULT).await.unwrap();

        assert!(get_classification(&pool, "note", &note.id)
            .await
            .unwrap()
            .is_none());
        assert!(get_item_subjects(&pool, "note", &note.id)
            .await
            .unwrap()
            .is_empty());
        assert!(set_genre(
            &pool, "note", &note.id, "note", None, None, "user", 1.0, "", false, None, None
        )
        .await
        .is_err());
        assert!(
            add_subject(&pool, "note", &note.id, &subj.id, false, "user", 1.0, "")
                .await
                .is_err()
        );

        let side = sidebar_summary(&pool).await.unwrap();
        assert!(side.genres.is_empty());
        assert_eq!(side.needs_look_count, 0);
    }

    #[tokio::test]
    async fn subject_cap_and_primary_promotion_work() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Essay").await.unwrap();
        let mut sids = Vec::new();
        for name in ["One", "Two", "Three", "Four", "Five"] {
            sids.push(
                subjects::create_or_get(&pool, name, "", "provisional", "model")
                    .await
                    .unwrap()
                    .id,
            );
        }
        for sid in &sids[..4] {
            add_subject(&pool, "note", &note.id, sid, false, "model", 0.9, "fit")
                .await
                .unwrap();
        }
        assert!(
            add_subject(&pool, "note", &note.id, &sids[4], false, "model", 0.9, "fit")
                .await
                .is_err()
        );
        let held = get_item_subjects(&pool, "note", &note.id).await.unwrap();
        assert_eq!(held.len(), 4);
        assert!(held[0].is_primary);

        remove_subject(&pool, "note", &note.id, &sids[0])
            .await
            .unwrap();
        let after = get_item_subjects(&pool, "note", &note.id).await.unwrap();
        assert_eq!(after.len(), 3);
        assert!(after.iter().any(|s| s.is_primary));
    }

    #[tokio::test]
    async fn combined_filters_and_schema_ancestors_work() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let op = notes::create_note(&pool, Some(&folder.id), "Op-ed 1")
            .await
            .unwrap();
        let rec = notes::create_note(&pool, Some(&folder.id), "Bread")
            .await
            .unwrap();
        let ai = subjects::create_or_get(&pool, "AI in education", "", "established", "user")
            .await
            .unwrap();

        set_genre(
            &pool,
            "note",
            &op.id,
            "op-ed",
            Some("OpinionNewsArticle"),
            None,
            "model:test",
            0.9,
            "argument",
            false,
            Some(200),
            None,
        )
        .await
        .unwrap();
        add_subject(
            &pool,
            "note",
            &op.id,
            &ai.id,
            true,
            "model:test",
            0.9,
            "topic",
        )
        .await
        .unwrap();
        set_genre(
            &pool,
            "note",
            &rec.id,
            "recipe",
            Some("Recipe"),
            None,
            "model:test",
            0.9,
            "ingredients",
            false,
            Some(200),
            None,
        )
        .await
        .unwrap();

        let articles = list_filtered_items(
            &pool,
            &ItemFilter {
                schema_type: Some("Article".into()),
                subject_ids: vec![ai.id.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(articles.notes.len(), 1);
        assert_eq!(articles.notes[0].summary.id, op.id);
    }
}
