//! Window creation. One window (`main`); settings and the wizard are routes
//! inside it. The custom title bar (centered note title + window buttons) is
//! frontend-rendered, so the desktop window is decorationless.

use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};

pub const MAIN: &str = "main";

pub fn create_main(app: &AppHandle) -> Result<(), String> {
    let builder = WebviewWindowBuilder::new(
        app,
        MAIN,
        WebviewUrl::App("src/windows/main/index.html".into()),
    )
    .title("Bacon")
    .inner_size(1200.0, 800.0)
    .min_inner_size(800.0, 600.0)
    .center();

    #[cfg(desktop)]
    let builder = builder.decorations(false);

    builder
        .build()
        .map(|_| ())
        .map_err(|e| format!("could not open the Bacon window: {e}"))
}
