//! Window creation. The first window is `main`; Ctrl+N opens more (`main-2`,
//! `main-3`, …), each a full Bacon window over the same notes. Settings and
//! the wizard are routes inside a window. The custom title bar (centered note title + window buttons) is
//! frontend-rendered, so the desktop window is decorationless.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::crash_log::crumb;

pub const MAIN: &str = "main";

/// Windows that were opened while no other window existed — they auto-open the
/// last note the user was working on, once.
static RESTORE_ON_OPEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn restore_set() -> &'static Mutex<HashSet<String>> {
    RESTORE_ON_OPEN.get_or_init(Default::default)
}

/// Whether this window opened with no other window open (consumed once).
pub fn take_restore(label: &str) -> bool {
    restore_set()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(label)
}

/// The page of this window is being loaded again: it reopens the last note.
#[cfg(windows)]
pub fn restore_again(label: &str) {
    restore_set()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(label.to_string());
}

/// Windows opened on a particular note ("Open in new window"), by label.
static OPEN_ON: OnceLock<Mutex<std::collections::HashMap<String, String>>> = OnceLock::new();

fn open_on() -> &'static Mutex<std::collections::HashMap<String, String>> {
    OPEN_ON.get_or_init(Default::default)
}

/// The note this window was opened on, if any (consumed once).
pub fn take_open_on(label: &str) -> Option<String> {
    open_on()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(label)
}

pub fn create_main(app: &AppHandle) -> Result<(), String> {
    build(app, MAIN, None)
}

/// Another window, offset a little from the one it was opened from so the two
/// do not sit exactly on top of each other; with `note_id`, opened on that note.
pub fn create_another(
    app: &AppHandle,
    from: Option<&tauri::WebviewWindow>,
    note_id: Option<String>,
) -> Result<(), String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(2);
    let mut n = NEXT.fetch_add(1, Ordering::SeqCst);
    while app.get_webview_window(&format!("{MAIN}-{n}")).is_some() {
        n = NEXT.fetch_add(1, Ordering::SeqCst);
    }
    let at = from.and_then(|w| {
        let scale = w.scale_factor().ok()?;
        let pos = w.outer_position().ok()?.to_logical::<f64>(scale);
        Some((pos.x + 32.0, pos.y + 32.0))
    });
    let label = format!("{MAIN}-{n}");
    if let Some(id) = note_id {
        open_on()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(label.clone(), id);
    }
    let res = build(app, &label, at);
    if res.is_err() {
        let _ = take_open_on(&label);
    }
    res
}

fn build(app: &AppHandle, label: &str, at: Option<(f64, f64)>) -> Result<(), String> {
    let restore = app.webview_windows().is_empty();
    if restore {
        restore_set()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(label.to_string());
    }
    let builder = WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App("src/windows/main/index.html".into()),
    )
    .title("Bacon")
    .inner_size(1300.0, 800.0)
    .min_inner_size(800.0, 600.0);
    let builder = match at {
        Some((x, y)) => builder.position(x, y),
        None => builder.center(),
    };

    #[cfg(desktop)]
    let builder = builder.decorations(false);

    let res = builder
        .build()
        .map(|window| {
            crumb!("window {label} opened");
            watch(&window);
            crate::context_menu::install(&window)
        })
        .map_err(|e| format!("could not open the Bacon window: {e}"));
    if res.is_err() && restore {
        let _ = take_restore(label);
    }
    res
}

/// Windows whose page has taken the close request in hand.
static CLOSING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn closing() -> std::sync::MutexGuard<'static, HashSet<String>> {
    CLOSING
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// The page heard the close request and is saving its note.
pub fn ack_close(label: &str) {
    closing().insert(label.to_string());
}

/// How long the page has to answer a close request.
const CLOSE_ANSWER: std::time::Duration = std::time::Duration::from_secs(3);

/// The page saves the open note and then closes its window itself
/// (`lib/closeWindow.ts`). A page that crashed or hangs would never do it, and
/// its window could not be closed at all: without an answer, close it here.
fn close_if_unanswered(app: &AppHandle, label: &str) {
    closing().remove(label);
    let app = app.clone();
    let label = label.to_string();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(CLOSE_ANSWER).await;
        if closing().remove(&label) {
            return;
        }
        if let Some(window) = app.get_webview_window(&label) {
            tracing::warn!(window = %label, "the page did not answer the close request; closing it");
            let _ = window.destroy();
        }
    });
}

/// Breadcrumbs for the window's life and OS drag-drop over it (both run
/// native COM and window code in the process). Hovering is not logged: it
/// fires on every mouse move.
fn watch(window: &tauri::WebviewWindow) {
    let label = window.label().to_string();
    let app = window.app_handle().clone();
    window.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { .. } => {
            crumb!("window {label} close requested");
            close_if_unanswered(&app, &label);
        }
        tauri::WindowEvent::Destroyed => crumb!("window {label} destroyed"),
        tauri::WindowEvent::DragDrop(drop) => match drop {
            tauri::DragDropEvent::Enter { paths, .. } => {
                crumb!("window {label} OS drag entered ({} item(s))", paths.len())
            }
            tauri::DragDropEvent::Drop { paths, .. } => {
                crumb!("window {label} OS drop ({} item(s))", paths.len())
            }
            tauri::DragDropEvent::Leave => crumb!("window {label} OS drag left"),
            _ => {}
        },
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_flag_is_consumed_once_per_window_label() {
        restore_set()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert("test-win".to_string());
        assert!(take_restore("test-win"));
        assert!(!take_restore("test-win"));
        assert!(!take_restore("other-win"));
    }
}
