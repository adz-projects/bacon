//! Step 2 of 4: Existing subject lookup & weighted precedent voting.
//!
//! Gathers up to 12 candidate existing subjects from:
//! - Embedding similarity against `subject_vectors`
//! - Lexical overlap with subject names and aliases
//! - Weighted voting across top K=15 non-vault neighbor items (user/confirmed
//!   assignments carry weight 2.0, model established 1.0, model provisional 0.5)
//!
//! Then scores the top candidates with `Decider::yes_scores` (when configured)
//! or a single `ModelUse::Organize` JSON turn. Provisionality affects internal
//! precedent weight only — all subjects remain equal in the UI.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};

use crate::approvals::ToolScope;
use crate::bigtiny::client::BigTinyClient;
use crate::bigtiny::{embeddings, failover};
use crate::config::ModelUse;
use crate::db::{search, subjects, taxonomy, vectors};
use crate::decider::Decider;
use crate::state::AppState;

use super::{strip_json_fence, ItemContent, SortError};

pub const WEIGHT_USER: f32 = 2.0;
pub const WEIGHT_ESTABLISHED: f32 = 1.0;
pub const WEIGHT_PROVISIONAL: f32 = 0.5;
const NEIGHBOR_K: usize = 15;
const MAX_CANDIDATES: usize = 12;

#[derive(Debug, Clone)]
pub struct CandidateSubject {
    pub subject_id: String,
    pub name: String,
    pub description: String,
    pub score: f32,
    pub reason_hint: String,
}

#[derive(Debug, Clone)]
pub struct MatchedSubject {
    pub subject_id: String,
    pub confidence: f32,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
struct PickedReply {
    #[serde(default)]
    picked: Vec<PickedEntry>,
}

#[derive(Debug, Deserialize)]
struct PickedEntry {
    subject_id: String,
    confidence: Option<f32>,
    reason: Option<String>,
}

/// Precedent voting weight for a neighbor assignment.
pub fn precedent_weight(set_by: &str, confirmed_at: Option<&str>, status: &str) -> f32 {
    if set_by == "user" || confirmed_at.is_some() {
        WEIGHT_USER
    } else if status == "established" {
        WEIGHT_ESTABLISHED
    } else {
        WEIGHT_PROVISIONAL
    }
}

/// Whole-word (non-alphanumeric boundary) case-insensitive term match.
/// Allows 2-character acronyms like "AI" or "ML" while avoiding substring
/// false positives like "Law" matching "flaw".
fn contains_term(haystack_lower: &str, needle: &str) -> bool {
    let needle_lower = needle.trim().to_ascii_lowercase();
    if needle_lower.chars().count() < 2 {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = haystack_lower[start..].find(&needle_lower) {
        let idx = start + rel;
        let end = idx + needle_lower.len();
        let before_ok = haystack_lower[..idx]
            .chars()
            .next_back()
            .map_or(true, |c| !c.is_alphanumeric());
        let after_ok = haystack_lower[end..]
            .chars()
            .next()
            .map_or(true, |c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        start = idx + needle_lower.chars().next().map_or(1, char::len_utf8);
        if start >= haystack_lower.len() {
            break;
        }
    }
    false
}

async fn neighbor_items(
    pool: &SqlitePool,
    query_text: &str,
    query_vec: Option<&(String, Vec<f32>)>,
    self_kind: &str,
    self_id: &str,
) -> Result<Vec<(String, String, f32)>, String> {
    let mut ranked: HashMap<(String, String), f32> = HashMap::new();

    // Keyword neighbors (OR-ed natural-language query so long excerpts don't fail strict AND)
    let kw_hits = search::keyword_any(pool, query_text, None, 24)
        .await
        .unwrap_or_default();
    for (rank, hit) in kw_hits.into_iter().enumerate() {
        let (kind, id) = match (hit.note_id, hit.source_id) {
            (Some(nid), _) => ("note".to_string(), nid),
            (_, Some(sid)) => ("source".to_string(), sid),
            _ => continue,
        };
        if kind == self_kind && id == self_id {
            continue;
        }
        let rrf = 1.0 / (60.0 + (rank as f32) + 1.0);
        *ranked.entry((kind, id)).or_insert(0.0) += rrf;
    }

    // Vector neighbors when embedding model is available
    if let Some((model, vec)) = query_vec {
        let vec_hits = search::vector(pool, vec, model, None, 24)
            .await
            .unwrap_or_default();
        for (rank, hit) in vec_hits.into_iter().enumerate() {
            let (kind, id) = match (hit.note_id, hit.source_id) {
                (Some(nid), _) => ("note".to_string(), nid),
                (_, Some(sid)) => ("source".to_string(), sid),
                _ => continue,
            };
            if kind == self_kind && id == self_id {
                continue;
            }
            let rrf = 1.0 / (60.0 + (rank as f32) + 1.0);
            *ranked.entry((kind, id)).or_insert(0.0) += rrf;
        }
    }

    let mut list: Vec<(String, String, f32)> =
        ranked.into_iter().map(|((k, id), s)| (k, id, s)).collect();
    list.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    list.truncate(NEIGHBOR_K);
    Ok(list)
}

pub async fn gather_candidates(
    app: &AppHandle,
    client: &BigTinyClient,
    pool: &SqlitePool,
    item: &ItemContent,
    exclude_subject_ids: &HashSet<String>,
) -> Result<Vec<CandidateSubject>, String> {
    let all_subjects = subjects::list(pool).await?;
    if all_subjects.is_empty() {
        return Ok(Vec::new());
    }

    let by_id: HashMap<String, subjects::Subject> = all_subjects
        .iter()
        .map(|s| (s.id.clone(), s.clone()))
        .collect();
    let mut scores: HashMap<String, f32> = HashMap::new();
    let mut hints: HashMap<String, String> = HashMap::new();

    // Embed excerpt once if an embedding model is available.
    let excerpt: String = format!(
        "{}\n{}",
        item.title,
        item.text.chars().take(1800).collect::<String>()
    );
    let query_vec = if let Ok(Some(batch)) =
        embeddings::embed_texts(client, std::slice::from_ref(&excerpt)).await
    {
        batch
            .embeddings
            .into_iter()
            .next()
            .map(|v| (batch.model, v))
    } else {
        None
    };

    // A) Subject description embeddings
    if let Some((model, qv)) = &query_vec {
        let sv = subjects::vectors_for_model(pool, model).await?;
        for (sid, vec) in sv {
            if exclude_subject_ids.contains(&sid) || !by_id.contains_key(&sid) {
                continue;
            }
            let cos = vectors::cosine(qv, &vec);
            if cos >= 0.42 {
                *scores.entry(sid.clone()).or_insert(0.0) += cos * 1.5;
                hints
                    .entry(sid)
                    .or_insert_with(|| format!("Subject description similarity ({cos:.2})."));
            }
        }
    }

    // B) Lexical name + alias match (bulk-load aliases in one query)
    let alias_rows =
        sqlx::query_as::<_, (String, String)>("SELECT subject_id, alias FROM subject_aliases")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    let mut aliases_by_subject: HashMap<String, Vec<String>> = HashMap::new();
    for (sid, alias) in alias_rows {
        aliases_by_subject.entry(sid).or_default().push(alias);
    }

    let hay_lower = excerpt.to_ascii_lowercase();
    for s in &all_subjects {
        if exclude_subject_ids.contains(&s.id) {
            continue;
        }
        let mut matched = contains_term(&hay_lower, &s.name);
        if !matched {
            if let Some(aliases) = aliases_by_subject.get(&s.id) {
                matched = aliases.iter().any(|a| contains_term(&hay_lower, a));
            }
        }
        if matched {
            *scores.entry(s.id.clone()).or_insert(0.0) += 0.9;
            hints
                .entry(s.id.clone())
                .or_insert_with(|| format!("Mentions \"{}\".", s.name));
        }
    }

    // C) Top K=15 neighbor precedent voting
    let neighbors = neighbor_items(
        pool,
        &excerpt,
        query_vec.as_ref(),
        &item.item_kind,
        &item.item_id,
    )
    .await?;
    for (nkind, nid, sim) in neighbors {
        let n_subjs = taxonomy::get_item_subjects(pool, &nkind, &nid).await?;
        for ns in n_subjs {
            if exclude_subject_ids.contains(&ns.subject_id) || !by_id.contains_key(&ns.subject_id) {
                continue;
            }
            let w = precedent_weight(&ns.set_by, ns.confirmed_at.as_deref(), &ns.status);
            let boost = (sim * 30.0).min(1.5) * w;
            *scores.entry(ns.subject_id.clone()).or_insert(0.0) += boost;
            hints
                .entry(ns.subject_id.clone())
                .or_insert_with(|| format!("Similar notes carry \"{}\".", ns.name));
        }
    }

    let _ = app; // reserved for future app-level signals
    let mut candidates: Vec<CandidateSubject> = scores
        .into_iter()
        .filter_map(|(sid, sc)| {
            let s = by_id.get(&sid)?;
            Some(CandidateSubject {
                subject_id: sid.clone(),
                name: s.name.clone(),
                description: s.description.clone(),
                score: sc,
                reason_hint: hints.remove(&sid).unwrap_or_default(),
            })
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates.truncate(MAX_CANDIDATES);
    Ok(candidates)
}

pub async fn score_candidates(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    item: &ItemContent,
    candidates: &[CandidateSubject],
    slots_left: usize,
) -> Result<Vec<MatchedSubject>, SortError> {
    if candidates.is_empty() || slots_left == 0 {
        return Ok(Vec::new());
    }
    let excerpt: String = item.text.chars().take(2500).collect();

    // 1. Try System One Decider when configured.
    let settings = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .decision_model
        .clone();
    let decider = if settings.configured() {
        let key = crate::config::providers::get_secret_async(
            crate::commands::decision_model::DECISION_MODEL_KEY,
        )
        .await;
        Decider::from_settings(&settings, key)
    } else {
        None
    };

    if let Some(decider) = decider {
        let items: Vec<(String, String)> = candidates
            .iter()
            .map(|c| {
                let desc = if c.description.trim().is_empty() {
                    String::new()
                } else {
                    format!(" — {}", c.description)
                };
                let prompt = format!(
                    "Title: {}\nExcerpt:\n{}\n\nDoes this {} genuinely belong under the subject \"{}\"{}? Answer yes or no.",
                    item.title, excerpt, item.item_kind, c.name, desc
                );
                (c.subject_id.clone(), prompt)
            })
            .collect();
        if let Some(scores) = decider.yes_scores("sorting-precedent", &items).await {
            let mut matched: Vec<MatchedSubject> = candidates
                .iter()
                .zip(scores)
                .filter_map(|(c, sc)| {
                    let s = sc?;
                    (s >= 0.55).then(|| MatchedSubject {
                        subject_id: c.subject_id.clone(),
                        confidence: s.clamp(0.0, 1.0),
                        reason: c.reason_hint.clone(),
                    })
                })
                .collect();
            matched.sort_by(|a, b| {
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            matched.truncate(slots_left);
            return Ok(matched);
        }
    }

    // 2. Otherwise verify all top candidates in one Organize turn.
    let mut list_text = String::new();
    for c in candidates {
        let desc = if c.description.trim().is_empty() {
            String::new()
        } else {
            format!(" ({})", c.description)
        };
        list_text.push_str(&format!(
            "- id: {} | name: {}{}\n",
            c.subject_id, c.name, desc
        ));
    }
    let prompt = format!(
        "Pick at most {slots_left} existing subjects from the list below that clearly describe \
         what this {} is ABOUT (topics/entities, never genre or format). Return none if none fit.\n\n\
         Candidates:\n{list_text}\n\
         Title: {}\n<document>\n{excerpt}\n</document>\n\n\
         Respond ONLY with JSON (no fence, no prose): \
         {{\"picked\": [{{\"subject_id\": \"...\", \"confidence\": 0.0, \"reason\": \"...\"}}]}}",
        item.item_kind, item.title
    );

    let outcome = failover::send_turn(
        app,
        client,
        session_id,
        json!({ "message": prompt }),
        ModelUse::Organize,
        ToolScope::Library,
        |_| {},
    )
    .await
    .map_err(SortError::Offline)?;

    if let Some(err) = outcome.error {
        if outcome.text.trim().is_empty() {
            return Err(SortError::Offline(err));
        }
    }

    let valid_ids: HashSet<&str> = candidates.iter().map(|c| c.subject_id.as_str()).collect();
    let by_id: HashMap<&str, &CandidateSubject> = candidates
        .iter()
        .map(|c| (c.subject_id.as_str(), c))
        .collect();
    if let Ok(parsed) = serde_json::from_str::<PickedReply>(strip_json_fence(&outcome.text)) {
        let mut matched = Vec::new();
        let mut seen = HashSet::new();
        for p in parsed.picked {
            if !valid_ids.contains(p.subject_id.as_str()) || !seen.insert(p.subject_id.clone()) {
                continue;
            }
            let conf = p
                .confidence
                .filter(|c| c.is_finite())
                .map(|c| c.clamp(0.0, 1.0))
                .unwrap_or(0.75);
            if conf < 0.55 {
                continue;
            }
            let reason = p
                .reason
                .map(|r| r.trim().to_string())
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| {
                    by_id
                        .get(p.subject_id.as_str())
                        .map(|c| c.reason_hint.clone())
                        .unwrap_or_default()
                });
            matched.push(MatchedSubject {
                subject_id: p.subject_id,
                confidence: conf,
                reason,
            });
            if matched.len() >= slots_left {
                break;
            }
        }
        return Ok(matched);
    }

    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedent_weights_prioritize_user_then_established_then_provisional() {
        assert_eq!(precedent_weight("user", None, "provisional"), WEIGHT_USER);
        assert_eq!(
            precedent_weight("model:gpt", Some("2026-01-01T00:00:00Z"), "provisional"),
            WEIGHT_USER
        );
        assert_eq!(
            precedent_weight("model:gpt", None, "established"),
            WEIGHT_ESTABLISHED
        );
        assert_eq!(
            precedent_weight("model:gpt", None, "provisional"),
            WEIGHT_PROVISIONAL
        );
    }

    #[test]
    fn contains_term_uses_word_boundaries_and_allows_two_char_acronyms() {
        assert!(contains_term("notes on ai research", "AI"));
        assert!(!contains_term("he paid the invoice", "AI"));
        assert!(contains_term("constitutional law overview", "Law"));
        assert!(!contains_term("a fatal flaw in the proof", "Law"));
        assert!(!contains_term("x marks the spot", "x"));
    }
}
