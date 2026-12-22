//! Ask everything acting on the library: renaming notes, moving notes and
//! sources between folders, creating and renaming folders — when the user
//! asks for it in the chat.
//!
//! The model never gets write tools. It answers with one ```` ```bacon-actions ````
//! fenced JSON block (the Ask prompt's ORGANIZING section, [`ACTIONS_GUIDE`]);
//! Bacon parses it ([`parse_actions`]), applies each step through the same
//! db functions the UI uses (so the vault, the inbox and the system folders
//! keep their rules), and reports every change with an Undo for the batch.
//! The vault is never touched: its notes are not in the library map, and a
//! step naming one, or the vault folder, is refused here.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

use crate::db::{folders, notes, sources, VAULT};

/// The fence the model writes its steps in.
pub const FENCE: &str = "bacon-actions";

/// At most this many steps from one answer.
const MAX_STEPS: usize = 200;

/// The Ask prompt's section on acting (Ask everything only).
pub const ACTIONS_GUIDE: &str = "\
ORGANIZING - you can change the library when the user asks you to: rename notes, move notes or \
sources into folders, create folders, rename folders. Only when the user's message asks for a \
change; never on your own initiative, and never for a question. To make changes, include ONE \
fenced block labelled bacon-actions holding a JSON array of steps, using the ids in square \
brackets from the library map:
```bacon-actions
[
  {\"op\": \"create_folder\", \"ref\": \"f1\", \"name\": \"Recipes\", \"parent_id\": null},
  {\"op\": \"move_note\", \"note_id\": \"note_abc\", \"folder_id\": \"f1\"},
  {\"op\": \"move_source\", \"source_id\": \"source_def\", \"folder_id\": \"folder_xyz\"},
  {\"op\": \"rename_note\", \"note_id\": \"note_abc\", \"title\": \"Weeknight dinners\"},
  {\"op\": \"rename_folder\", \"folder_id\": \"folder_xyz\", \"name\": \"Reading\"}
]
```
A folder made in the same block is named by its \"ref\" wherever a folder id goes \
(\"folder_id\" or \"parent_id\"); \"parent_id\": null makes a top-level folder. General cannot be \
renamed. Outside the block, say in a sentence or a short list what you changed. Bacon applies the \
steps and shows each one with an Undo, so do not ask for confirmation first.";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Step {
    RenameNote {
        note_id: String,
        title: String,
    },
    MoveNote {
        note_id: String,
        folder_id: String,
    },
    MoveSource {
        source_id: String,
        folder_id: String,
    },
    CreateFolder {
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        name: String,
        #[serde(default)]
        parent_id: Option<String>,
    },
    RenameFolder {
        folder_id: String,
        name: String,
    },
}

/// The steps in an answer's `bacon-actions` block (the first one), or an
/// empty list when there is none. A block that is not valid JSON, or a step
/// of an unknown kind, is reported rather than half-applied.
pub fn parse_actions(answer: &str) -> Result<Vec<Step>, String> {
    let Some(body) = fenced_block(answer) else {
        return Ok(Vec::new());
    };
    let values: Vec<serde_json::Value> = serde_json::from_str(body.trim())
        .map_err(|e| format!("The changes could not be read ({e})"))?;
    if values.len() > MAX_STEPS {
        return Err(format!("Too many changes at once (at most {MAX_STEPS})"));
    }
    values
        .into_iter()
        .map(|v| serde_json::from_value(v).map_err(|e| format!("A change could not be read ({e})")))
        .collect()
}

fn fenced_block(answer: &str) -> Option<&str> {
    let open = format!("```{FENCE}");
    let start = answer.find(&open)? + open.len();
    let rest = &answer[start..];
    let rest = rest
        .strip_prefix('\n')
        .or_else(|| rest.strip_prefix("\r\n"))
        .unwrap_or(rest);
    let end = rest.find("```")?;
    Some(&rest[..end])
}

/// The answer without the actions block. The frontend does the same for
/// display (`lib/organize.ts`); this pins the shape both agree on.
#[cfg(test)]
pub fn strip_actions(answer: &str) -> String {
    let open = format!("```{FENCE}");
    let Some(start) = answer.find(&open) else {
        return answer.to_string();
    };
    let after = &answer[start + open.len()..];
    let end = after
        .find("```")
        .map(|e| start + open.len() + e + 3)
        .unwrap_or(answer.len());
    let mut out = String::new();
    out.push_str(answer[..start].trim_end());
    let tail = answer[end..].trim_start();
    if !tail.is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(tail);
    }
    out
}

/// One change as the chat lists it.
#[derive(Debug, Clone, Serialize)]
pub struct ChangeLine {
    pub text: String,
    /// False when the step was refused; `text` then says why.
    pub applied: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppliedBatch {
    /// For Undo; None when nothing was changed.
    pub batch_id: Option<String>,
    pub lines: Vec<ChangeLine>,
}

/// How to put one applied step back.
#[derive(Debug, Clone)]
enum Undo {
    NoteTitle { id: String, title: String },
    NoteFolder { id: String, folder: String },
    SourceFolder { id: String, folder: String },
    FolderName { id: String, name: String },
    RemoveFolder { id: String },
}

static UNDO: Mutex<Option<HashMap<String, Vec<Undo>>>> = Mutex::new(None);

fn quoted(s: &str) -> String {
    let s = s.trim();
    format!("“{}”", if s.is_empty() { "Untitled" } else { s })
}

/// Apply the steps in order. Each is checked on its own; a refused step is
/// listed with the reason and the rest still run.
pub async fn apply(pool: &SqlitePool, steps: &[Step]) -> AppliedBatch {
    let mut lines = Vec::new();
    let mut undo = Vec::new();
    let mut refs: HashMap<String, String> = HashMap::new();
    let folder_names: HashMap<String, String> = folders::list(pool)
        .await
        .map(|all| all.into_iter().map(|f| (f.id, f.name)).collect())
        .unwrap_or_default();
    let mut names = folder_names;
    let resolve = |refs: &HashMap<String, String>, id: &str| -> String {
        refs.get(id).cloned().unwrap_or_else(|| id.to_string())
    };

    for step in steps {
        let result: Result<(String, Undo), String> = match step {
            Step::RenameNote { note_id, title } => rename_note(pool, note_id, title).await,
            Step::MoveNote { note_id, folder_id } => {
                let target = resolve(&refs, folder_id);
                move_note(pool, note_id, &target, &names).await
            }
            Step::MoveSource {
                source_id,
                folder_id,
            } => {
                let target = resolve(&refs, folder_id);
                move_source(pool, source_id, &target, &names).await
            }
            Step::CreateFolder {
                reference,
                name,
                parent_id,
            } => {
                let parent = parent_id.as_deref().map(|p| resolve(&refs, p));
                match folders::create_folder(pool, name, parent.as_deref()).await {
                    Ok(f) => {
                        if let Some(r) = reference {
                            refs.insert(r.clone(), f.id.clone());
                        }
                        names.insert(f.id.clone(), f.name.clone());
                        let under = parent
                            .as_deref()
                            .and_then(|p| names.get(p))
                            .map(|n| format!(" in {}", quoted(n)))
                            .unwrap_or_default();
                        Ok((
                            format!("Made the folder {}{under}", quoted(&f.name)),
                            Undo::RemoveFolder { id: f.id },
                        ))
                    }
                    Err(e) => Err(format!("Could not make the folder {}: {e}", quoted(name))),
                }
            }
            Step::RenameFolder { folder_id, name } => {
                let id = resolve(&refs, folder_id);
                let old = names.get(&id).cloned();
                match (old, folders::rename(pool, &id, name).await) {
                    (Some(old), Ok(())) => {
                        names.insert(id.clone(), name.trim().to_string());
                        Ok((
                            format!("Renamed the folder {} to {}", quoted(&old), quoted(name)),
                            Undo::FolderName { id, name: old },
                        ))
                    }
                    (None, _) => Err("Could not rename a folder: no such folder".to_string()),
                    (Some(old), Err(e)) => {
                        Err(format!("Could not rename the folder {}: {e}", quoted(&old)))
                    }
                }
            }
        };
        match result {
            Ok((text, u)) => {
                lines.push(ChangeLine {
                    text,
                    applied: true,
                });
                undo.push(u);
            }
            Err(text) => lines.push(ChangeLine {
                text,
                applied: false,
            }),
        }
    }

    let batch_id = if undo.is_empty() {
        None
    } else {
        let id = crate::db::new_id("changes");
        UNDO.lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(id.clone(), undo);
        Some(id)
    };
    AppliedBatch { batch_id, lines }
}

async fn rename_note(pool: &SqlitePool, id: &str, title: &str) -> Result<(String, Undo), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("Could not rename a note: no new title given".to_string());
    }
    if notes::in_vault(pool, id).await? {
        return Err("Notes in the vault are never changed by the assistant".to_string());
    }
    let note = notes::get(pool, id)
        .await
        .map_err(|_| "Could not rename a note: no such note".to_string())?;
    notes::update(pool, id, Some(title), None).await?;
    Ok((
        format!("Renamed {} to {}", quoted(&note.title), quoted(title)),
        Undo::NoteTitle {
            id: id.to_string(),
            title: note.title,
        },
    ))
}

async fn move_note(
    pool: &SqlitePool,
    id: &str,
    target: &str,
    names: &HashMap<String, String>,
) -> Result<(String, Undo), String> {
    if target == VAULT || notes::in_vault(pool, id).await? {
        return Err("Notes are never moved into or out of the vault by the assistant".to_string());
    }
    let note = notes::get(pool, id)
        .await
        .map_err(|_| "Could not move a note: no such note".to_string())?;
    let Some(name) = names.get(target) else {
        return Err(format!(
            "Could not move {}: no such folder",
            quoted(&note.title)
        ));
    };
    if note.folder_id == target {
        return Err(format!(
            "{} is already in {}",
            quoted(&note.title),
            quoted(name)
        ));
    }
    notes::move_note(pool, id, target).await?;
    Ok((
        format!("Moved {} to {}", quoted(&note.title), quoted(name)),
        Undo::NoteFolder {
            id: id.to_string(),
            folder: note.folder_id,
        },
    ))
}

async fn move_source(
    pool: &SqlitePool,
    id: &str,
    target: &str,
    names: &HashMap<String, String>,
) -> Result<(String, Undo), String> {
    let source = sources::get(pool, id)
        .await
        .map_err(|_| "Could not move a source: no such source".to_string())?;
    let Some(name) = names.get(target) else {
        return Err(format!(
            "Could not move {}: no such folder",
            quoted(&source.title)
        ));
    };
    if source.folder_id == target {
        return Err(format!(
            "{} is already in {}",
            quoted(&source.title),
            quoted(name)
        ));
    }
    sources::move_to_folder(pool, id, target).await?;
    Ok((
        format!("Moved {} to {}", quoted(&source.title), quoted(name)),
        Undo::SourceFolder {
            id: id.to_string(),
            folder: source.folder_id,
        },
    ))
}

/// Put a batch back, last change first. Refuses a batch already undone (or
/// from before a restart: undo lives in memory).
pub async fn undo(pool: &SqlitePool, batch_id: &str) -> Result<(), String> {
    let steps = UNDO
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|m| m.remove(batch_id))
        .ok_or_else(|| "These changes can no longer be undone".to_string())?;
    let mut failed = Vec::new();
    for step in steps.into_iter().rev() {
        let r = match &step {
            Undo::NoteTitle { id, title } => {
                notes::update(pool, id, Some(title), None).await.map(|_| ())
            }
            Undo::NoteFolder { id, folder } => notes::move_note(pool, id, folder).await.map(|_| ()),
            Undo::SourceFolder { id, folder } => {
                sources::move_to_folder(pool, id, folder).await.map(|_| ())
            }
            Undo::FolderName { id, name } => folders::rename(pool, id, name).await,
            Undo::RemoveFolder { id } => folders::delete(pool, id).await,
        };
        if let Err(e) = r {
            failed.push(e);
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Some changes could not be undone: {}",
            failed.join("; ")
        ))
    }
}

/// Apply an answer's changes (Ask everything only). Called once per answer.
pub async fn apply_answer(app: &AppHandle, answer: &str) -> Option<AppliedBatch> {
    let pool = crate::commands::pool(app).ok()?;
    match parse_actions(answer) {
        Ok(steps) if steps.is_empty() => None,
        Ok(steps) => {
            let batch = apply(&pool, &steps).await;
            if batch.batch_id.is_some() {
                // Every window re-reads its lists and open note.
                let _ = app.emit("db://changed", ());
            }
            Some(batch)
        }
        Err(e) => Some(AppliedBatch {
            batch_id: None,
            lines: vec![ChangeLine {
                text: e,
                applied: false,
            }],
        }),
    }
}

#[tauri::command]
pub async fn undo_changes(app: AppHandle, batch_id: String) -> Result<(), String> {
    let result = undo(&crate::commands::pool(&app)?, &batch_id).await;
    let _ = app.emit("db://changed", ());
    result
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderGatherItem {
    pub item_kind: String,
    pub item_id: String,
    pub title: String,
    pub current_folder_id: String,
    pub current_folder_name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderGatherPreview {
    pub target_folder_name: String,
    pub target_folder_id: Option<String>,
    pub items: Vec<FolderGatherItem>,
    pub filter: crate::db::taxonomy::ItemFilter,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GatherTargetItem {
    pub item_kind: String,
    pub item_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderGatherApplied {
    pub log_entry_id: String,
    pub folder_id: String,
    pub folder_name: String,
    pub moved_count: usize,
    pub rule_id: Option<String>,
}

/// Preview items matching `filter` to gather into `target_folder_name`
/// (creating the folder only after user confirmation). Vault is always excluded.
#[tauri::command]
pub async fn preview_folder_gather(
    app: AppHandle,
    target_folder_name: String,
    filter: crate::db::taxonomy::ItemFilter,
) -> Result<FolderGatherPreview, String> {
    let clean_target = target_folder_name.trim().to_string();
    if clean_target.is_empty() {
        return Err("Enter a folder name to gather items into".to_string());
    }
    if clean_target.eq_ignore_ascii_case(VAULT) {
        return Err("Items cannot be gathered into the Vault automatically".to_string());
    }
    let pool = crate::commands::pool(&app)?;
    let all_folders = folders::list(&pool).await?;
    let folder_names: HashMap<String, String> = all_folders
        .iter()
        .map(|f| (f.id.clone(), f.name.clone()))
        .collect();
    let existing_target = all_folders
        .iter()
        .find(|f| f.id != VAULT && f.name.eq_ignore_ascii_case(&clean_target))
        .map(|f| f.id.clone());

    let matched = crate::db::taxonomy::list_filtered_items(&pool, &filter).await?;
    let mut items = Vec::new();
    for n in matched.notes {
        if n.summary.folder_id == VAULT
            || existing_target
                .as_deref()
                .is_some_and(|tid| tid == n.summary.folder_id)
        {
            continue;
        }
        let reason = match (&n.genre_name, &n.primary_subject) {
            (Some(g), Some(s)) => format!("{g} · {s}"),
            (Some(g), None) => g.clone(),
            (None, Some(s)) => s.clone(),
            (None, None) => "Matches selected filter".to_string(),
        };
        let fname = folder_names
            .get(&n.summary.folder_id)
            .cloned()
            .unwrap_or_else(|| n.summary.folder_id.clone());
        items.push(FolderGatherItem {
            item_kind: "note".to_string(),
            item_id: n.summary.id,
            title: n.summary.title,
            current_folder_id: n.summary.folder_id,
            current_folder_name: fname,
            reason,
        });
    }
    for s in matched.sources {
        if s.source.folder_id == VAULT
            || existing_target
                .as_deref()
                .is_some_and(|tid| tid == s.source.folder_id)
        {
            continue;
        }
        let reason = match (&s.genre_name, &s.primary_subject) {
            (Some(g), Some(sub)) => format!("{g} · {sub}"),
            (Some(g), None) => g.clone(),
            (None, Some(sub)) => sub.clone(),
            (None, None) => "Matches selected filter".to_string(),
        };
        let fname = folder_names
            .get(&s.source.folder_id)
            .cloned()
            .unwrap_or_else(|| s.source.folder_id.clone());
        items.push(FolderGatherItem {
            item_kind: "source".to_string(),
            item_id: s.source.id,
            title: s.source.title,
            current_folder_id: s.source.folder_id,
            current_folder_name: fname,
            reason,
        });
    }

    Ok(FolderGatherPreview {
        target_folder_name: clean_target,
        target_folder_id: existing_target,
        items,
        filter,
    })
}

/// Apply user-confirmed folder gather moves as one undoable `sorting_log` entry
/// and optionally create an opt-in `folder_rules` automation rule — all inside
/// a single `BEGIN IMMEDIATE` transaction so a mid-loop error never leaves
/// un-undoable moves or orphan folders.
#[tauri::command]
pub async fn apply_folder_gather(
    app: AppHandle,
    target_folder_name: String,
    target_folder_id: Option<String>,
    items: Vec<GatherTargetItem>,
    create_rule_filter: Option<crate::db::taxonomy::ItemFilter>,
) -> Result<FolderGatherApplied, String> {
    if target_folder_id.as_deref() == Some(VAULT)
        || target_folder_name.trim().eq_ignore_ascii_case(VAULT)
    {
        return Err("Cannot gather into the Vault".to_string());
    }
    if let Some(ref filter) = create_rule_filter {
        let has_criteria = filter
            .genre_id
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || filter
                .schema_type
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            || !filter.subject_ids.is_empty();
        if !has_criteria {
            return Err(
                "Choose at least one genre, schema type, or subject criterion for the rule"
                    .to_string(),
            );
        }
    }

    let pool = crate::commands::pool(&app)?;
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;

    let mut created_folder_ids = Vec::new();
    let (folder_id, folder_name) = match target_folder_id {
        Some(fid) => {
            let name: Option<String> = sqlx::query_scalar("SELECT name FROM folders WHERE id = ?")
                .bind(&fid)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            let name = name.ok_or_else(|| "That folder does not exist".to_string())?;
            (fid, name)
        }
        None => {
            let clean = target_folder_name.trim();
            if clean.is_empty() {
                return Err("A folder needs a name".to_string());
            }
            let fid = crate::db::new_id("folder");
            sqlx::query(
                "INSERT INTO folders (id, parent_id, name, is_system) VALUES (?, NULL, ?, 0)",
            )
            .bind(&fid)
            .bind(clean)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            created_folder_ids.push(fid.clone());
            (fid, clean.to_string())
        }
    };

    let stamp = crate::db::now();
    let style_sheet_id: Option<String> =
        sqlx::query_scalar("SELECT value FROM app_state WHERE key = ?")
            .bind(notes::STYLE_SHEET_KEY)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    let mut moves = Vec::new();
    for item in items {
        match item.item_kind.as_str() {
            "note" => {
                if style_sheet_id.as_deref() == Some(item.item_id.as_str())
                    && folder_id != crate::db::GENERAL
                {
                    continue;
                }
                let row = sqlx::query_as::<_, (String, String)>(
                    "SELECT folder_id, placed_by FROM notes WHERE id = ?",
                )
                .bind(&item.item_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                let Some((from_folder, from_placed_by)) = row else {
                    continue;
                };
                if from_folder == VAULT || from_folder == folder_id {
                    continue;
                }
                sqlx::query(
                    "UPDATE notes SET folder_id = ?, placed_by = 'organize', updated_at = ? WHERE id = ?",
                )
                .bind(&folder_id)
                .bind(&stamp)
                .bind(&item.item_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                moves.push(crate::db::sorting_log::FolderMoveSnapshot {
                    item_kind: "note".to_string(),
                    item_id: item.item_id,
                    from_folder_id: from_folder,
                    from_placed_by: Some(from_placed_by),
                    to_folder_id: folder_id.clone(),
                });
            }
            "source" => {
                let from_folder: Option<String> =
                    sqlx::query_scalar("SELECT folder_id FROM sources WHERE id = ?")
                        .bind(&item.item_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                let Some(from_folder) = from_folder else {
                    continue;
                };
                if from_folder == VAULT || from_folder == folder_id {
                    continue;
                }
                sqlx::query("UPDATE sources SET folder_id = ? WHERE id = ?")
                    .bind(&folder_id)
                    .bind(&item.item_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
                moves.push(crate::db::sorting_log::FolderMoveSnapshot {
                    item_kind: "source".to_string(),
                    item_id: item.item_id,
                    from_folder_id: from_folder,
                    from_placed_by: None,
                    to_folder_id: folder_id.clone(),
                });
            }
            _ => {}
        }
    }

    let rule_id = if let Some(filter) = create_rule_filter {
        let rid = crate::db::new_id("frule");
        let rule_name = format!("Keep “{folder_name}” updated");
        let filter_json = serde_json::to_string(&filter).map_err(|e| e.to_string())?;
        sqlx::query(
            "INSERT INTO folder_rules (id, name, folder_id, filter_json, enabled, created_at)
             VALUES (?, ?, ?, ?, 1, ?)",
        )
        .bind(&rid)
        .bind(&rule_name)
        .bind(&folder_id)
        .bind(&filter_json)
        .bind(&stamp)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        Some(rid)
    } else {
        None
    };

    let moved_count = moves.len();
    let payload = crate::db::sorting_log::UndoPayload::FolderOp(
        crate::db::sorting_log::FolderOpUndoPayload {
            created_folder_ids,
            moves,
            renames: Vec::new(),
            created_rule_id: rule_id.clone(),
        },
    );
    let summary = format!("Gathered {moved_count} items into “{folder_name}”");
    let log_entry_id = crate::db::new_id("slog");
    let payload_json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO sorting_log
         (id, batch_id, kind, item_kind, item_id, summary, undo_payload, created_at, undone_at)
         VALUES (?, NULL, 'folder_gather', NULL, NULL, ?, ?, ?, NULL)",
    )
    .bind(&log_entry_id)
    .bind(&summary)
    .bind(&payload_json)
    .bind(&stamp)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    tx.commit().await.map_err(|e| e.to_string())?;

    let _ = app.emit("db://changed", ());
    Ok(FolderGatherApplied {
        log_entry_id,
        folder_id,
        folder_name,
        moved_count,
        rule_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{test_pool, GENERAL};

    #[test]
    fn steps_are_read_from_the_fenced_block() {
        let answer = "Done.\n```bacon-actions\n[{\"op\":\"rename_note\",\"note_id\":\"n1\",\"title\":\"New\"},\
                      {\"op\":\"create_folder\",\"ref\":\"f1\",\"name\":\"Recipes\",\"parent_id\":null}]\n```\nAll set.";
        let steps = parse_actions(answer).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(
            steps[0],
            Step::RenameNote {
                note_id: "n1".into(),
                title: "New".into()
            }
        );
        assert_eq!(strip_actions(answer), "Done.\n\nAll set.");
        assert!(parse_actions("no block here").unwrap().is_empty());
        assert!(parse_actions("```bacon-actions\n[{\"op\":\"delete_note\"}]\n```").is_err());
    }

    #[tokio::test]
    async fn changes_apply_in_order_and_undo_puts_them_back() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Pasta").await.unwrap();
        let steps = vec![
            Step::CreateFolder {
                reference: Some("f1".into()),
                name: "Recipes".into(),
                parent_id: None,
            },
            Step::MoveNote {
                note_id: note.id.clone(),
                folder_id: "f1".into(),
            },
            Step::RenameNote {
                note_id: note.id.clone(),
                title: "Weeknight pasta".into(),
            },
        ];
        let batch = apply(&pool, &steps).await;
        assert!(batch.lines.iter().all(|l| l.applied), "{:?}", batch.lines);
        let moved = notes::get(&pool, &note.id).await.unwrap();
        assert_ne!(moved.folder_id, GENERAL);
        assert_eq!(moved.title, "Weeknight pasta");

        undo(&pool, batch.batch_id.as_deref().unwrap())
            .await
            .unwrap();
        let back = notes::get(&pool, &note.id).await.unwrap();
        assert_eq!(back.title, "Pasta");
        assert_eq!(back.folder_id, GENERAL);
        assert!(!folders::list(&pool)
            .await
            .unwrap()
            .iter()
            .any(|f| f.name == "Recipes"));
    }

    /// The vault is never read or changed by a model (AGENTS.md).
    #[tokio::test]
    async fn the_vault_is_refused() {
        let pool = test_pool().await;
        let note = notes::create_note(&pool, None, "Private").await.unwrap();
        let batch = apply(
            &pool,
            &[Step::MoveNote {
                note_id: note.id.clone(),
                folder_id: VAULT.into(),
            }],
        )
        .await;
        assert!(!batch.lines[0].applied);
        assert!(batch.batch_id.is_none());
        assert_eq!(
            notes::get(&pool, &note.id).await.unwrap().folder_id,
            GENERAL
        );
    }
}
