//! Step 3 of 4: Intrinsic subject proposals when existing subjects miss.
//!
//! Asks `ModelUse::Organize` for 1–2 concise noun-phrase topics, rejects genre
//! or format words (`bacon_taxonomy::metadata::is_genre_word`), deduplicates
//! against existing names/aliases and subject description vectors (`>= 0.86`),
//! and creates genuinely new subjects as `'provisional'`.

use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;
use tauri::AppHandle;

use crate::approvals::ToolScope;
use crate::bigtiny::client::BigTinyClient;
use crate::bigtiny::{embeddings, failover};
use crate::config::ModelUse;
use crate::db::{subjects, vectors};

use super::{strip_json_fence, ItemContent, SortError};

const DEDUP_VECTOR_COSINE: f32 = 0.86;

#[derive(Debug, Clone)]
pub struct IntrinsicAssignment {
    pub subject_id: String,
    pub newly_created: bool,
    pub confidence: f32,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
struct ProposalsReply {
    #[serde(default)]
    subjects: Vec<RawProposal>,
}

#[derive(Debug, Deserialize)]
struct RawProposal {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    reason: String,
}

fn valid_subject_phrase(raw: &str) -> Option<String> {
    let clean: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'');
    if clean.chars().count() < 2 || clean.split_whitespace().count() > 5 {
        return None;
    }
    if bacon_taxonomy::metadata::is_genre_word(clean) {
        return None;
    }
    Some(clean.to_string())
}

pub async fn propose_and_resolve(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    pool: &SqlitePool,
    item: &ItemContent,
    slots_left: usize,
) -> Result<Vec<IntrinsicAssignment>, SortError> {
    if slots_left == 0 {
        return Ok(Vec::new());
    }
    let max_new = slots_left.min(2);
    let excerpt: String = item.text.chars().take(3500).collect();
    let prompt = format!(
        "No existing subjects fit this {}. Propose 1 or 2 concise noun-phrase SUBJECTS \
         describing what it is ABOUT (e.g. \"Roman Taxation\", \"Linear Programming\", \
         \"Kitchen Renovation\"). Never propose document types or genres (e.g. \"Essay\", \
         \"Notes\", \"Article\", \"PDF\", \"Draft\").\n\n\
         Title: {}\n<document>\n{excerpt}\n</document>\n\n\
         Respond ONLY with JSON (no fence, no prose): \
         {{\"subjects\": [{{\"name\": \"...\", \"description\": \"one sentence\", \"reason\": \"why this fits\"}}]}}",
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

    let Ok(parsed) = serde_json::from_str::<ProposalsReply>(strip_json_fence(&outcome.text))
    else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for raw in parsed.subjects.into_iter().take(max_new) {
        let Some(name) = valid_subject_phrase(&raw.name) else {
            continue;
        };
        let description = raw.description.trim().to_string();
        let reason = if raw.reason.trim().is_empty() {
            format!("Extracted subject \"{name}\" from text.")
        } else {
            raw.reason.trim().to_string()
        };

        // 1. Exact name or alias match
        if let Ok(Some(existing)) = subjects::find_by_name_or_alias(pool, &name).await {
            if !out
                .iter()
                .any(|x: &IntrinsicAssignment| x.subject_id == existing.id)
            {
                out.push(IntrinsicAssignment {
                    subject_id: existing.id,
                    newly_created: false,
                    confidence: 0.78,
                    reason,
                });
            }
            continue;
        }

        // 2. Semantic match against existing subject_vectors (>= 0.86)
        let embed_text = if description.is_empty() {
            name.clone()
        } else {
            format!("{name}: {description}")
        };
        let maybe_vec = match embeddings::embed_texts(client, &[embed_text]).await {
            Ok(Some(batch)) => batch
                .embeddings
                .into_iter()
                .next()
                .map(|v| (batch.model, v)),
            _ => None,
        };
        if let Some((ref model, ref vec)) = maybe_vec {
            if let Ok(existing_vecs) = subjects::vectors_for_model(pool, model).await {
                let mut best: Option<(String, f32)> = None;
                for (sid, evec) in existing_vecs {
                    let cos = vectors::cosine(vec, &evec);
                    if cos >= DEDUP_VECTOR_COSINE
                        && best.as_ref().map_or(true, |(_, b)| cos > *b)
                    {
                        best = Some((sid, cos));
                    }
                }
                if let Some((matched_id, _)) = best {
                    if !out.iter().any(|x| x.subject_id == matched_id) {
                        out.push(IntrinsicAssignment {
                            subject_id: matched_id,
                            newly_created: false,
                            confidence: 0.76,
                            reason,
                        });
                    }
                    continue;
                }
            }
        }

        // 3. Create genuinely new provisional subject (status = 'provisional').
        match subjects::create_or_get(pool, &name, &description, "provisional", "model").await {
            Ok(subj) => {
                if let Some((ref model, ref vec)) = maybe_vec {
                    let _ = subjects::store_vector(pool, &subj.id, model, vec).await;
                }
                if !out.iter().any(|x| x.subject_id == subj.id) {
                    out.push(IntrinsicAssignment {
                        subject_id: subj.id,
                        newly_created: true,
                        confidence: 0.72,
                        reason,
                    });
                }
            }
            Err(e) => tracing::warn!("create provisional subject '{name}': {e}"),
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_genre_words_as_subjects() {
        assert!(valid_subject_phrase("Essay").is_none());
        assert!(valid_subject_phrase("notes").is_none());
        assert!(valid_subject_phrase("Research Article").is_none());
        assert!(valid_subject_phrase("Meeting Note").is_none());
        assert_eq!(
            valid_subject_phrase("Roman Taxation").as_deref(),
            Some("Roman Taxation")
        );
    }
}
