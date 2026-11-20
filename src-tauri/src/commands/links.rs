//! Opening web links from notes and answers in the user's browser.

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

/// Open an `http(s):` or `mailto:` link in the default handler, and let it
/// come to the front. Windows only lets the foreground app hand focus on; the
/// browser is a different (often already running) process, so without this
/// it opens the page behind Bacon.
#[tauri::command]
pub async fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:"))
    {
        return Err("Only web and email links can be opened".to_string());
    }
    allow_any_foreground();
    app.opener().open_url(&url, None::<&str>).map_err(|e| {
        tracing::warn!("could not open {url}: {e}");
        "Could not open the link".to_string()
    })
}

#[cfg(windows)]
fn allow_any_foreground() {
    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(process_id: u32) -> i32;
    }
    /// `ASFW_ANY`: any process may take the foreground next.
    const ASFW_ANY: u32 = u32::MAX;
    // SAFETY: a plain Win32 call with no pointers; failure only means the
    // browser may open behind Bacon, as before.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

#[cfg(not(windows))]
fn allow_any_foreground() {}

/// Open another Bacon window (Ctrl+N), or one on a note ("Open in new
/// window" in the note list's menu).
#[tauri::command]
pub async fn new_window(
    app: AppHandle,
    window: tauri::WebviewWindow,
    note_id: Option<String>,
) -> Result<(), String> {
    crate::windows::create_another(&app, Some(&window), note_id).map_err(|e| {
        tracing::warn!("{e}");
        "Could not open a new window".to_string()
    })
}
