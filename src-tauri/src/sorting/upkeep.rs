//! Automatic subject upkeep:
//! - Near-duplicate merges (vector cosine >= 0.90 or normalized stem match),
//!   respecting `rejected_merges`, absorbing provisional into established.
//! - Broad-subject splitting for oversized subjects with distinct vector clusters,
//!   preserving `'user'`-locked memberships.
//!
//! Every merge and split writes an undoable `sorting_log` entry and metric.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

use crate::db::sorting_log::UndoPayload;
use crate::db::subjects::MergeItemSnapshot;
use crate::db::{new_id, now, sorting_log, subjects, taxonomy, vectors, VAULT};

pub const SPLIT_REJECT_SENTINEL: &str = "__split__";

const NEAR_DUP_COSINE: f32 = 0.90;
const SPLIT_MIN_ITEMS: i64 = 25;
const SPLIT_MAX_SHARE_PCT: i64 = 40;
const SPLIT_MAX_CENTROID_COSINE: f32 = 0.72;

#[derive(Debug, Clone, Serialize)]
pub struct UpkeepSummary {
    pub batch_id: String,
    pub merges_applied: usize,
    pub splits_applied: usize,
}

fn canonical_pair<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

async fn load_rejected_set(pool: &SqlitePool) -> Result<HashSet<(String, String)>, String> {
    let rows =
        sqlx::query_as::<_, (String, String)>("SELECT subject_a, subject_b FROM rejected_merges")
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().collect())
}

async fn record_rejected_pair(pool: &SqlitePool, a: &str, b: &str) -> Result<(), String> {
    let (sa, sb) = canonical_pair(a, b);
    sqlx::query(
        "INSERT INTO rejected_merges (subject_a, subject_b, at) VALUES (?, ?, ?)
         ON CONFLICT(subject_a, subject_b) DO NOTHING",
    )
    .bind(sa)
    .bind(sb)
    .bind(now())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn title_case_word(w: &str) -> String {
    let mut chars = w.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn cluster_label_and_desc(
    parent_name: &str,
    own_terms: &[String],
    other_terms: &[String],
    fallback_tag: &str,
) -> (String, String) {
    let parent_words: HashSet<String> = parent_name
        .split(|c: char| !c.is_alphanumeric())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let other_set: HashSet<&str> = other_terms.iter().map(String::as_str).collect();

    let distinctive: Vec<&str> = own_terms
        .iter()
        .map(String::as_str)
        .filter(|t| !parent_words.contains(*t) && !other_set.contains(*t))
        .collect();
    let chosen: Vec<&str> = if !distinctive.is_empty() {
        distinctive
    } else {
        own_terms
            .iter()
            .map(String::as_str)
            .filter(|t| !parent_words.contains(*t))
            .collect()
    };

    let label = if chosen.is_empty() {
        format!("{parent_name} — {fallback_tag}")
    } else {
        let head: Vec<String> = chosen.iter().take(2).map(|w| title_case_word(w)).collect();
        format!("{parent_name} — {}", head.join(" & "))
    };
    let desc = if chosen.is_empty() {
        format!("Distinct {fallback_tag} sub-topic split from {parent_name}.")
    } else {
        let kws: Vec<&str> = chosen.into_iter().take(6).collect();
        format!("Sub-topic of {parent_name} focusing on {}.", kws.join(", "))
    };
    (label, desc)
}

#[cfg(test)]
async fn is_rejected_merge(pool: &SqlitePool, a: &str, b: &str) -> Result<bool, String> {
    let (sa, sb) = canonical_pair(a, b);
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM rejected_merges WHERE subject_a = ? AND subject_b = ?",
    )
    .bind(sa)
    .bind(sb)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(count > 0)
}

fn normalized_stem(raw: &str) -> String {
    let clean: String = raw
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    if clean.len() > 4 && clean.ends_with("ies") {
        format!("{}y", &clean[..clean.len() - 3])
    } else if clean.len() > 4 && clean.ends_with("es") {
        clean[..clean.len() - 2].to_string()
    } else if clean.len() > 3 && clean.ends_with('s') {
        clean[..clean.len() - 1].to_string()
    } else {
        clean
    }
}

fn pick_survivor<'a>(
    a: &'a subjects::SubjectSummary,
    b: &'a subjects::SubjectSummary,
) -> (&'a subjects::SubjectSummary, &'a subjects::SubjectSummary) {
    let a_est = a.status == "established";
    let b_est = b.status == "established";
    if a_est != b_est {
        return if a_est { (a, b) } else { (b, a) };
    }
    if a.item_count != b.item_count {
        return if a.item_count > b.item_count {
            (a, b)
        } else {
            (b, a)
        };
    }
    if a.id <= b.id {
        (a, b)
    } else {
        (b, a)
    }
}

async fn active_vector_model(pool: &SqlitePool) -> Option<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT model FROM subject_vectors GROUP BY model ORDER BY COUNT(*) DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

pub async fn run_subject_upkeep(
    app: Option<&AppHandle>,
    pool: &SqlitePool,
) -> Result<UpkeepSummary, String> {
    let batch_id = new_id("upkeep");
    let merges_applied = auto_merge_duplicates(pool, &batch_id).await?;
    let splits_applied = auto_split_broad_subjects(pool, &batch_id).await?;
    if merges_applied > 0 || splits_applied > 0 {
        if let Some(h) = app {
            let _ = h.emit("db://changed", ());
        }
    }
    Ok(UpkeepSummary {
        batch_id,
        merges_applied,
        splits_applied,
    })
}

async fn auto_merge_duplicates(pool: &SqlitePool, batch_id: &str) -> Result<usize, String> {
    let summaries = subjects::list_summaries(pool).await?;
    if summaries.len() < 2 {
        return Ok(0);
    }
    let model = active_vector_model(pool).await;
    let vec_map: HashMap<String, Vec<f32>> = if let Some(ref m) = model {
        subjects::vectors_for_model(pool, m)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect()
    } else {
        HashMap::new()
    };

    let stems: Vec<String> = summaries.iter().map(|s| normalized_stem(&s.name)).collect();
    let rejected = load_rejected_set(pool).await?;
    let mut absorbed_ids: HashSet<String> = HashSet::new();
    let mut merges = 0usize;

    for i in 0..summaries.len() {
        if absorbed_ids.contains(&summaries[i].id) {
            continue;
        }
        for j in (i + 1)..summaries.len() {
            if absorbed_ids.contains(&summaries[i].id) || absorbed_ids.contains(&summaries[j].id) {
                continue;
            }
            let a = &summaries[i];
            let b = &summaries[j];
            let (sa, sb) = canonical_pair(&a.id, &b.id);
            if rejected.contains(&(sa.to_string(), sb.to_string())) {
                continue;
            }
            let stem_match = !stems[i].is_empty() && stems[i] == stems[j];
            let vec_match = vec_map
                .get(&a.id)
                .zip(vec_map.get(&b.id))
                .is_some_and(|(va, vb)| vectors::cosine(va, vb) >= NEAR_DUP_COSINE);
            if !stem_match && !vec_match {
                continue;
            }

            let (survivor, absorbed) = pick_survivor(a, b);
            if let Ok(undo) = subjects::merge(pool, &absorbed.id, &survivor.id, None).await {
                let summary_text = format!(
                    "Auto-merged near-duplicate “{}” into “{}”",
                    absorbed.name, survivor.name
                );
                let _ = sorting_log::record(
                    pool,
                    Some(batch_id),
                    "merge_subject",
                    None,
                    None,
                    &summary_text,
                    &UndoPayload::MergeSubject(undo),
                )
                .await;
                let _ = sorting_log::record_metric(
                    pool,
                    "merge_applied",
                    Some(&survivor.id),
                    &absorbed.id,
                )
                .await;
                absorbed_ids.insert(absorbed.id.clone());
                merges += 1;
            }
        }
    }
    Ok(merges)
}

fn mean_vec(vecs: &[&[f32]]) -> Vec<f32> {
    if vecs.is_empty() {
        return Vec::new();
    }
    let dims = vecs[0].len();
    let mut acc = vec![0.0f32; dims];
    let mut count = 0.0f32;
    for v in vecs {
        if v.len() != dims {
            continue;
        }
        for (a, x) in acc.iter_mut().zip(v.iter()) {
            *a += *x;
        }
        count += 1.0;
    }
    if count > 0.0 {
        for a in &mut acc {
            *a /= count;
        }
    }
    acc
}

fn two_means_cluster(items: &[(String, String, Vec<f32>)]) -> Option<(Vec<usize>, Vec<usize>)> {
    if items.len() < 12 {
        return None;
    }
    // Seed with the two most dissimilar items.
    let mut seed_a = 0usize;
    let mut seed_b = 1usize;
    let mut min_cos = 1.0f32;
    for i in 0..items.len().min(32) {
        for j in (i + 1)..items.len().min(32) {
            let c = vectors::cosine(&items[i].2, &items[j].2);
            if c < min_cos {
                min_cos = c;
                seed_a = i;
                seed_b = j;
            }
        }
    }
    let mut ca = items[seed_a].2.clone();
    let mut cb = items[seed_b].2.clone();
    let mut group_a = Vec::new();
    let mut group_b = Vec::new();

    for _ in 0..6 {
        group_a.clear();
        group_b.clear();
        for (idx, (_, _, v)) in items.iter().enumerate() {
            if vectors::cosine(v, &ca) >= vectors::cosine(v, &cb) {
                group_a.push(idx);
            } else {
                group_b.push(idx);
            }
        }
        if group_a.len() < 5 || group_b.len() < 5 {
            return None;
        }
        let va: Vec<&[f32]> = group_a.iter().map(|&i| items[i].2.as_slice()).collect();
        let vb: Vec<&[f32]> = group_b.iter().map(|&i| items[i].2.as_slice()).collect();
        ca = mean_vec(&va);
        cb = mean_vec(&vb);
    }

    if vectors::cosine(&ca, &cb) < SPLIT_MAX_CENTROID_COSINE {
        Some((group_a, group_b))
    } else {
        None
    }
}

async fn auto_split_broad_subjects(pool: &SqlitePool, batch_id: &str) -> Result<usize, String> {
    let Some(model) = active_vector_model(pool).await else {
        return Ok(0);
    };
    let total_sorted: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM item_classifications ic
         LEFT JOIN notes n ON ic.item_kind = 'note' AND n.id = ic.item_id
         LEFT JOIN sources s ON ic.item_kind = 'source' AND s.id = ic.item_id
         WHERE (ic.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
            OR (ic.item_kind = 'source' AND s.id IS NOT NULL AND s.folder_id <> ?)",
    )
    .bind(VAULT)
    .bind(VAULT)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    if total_sorted == 0 {
        return Ok(0);
    }

    let summaries = subjects::list_summaries(pool).await?;
    let rejected = load_rejected_set(pool).await?;
    let mut splits = 0usize;
    for subj in summaries {
        if subj.item_count < SPLIT_MIN_ITEMS
            || subj.item_count * 100 <= total_sorted * SPLIT_MAX_SHARE_PCT
        {
            continue;
        }
        if rejected.contains(&(subj.id.clone(), SPLIT_REJECT_SENTINEL.to_string())) {
            continue;
        }
        // Only split non-user memberships so user assignments are never touched.
        let rows = sqlx::query_as::<
            _,
            (
                String,
                String,
                i64,
                String,
                f64,
                String,
                Option<String>,
                String,
                String,
                String,
            ),
        >(
            "SELECT isub.item_kind, isub.item_id, isub.is_primary, isub.set_by, isub.confidence,
                    isub.reason, isub.confirmed_at, isub.assigned_at,
                    COALESCE(n.title, s.title, ''),
                    COALESCE(substr(n.body_md, 1, 400), '')
             FROM item_subjects isub
             LEFT JOIN notes n ON isub.item_kind = 'note' AND n.id = isub.item_id
             LEFT JOIN sources s ON isub.item_kind = 'source' AND s.id = isub.item_id
             WHERE isub.subject_id = ? AND isub.set_by <> 'user'
               AND ((isub.item_kind = 'note' AND n.id IS NOT NULL AND n.folder_id <> ?)
                 OR (isub.item_kind = 'source' AND s.id IS NOT NULL AND s.folder_id <> ?))",
        )
        .bind(&subj.id)
        .bind(VAULT)
        .bind(VAULT)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;

        // Bulk-fetch the first chunk vector for every candidate item in one query.
        let vec_rows = sqlx::query_as::<_, (String, String, Vec<u8>)>(
            "SELECT isub.item_kind, isub.item_id, cv.vector
             FROM item_subjects isub
             JOIN chunks c
               ON (isub.item_kind = 'note' AND c.note_id = isub.item_id)
               OR (isub.item_kind = 'source' AND c.source_id = isub.item_id)
             JOIN chunk_vectors cv ON cv.chunk_id = c.id AND cv.model = ?1
             WHERE isub.subject_id = ?2 AND isub.set_by <> 'user'
             ORDER BY isub.item_kind, isub.item_id, c.ordinal ASC",
        )
        .bind(&model)
        .bind(&subj.id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;

        let mut first_vecs: HashMap<(String, String), Vec<f32>> = HashMap::new();
        for (kind, id, blob) in vec_rows {
            first_vecs
                .entry((kind, id))
                .or_insert_with(|| vectors::bytes_to_vec(&blob));
        }

        let mut vec_items: Vec<(String, String, Vec<f32>)> = Vec::new();
        let mut texts_by_key: HashMap<(String, String), (String, String)> = HashMap::new();
        let mut snapshots_by_key: HashMap<(String, String), MergeItemSnapshot> = HashMap::new();
        for r in rows {
            let key = (r.0.clone(), r.1.clone());
            let Some(vec) = first_vecs.remove(&key) else {
                continue;
            };
            let snap = MergeItemSnapshot {
                item_kind: r.0.clone(),
                item_id: r.1.clone(),
                is_primary: r.2 != 0,
                set_by: r.3,
                confidence: r.4 as f32,
                reason: r.5,
                confirmed_at: r.6,
                assigned_at: r.7,
            };
            texts_by_key.insert(key.clone(), (r.8, r.9));
            vec_items.push((r.0, r.1, vec));
            snapshots_by_key.insert(key, snap);
        }

        let Some((ga, gb)) = two_means_cluster(&vec_items) else {
            continue;
        };

        let collect_cluster_text = |group: &[usize]| -> (String, String) {
            let mut titles = String::new();
            let mut bodies = String::new();
            for &idx in group {
                let (k, id, _) = &vec_items[idx];
                if let Some((t, b)) = texts_by_key.get(&(k.clone(), id.clone())) {
                    titles.push_str(t);
                    titles.push(' ');
                    bodies.push_str(b);
                    bodies.push(' ');
                }
            }
            (titles, bodies)
        };
        let (ta, ba) = collect_cluster_text(&ga);
        let (tb, bb) = collect_cluster_text(&gb);
        let terms_a = crate::sorting::drift::top_terms(&ta, &ba, 16);
        let terms_b = crate::sorting::drift::top_terms(&tb, &bb, 16);
        let (name_a, desc_a) = cluster_label_and_desc(&subj.name, &terms_a, &terms_b, "Focus A");
        let (name_b, desc_b) = cluster_label_and_desc(&subj.name, &terms_b, &terms_a, "Focus B");
        let name_b = if name_b.eq_ignore_ascii_case(&name_a) {
            format!("{} — Focus B", subj.name)
        } else {
            name_b
        };

        let child_a =
            subjects::create_or_get(pool, &name_a, &desc_a, "provisional", "model").await?;
        let child_b =
            subjects::create_or_get(pool, &name_b, &desc_b, "provisional", "model").await?;
        // Prevent auto-merge from immediately collapsing split siblings back together.
        record_rejected_pair(pool, &child_a.id, &child_b.id).await?;

        let mut restored_memberships = Vec::new();
        for (target_id, group) in [(&child_a.id, ga), (&child_b.id, gb)] {
            for idx in group {
                let (kind, id, _) = &vec_items[idx];
                if let Some(snap) = snapshots_by_key.get(&(kind.clone(), id.clone())) {
                    restored_memberships.push(snap.clone());
                }
                let is_prim = snapshots_by_key
                    .get(&(kind.clone(), id.clone()))
                    .is_some_and(|s| s.is_primary);
                let _ = taxonomy::remove_subject(pool, kind, id, &subj.id).await;
                let _ = taxonomy::add_subject(
                    pool,
                    kind,
                    id,
                    target_id,
                    is_prim,
                    "model:upkeep",
                    0.75,
                    &format!("Split from broad subject “{}”.", subj.name),
                )
                .await;
                let _ = subjects::maybe_promote(pool, target_id).await;
            }
        }

        let payload = UndoPayload::SplitSubject {
            parent_subject_id: subj.id.clone(),
            created_subject_ids: vec![child_a.id.clone(), child_b.id.clone()],
            restored_memberships,
        };
        let summary_text = format!(
            "Split broad subject “{}” into “{}” and “{}”",
            subj.name, child_a.name, child_b.name
        );
        let _ = sorting_log::record(
            pool,
            Some(batch_id),
            "split_subject",
            None,
            None,
            &summary_text,
            &payload,
        )
        .await;
        let _ =
            sorting_log::record_metric(pool, "split_applied", Some(&subj.id), &child_a.id).await;
        splits += 1;
    }

    Ok(splits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{notes, test_pool, GENERAL};

    #[tokio::test]
    async fn auto_merge_absorbs_provisional_and_respects_rejected_merges_after_undo() {
        let pool = test_pool().await;
        let n1 = notes::create_note(&pool, Some(GENERAL), "n1")
            .await
            .unwrap();
        let n2 = notes::create_note(&pool, Some(GENERAL), "n2")
            .await
            .unwrap();

        let s_est = subjects::create_or_get(&pool, "Neural Network", "", "established", "user")
            .await
            .unwrap();
        let s_prov = subjects::create_or_get(&pool, "Neural-Networks", "", "provisional", "model")
            .await
            .unwrap();

        taxonomy::add_subject(&pool, "note", &n1.id, &s_est.id, true, "user", 1.0, "user")
            .await
            .unwrap();
        taxonomy::add_subject(
            &pool,
            "note",
            &n2.id,
            &s_prov.id,
            true,
            "model:test",
            0.8,
            "auto",
        )
        .await
        .unwrap();

        let res = run_subject_upkeep(None, &pool).await.unwrap();
        assert_eq!(res.merges_applied, 1);
        assert!(subjects::get(&pool, &s_prov.id).await.is_err());

        // Undo the merge -> recreates s_prov AND writes rejected_merges row.
        let undone = sorting_log::undo_batch(&pool, &res.batch_id).await.unwrap();
        assert_eq!(undone, 1);
        assert!(subjects::get(&pool, &s_prov.id).await.is_ok());
        assert!(is_rejected_merge(&pool, &s_est.id, &s_prov.id)
            .await
            .unwrap());

        // Running upkeep again MUST NOT re-merge the rejected pair.
        let res2 = run_subject_upkeep(None, &pool).await.unwrap();
        assert_eq!(res2.merges_applied, 0);
    }
}
