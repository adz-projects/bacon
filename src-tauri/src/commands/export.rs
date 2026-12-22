//! Export commands: pre-export checks, Word, per-table CSV, folder list CSV.
//! All deterministic — no model in the path.

use serde::Serialize;
use tauri::AppHandle;

use crate::db::{notes, sources, tags};
use crate::export::{self, AssemblePart, ExportCheck};

use super::pool;

#[tauri::command]
pub async fn preexport_checks(app: AppHandle, note_id: String) -> Result<Vec<ExportCheck>, String> {
    let note = notes::get(&pool(&app)?, &note_id).await?;
    Ok(export::preexport_checks(&note.body_md))
}

#[tauri::command]
pub async fn export_note_docx(app: AppHandle, note_id: String, dest: String) -> Result<(), String> {
    let note = notes::get(&pool(&app)?, &note_id).await?;
    let dest = std::path::PathBuf::from(dest);
    let title = note.title.clone();
    let body = note.body_md.clone();
    tokio::task::spawn_blocking(move || export::export_docx(&title, &body, &dest))
        .await
        .map_err(|e| format!("export task panicked: {e}"))?
}

/// What assembling a folder would produce, and what the pre-export checks
/// say about it, so the user can decide before anything is written.
#[derive(Debug, Clone, Serialize)]
pub struct FolderExportPreview {
    pub note_count: usize,
    pub folder_count: usize,
    pub checks: Vec<ExportCheck>,
}

struct Assembled {
    folder_name: String,
    parts: Vec<AssemblePart>,
    note_count: usize,
    folder_count: usize,
}

/// Sort notes for assembly: `title` (A–Z), `oldest` or `newest` first by
/// creation time. Ties fall back to the id so the order is always the same.
fn sort_notes(notes: &mut [notes::Note], order: &str) {
    match order {
        "oldest" => notes.sort_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id))),
        "newest" => notes.sort_by(|a, b| (&b.created_at, &b.id).cmp(&(&a.created_at, &a.id))),
        _ => notes
            .sort_by(|a, b| (a.title.to_lowercase(), &a.id).cmp(&(b.title.to_lowercase(), &b.id))),
    }
}

async fn assemble_folder(
    pool: &sqlx::SqlitePool,
    folder_id: &str,
    include_subfolders: bool,
    order: &str,
) -> Result<Assembled, String> {
    let folders = crate::db::folders::list(pool).await?;
    let root = folders
        .iter()
        .find(|f| f.id == folder_id)
        .ok_or("That folder does not exist")?
        .clone();

    // The folders taking part, each with its notes loaded and sorted.
    let mut included: Vec<&crate::db::folders::Folder> = vec![&root];
    if include_subfolders {
        for id in crate::db::search::folder_subtree(pool, folder_id).await? {
            if id != folder_id {
                if let Some(f) = folders.iter().find(|f| f.id == id) {
                    included.push(f);
                }
            }
        }
    }
    let mut by_folder: std::collections::HashMap<String, Vec<notes::Note>> =
        std::collections::HashMap::new();
    for f in &included {
        let mut full = notes::list_full(pool, &f.id).await?;
        sort_notes(&mut full, order);
        by_folder.insert(f.id.clone(), full);
    }

    // Depth-first: a folder's own notes, then its subfolders (A–Z). A
    // subfolder with nothing in it (at any depth) is left out.
    fn walk(
        id: &str,
        depth: usize,
        folders: &[crate::db::folders::Folder],
        by_folder: &std::collections::HashMap<String, Vec<notes::Note>>,
        parts: &mut Vec<AssemblePart>,
        folder_count: &mut usize,
    ) -> usize {
        let mut count = 0;
        for n in by_folder.get(id).map(Vec::as_slice).unwrap_or_default() {
            parts.push(AssemblePart::Note {
                title: n.title.clone(),
                body: n.body_md.clone(),
                depth,
            });
            count += 1;
        }
        let mut kids: Vec<&crate::db::folders::Folder> = folders
            .iter()
            .filter(|f| f.parent_id.as_deref() == Some(id) && by_folder.contains_key(&f.id))
            .collect();
        kids.sort_by_key(|f| f.name.to_lowercase());
        for kid in kids {
            let before = parts.len();
            parts.push(AssemblePart::Folder {
                name: kid.name.clone(),
                depth: depth + 1,
            });
            let inner = walk(&kid.id, depth + 1, folders, by_folder, parts, folder_count);
            if inner == 0 {
                parts.truncate(before);
            } else {
                *folder_count += 1;
                count += inner;
            }
        }
        count
    }

    let mut parts = Vec::new();
    let mut folder_count = 0;
    let note_count = walk(
        &root.id,
        0,
        &folders,
        &by_folder,
        &mut parts,
        &mut folder_count,
    );
    Ok(Assembled {
        folder_name: root.name,
        parts,
        note_count,
        folder_count,
    })
}

#[tauri::command]
pub async fn preview_folder_docx(
    app: AppHandle,
    folder_id: String,
    include_subfolders: bool,
    order: String,
) -> Result<FolderExportPreview, String> {
    let a = assemble_folder(&pool(&app)?, &folder_id, include_subfolders, &order).await?;
    let body = export::assemble_document(&a.parts);
    Ok(FolderExportPreview {
        note_count: a.note_count,
        folder_count: a.folder_count,
        checks: export::preexport_checks(&body),
    })
}

/// Every note in a folder (and optionally its subfolders), assembled into one
/// Word document: a title page heading per note, the notes' own headings
/// nested beneath. Deterministic like the single-note export.
#[tauri::command]
pub async fn export_folder_docx(
    app: AppHandle,
    folder_id: String,
    dest: String,
    include_subfolders: bool,
    order: String,
) -> Result<(), String> {
    let a = assemble_folder(&pool(&app)?, &folder_id, include_subfolders, &order).await?;
    if a.note_count == 0 {
        return Err("There are no notes in this folder to export".to_string());
    }
    let body = export::assemble_document(&a.parts);
    let dest = std::path::PathBuf::from(dest);
    let title = a.folder_name;
    tokio::task::spawn_blocking(move || export::export_docx(&title, &body, &dest))
        .await
        .map_err(|e| format!("export task panicked: {e}"))?
}

/// One note as markdown (.md): its title as a level-1 heading, its own
/// headings nested beneath — the same shape the Word export gives it.
/// Deterministic: the same note, the same file.
#[tauri::command]
pub async fn export_note_md(app: AppHandle, note_id: String, dest: String) -> Result<(), String> {
    let note = notes::get(&pool(&app)?, &note_id).await?;
    let dest = std::path::PathBuf::from(dest);
    let title = note.title.clone();
    let body = note.body_md.clone();
    tokio::task::spawn_blocking(move || {
        let text = export::note_markdown(&title, &body);
        let text = crate::images::beside(&crate::images::dir()?, &text, &dest)?;
        std::fs::write(&dest, text).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("export task panicked: {e}"))?
}

/// Every note in a folder (and optionally its subfolders) as its own `.md`
/// file under `dest_dir`: subfolders become subdirectories, empty ones are
/// skipped, and same-titled notes get `_2`, `_3` suffixes. Deterministic like
/// the Word assembly. Returns the paths written.
#[tauri::command]
pub async fn export_folder_md(
    app: AppHandle,
    folder_id: String,
    dest_dir: String,
    include_subfolders: bool,
) -> Result<Vec<String>, String> {
    let pool = pool(&app)?;
    let folders = crate::db::folders::list(&pool).await?;
    let root = folders
        .iter()
        .find(|f| f.id == folder_id)
        .ok_or("That folder does not exist")?;

    let mut included_ids: std::collections::HashSet<String> =
        std::collections::HashSet::from([root.id.clone()]);
    if include_subfolders {
        for id in crate::db::search::folder_subtree(&pool, &folder_id).await? {
            included_ids.insert(id);
        }
    }

    // Walk from the root, giving sibling subfolders unique, case-insensitive
    // directory names (`_2`, `_3`…) so two folders like `Q1/2026` and `Q1:2026`
    // (or `Docs` and `docs` on Windows) never collide on disk.
    fn collect_dirs(
        parent_id: &str,
        parent_path: &std::path::Path,
        folders: &[crate::db::folders::Folder],
        included_ids: &std::collections::HashSet<String>,
        out: &mut Vec<(String, std::path::PathBuf)>,
    ) {
        let mut kids: Vec<&crate::db::folders::Folder> = folders
            .iter()
            .filter(|f| f.parent_id.as_deref() == Some(parent_id) && included_ids.contains(&f.id))
            .collect();
        kids.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
        let raw_names: Vec<String> = kids.iter().map(|f| f.name.clone()).collect();
        let dir_names = export::unique_names(&raw_names, "folder", "");
        for (kid, dir_name) in kids.into_iter().zip(dir_names) {
            let path = parent_path.join(dir_name);
            out.push((kid.id.clone(), path.clone()));
            collect_dirs(&kid.id, &path, folders, included_ids, out);
        }
    }

    let mut folder_paths: Vec<(String, std::path::PathBuf)> =
        vec![(root.id.clone(), std::path::PathBuf::new())];
    if include_subfolders {
        collect_dirs(
            &root.id,
            std::path::Path::new(""),
            &folders,
            &included_ids,
            &mut folder_paths,
        );
    }

    let mut dirs: Vec<(std::path::PathBuf, Vec<notes::Note>)> = Vec::new();
    for (fid, rel) in folder_paths {
        let mut full = notes::list_full(&pool, &fid).await?;
        if full.is_empty() {
            continue;
        }
        full.sort_by(|a, b| (a.title.to_lowercase(), &a.id).cmp(&(b.title.to_lowercase(), &b.id)));
        dirs.push((rel, full));
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));

    let mut files: Vec<(std::path::PathBuf, String)> = Vec::new();
    for (dir, full) in dirs {
        let titles: Vec<String> = full.iter().map(|n| n.title.clone()).collect();
        let names = export::md_filenames(&titles);
        for (note, name) in full.iter().zip(names) {
            files.push((
                dir.join(name),
                export::note_markdown(&note.title, &note.body_md),
            ));
        }
    }
    if files.is_empty() {
        return Err("There are no notes in this folder to export".to_string());
    }
    let dest = std::path::PathBuf::from(dest_dir);
    let paths: Vec<String> = files
        .iter()
        .map(|(p, _)| dest.join(p).to_string_lossy().into_owned())
        .collect();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        for (rel, content) in files {
            let path = dest.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let content = crate::images::beside(&crate::images::dir()?, &content, &path)?;
            std::fs::write(&path, content).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("export task panicked: {e}"))??;
    Ok(paths)
}

#[tauri::command]
pub async fn export_note_csv(
    app: AppHandle,
    note_id: String,
    dest_dir: String,
) -> Result<Vec<String>, String> {
    let note = notes::get(&pool(&app)?, &note_id).await?;
    let dir = std::path::PathBuf::from(dest_dir);
    let title = note.title.clone();
    let body = note.body_md.clone();
    let paths = tokio::task::spawn_blocking(move || export::export_tables_csv(&title, &body, &dir))
        .await
        .map_err(|e| format!("export task panicked: {e}"))??;
    Ok(paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

#[tauri::command]
pub async fn export_folder_csv(
    app: AppHandle,
    folder_id: String,
    dest: String,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let folder = crate::db::folders::list(&pool)
        .await?
        .into_iter()
        .find(|f| f.id == folder_id)
        .ok_or("That folder does not exist")?;
    let notes_in = notes::list_full(&pool, &folder_id).await?;
    let mut tag_names = tags::names_by_note_in_folder(&pool, &folder_id).await?;
    let rows: Vec<_> = notes_in
        .into_iter()
        .map(|full| {
            let names = tag_names.remove(&full.id).unwrap_or_default();
            (
                full.title,
                folder.name.clone(),
                names.join("; "),
                full.created_at,
                full.updated_at,
            )
        })
        .collect();
    let dest = std::path::PathBuf::from(dest);
    tokio::task::spawn_blocking(move || export::export_folder_csv(&rows, &dest))
        .await
        .map_err(|e| format!("export task panicked: {e}"))?
}

/// Sources are exported as their extracted text (the original file already
/// lives in Bacon's data dir; Word/CSV apply to notes).
#[tauri::command]
pub async fn export_source_text(
    app: AppHandle,
    source_id: String,
    dest: String,
) -> Result<(), String> {
    let pool = pool(&app)?;
    let source = sources::get(&pool, &source_id).await?;
    let text = sources::text(&pool, &source_id).await?;
    let header = format!("{}\nOrigin: {}\n\n", source.title, source.origin);
    let contents = format!("{header}{text}");
    tokio::task::spawn_blocking(move || {
        std::fs::write(&dest, contents).map_err(|e| format!("{dest}: {e}"))
    })
    .await
    .map_err(|e| format!("export task panicked: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{folders, test_pool};

    async fn add_note(pool: &sqlx::SqlitePool, folder: &str, title: &str, body: &str) {
        let n = notes::create_note(pool, Some(folder), title).await.unwrap();
        notes::update(pool, &n.id, None, Some(body)).await.unwrap();
    }

    fn titles(parts: &[AssemblePart]) -> Vec<String> {
        parts
            .iter()
            .map(|p| match p {
                AssemblePart::Folder { name, depth } => format!("[{depth}]{name}"),
                AssemblePart::Note { title, depth, .. } => format!("{depth}:{title}"),
            })
            .collect()
    }

    #[tokio::test]
    async fn a_folders_notes_assemble_in_the_chosen_order() {
        let pool = test_pool().await;
        let f = folders::create_folder(&pool, "Book", None).await.unwrap();
        add_note(&pool, &f.id, "banana", "b").await;
        add_note(&pool, &f.id, "Apple", "a").await;
        add_note(&pool, &f.id, "cherry", "c").await;

        let a = assemble_folder(&pool, &f.id, false, "title").await.unwrap();
        assert_eq!(a.folder_name, "Book");
        assert_eq!(titles(&a.parts), ["0:Apple", "0:banana", "0:cherry"]);
        assert_eq!((a.note_count, a.folder_count), (3, 0));

        // Creation order: the order they were written in (newest is the reverse).
        let oldest = assemble_folder(&pool, &f.id, false, "oldest")
            .await
            .unwrap();
        let newest = assemble_folder(&pool, &f.id, false, "newest")
            .await
            .unwrap();
        let mut reversed = titles(&newest.parts);
        reversed.reverse();
        assert_eq!(titles(&oldest.parts), reversed);
        assert_eq!(titles(&oldest.parts).len(), 3);
    }

    #[tokio::test]
    async fn subfolders_join_in_after_their_parents_notes_and_empty_ones_are_skipped() {
        let pool = test_pool().await;
        let root = folders::create_folder(&pool, "Book", None).await.unwrap();
        let part_b = folders::create_folder(&pool, "Part B", Some(&root.id))
            .await
            .unwrap();
        let part_a = folders::create_folder(&pool, "Part A", Some(&root.id))
            .await
            .unwrap();
        let empty = folders::create_folder(&pool, "Empty", Some(&root.id))
            .await
            .unwrap();
        folders::create_folder(&pool, "Deep empty", Some(&empty.id))
            .await
            .unwrap();
        let deep = folders::create_folder(&pool, "Deeper", Some(&part_a.id))
            .await
            .unwrap();
        add_note(&pool, &root.id, "Intro", "i").await;
        add_note(&pool, &part_b.id, "B1", "b").await;
        add_note(&pool, &part_a.id, "A1", "a").await;
        add_note(&pool, &deep.id, "D1", "d").await;

        let with = assemble_folder(&pool, &root.id, true, "title")
            .await
            .unwrap();
        assert_eq!(
            titles(&with.parts),
            [
                "0:Intro",
                "[1]Part A",
                "1:A1",
                "[2]Deeper",
                "2:D1",
                "[1]Part B",
                "1:B1"
            ]
        );
        assert_eq!((with.note_count, with.folder_count), (4, 3));

        // Without subfolders only the folder's own notes are taken.
        let without = assemble_folder(&pool, &root.id, false, "title")
            .await
            .unwrap();
        assert_eq!(titles(&without.parts), ["0:Intro"]);

        // The assembled text nests the headings as the structure says.
        let doc = export::assemble_document(&with.parts);
        assert!(
            doc.contains("# Part A\n\n## A1\n\na\n\n## Deeper\n\n### D1\n\nd"),
            "{doc}"
        );
        assert!(assemble_folder(&pool, "nope", false, "title")
            .await
            .is_err());
    }
}
