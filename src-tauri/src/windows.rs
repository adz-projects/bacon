//! Window creation. The first window is `main`; Ctrl+N opens more (`main-2`,
//! `main-3`, …), each a full Bacon window over the same notes. Settings and
//! the wizard are routes inside a window. The custom title bar (centered note title + window buttons) is
//! frontend-rendered, so the desktop window is decorationless.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const MAIN: &str = "main";

pub fn create_main(app: &AppHandle) -> Result<(), String> {
    build(app, MAIN, None)
}

/// Another window, offset a little from the one it was opened from so the two
/// do not sit exactly on top of each other.
pub fn create_another(app: &AppHandle, from: Option<&tauri::WebviewWindow>) -> Result<(), String> {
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
    build(app, &format!("{MAIN}-{n}"), at)
}

fn build(app: &AppHandle, label: &str, at: Option<(f64, f64)>) -> Result<(), String> {
    let builder = WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App("src/windows/main/index.html".into()),
    )
    .title("Bacon")
    .inner_size(1200.0, 800.0)
    .min_inner_size(800.0, 600.0);
    let builder = match at {
        Some((x, y)) => builder.position(x, y),
        None => builder.center(),
    };

    #[cfg(desktop)]
    let builder = builder.decorations(false);

    builder
        .build()
        .map(|_| ())
        .map_err(|e| format!("could not open the Bacon window: {e}"))
}
