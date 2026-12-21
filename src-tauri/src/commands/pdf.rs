//! Export a note as PDF. The page lays the note out for print first (the
//! `.print-root` element, shown only to print media: the note's text in
//! Bacon's reading face, black on white, headings kept with what follows), then
//! asks for this command; WebView2 writes that page to the chosen file with
//! `PrintToPdf`. No second renderer and no model: the same note gives the same
//! document. Windows only (WebView2); elsewhere the command says so.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct PdfOptions {
    /// `letter` or `a4`.
    pub page_size: String,
    /// The note's title at the top of each page and page numbers at the foot.
    pub header_footer: bool,
    pub title: String,
}

/// Page size in inches.
fn page_inches(size: &str) -> (f64, f64) {
    match size {
        "a4" => (8.27, 11.69),
        _ => (8.5, 11.0),
    }
}

#[tauri::command]
pub async fn export_pdf(
    window: tauri::WebviewWindow,
    dest: String,
    options: PdfOptions,
) -> Result<(), String> {
    if !dest.to_ascii_lowercase().ends_with(".pdf") {
        return Err("Choose a file name ending in .pdf".to_string());
    }
    #[cfg(windows)]
    {
        imp::print(&window, dest, options).await
    }
    #[cfg(not(windows))]
    {
        let _ = (window, dest, options);
        Err("PDF export is available on Windows".to_string())
    }
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use tokio::sync::oneshot;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment6, ICoreWebView2_7,
    };
    use webview2_com::PrintToPdfCompletedHandler;
    use windows_core::{Interface, HSTRING};

    use super::{page_inches, PdfOptions};

    /// How long a PDF may take to write before the export gives up.
    const TIMEOUT: Duration = Duration::from_secs(90);

    type Done = oneshot::Sender<Result<(), String>>;

    pub async fn print(
        window: &tauri::WebviewWindow,
        dest: String,
        options: PdfOptions,
    ) -> Result<(), String> {
        crate::crash_log::crumb!("window {} PDF print started", window.label());
        let (tx, rx) = oneshot::channel();
        window
            .with_webview(move |webview| unsafe {
                if let Err((tx, e)) = start(&webview, &dest, &options, tx) {
                    tracing::warn!("PDF export could not start: {e}");
                    let _ = tx.send(Err("The PDF could not be started".to_string()));
                }
            })
            .map_err(|e| {
                tracing::warn!("PDF export: no webview: {e}");
                "The PDF could not be started".to_string()
            })?;
        let result = match tokio::time::timeout(TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("The PDF was not written".to_string()),
            Err(_) => Err("Writing the PDF took too long".to_string()),
        };
        crate::crash_log::crumb!(
            "window {} PDF print finished ({})",
            window.label(),
            if result.is_ok() { "ok" } else { "failed" }
        );
        result
    }

    /// Set up the print and hand `done` to its completion handler. On an
    /// error before the handler owns it, `done` comes back with the error.
    unsafe fn start(
        webview: &tauri::webview::PlatformWebview,
        dest: &str,
        options: &PdfOptions,
        done: Done,
    ) -> Result<(), (Done, windows_core::Error)> {
        let prepared = (|| -> windows_core::Result<_> {
            let core = webview
                .controller()
                .CoreWebView2()?
                .cast::<ICoreWebView2_7>()?;
            let env = webview.environment().cast::<ICoreWebView2Environment6>()?;
            let settings = env.CreatePrintSettings()?;
            let (w, h) = page_inches(&options.page_size);
            settings.SetPageWidth(w)?;
            settings.SetPageHeight(h)?;
            settings.SetMarginTop(1.0)?;
            settings.SetMarginBottom(1.0)?;
            settings.SetMarginLeft(1.0)?;
            settings.SetMarginRight(1.0)?;
            settings.SetScaleFactor(1.0)?;
            settings.SetShouldPrintBackgrounds(true)?;
            settings.SetShouldPrintHeaderAndFooter(options.header_footer)?;
            // The note's title in the header; no page address in the footer.
            settings.SetHeaderTitle(&HSTRING::from(options.title.as_str()))?;
            settings.SetFooterUri(&HSTRING::from(""))?;
            Ok((core, settings))
        })();
        let (core, settings) = match prepared {
            Ok(v) => v,
            Err(e) => return Err((done, e)),
        };
        // The handler owns `done` from here; a failure to start is reported
        // through a second sender kept for that case.
        let (inner_tx, inner_rx) = oneshot::channel::<Result<(), String>>();
        let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, ok| {
            let outcome = match result {
                Ok(()) if ok => Ok(()),
                Ok(()) => Err("The PDF could not be written there (is the file open?)".to_string()),
                Err(e) => {
                    tracing::warn!("PrintToPdf failed: {e}");
                    Err("The PDF could not be written".to_string())
                }
            };
            let _ = inner_tx.send(outcome);
            Ok(())
        }));
        if let Err(e) = core.PrintToPdf(&HSTRING::from(dest), &settings, &handler) {
            return Err((done, e));
        }
        tauri::async_runtime::spawn(async move {
            let outcome = inner_rx
                .await
                .unwrap_or_else(|_| Err("The PDF was not written".to_string()));
            let _ = done.send(outcome);
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::page_inches;

    #[test]
    fn page_sizes_are_in_inches() {
        assert_eq!(page_inches("letter"), (8.5, 11.0));
        assert_eq!(page_inches("a4"), (8.27, 11.69));
        assert_eq!(page_inches("anything"), (8.5, 11.0));
    }
}
