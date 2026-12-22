//! Bacon's own spellchecker: spellbook (Hunspell-compatible, pure Rust) with
//! the SCOWL-derived en-US and en-GB dictionaries bundled under
//! `dictionaries/` (MIT + BSD, licenses beside them), plus a personal
//! dictionary file in the config dir. The frontend gates this to desktop;
//! Android keeps the keyboard's checker.
//!
//! The dictionary for the configured locale loads once, off the main thread,
//! on the first check; switching locale reloads. Personal words are kept
//! lowercased and apply to whichever dictionary is active.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;

const EN_US_AFF: &str = include_str!("../dictionaries/en_US.aff");
const EN_US_DIC: &str = include_str!("../dictionaries/en_US.dic");
const EN_GB_AFF: &str = include_str!("../dictionaries/en_GB.aff");
const EN_GB_DIC: &str = include_str!("../dictionaries/en_GB.dic");

/// The locales on offer; anything else (a hand-edited file) reads as en-US.
pub fn normalize_locale(locale: &str) -> &'static str {
    if locale == "en-GB" {
        "en-GB"
    } else {
        "en-US"
    }
}

pub struct Engine {
    pub locale: &'static str,
    dict: spellbook::Dictionary,
    /// Personal words, lowercased.
    personal: HashSet<String>,
}

impl Engine {
    pub fn build(locale: &str, personal: HashSet<String>) -> Result<Self, String> {
        let locale = normalize_locale(locale);
        let (aff, dic) = if locale == "en-GB" {
            (EN_GB_AFF, EN_GB_DIC)
        } else {
            (EN_US_AFF, EN_US_DIC)
        };
        let dict = spellbook::Dictionary::new(aff, dic)
            .map_err(|e| format!("The spelling dictionary could not be read: {e}"))?;
        Ok(Self {
            locale,
            dict,
            personal,
        })
    }

    /// Whether a word is misspelled. Personal words always pass (straight and
    /// curly apostrophes normalized alike); spellbook applies Hunspell's case
    /// and ICONV rules (Hello/HELLO pass when hello is listed).
    pub fn misspelled(&self, word: &str) -> bool {
        if self.personal.contains(&personal_key(word)) {
            return false;
        }
        !self.dict.check(word)
    }

    pub fn suggest(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.dict.suggest(word, &mut out);
        out.truncate(8);
        out
    }
}

/// Normalize curly apostrophes to straight ASCII and lowercase, so a personal
/// word added from a smart-quoted note (`o’reilly`) matches plain text
/// (`O'Reilly`) and vice versa.
fn personal_key(word: &str) -> String {
    word.trim().replace('’', "'").to_lowercase()
}

/// The personal dictionary file: one word per line, in the config dir.
pub fn personal_path() -> Result<PathBuf, String> {
    Ok(crate::config::config_dir()?.join("personal-dictionary.txt"))
}

pub fn load_personal_from(path: &Path) -> HashSet<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashSet::new();
    };
    text.lines()
        .map(personal_key)
        .filter(|w| !w.is_empty())
        .collect()
}

fn save_personal_to(path: &Path, words: &HashSet<String>) -> Result<(), String> {
    let mut sorted: Vec<&str> = words.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, sorted.join("\n") + "\n").map_err(|e| e.to_string())
}

/// A word the personal dictionary accepts: letters, internal apostrophes
/// and hyphens, bounded length. Anything else is refused, not stored.
pub fn valid_personal_word(word: &str) -> bool {
    let word = word.trim();
    !word.is_empty()
        && word.chars().count() <= 64
        && word.chars().next().is_some_and(|c| c.is_alphabetic())
        && word.chars().last().is_some_and(|c| c.is_alphabetic())
        && word
            .chars()
            .all(|c| c.is_alphabetic() || c == '\'' || c == '’' || c == '-')
}

/// The engine for the configured locale, loaded on first use (off the main
/// thread) and reloaded when the locale changes.
async fn engine(app: &AppHandle) -> Result<Arc<Engine>, String> {
    let state = app.state::<AppState>();
    let locale = normalize_locale(
        &state
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .spellcheck_locale,
    )
    .to_string();
    let mut guard = state.spell.lock().await;
    if let Some(e) = guard.as_ref() {
        if e.locale == locale {
            return Ok(e.clone());
        }
    }
    let personal = load_personal_from(&personal_path()?);
    let built = tokio::task::spawn_blocking(move || Engine::build(&locale, personal))
        .await
        .map_err(|e| e.to_string())??;
    let built = Arc::new(built);
    *guard = Some(built.clone());
    Ok(built)
}

/// Check a batch of unique words; returns the misspelled ones. The frontend
/// extracts them from prose only (never code or URLs).
#[tauri::command]
pub async fn spell_check(app: AppHandle, words: Vec<String>) -> Result<Vec<String>, String> {
    if words.len() > 50_000 {
        return Err("Too many words to check at once".to_string());
    }
    let engine = engine(&app).await?;
    Ok(words
        .into_iter()
        .filter(|w| !w.is_empty() && engine.misspelled(w))
        .collect())
}

/// Suggestions for one misspelled word (right-click menu).
#[tauri::command]
pub async fn spell_suggest(app: AppHandle, word: String) -> Result<Vec<String>, String> {
    let engine = engine(&app).await?;
    Ok(engine.suggest(&word))
}

/// Add a word to the personal dictionary (it passes in every locale).
#[tauri::command]
pub async fn spell_add_word(app: AppHandle, word: String) -> Result<(), String> {
    let word = word.trim();
    if !valid_personal_word(word) {
        return Err("That cannot be added to the dictionary".to_string());
    }
    let path = personal_path()?;
    let mut words = load_personal_from(&path);
    words.insert(personal_key(word));
    save_personal_to(&path, &words)?;
    reload_personal(&app, words).await?;
    let _ = app.emit("spellcheck://changed", ());
    Ok(())
}

/// Remove a word from the personal dictionary.
#[tauri::command]
pub async fn spell_remove_word(app: AppHandle, word: String) -> Result<(), String> {
    let path = personal_path()?;
    let mut words = load_personal_from(&path);
    words.remove(&personal_key(&word));
    save_personal_to(&path, &words)?;
    reload_personal(&app, words).await?;
    let _ = app.emit("spellcheck://changed", ());
    Ok(())
}

/// A loaded engine picks up the new personal set at once (the dictionary is
/// rebuilt from the bundled source off the main thread); with none loaded,
/// the file is enough — the next check reads it.
async fn reload_personal(app: &AppHandle, words: HashSet<String>) -> Result<(), String> {
    let state = app.state::<AppState>();
    let mut guard = state.spell.lock().await;
    if let Some(e) = guard.as_ref() {
        let locale = e.locale;
        let rebuilt = tokio::task::spawn_blocking(move || Engine::build(locale, words))
            .await
            .map_err(|e| e.to_string())??;
        *guard = Some(Arc::new(rebuilt));
    }
    Ok(())
}

/// The personal dictionary, sorted (Settings shows it with remove buttons).
#[tauri::command]
pub async fn spell_personal_words() -> Result<Vec<String>, String> {
    let mut words: Vec<String> = load_personal_from(&personal_path()?).into_iter().collect();
    words.sort();
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(locale: &str) -> Engine {
        Engine::build(locale, HashSet::new()).unwrap()
    }

    #[test]
    fn the_bundled_dictionaries_check_and_suggest() {
        let us = engine("en-US");
        assert!(!us.misspelled("hello"));
        assert!(!us.misspelled("Hello"));
        assert!(!us.misspelled("HELLO"));
        assert!(us.misspelled("helo"));
        assert!(us.suggest("helo").contains(&"hello".to_string()));
        assert!(!us.misspelled("color"));
        // The British dictionary takes -ise and colour; the American one
        // takes color. (Each keeps its own variant.)
        let gb = engine("en-GB");
        assert!(!gb.misspelled("colour"));
        assert!(!gb.misspelled("realise"));
        assert!(!us.misspelled("realize"));
        // An unknown locale reads as en-US.
        assert_eq!(engine("fr").locale, "en-US");
    }

    #[test]
    fn personal_words_pass_in_any_case_and_locale() {
        let mut personal = HashSet::new();
        personal.insert(personal_key("bacon"));
        personal.insert(personal_key("o’reilly"));
        let e = Engine::build("en-GB", personal).unwrap();
        assert!(!e.misspelled("bacon"));
        assert!(!e.misspelled("Bacon"));
        assert!(!e.misspelled("O'Reilly"));
        assert!(!e.misspelled("O’Reilly"));
        // Smart-quote contractions also pass in the bundled dictionary via ICONV.
        assert!(!e.misspelled("don’t"));
        assert!(e.misspelled("baconz"));
    }

    #[test]
    fn the_personal_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("personal-dictionary.txt");
        let mut words = HashSet::new();
        words.insert("zeta".to_string());
        words.insert("alpha".to_string());
        save_personal_to(&path, &words).unwrap();
        let back = load_personal_from(&path);
        assert_eq!(back, words);
        // Mixed case and blank lines normalize on read.
        std::fs::write(&path, "  Mixed \n\nUPPER\n").unwrap();
        let back = load_personal_from(&path);
        assert!(back.contains("mixed"));
        assert!(back.contains("upper"));
        assert_eq!(back.len(), 2);
        // A missing file is an empty dictionary, not an error.
        assert!(load_personal_from(&dir.path().join("missing.txt")).is_empty());
    }

    #[test]
    fn only_word_shaped_personal_entries_are_accepted() {
        assert!(valid_personal_word("bacon"));
        assert!(valid_personal_word("don't"));
        assert!(valid_personal_word("well-known"));
        assert!(valid_personal_word("  spaced  "));
        assert!(!valid_personal_word(""));
        assert!(!valid_personal_word("   "));
        assert!(!valid_personal_word("123"));
        assert!(!valid_personal_word("a1b"));
        assert!(!valid_personal_word("-lead"));
        assert!(!valid_personal_word("trail-"));
        assert!(!valid_personal_word("has space"));
        assert!(!valid_personal_word(&"x".repeat(65)));
    }
}
