//! Paths the user names in a chat turn become readable for that conversation.
//!
//! Only the user's own words are scanned — never note, source or library text
//! quoted into a prompt, which could otherwise grant itself access. A path is
//! granted only if it exists, is absolute and is not a drive root; the grant
//! is read-only (the approval gate in `crate::approvals` still refuses every
//! write and Bacon's own database/settings). Grants are kept per engine
//! session in `session_grants`, also recorded as the session's engine
//! `attached_paths`, and named to the model in the prompt. Settings →
//! Advanced turns the whole thing off (`grant_mentioned_paths`).

use std::path::{Path, PathBuf};

use serde_json::json;
use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};

use crate::bigtiny::client::BigTinyClient;
use crate::db::now;
use crate::state::AppState;

/// Characters that cannot be part of a Windows path (or that close the
/// quoting/bracketing a path is usually wrapped in), so a candidate stops
/// there.
const STOP: &[char] = &[
    '\n', '\r', '"', '\'', '`', '<', '>', '|', '*', '?', ')', ']', '}',
];

/// Trailing punctuation that belongs to the sentence, not the path.
const TRAILING: &[char] = &['.', ',', ';', ':', '!', ' ', '\t'];

/// Every existing absolute path named in `text`, longest match per mention,
/// in order of appearance, without duplicates. `exists` is the file-system
/// check (injected for tests).
pub fn mentioned_paths(text: &str, exists: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let starts_drive = i + 2 < bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/');
        let starts_unc = i + 2 < bytes.len()
            && bytes[i] == b'\\'
            && bytes[i + 1] == b'\\'
            && bytes[i + 2].is_ascii_alphanumeric()
            && (i == 0 || bytes[i - 1] != b'\\');
        if !boundary || !(starts_drive || starts_unc) {
            i += 1;
            continue;
        }
        let rest = &text[i..];
        let end = rest.find(STOP).unwrap_or(rest.len());
        let mut candidate = rest[..end].trim_end_matches(TRAILING);
        // Unquoted paths may contain spaces, so the sentence may run on after
        // one: shorten word by word until something exists.
        let mut matched = None;
        loop {
            let path = Path::new(candidate);
            if is_grantable(candidate) && exists(path) {
                matched = Some(candidate.to_string());
                break;
            }
            match candidate.rfind([' ', '\t']) {
                Some(at) => candidate = candidate[..at].trim_end_matches(TRAILING),
                None => break,
            }
        }
        match matched {
            Some(path) => {
                i += path.len();
                let path = PathBuf::from(path);
                if !found.contains(&path) {
                    found.push(path);
                }
            }
            None => i += 1,
        }
    }
    found
}

/// A drive or UNC path with no `..` that names something below the root
/// (naming `C:\` must not open the whole disk).
fn is_grantable(candidate: &str) -> bool {
    let normalized = candidate.replace('/', "\\");
    let segments: Vec<&str> = normalized.split('\\').filter(|s| !s.is_empty()).collect();
    if segments.contains(&"..") {
        return false;
    }
    if normalized.starts_with("\\\\") {
        // \\server\share is the root of a share.
        segments.len() >= 3
    } else {
        // C: plus at least one name.
        segments.len() >= 2
    }
}

pub async fn add(pool: &SqlitePool, session_id: &str, paths: &[PathBuf]) -> Result<(), String> {
    for path in paths {
        sqlx::query(
            "INSERT INTO session_grants (session_id, path, created_at) VALUES (?, ?, ?)
             ON CONFLICT(session_id, path) DO NOTHING",
        )
        .bind(session_id)
        .bind(path.to_string_lossy())
        .bind(now())
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Every path granted in this session (for the approval gate).
pub async fn for_session(pool: &SqlitePool, session_id: &str) -> Result<Vec<PathBuf>, String> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT path FROM session_grants WHERE session_id = ? ORDER BY created_at, path",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(PathBuf::from).collect())
}

/// Grant what the user named in `message` for this session, if the setting
/// is on. Returns the paths granted by this turn (for the prompt). Best
/// effort: a failure leaves the turn as it was, without the grant.
pub async fn grant_from_message(
    app: &AppHandle,
    pool: &SqlitePool,
    client: &BigTinyClient,
    session_id: &str,
    message: &str,
) -> Vec<PathBuf> {
    let enabled = app
        .state::<AppState>()
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .grant_mentioned_paths;
    if !enabled {
        return Vec::new();
    }
    let paths = mentioned_paths(message, |p| p.exists());
    if paths.is_empty() {
        return paths;
    }
    if let Err(e) = add(pool, session_id, &paths).await {
        tracing::warn!("could not record the paths named in a turn: {e}");
        return Vec::new();
    }
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    // The engine's own grant list (union-merged), so its containment check
    // and tool choice know about them too.
    if let Err(e) = client
        .patch_json(
            &format!("/api/chat/{session_id}/config"),
            &json!({ "attached_paths": names }),
        )
        .await
    {
        tracing::debug!("could not attach the named paths to the session: {e}");
    }
    paths
}

/// Tell the model which named paths it may read, just before the user's
/// message (which must stay last; see `chat::display_text`).
pub fn annotate(prompt: String, paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return prompt;
    }
    let list: Vec<String> = paths
        .iter()
        .map(|p| format!("- {}", p.to_string_lossy()))
        .collect();
    let note = format!(
        "FILES THE USER NAMED: the user's message below names these files or folders, and you \
         may read them (and anything inside a named folder) with your read-only file tools:\n{}\n\n",
        list.join("\n")
    );
    match prompt.rfind(crate::bigtiny::chat::USER_OPEN) {
        Some(at) => format!("{}{note}{}", &prompt[..at], &prompt[at..]),
        None => format!("{prompt}\n\n{note}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(existing: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p: &Path| existing.iter().any(|e| Path::new(e) == p)
    }

    #[test]
    fn an_unquoted_path_with_spaces_is_found_by_shortening() {
        let exists = fs(&["D:\\Coding Projects\\Kitty\\Bacon"]);
        let text = "Please read the existing docs here and give me a sense: \
                    D:\\Coding Projects\\Kitty\\Bacon and tell me";
        assert_eq!(
            mentioned_paths(text, exists),
            vec![PathBuf::from("D:\\Coding Projects\\Kitty\\Bacon")]
        );
    }

    #[test]
    fn trailing_punctuation_and_quotes_are_not_part_of_the_path() {
        let exists = fs(&["C:\\notes\\a.md", "E:/data/report.pdf"]);
        let text = "Compare \"C:\\notes\\a.md\" with (E:/data/report.pdf).";
        assert_eq!(
            mentioned_paths(text, exists),
            vec![
                PathBuf::from("C:\\notes\\a.md"),
                PathBuf::from("E:/data/report.pdf")
            ]
        );
    }

    #[test]
    fn missing_paths_roots_and_traversal_are_not_granted() {
        let exists = fs(&["C:\\", "C:\\a\\..\\b", "D:\\real", "\\\\srv\\share"]);
        assert!(mentioned_paths("look at C:\\ please", &exists).is_empty());
        assert!(mentioned_paths("C:\\a\\..\\b", &exists).is_empty());
        assert!(mentioned_paths("D:\\nope\\x", &exists).is_empty());
        assert!(mentioned_paths("the share \\\\srv\\share", &exists).is_empty());
        // A drive letter glued to a word is not a path start.
        assert!(mentioned_paths("abcD:\\real", &exists).is_empty());
    }

    #[test]
    fn the_same_path_is_listed_once() {
        let exists = fs(&["D:\\real"]);
        assert_eq!(mentioned_paths("D:\\real and D:\\real", exists).len(), 1);
    }

    #[test]
    fn the_note_goes_just_before_the_users_message() {
        let prompt = format!("GUIDE\n\n{}", crate::bigtiny::chat::wrap_user_message("hi"));
        let out = annotate(prompt, &[PathBuf::from("D:\\x")]);
        assert!(out.find("FILES THE USER NAMED").unwrap() < out.find("<user_message>").unwrap());
        assert!(out.ends_with("</user_message>"));
        assert_eq!(crate::bigtiny::chat::display_text("user", &out), "hi");
        assert_eq!(annotate("P".into(), &[]), "P");
    }

    #[tokio::test]
    async fn grants_are_kept_per_session() {
        let pool = crate::db::test_pool().await;
        add(
            &pool,
            "s1",
            &[PathBuf::from("D:\\a"), PathBuf::from("D:\\a")],
        )
        .await
        .unwrap();
        add(&pool, "s2", &[PathBuf::from("E:\\b")]).await.unwrap();
        assert_eq!(
            for_session(&pool, "s1").await.unwrap(),
            vec![PathBuf::from("D:\\a")]
        );
        assert!(for_session(&pool, "s3").await.unwrap().is_empty());
    }
}
