//! Step 1 of 4: Genre + Schema.org type (+ optional main entity type).
//!
//! Deterministic imported metadata (`sources.imported_meta_json` mapped via
//! `bacon_taxonomy::metadata`) runs first with zero AI cost. Otherwise the
//! `bacon-genre-classifier` specialist (pinned to `ModelUse::Organize`, falling
//! back to a plain JSON turn) picks one of Bacon's 28 genres and a schema type,
//! normalized through `bacon_taxonomy::normalize_classification`.

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::approvals::ToolScope;
use crate::bigtiny::client::BigTinyClient;
use crate::bigtiny::{failover, specialists};
use crate::config::ModelUse;
use crate::state::AppState;

use super::{strip_json_fence, ItemContent, SortError, GENRE_CONFIDENCE_THRESHOLD};

#[derive(Debug, Clone)]
pub struct GenreOutcome {
    pub genre_id: String,
    pub schema_type: String,
    pub main_entity_type: Option<String>,
    pub set_by: String,
    pub confidence: f32,
    pub reason: String,
    pub unsure: bool,
}

#[derive(Debug, Deserialize)]
struct RawGenreReply {
    genre_id: Option<String>,
    schema_type: Option<String>,
    main_entity_type: Option<String>,
    confidence: Option<f32>,
    reason: Option<String>,
}

fn build_genre_prompt(item: &ItemContent) -> String {
    let mut genres_table = String::new();
    for g in bacon_taxonomy::GENRES {
        let entities = if g.main_entity_types.is_empty() {
            String::new()
        } else {
            format!(" | main_entity: {}", g.main_entity_types.join(", "))
        };
        genres_table.push_str(&format!(
            "- {} ({}) | default_schema: {} | allowed: {}{}\n",
            g.id,
            g.name,
            g.default_schema_type,
            g.allowed_schema_types.join(", "),
            entities
        ));
    }
    let excerpt: String = item.text.chars().take(4000).collect();
    format!(
        "Classify this {} into one genre from the list below.\n\
         Valid genres:\n{genres_table}\n\
         Title: {}\n\
         <document>\n{excerpt}\n</document>",
        item.item_kind, item.title
    )
}

fn parse_genre_reply(val: &Value) -> Option<RawGenreReply> {
    if let Some(s) = val.as_str() {
        let cleaned = strip_json_fence(s);
        return serde_json::from_str::<RawGenreReply>(cleaned).ok();
    }
    serde_json::from_value::<RawGenreReply>(val.clone()).ok()
}

fn normalize_outcome(raw: RawGenreReply, set_by: &str) -> GenreOutcome {
    let raw_genre = raw
        .genre_id
        .as_deref()
        .unwrap_or(bacon_taxonomy::FALLBACK_GENRE_ID);
    let was_valid_genre = bacon_taxonomy::find_genre(raw_genre).is_some();
    let (genre, schema_type, main_entity_type) = bacon_taxonomy::normalize_classification(
        raw_genre,
        raw.schema_type.as_deref(),
        raw.main_entity_type.as_deref(),
    );
    let raw_conf = raw
        .confidence
        .filter(|c| c.is_finite())
        .map(|c| c.clamp(0.0, 1.0))
        .unwrap_or(0.5);
    let conf = if was_valid_genre {
        raw_conf
    } else {
        raw_conf.min(0.45)
    };
    let unsure = !was_valid_genre || conf < GENRE_CONFIDENCE_THRESHOLD;
    let reason = raw
        .reason
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| format!("Classified as {}.", genre.name));
    GenreOutcome {
        genre_id: genre.id.to_string(),
        schema_type: schema_type.to_string(),
        main_entity_type: main_entity_type.map(str::to_string),
        set_by: set_by.to_string(),
        confidence: conf,
        reason,
        unsure,
    }
}

pub async fn classify_genre(
    app: &AppHandle,
    client: &BigTinyClient,
    session_id: &str,
    item: &ItemContent,
    model_label: &str,
) -> Result<GenreOutcome, SortError> {
    if let Some(meta) = &item.imported_meta {
        if let Some(mapped) = crate::import::map_imported_meta(meta) {
            return Ok(GenreOutcome {
                genre_id: mapped.genre_id.to_string(),
                schema_type: mapped.schema_type.to_string(),
                main_entity_type: mapped.main_entity_type.map(str::to_string),
                set_by: "import".to_string(),
                confidence: 0.95,
                reason: "Matched imported document metadata.".to_string(),
                unsure: false,
            });
        }
    }

    let organize_model = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ai_defaults
        .organize
        .model
        .clone();
    let request = build_genre_prompt(item);

    // 1. Try the dedicated JSON-schema specialist first (upsert cached per model).
    if specialists::ensure_genre_classifier_cached(client, organize_model.as_ref())
        .await
        .is_ok()
    {
        match specialists::run_genre_classifier(client, session_id, &request).await {
            Ok(val) => {
                if let Some(parsed) = parse_genre_reply(&val) {
                    return Ok(normalize_outcome(parsed, &format!("model:{model_label}")));
                }
            }
            Err(_) => {
                specialists::invalidate_genre_classifier_cache();
            }
        }
    }

    // 2. Fallback to a single plain-JSON Organize turn.
    let prompt = format!(
        "{request}\n\nRespond ONLY with a single JSON object (no prose, no fence): \
         {{\"genre_id\": \"...\", \"schema_type\": \"...\", \"main_entity_type\": null, \
         \"confidence\": 0.0, \"reason\": \"...\"}}."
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

    if let Ok(parsed) = serde_json::from_str::<RawGenreReply>(strip_json_fence(&outcome.text)) {
        return Ok(normalize_outcome(parsed, &format!("model:{model_label}")));
    }

    let fallback = bacon_taxonomy::find_genre(bacon_taxonomy::FALLBACK_GENRE_ID)
        .expect("fallback genre always exists");
    Ok(GenreOutcome {
        genre_id: fallback.id.to_string(),
        schema_type: fallback.default_schema_type.to_string(),
        main_entity_type: None,
        set_by: format!("model:{model_label}"),
        confidence: 0.45,
        reason: "Could not read classifier output confidently; defaulted to Note.".to_string(),
        unsure: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_invalid_genre_to_fallback() {
        let raw = RawGenreReply {
            genre_id: Some("totally-fake-genre".into()),
            schema_type: Some("BogusSchema".into()),
            main_entity_type: None,
            confidence: Some(0.9),
            reason: Some("".into()),
        };
        let out = normalize_outcome(raw, "model:test");
        assert_eq!(out.genre_id, bacon_taxonomy::FALLBACK_GENRE_ID);
        assert_eq!(out.schema_type, "NoteDigitalDocument");
        assert!(out.unsure);
        assert!(out.confidence <= 0.45);
    }

    #[test]
    fn low_confidence_marks_unsure() {
        let raw = RawGenreReply {
            genre_id: Some("essay-or-article".into()),
            schema_type: Some("Article".into()),
            main_entity_type: None,
            confidence: Some(0.55),
            reason: Some("Might be a short essay.".into()),
        };
        let out = normalize_outcome(raw, "model:test");
        assert!(out.unsure);
    }
}
