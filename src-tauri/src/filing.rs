//! The filing rules engine. The model decides which folder a new note goes in;
//! Rust enforces the rules, files it, and records the decision. Nobody is
//! asked: a confident decision is simply carried out, and the user can see it
//! in Settings and change a wrong one. Every rule here has a test below.
//!
//! 1. Only notes with `placed_by = 'default'` in To Be Filed may be moved.
//! 2. The model picks one EXISTING folder. Only the provider model, asked
//!    because no existing folder fitted, may name a NEW folder for the topic
//!    (`new_folder`); Rust creates it (or reuses a same-named sibling) and
//!    only when the decision clears the threshold. Never in the inbox or vault.
//! 3. Below the confidence threshold the note stays in To Be Filed; the
//!    decision (and why) is still recorded.
//! 4. Tagging prefers existing tags; new tags per note are capped.
//! 5. Every move and model-added tag is logged and undoable in one action.
//! 6. Filing never runs while the note is being edited (the trigger is
//!    close/idle, and `should_run` re-checks).
//!
//! Two deciders feed the same rules: the **decision model** when one is set up
//! (a series of yes/no questions, one per folder; the most confident yes wins)
//! and otherwise the provider model's structured answer.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;

use crate::db::{filing, folders, notes, tags, GENERAL, VAULT};
use crate::decider::{self, Decider};

pub const SOURCE_DECISION_MODEL: &str = "decision_model";
pub const SOURCE_PROVIDER: &str = "provider";

const DECIDER_STATE_CHARS: usize = 3000;
/// Notes named in a folder's question, to say what the folder is about.
const SAMPLE_TITLES: usize = 6;
/// The runners-up kept with a decision.
const ALTERNATIVES: usize = 3;
/// Most existing tags the decision model attaches to one note.
const MAX_DECIDER_TAGS: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alternative {
    pub folder_id: String,
    pub score: f32,
}

/// A folder the provider model proposes when no existing one fits.
#[derive(Debug, Clone, PartialEq)]
pub struct NewFolder {
    pub name: String,
    /// Where it goes; `None` = top level.
    pub parent_id: Option<String>,
}

/// Longest name a model-made folder may have.
const NEW_FOLDER_NAME_CAP: usize = 60;

impl NewFolder {
    /// From the filer's JSON (`{"name": "...", "parent_id": "..."}`); `None`
    /// when there is no usable name.
    fn parse(value: Option<&Value>) -> Option<Self> {
        let obj = value?.as_object()?;
        let name: String = obj
            .get("name")
            .and_then(Value::as_str)?
            .replace(['/', '\\', '\n', '\r'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(NEW_FOLDER_NAME_CAP)
            .collect();
        let name = name.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let parent_id = obj
            .get("parent_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Some(Self { name, parent_id })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FilerDecision {
    /// The chosen folder's id, or empty when none fits.
    pub folder_id: String,
    pub confidence: f32,
    pub tags: Vec<String>,
    pub source: &'static str,
    /// A new folder for the topic, when no existing one fits (provider only).
    pub new_folder: Option<NewFolder>,
    /// The best-scoring folders (winner first), for the decisions view.
    pub alternatives: Vec<Alternative>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum FilingOutcome {
    Filed {
        entry_id: String,
        decision_id: String,
        folder_name: String,
        tags_added: Vec<String>,
    },
    /// No folder was confident enough; the note stays in To Be Filed.
    Stayed {
        decision_id: String,
    },
    Skipped,
}

/// Rule 1: the note must be default-placed and sitting in General.
pub fn can_file(note: &notes::Note) -> bool {
    note.placed_by == "default" && note.folder_id == GENERAL
}

/// Rule 6: never while editing (the trigger is close/idle by construction;
/// this is the belt-and-braces re-check at run time).
pub fn should_run(note: &notes::Note, editing: bool) -> bool {
    can_file(note) && !editing
}

/// Whether a decision has already been made about this note. A note is decided
/// once; "try again" in Settings removes the record first.
pub async fn has_prior_decision(pool: &SqlitePool, note_id: &str) -> Result<bool, String> {
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM filing_decisions WHERE note_id = ?")
        .bind(note_id)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(count > 0)
}

/// Forget the decision about a note so it can be decided again.
pub async fn clear_decisions(pool: &SqlitePool, note_id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM filing_decisions WHERE note_id = ?")
        .bind(note_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Whether `name` matches the reserved `author_context_tag` (case-insensitive).
/// Model auto-tagging must never attach this tag, because tagged notes calibrate
/// every AI prompt across Partner, Critique, and Comments.
pub fn is_reserved_tag(name: &str, reserved: Option<&str>) -> bool {
    let Some(reserved) = reserved.map(str::trim).filter(|r| !r.is_empty()) else {
        return false;
    };
    name.trim().eq_ignore_ascii_case(reserved)
}

/// Auto-tag a note without moving it (it is not a default-placed TBF note).
/// Tags are merged as model-added and logged as a tag-only entry so they stay
/// undoable in one action (rule 5). Returns the tag names actually added.
pub async fn apply_tags_only(
    pool: &SqlitePool,
    note: &notes::Note,
    decision: &FilerDecision,
    max_new_tags: u32,
    reserved_tag: Option<&str>,
) -> Result<Vec<String>, String> {
    // The vault is never tagged by a model (the note may have been moved
    // there while the model was deciding).
    if decision.tags.is_empty() || notes::in_vault(pool, &note.id).await? {
        return Ok(Vec::new());
    }
    let (tag_ids, tag_names) =
        resolve_tags(pool, &decision.tags, max_new_tags, reserved_tag).await?;
    let before = tags::for_note(pool, &note.id).await?;
    tags::add_note_tags(pool, &note.id, &tag_ids, "model").await?;
    let after = tags::for_note(pool, &note.id).await?;
    let added: Vec<String> = tag_names
        .into_iter()
        .filter(|name| {
            after.iter().any(|t| t.name == *name) && !before.iter().any(|t| t.name == *name)
        })
        .collect();
    if !added.is_empty() {
        // Tag-only log entry (from == to) so undo removes exactly these tags.
        let added_ids: Vec<String> = after
            .iter()
            .filter(|t| added.contains(&t.name))
            .map(|t| t.id.clone())
            .collect();
        filing::log_move(pool, &note.id, &note.folder_id, &note.folder_id, &added_ids).await?;
    }
    Ok(added)
}

/// The provider model's answer may be a JSON object or a JSON string.
pub fn parse_decision(result: &Value) -> Result<FilerDecision, String> {
    let obj = match result {
        Value::Object(_) => result.clone(),
        Value::String(s) => serde_json::from_str(s).map_err(|e| format!("invalid JSON: {e}"))?,
        _ => return Err("the filer returned no JSON".to_string()),
    };
    let folder_id = obj
        .get("folder_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let confidence = obj
        .get("confidence")
        .and_then(Value::as_f64)
        .ok_or("the filer returned no confidence")? as f32;
    let tags = obj
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let folder_id_empty = folder_id.is_empty();
    let alternatives = if folder_id.is_empty() {
        Vec::new()
    } else {
        vec![Alternative {
            folder_id: folder_id.clone(),
            score: confidence,
        }]
    };
    Ok(FilerDecision {
        folder_id,
        confidence,
        tags,
        source: SOURCE_PROVIDER,
        new_folder: if folder_id_empty {
            NewFolder::parse(obj.get("new_folder"))
        } else {
            None
        },
        alternatives,
    })
}

/// Apply a decision under the rules and record it. Returns what happened; the
/// caller emits the matching event.
pub async fn apply_decision(
    pool: &SqlitePool,
    note: &notes::Note,
    decision: &FilerDecision,
    confidence_threshold: f32,
    max_new_tags: u32,
    reserved_tag: Option<&str>,
) -> Result<FilingOutcome, String> {
    if !can_file(note) {
        return Ok(FilingOutcome::Skipped);
    }
    // Rule 2: only an existing folder is ever used, and never the inbox itself
    // — nor the vault, which no model may put anything into.
    let all_folders = folders::list(pool).await?;
    let mut target = all_folders
        .iter()
        .find(|f| f.id == decision.folder_id && f.id != GENERAL && f.id != VAULT)
        .cloned();
    // ...or, when none fitted, the new folder the provider proposed — made
    // only for a confident decision.
    if target.is_none() && decision.confidence >= confidence_threshold {
        if let Some(proposed) = &decision.new_folder {
            target = Some(make_folder(pool, &all_folders, proposed).await?);
        }
    }

    // Rule 3: no folder, or not confident enough: the note stays. The tags
    // are still worth having, and the decision is still recorded.
    let Some(target) = target.filter(|_| decision.confidence >= confidence_threshold) else {
        apply_tags_only(pool, note, decision, max_new_tags, reserved_tag).await?;
        let decision_id = record_decision(pool, &note.id, None, decision, None).await?;
        return Ok(FilingOutcome::Stayed { decision_id });
    };

    let (tag_ids, tag_names) =
        resolve_tags(pool, &decision.tags, max_new_tags, reserved_tag).await?;
    let Some(entry_id) = file_note(pool, note, &target.id, &tag_ids).await? else {
        // The note was placed (or vaulted) while the model ran: leave it be.
        tags::prune_orphans(pool).await?;
        return Ok(FilingOutcome::Skipped);
    };
    let decision_id =
        record_decision(pool, &note.id, Some(&target.id), decision, Some(&entry_id)).await?;
    Ok(FilingOutcome::Filed {
        entry_id,
        decision_id,
        folder_name: target.name.clone(),
        tags_added: tag_names,
    })
}

/// Rule 2's one exception: create the proposed folder, under its parent when
/// that is a real, ordinary folder (else at the top level), reusing a
/// same-named sibling rather than making a duplicate.
async fn make_folder(
    pool: &SqlitePool,
    all: &[folders::Folder],
    proposed: &NewFolder,
) -> Result<folders::Folder, String> {
    let parent = proposed
        .parent_id
        .as_deref()
        .filter(|p| *p != GENERAL && *p != VAULT)
        .filter(|p| all.iter().any(|f| f.id == *p));
    if let Some(existing) = all.iter().find(|f| {
        f.parent_id.as_deref() == parent
            && f.id != GENERAL
            && f.id != VAULT
            && f.name.eq_ignore_ascii_case(&proposed.name)
    }) {
        return Ok(existing.clone());
    }
    folders::create_folder(pool, &proposed.name, parent).await
}

/// Rule 4: prefer existing tags (case-insensitive); create at most
/// `max_new_tags` new ones. Never attach `reserved_tag` (the user's
/// author-context tag).
async fn resolve_tags(
    pool: &SqlitePool,
    wanted: &[String],
    max_new_tags: u32,
    reserved_tag: Option<&str>,
) -> Result<(Vec<String>, Vec<String>), String> {
    let existing = tags::list(pool).await?;
    let mut ids = Vec::new();
    let mut names = Vec::new();
    let mut created = 0u32;
    for name in wanted {
        if is_reserved_tag(name, reserved_tag) {
            continue;
        }
        if let Some(tag) = existing.iter().find(|t| t.name.eq_ignore_ascii_case(name)) {
            if !ids.contains(&tag.id) {
                ids.push(tag.id.clone());
                names.push(tag.name.clone());
            }
            continue;
        }
        if created >= max_new_tags {
            continue;
        }
        let tag = tags::create_tag(pool, name).await?;
        created += 1;
        ids.push(tag.id.clone());
        names.push(tag.name);
    }
    Ok((ids, names))
}

/// The move itself: rule 1 placement state, rule 4 model-added tags merged
/// (never replacing the user's), rule 5 log entry. The move only happens if
/// the note is still a default-placed To Be Filed note at write time — the
/// user may have moved it while the model was deciding. `None` when it was not
/// moved.
async fn file_note(
    pool: &SqlitePool,
    note: &notes::Note,
    folder_id: &str,
    tag_ids: &[String],
) -> Result<Option<String>, String> {
    let moved = sqlx::query(
        "UPDATE notes SET folder_id = ?, placed_by = 'model'
         WHERE id = ? AND placed_by = 'default' AND folder_id = ?",
    )
    .bind(folder_id)
    .bind(&note.id)
    .bind(GENERAL)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    if moved.rows_affected() == 0 {
        return Ok(None);
    }
    tags::add_note_tags(pool, &note.id, tag_ids, "model").await?;
    let entry = filing::log_move(pool, &note.id, GENERAL, folder_id, tag_ids).await?;
    Ok(Some(entry.id))
}

// ------------------------------------------------------------- decisions

async fn record_decision(
    pool: &SqlitePool,
    note_id: &str,
    folder_id: Option<&str>,
    decision: &FilerDecision,
    log_entry_id: Option<&str>,
) -> Result<String, String> {
    let id = crate::db::new_id("fdec");
    sqlx::query(
        "INSERT INTO filing_decisions
         (id, note_id, folder_id, confidence, source, alternatives, log_entry_id, corrected_to, at)
         VALUES (?, ?, ?, ?, ?, ?, ?, NULL, ?)",
    )
    .bind(&id)
    .bind(note_id)
    .bind(folder_id)
    .bind(decision.confidence as f64)
    .bind(decision.source)
    .bind(serde_json::to_string(&decision.alternatives).map_err(|e| e.to_string())?)
    .bind(log_entry_id)
    .bind(crate::db::now())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(id)
}

#[derive(Debug, Clone, Serialize)]
pub struct AlternativeView {
    pub folder_id: String,
    pub folder_name: String,
    pub score: f32,
}

/// One decision as Settings shows it.
#[derive(Debug, Clone, Serialize)]
pub struct DecisionView {
    pub id: String,
    pub note_id: String,
    pub note_title: String,
    /// The folder the note was filed into; `None` when it stayed in To Be Filed.
    pub folder_id: Option<String>,
    pub folder_name: Option<String>,
    pub confidence: f32,
    pub source: String,
    pub alternatives: Vec<AlternativeView>,
    /// The filing-log entry to undo, if the move has not been undone.
    pub undoable_entry_id: Option<String>,
    /// Set when the user moved the note somewhere else afterwards.
    pub corrected_to: Option<String>,
    pub corrected_name: Option<String>,
    /// Where the note is now.
    pub current_folder_id: String,
    pub current_folder_name: String,
    pub at: String,
}

type DecisionRow = (
    String,
    String,
    String,
    Option<String>,
    f64,
    String,
    String,
    Option<String>,
    Option<i64>,
    Option<String>,
    String,
    String,
);

/// Recent decisions, newest first.
pub async fn list_decisions(pool: &SqlitePool, limit: i64) -> Result<Vec<DecisionView>, String> {
    let rows = sqlx::query_as::<_, DecisionRow>(
        "SELECT d.id, d.note_id, n.title, d.folder_id, d.confidence, d.source, d.alternatives,
                d.log_entry_id, l.undone, d.corrected_to, d.at, n.folder_id
         FROM filing_decisions d
         JOIN notes n ON n.id = d.note_id
         LEFT JOIN filing_log l ON l.id = d.log_entry_id
         ORDER BY d.at DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let all = folders::list(pool).await?;
    let name = |id: &str| {
        all.iter()
            .find(|f| f.id == id)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "(deleted folder)".to_string())
    };
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                note_id,
                title,
                folder_id,
                confidence,
                source,
                alts,
                entry,
                undone,
                corrected,
                at,
                current,
            )| {
                let alternatives: Vec<Alternative> =
                    serde_json::from_str(&alts).unwrap_or_default();
                DecisionView {
                    id,
                    note_id,
                    note_title: title,
                    folder_name: folder_id.as_deref().map(&name),
                    folder_id,
                    confidence: confidence as f32,
                    source,
                    alternatives: alternatives
                        .into_iter()
                        .map(|a| AlternativeView {
                            folder_name: name(&a.folder_id),
                            folder_id: a.folder_id,
                            score: a.score,
                        })
                        .collect(),
                    // Only a move that is still in effect and has not been corrected.
                    undoable_entry_id: match (entry, undone, &corrected) {
                        (Some(e), Some(0), None) => Some(e),
                        _ => None,
                    },
                    corrected_name: corrected.as_deref().map(&name),
                    corrected_to: corrected,
                    current_folder_name: name(&current),
                    current_folder_id: current,
                    at,
                }
            },
        )
        .collect())
}

/// The note a decision was about.
pub async fn decision_note(pool: &SqlitePool, decision_id: &str) -> Result<String, String> {
    sqlx::query_scalar("SELECT note_id FROM filing_decisions WHERE id = ?")
        .bind(decision_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That decision does not exist".to_string())
}

/// The user's correction of a decision: the note goes where they say (a hand
/// move, so the model never moves it again) and the decision remembers it.
pub async fn correct_decision(
    pool: &SqlitePool,
    decision_id: &str,
    folder_id: &str,
) -> Result<(), String> {
    let note_id = decision_note(pool, decision_id).await?;
    notes::move_note(pool, &note_id, folder_id).await?;
    sqlx::query("UPDATE filing_decisions SET corrected_to = ? WHERE id = ?")
        .bind(folder_id)
        .bind(decision_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ----------------------------------------------------- the decision model

/// A folder the decision model may choose, with what it already holds.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderProfile {
    pub id: String,
    pub path: String,
    pub titles: Vec<String>,
}

/// `Research / Papers` style path of a folder.
pub fn folder_path(all: &[folders::Folder], folder: &folders::Folder) -> String {
    let mut parts = vec![folder.name.clone()];
    let mut parent = folder.parent_id.clone();
    let mut guard = 0;
    while let Some(pid) = parent {
        guard += 1;
        if guard > 64 {
            break;
        }
        match all.iter().find(|f| f.id == pid) {
            Some(p) => {
                parts.push(p.name.clone());
                parent = p.parent_id.clone();
            }
            None => break,
        }
    }
    parts.reverse();
    parts.join(" / ")
}

/// Every folder a note could be filed into (everything but the inbox).
pub async fn folder_profiles(pool: &SqlitePool) -> Result<Vec<FolderProfile>, String> {
    let all = folders::list(pool).await?;
    // The newest few titles of every folder in one query.
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT folder_id, title FROM (
             SELECT folder_id, title,
                    ROW_NUMBER() OVER (PARTITION BY folder_id ORDER BY updated_at DESC) AS rn
             FROM notes WHERE trim(title) <> '' AND folder_id <> ?
         ) WHERE rn <= ? ORDER BY folder_id, rn",
    )
    .bind(VAULT)
    .bind(SAMPLE_TITLES as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut titles: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for (folder_id, title) in rows {
        titles.entry(folder_id).or_default().push(title);
    }
    Ok(all
        .iter()
        .filter(|f| f.id != GENERAL && !f.is_system)
        .map(|folder| FolderProfile {
            id: folder.id.clone(),
            path: folder_path(&all, folder),
            titles: titles.remove(&folder.id).unwrap_or_default(),
        })
        .collect())
}

/// What the decision model reads: the note's title and opening text.
pub fn note_state(note: &notes::Note) -> String {
    let body: String = note.body_md.chars().take(DECIDER_STATE_CHARS).collect();
    format!("Title: {}\n\n{body}", note.title)
}

/// The yes/no question for one folder.
pub fn folder_question(p: &FolderProfile) -> String {
    let mut q = format!("Does this note belong in the folder \"{}\"?", p.path);
    if !p.titles.is_empty() {
        q.push_str(&format!(
            " That folder already holds notes titled: {}.",
            p.titles.join("; ")
        ));
    }
    q
}

/// The folder and tag decision from the decision model's scores. Pure: the
/// highest yes wins; nothing wins when no folder was scored.
pub fn decide_from_scores(
    folder_ids: &[String],
    folder_scores: &[Option<f32>],
    tag_names: &[String],
    tag_scores: &[Option<f32>],
    threshold: f32,
) -> FilerDecision {
    let ranked = decider::rank(folder_ids, folder_scores);
    let (folder_id, confidence) = ranked
        .first()
        .map(|(id, p)| (id.clone(), *p))
        .unwrap_or_default();
    let alternatives = ranked
        .iter()
        .take(ALTERNATIVES)
        .map(|(id, p)| Alternative {
            folder_id: id.clone(),
            score: *p,
        })
        .collect();
    let tags = decider::rank(tag_names, tag_scores)
        .into_iter()
        .filter(|(_, p)| *p >= threshold)
        .take(MAX_DECIDER_TAGS)
        .map(|(name, _)| name)
        .collect();
    FilerDecision {
        folder_id,
        confidence,
        tags,
        source: SOURCE_DECISION_MODEL,
        new_folder: None,
        alternatives,
    }
}

/// Ask the decision model: one yes/no question per folder (when the note can be
/// filed) and one per existing tag. `Ok(None)` means it could not be asked, and
/// the caller falls back to the provider model.
pub async fn decide_with_decider(
    pool: &SqlitePool,
    decider: &Decider,
    note: &notes::Note,
    want_folder: bool,
    threshold: f32,
    reserved_tag: Option<&str>,
) -> Result<Option<FilerDecision>, String> {
    let state = note_state(note);

    let mut folder_ids: Vec<String> = Vec::new();
    let mut folder_scores: Vec<Option<f32>> = Vec::new();
    if want_folder {
        let profiles = folder_profiles(pool).await?;
        if !profiles.is_empty() {
            let items: Vec<(String, String)> = profiles
                .iter()
                .enumerate()
                .map(|(i, p)| (format!("f{i}"), folder_question(p)))
                .collect();
            let Some(scores) = decider.yes_scores(&state, &items).await else {
                return Ok(None);
            };
            // An answer that scored no folder at all is no opinion, not a
            // zero-confidence decision: fall back to the provider model rather
            // than record a decision that blocks the note forever.
            if scores.iter().all(Option::is_none) {
                return Ok(None);
            }
            folder_ids = profiles.into_iter().map(|p| p.id).collect();
            folder_scores = scores;
        }
    }

    let tag_names: Vec<String> = tags::list(pool)
        .await?
        .into_iter()
        .map(|t| t.name)
        .filter(|name| !is_reserved_tag(name, reserved_tag))
        .collect();
    let tag_items: Vec<(String, String)> = tag_names
        .iter()
        .enumerate()
        .map(|(i, t)| (format!("t{i}"), format!("Is this note about \"{t}\"?")))
        .collect();
    // Tags are a nicety: failing to score them does not fail the decision.
    let tag_scores = match decider.yes_scores(&state, &tag_items).await {
        Some(s) => s,
        None if !want_folder => return Ok(None),
        None => Vec::new(),
    };
    let tag_names_scored: Vec<String> = tag_names.into_iter().take(tag_scores.len()).collect();

    Ok(Some(decide_from_scores(
        &folder_ids,
        &folder_scores,
        &tag_names_scored,
        &tag_scores,
        threshold,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    async fn tbf_note(pool: &SqlitePool) -> notes::Note {
        notes::create_note(pool, None, "a note").await.unwrap()
    }

    fn decision(folder_id: &str, confidence: f32, tags: &[&str]) -> FilerDecision {
        FilerDecision {
            folder_id: folder_id.to_string(),
            confidence,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            source: SOURCE_PROVIDER,
            new_folder: None,
            alternatives: vec![Alternative {
                folder_id: folder_id.to_string(),
                score: confidence,
            }],
        }
    }

    /// Rule 1: only default-placed notes in To Be Filed may be moved.
    #[tokio::test]
    async fn rule1_only_default_placed_tbf_notes_are_fileable() {
        let pool = test_pool().await;
        let note = tbf_note(&pool).await;
        assert!(can_file(&note));

        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let user_note = notes::create_note(&pool, Some(&folder.id), "n")
            .await
            .unwrap();
        assert!(!can_file(&user_note));

        let moved = notes::move_note(&pool, &note.id, &folder.id).await.unwrap();
        assert!(!can_file(&moved));

        sqlx::query("UPDATE notes SET placed_by = 'model' WHERE id = ?")
            .bind(&note.id)
            .execute(&pool)
            .await
            .unwrap();
        let model_placed = notes::get(&pool, &note.id).await.unwrap();
        assert!(!can_file(&model_placed));
    }

    /// Rule 2: a folder is never created. A decision naming a folder that does
    /// not exist (or the inbox itself) leaves the note where it is.
    #[tokio::test]
    async fn rule2_a_decision_never_creates_a_folder() {
        let pool = test_pool().await;
        let note = tbf_note(&pool).await;
        let before = folders::list(&pool).await.unwrap().len();
        for target in ["no-such-folder", GENERAL, ""] {
            let outcome = apply_decision(&pool, &note, &decision(target, 0.99, &[]), 0.7, 3, None)
                .await
                .unwrap();
            assert!(matches!(outcome, FilingOutcome::Stayed { .. }), "{target}");
        }
        assert_eq!(folders::list(&pool).await.unwrap().len(), before);
        let unchanged = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(unchanged.folder_id, GENERAL);
        assert_eq!(unchanged.placed_by, "default");
    }

    /// Rule 2's exception: the provider may name a new folder when none fits;
    /// it is made (or a same-named sibling reused) only above the threshold,
    /// never inside the inbox or the vault.
    #[tokio::test]
    async fn rule2_a_proposed_new_folder_is_made_only_when_confident() {
        let pool = test_pool().await;
        let before = folders::list(&pool).await.unwrap().len();
        let proposal = |parent: Option<&str>| FilerDecision {
            new_folder: Some(NewFolder {
                name: "Sourdough".to_string(),
                parent_id: parent.map(str::to_string),
            }),
            ..decision("", 0.9, &[])
        };

        // Not confident: nothing is made.
        let note = tbf_note(&pool).await;
        let low = FilerDecision {
            confidence: 0.3,
            ..proposal(None)
        };
        let outcome = apply_decision(&pool, &note, &low, 0.7, 3, None)
            .await
            .unwrap();
        assert!(matches!(outcome, FilingOutcome::Stayed { .. }));
        assert_eq!(folders::list(&pool).await.unwrap().len(), before);

        // Confident: made at the top level (General parent is ignored).
        let outcome = apply_decision(&pool, &note, &proposal(Some(GENERAL)), 0.7, 3, None)
            .await
            .unwrap();
        let FilingOutcome::Filed { folder_name, .. } = outcome else {
            panic!("not filed");
        };
        assert_eq!(folder_name, "Sourdough");
        let all = folders::list(&pool).await.unwrap();
        assert_eq!(all.len(), before + 1);
        let made = all.iter().find(|f| f.name == "Sourdough").unwrap();
        assert_eq!(made.parent_id, None);

        // A second note reuses it rather than making a duplicate.
        let other = tbf_note(&pool).await;
        apply_decision(&pool, &other, &proposal(Some(VAULT)), 0.7, 3, None)
            .await
            .unwrap();
        assert_eq!(folders::list(&pool).await.unwrap().len(), before + 1);
        assert_eq!(
            notes::get(&pool, &other.id).await.unwrap().folder_id,
            made.id
        );
    }

    #[test]
    fn a_new_folder_is_parsed_only_when_no_folder_was_chosen() {
        let d = parse_decision(&serde_json::json!({
            "folder_id": "", "confidence": 0.8, "tags": [],
            "new_folder": {"name": "  Bread / baking\n", "parent_id": ""}
        }))
        .unwrap();
        assert_eq!(
            d.new_folder,
            Some(NewFolder {
                name: "Bread baking".to_string(),
                parent_id: None
            })
        );
        let d = parse_decision(&serde_json::json!({
            "folder_id": "f1", "confidence": 0.8, "tags": [],
            "new_folder": {"name": "X"}
        }))
        .unwrap();
        assert_eq!(d.new_folder, None);
    }

    /// Rule 3: below threshold the note stays; nothing is asked of the user,
    /// but the decision is recorded and the tags are still applied.
    #[tokio::test]
    async fn rule3_low_confidence_stays_and_is_recorded() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = tbf_note(&pool).await;
        let d = decision(&folder.id, 0.4, &["x"]);
        let outcome = apply_decision(&pool, &note, &d, 0.7, 3, None)
            .await
            .unwrap();
        let FilingOutcome::Stayed { decision_id } = outcome else {
            panic!("expected Stayed");
        };
        let unchanged = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(unchanged.folder_id, GENERAL);
        assert_eq!(unchanged.placed_by, "default");

        let recorded = list_decisions(&pool, 10).await.unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].id, decision_id);
        assert_eq!(recorded[0].folder_id, None);
        assert!((recorded[0].confidence - 0.4).abs() < 1e-6);
        assert_eq!(recorded[0].alternatives[0].folder_name, "Work");
        assert!(has_prior_decision(&pool, &note.id).await.unwrap());
        // The tag was still attached.
        assert_eq!(tags::for_note(&pool, &note.id).await.unwrap().len(), 1);
    }

    /// Rule 4: existing tags are preferred; new tags are capped.
    #[tokio::test]
    async fn rule4_existing_tags_preferred_and_new_capped() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let existing = tags::create_tag(&pool, "Research").await.unwrap();
        let note = tbf_note(&pool).await;
        let d = decision(&folder.id, 0.9, &["research", "new1", "new2", "new3"]);
        apply_decision(&pool, &note, &d, 0.7, 2, None)
            .await
            .unwrap();

        let all = tags::list(&pool).await.unwrap();
        // research reused (no duplicate), only 2 of the 3 new tags created.
        assert_eq!(
            all.iter()
                .filter(|t| t.name.eq_ignore_ascii_case("research"))
                .count(),
            1
        );
        assert_eq!(all.len(), 3);
        let on_note = tags::for_note(&pool, &note.id).await.unwrap();
        assert!(on_note.iter().any(|t| t.id == existing.id));
        assert_eq!(on_note.len(), 3);
    }

    /// Rule 5: every move and model tag is logged and undoable in one action.
    #[tokio::test]
    async fn rule5_filing_is_logged_and_undoable() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = tbf_note(&pool).await;
        let d = decision(&folder.id, 0.9, &["tagged"]);
        let outcome = apply_decision(&pool, &note, &d, 0.7, 3, None)
            .await
            .unwrap();
        let FilingOutcome::Filed { entry_id, .. } = outcome else {
            panic!("expected Filed");
        };
        // The decision points at the log entry, and offers its undo.
        let shown = list_decisions(&pool, 10).await.unwrap();
        assert_eq!(
            shown[0].undoable_entry_id.as_deref(),
            Some(entry_id.as_str())
        );
        assert_eq!(shown[0].folder_name.as_deref(), Some("Work"));
        assert_eq!(shown[0].current_folder_name, "Work");

        filing::undo(&pool, &entry_id).await.unwrap();
        let restored = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(restored.folder_id, GENERAL);
        assert_eq!(restored.placed_by, "default");
        assert!(tags::for_note(&pool, &note.id).await.unwrap().is_empty());
        // Once undone there is nothing left to undo.
        assert_eq!(
            list_decisions(&pool, 10).await.unwrap()[0].undoable_entry_id,
            None
        );
    }

    /// Rule 6: filing never runs while the note is being edited.
    #[test]
    fn rule6_never_while_editing() {
        let note = notes::Note {
            id: "n".into(),
            folder_id: GENERAL.into(),
            title: String::new(),
            body_md: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            placed_by: "default".into(),
            created_by: "user".into(),
            encrypted: false,
            is_style_sample: false,
        };
        assert!(should_run(&note, false));
        assert!(!should_run(&note, true));
    }

    #[test]
    fn decisions_parse_from_objects_and_strings() {
        let obj = serde_json::json!({
            "folder_id": "f1", "confidence": 0.8, "tags": ["a"]
        });
        let d = parse_decision(&obj).unwrap();
        assert_eq!(d.folder_id, "f1");
        assert_eq!(d.confidence, 0.8);
        assert_eq!(d.source, SOURCE_PROVIDER);
        let d2 = parse_decision(&Value::String(obj.to_string())).unwrap();
        assert_eq!(d, d2);
        assert!(parse_decision(&Value::Null).is_err());
        // An old-style reply that suggests a new folder is simply read as "no folder".
        let old = serde_json::json!({
            "folder_id": "", "confidence": 0.9, "tags": [], "new_folder": "Proposed"
        });
        assert_eq!(parse_decision(&old).unwrap().folder_id, "");
    }

    #[tokio::test]
    async fn user_placed_notes_are_never_filed_even_with_a_good_decision() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        let note = notes::create_note(&pool, Some(&folder.id), "n")
            .await
            .unwrap();
        let outcome = apply_decision(&pool, &note, &decision(&folder.id, 0.99, &[]), 0.7, 3, None)
            .await
            .unwrap();
        assert!(matches!(outcome, FilingOutcome::Skipped));
        assert!(list_decisions(&pool, 10).await.unwrap().is_empty());
    }

    /// The author-context tag is reserved for the user: auto-tagging must never
    /// attach it even if a model proposes it.
    #[tokio::test]
    async fn reserved_author_context_tag_is_never_attached_by_the_model() {
        let pool = test_pool().await;
        let folder = folders::create_folder(&pool, "Work", None).await.unwrap();
        tags::create_tag(&pool, "author-context").await.unwrap();

        let note1 = tbf_note(&pool).await;
        let d = decision(&folder.id, 0.9, &["Author-Context", "writing"]);
        apply_decision(&pool, &note1, &d, 0.7, 3, Some("author-context"))
            .await
            .unwrap();
        let names1: Vec<String> = tags::for_note(&pool, &note1.id)
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names1, vec!["writing".to_string()]);

        let note2 = notes::create_note(&pool, Some(&folder.id), "Manual")
            .await
            .unwrap();
        let added = apply_tags_only(
            &pool,
            &note2,
            &decision(&folder.id, 0.9, &["author-context", "craft"]),
            3,
            Some("author-context"),
        )
        .await
        .unwrap();
        assert_eq!(added, vec!["craft".to_string()]);
        assert!(is_reserved_tag("Author-Context", Some("author-context")));
        assert!(!is_reserved_tag("craft", Some("author-context")));
    }

    /// The user can change a wrong decision: the note moves, as a hand move the
    /// model will never undo, and the decision remembers the correction.
    #[tokio::test]
    async fn a_wrong_decision_can_be_corrected_by_hand() {
        let pool = test_pool().await;
        let wrong = folders::create_folder(&pool, "Wrong", None).await.unwrap();
        let right = folders::create_folder(&pool, "Right", None).await.unwrap();
        let note = tbf_note(&pool).await;
        apply_decision(&pool, &note, &decision(&wrong.id, 0.9, &[]), 0.7, 3, None)
            .await
            .unwrap();
        let shown = list_decisions(&pool, 10).await.unwrap();
        correct_decision(&pool, &shown[0].id, &right.id)
            .await
            .unwrap();

        let moved = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(moved.folder_id, right.id);
        assert_eq!(moved.placed_by, "user");
        assert!(!can_file(&moved));
        let after = list_decisions(&pool, 10).await.unwrap();
        assert_eq!(after[0].corrected_name.as_deref(), Some("Right"));
        assert_eq!(after[0].current_folder_name, "Right");
        // A correction is not something to undo back into the inbox.
        assert_eq!(after[0].undoable_entry_id, None);
        assert!(correct_decision(&pool, "nope", &right.id).await.is_err());
        assert!(correct_decision(&pool, &after[0].id, "missing")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn clearing_a_decision_lets_the_note_be_decided_again() {
        let pool = test_pool().await;
        let note = tbf_note(&pool).await;
        apply_decision(&pool, &note, &decision("", 0.0, &[]), 0.7, 3, None)
            .await
            .unwrap();
        assert!(has_prior_decision(&pool, &note.id).await.unwrap());
        clear_decisions(&pool, &note.id).await.unwrap();
        assert!(!has_prior_decision(&pool, &note.id).await.unwrap());
    }

    // ---- the decision model's yes/no scores

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_most_confident_yes_wins_and_the_runners_up_are_kept() {
        let d = decide_from_scores(
            &ids(&["a", "b", "c", "d"]),
            &[Some(0.2), Some(0.93), Some(0.71), Some(0.4)],
            &[],
            &[],
            0.7,
        );
        assert_eq!(d.folder_id, "b");
        assert!((d.confidence - 0.93).abs() < 1e-6);
        assert_eq!(d.source, SOURCE_DECISION_MODEL);
        let order: Vec<_> = d
            .alternatives
            .iter()
            .map(|a| a.folder_id.as_str())
            .collect();
        assert_eq!(order, ["b", "c", "d"]);
    }

    #[test]
    fn no_scored_folder_means_no_winner() {
        let d = decide_from_scores(&ids(&["a", "b"]), &[None, None], &[], &[], 0.7);
        assert_eq!(d.folder_id, "");
        assert_eq!(d.confidence, 0.0);
        let none = decide_from_scores(&[], &[], &[], &[], 0.7);
        assert_eq!(none.folder_id, "");
        assert!(none.alternatives.is_empty());
    }

    #[test]
    fn tags_need_a_confident_yes_and_are_capped() {
        let names = ids(&["alpha", "beta", "gamma", "delta", "eps"]);
        let d = decide_from_scores(
            &[],
            &[],
            &names,
            &[Some(0.9), Some(0.5), Some(0.8), Some(0.95), Some(0.75)],
            0.7,
        );
        // delta .95, alpha .9, gamma .8 — the fourth (eps .75) is over the cap,
        // beta (.5) is under the threshold.
        assert_eq!(d.tags, ["delta", "alpha", "gamma"]);
    }

    #[test]
    fn a_folders_question_names_its_path_and_what_it_holds() {
        let p = FolderProfile {
            id: "f".into(),
            path: "Research / Papers".into(),
            titles: vec!["Attention".into(), "Scaling laws".into()],
        };
        let q = folder_question(&p);
        assert!(q.contains("\"Research / Papers\""));
        assert!(q.contains("Attention; Scaling laws"));
        let empty = FolderProfile {
            titles: vec![],
            ..p
        };
        assert!(!folder_question(&empty).contains("holds"));
    }

    #[tokio::test]
    async fn profiles_cover_every_folder_but_the_inbox_with_their_paths_and_notes() {
        let pool = test_pool().await;
        let research = folders::create_folder(&pool, "Research", None)
            .await
            .unwrap();
        let papers = folders::create_folder(&pool, "Papers", Some(&research.id))
            .await
            .unwrap();
        notes::create_note(&pool, Some(&papers.id), "Attention")
            .await
            .unwrap();
        let profiles = folder_profiles(&pool).await.unwrap();
        assert!(profiles.iter().all(|p| p.id != GENERAL));
        let paper = profiles.iter().find(|p| p.id == papers.id).unwrap();
        assert_eq!(paper.path, "Research / Papers");
        assert_eq!(paper.titles, ["Attention"]);
        let state = note_state(&notes::Note {
            id: "n".into(),
            folder_id: GENERAL.into(),
            title: "T".into(),
            body_md: "body".into(),
            created_at: String::new(),
            updated_at: String::new(),
            placed_by: "default".into(),
            created_by: "user".into(),
            encrypted: false,
            is_style_sample: false,
        });
        assert_eq!(state, "Title: T\n\nbody");
    }
}
