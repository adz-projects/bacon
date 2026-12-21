//! Breadcrumbs from the frontend: what the page is about to do natively
//! (a file dialog, a print) that Rust does not see itself. They go to
//! `bacon.log` with the rest (see `crash_log`).

use crate::crash_log::crumb;

/// The longest breadcrumb kept from the page.
const MAX_LEN: usize = 120;

/// One line, short, printable: what the page sent, made safe for the log.
fn clean(event: &str) -> String {
    event
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_LEN)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Write a breadcrumb from the page. The caller sends names and counts only,
/// never note text or paths.
#[tauri::command]
pub fn breadcrumb(event: String) -> Result<(), String> {
    let event = clean(&event);
    if !event.is_empty() {
        crumb!("page: {event}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_breadcrumb_is_one_short_line() {
        assert_eq!(clean("dialog open\nnext"), "dialog open next");
        assert_eq!(clean(&"x".repeat(500)).len(), MAX_LEN);
        assert_eq!(clean("  \t "), "");
    }
}
