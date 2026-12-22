//! Bacon's own right-click menu, and no browser keys.
//!
//! WebView2's built-in menu (Back, Reload, Save as, Print…) never shows. Each
//! window's `ContextMenuRequested` is handled here: the native menu is
//! suppressed, the request is held open (a deferral), and the native items
//! worth keeping — spelling suggestions, Add to dictionary, Cut/Copy/Paste,
//! Paste as plain text, Select all — are sent to the window as
//! `context-menu://requested`. The frontend (`lib/contextMenu.ts`) decides
//! whether there is a menu at all and draws it; when the user picks a native
//! item, `context_menu_choose` hands its command id back so WebView2 runs it
//! itself (a real paste event, so the editor's clipboard path still runs; a
//! real spelling replacement). Every close answers, with `None` when nothing
//! was picked.
//!
//! The browser's accelerator keys (Ctrl+F find, Ctrl+P print, Ctrl+R/F5
//! reload, Ctrl+U, DevTools) are switched off too; editing keys stay.
//! Windows only: elsewhere the frontend opens its menu from the DOM event.
//!
//! The same per-window hook watches WebView2's `ProcessFailed`: a page whose
//! renderer died (out of memory, a GPU fault) left a blank or frozen window
//! and no record. Each failure is now logged, and a page whose renderer
//! exited is reloaded — at most `MAX_RELOADS` times in `RELOAD_WINDOW`, so a
//! page that keeps crashing cannot spin.

use serde::Serialize;

/// A native item the frontend may offer.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NativeItem {
    pub command_id: i32,
    /// WebView2's stable name: `spellCheck`, `addToDictionary`, `cut`,
    /// `copy`, `paste`, `pasteAndMatchStyle`, `selectAll`, `inspectElement`.
    pub name: String,
    pub label: String,
    pub enabled: bool,
}

/// What the window is told about one right-click.
#[derive(Debug, Clone, Serialize)]
pub struct MenuRequest {
    pub editable: bool,
    pub has_selection: bool,
    pub items: Vec<NativeItem>,
}

/// Which native items are passed on. DevTools only in debug builds.
pub fn keep(name: &str, debug: bool) -> bool {
    matches!(
        name,
        "spellCheck"
            | "addToDictionary"
            | "cut"
            | "copy"
            | "paste"
            | "pasteAndMatchStyle"
            | "selectAll"
    ) || (debug && name == "inspectElement")
}

/// A native label without its access-key ampersands (`&Copy` → `Copy`,
/// `&&` → `&`).
pub fn clean_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                out.push('&');
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// What a WebView2 process failure was, by its `COREWEBVIEW2_PROCESS_FAILED_KIND`,
/// and whether the page should be reloaded (only when its renderer exited:
/// the page is gone then, and a reload brings the window back; a stalled
/// renderer may recover, and a reload would throw its work away).
pub fn process_failure(kind: i32) -> (&'static str, bool) {
    match kind {
        0 => ("browser process exited", false),
        1 => ("page renderer exited", true),
        2 => ("page renderer stopped responding", false),
        3 => ("frame renderer exited", false),
        4 => ("utility process exited", false),
        5 => ("sandbox helper exited", false),
        6 => ("GPU process exited", false),
        _ => ("a helper process exited", false),
    }
}

/// The browser process behind every window is gone, and with it every page:
/// only a fresh start brings Bacon back. Once per run (each window reports
/// it), and never straight after a launch, which could go round in circles.
#[cfg(windows)]
fn browser_gone(app: &tauri::AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static HANDLED: AtomicBool = AtomicBool::new(false);
    if HANDLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    if crate::crash_log::uptime() < MIN_UPTIME {
        std::thread::spawn(|| {
            crate::fatal::could_not_start(
                "Microsoft Edge WebView2, which draws Bacon's windows, stopped right after the \
                 start. Restarting Windows or repairing WebView2 in Settings → Apps may help.",
            )
        });
        return;
    }
    tracing::error!("restarting Bacon: its browser process is gone");
    app.request_restart();
}

/// How long Bacon must have been up before it restarts itself.
#[cfg(windows)]
const MIN_UPTIME: std::time::Duration = std::time::Duration::from_secs(60);

/// Reloads allowed per window within `RELOAD_WINDOW`.
const MAX_RELOADS: usize = 3;
const RELOAD_WINDOW: std::time::Duration = std::time::Duration::from_secs(300);

/// Whether another reload is allowed, given earlier reload times (oldest
/// first; pruned here) and now. Pure, for tests.
pub fn may_reload(history: &mut Vec<std::time::Instant>, now: std::time::Instant) -> bool {
    history.retain(|t| now.duration_since(*t) < RELOAD_WINDOW);
    if history.len() >= MAX_RELOADS {
        return false;
    }
    history.push(now);
    true
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::time::Duration;

    use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2ContextMenuItem, ICoreWebView2ContextMenuRequestedEventArgs,
        ICoreWebView2Deferral, ICoreWebView2Settings3, ICoreWebView2_11,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
        COREWEBVIEW2_PROCESS_FAILED_KIND,
    };
    use webview2_com::{take_pwstr, ContextMenuRequestedEventHandler, ProcessFailedEventHandler};
    use windows_core::{Interface, BOOL, PWSTR};

    use super::{clean_label, keep, MenuRequest, NativeItem};

    /// The requests held open, by window label (UI thread only: COM objects).
    struct Pending {
        args: ICoreWebView2ContextMenuRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
        seq: u64,
    }

    thread_local! {
        static PENDING: RefCell<HashMap<String, Pending>> = RefCell::new(HashMap::new());
        /// Earlier requests displaced inside `ContextMenuRequested`; drained on
        /// the next main-thread turn so WebView2 is never re-entered mid-dispatch.
        static DISPLACED: RefCell<Vec<(String, Pending)>> = const { RefCell::new(Vec::new()) };
        static SEQ: RefCell<u64> = const { RefCell::new(0) };
    }

    /// A held request is answered on its own after this long.
    const TIMEOUT: Duration = Duration::from_secs(30);

    /// Set up one window: browser keys off, the menu bridged.
    pub fn install(window: &WebviewWindow) {
        let app = window.app_handle().clone();
        let label = window.label().to_string();
        // A request still held when the window begins closing or is destroyed
        // is let go, never completed: leaving a deferral open can stall
        // WebView2 teardown on close/logoff, and a later window may reuse the
        // label (`main` reopened).
        let gone = label.clone();
        window.on_window_event(move |event| match event {
            tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed => {
                forget(&gone);
            }
            _ => {}
        });
        let result = window.with_webview(move |webview| unsafe {
            if let Err(e) = setup(&webview.controller(), app, label) {
                tracing::warn!("could not set up the context menu bridge: {e}");
            }
        });
        if let Err(e) = result {
            tracing::warn!("could not reach the webview to set up its menu: {e}");
        }
    }

    unsafe fn setup(
        controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
        app: AppHandle,
        label: String,
    ) -> windows_core::Result<()> {
        let core = controller.CoreWebView2()?;
        let failed_label = label.clone();
        let failed_app = app.clone();
        if let Ok(settings) = core.Settings()?.cast::<ICoreWebView2Settings3>() {
            settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
        }
        let core11 = core.cast::<ICoreWebView2_11>()?;
        let mut token = 0i64;
        core11.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    on_request(&app, &label, args)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let reloads = RefCell::new(Vec::new());
        let mut failed_token = 0i64;
        core.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |sender, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    args.ProcessFailedKind(&mut kind)?;
                }
                let (what, reload) = super::process_failure(kind.0);
                crate::crash_log::crumb!("window {failed_label} WebView2 {what} (kind {})", kind.0);
                tracing::error!(window = %failed_label, "WebView2 {what} (kind {})", kind.0);
                if reload {
                    if super::may_reload(&mut reloads.borrow_mut(), std::time::Instant::now()) {
                        if let Some(view) = sender {
                            tracing::warn!(window = %failed_label, "reloading the page");
                            crate::windows::restore_again(&failed_label);
                            view.Reload()?;
                        }
                    } else {
                        tracing::error!(window = %failed_label, "page keeps failing; not reloading again");
                    }
                } else if kind.0 == 0 {
                    super::browser_gone(&failed_app);
                }
                Ok(())
            })),
            &mut failed_token,
        )?;
        Ok(())
    }

    unsafe fn on_request(
        app: &AppHandle,
        label: &str,
        args: ICoreWebView2ContextMenuRequestedEventArgs,
    ) -> windows_core::Result<()> {
        crate::crash_log::crumb!("window {label} context menu requested");
        // The native menu never shows; Bacon's is drawn by the page.
        args.SetHandled(true)?;
        let deferral = args.GetDeferral()?;
        let target = args.ContextMenuTarget()?;
        let mut editable = BOOL::default();
        target.IsEditable(&mut editable)?;
        let mut has_selection = BOOL::default();
        target.HasSelection(&mut has_selection)?;
        let request = MenuRequest {
            editable: editable.as_bool(),
            has_selection: has_selection.as_bool(),
            items: native_items(&args).unwrap_or_default(),
        };
        // Take any earlier open request out before inserting the new one, and
        // complete its deferral after this callback returns so WebView2 is not
        // re-entered mid-dispatch.
        let displaced = PENDING.with(|p| p.borrow_mut().remove(label));
        let seq = SEQ.with(|s| {
            *s.borrow_mut() += 1;
            *s.borrow()
        });
        PENDING.with(|p| {
            p.borrow_mut().insert(
                label.to_string(),
                Pending {
                    args,
                    deferral,
                    seq,
                },
            )
        });
        if let Some(old) = displaced {
            let old_app = app.clone();
            let old_label = label.to_string();
            DISPLACED.with(|d| d.borrow_mut().push((old_label.clone(), old)));
            let _ = app.run_on_main_thread(move || {
                let items: Vec<(String, Pending)> =
                    DISPLACED.with(|d| std::mem::take(&mut *d.borrow_mut()));
                for (lbl, item) in items {
                    if old_app.get_webview_window(&lbl).is_some() {
                        crate::crash_log::crumb!("window {lbl} context menu displaced");
                        unsafe {
                            let _ = item.deferral.Complete();
                        }
                    }
                }
            });
        }
        if app
            .emit_to(label, "context-menu://requested", &request)
            .is_err()
        {
            finish(label, None);
            return Ok(());
        }
        let (app2, label2) = (app.clone(), label.to_string());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(TIMEOUT).await;
            let label3 = label2.clone();
            let _ = app2.run_on_main_thread(move || finish_if(&label3, seq));
        });
        Ok(())
    }

    unsafe fn native_items(
        args: &ICoreWebView2ContextMenuRequestedEventArgs,
    ) -> windows_core::Result<Vec<NativeItem>> {
        let items = args.MenuItems()?;
        let mut count = 0u32;
        items.Count(&mut count)?;
        let mut out = Vec::new();
        for i in 0..count {
            let item: ICoreWebView2ContextMenuItem = items.GetValueAtIndex(i)?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
            item.Kind(&mut kind)?;
            if kind != COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND {
                continue;
            }
            let mut name = PWSTR::null();
            item.Name(&mut name)?;
            let name = take_pwstr(name);
            if !keep(&name, cfg!(debug_assertions)) {
                tracing::trace!("native menu item left out: {name}");
                continue;
            }
            let mut label = PWSTR::null();
            item.Label(&mut label)?;
            let mut command_id = 0i32;
            item.CommandId(&mut command_id)?;
            let mut enabled = BOOL::default();
            item.IsEnabled(&mut enabled)?;
            out.push(NativeItem {
                command_id,
                name,
                label: clean_label(&take_pwstr(label)),
                enabled: enabled.as_bool(),
            });
        }
        Ok(out)
    }

    /// Answer the window's open request: run `command` (a native item), or
    /// nothing.
    pub fn finish(label: &str, command: Option<i32>) {
        let pending = PENDING.with(|p| p.borrow_mut().remove(label));
        if let Some(p) = pending {
            crate::crash_log::crumb!(
                "window {label} context menu answered ({})",
                if command.is_some() {
                    "native item"
                } else {
                    "none"
                }
            );
            unsafe {
                if let Some(id) = command {
                    let _ = p.args.SetSelectedCommandId(id);
                }
                let _ = p.deferral.Complete();
            }
        }
    }

    /// Drop the window's held request (and any displaced ones) without
    /// answering them. Window events arrive on the UI thread, where `PENDING`
    /// and `DISPLACED` live.
    fn forget(label: &str) {
        let pending = PENDING.with(|p| p.borrow_mut().remove(label));
        let dropped_displaced = DISPLACED.with(|d| {
            let mut vec = d.borrow_mut();
            let before = vec.len();
            vec.retain(|(lbl, _)| lbl != label);
            before - vec.len()
        });
        if pending.is_some() || dropped_displaced > 0 {
            tracing::info!(
                window = %label,
                dropped_displaced,
                "context menu: request dropped with its window"
            );
        }
    }

    fn finish_if(label: &str, seq: u64) {
        let same = PENDING.with(|p| p.borrow().get(label).is_some_and(|x| x.seq == seq));
        if same {
            finish(label, None);
        }
    }
}

#[cfg(windows)]
pub use imp::install;

/// Not Windows: nothing to bridge (the frontend uses the DOM event).
#[cfg(not(windows))]
pub fn install(_window: &tauri::WebviewWindow) {}

/// The frontend's answer to `context-menu://requested`: the native item the
/// user picked, or `None` (Bacon's own item, or the menu was closed).
#[tauri::command]
pub async fn context_menu_choose(
    window: tauri::WebviewWindow,
    command_id: Option<i32>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let label = window.label().to_string();
        window
            .run_on_main_thread(move || imp::finish(&label, command_id))
            .map_err(|e| {
                tracing::warn!("could not answer the context menu: {e}");
                "The menu could not be closed".to_string()
            })?;
    }
    #[cfg(not(windows))]
    {
        let _ = (window, command_id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_editing_and_spelling_items_are_kept() {
        for name in [
            "spellCheck",
            "addToDictionary",
            "cut",
            "copy",
            "paste",
            "pasteAndMatchStyle",
            "selectAll",
        ] {
            assert!(keep(name, false), "{name}");
        }
        for name in [
            "back", "forward", "reload", "saveAs", "print", "emoji", "share", "other",
        ] {
            assert!(!keep(name, true), "{name}");
        }
        assert!(!keep("inspectElement", false));
        assert!(keep("inspectElement", true));
    }

    #[test]
    fn only_an_exited_page_renderer_reloads() {
        assert_eq!(process_failure(1), ("page renderer exited", true));
        for kind in [0, 2, 3, 4, 5, 6, 7, 8, 9, 42] {
            assert!(!process_failure(kind).1, "{kind}");
        }
    }

    #[test]
    fn reloads_are_capped_within_the_window() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let mut history = Vec::new();
        for i in 0..MAX_RELOADS {
            assert!(may_reload(
                &mut history,
                start + Duration::from_secs(i as u64)
            ));
        }
        assert!(!may_reload(&mut history, start + Duration::from_secs(10)));
        // Once the earlier ones age out, a reload is allowed again.
        assert!(may_reload(
            &mut history,
            start + RELOAD_WINDOW + Duration::from_secs(5)
        ));
    }

    #[test]
    fn access_key_ampersands_are_dropped() {
        assert_eq!(clean_label("&Copy"), "Copy");
        assert_eq!(clean_label("Paste &as plain text"), "Paste as plain text");
        assert_eq!(clean_label("Salt && pepper"), "Salt & pepper");
        assert_eq!(clean_label("receive"), "receive");
    }
}
