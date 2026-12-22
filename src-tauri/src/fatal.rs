//! A start that cannot go on (the notes database will not open, the window
//! cannot be made). A release build has no console and no window yet, so
//! without this Bacon would seem to do nothing when it is opened: say what
//! happened, where the notes are, and leave.

/// Tell the user why Bacon cannot start, then end the process.
pub fn could_not_start(what: &str) -> ! {
    tracing::error!("Bacon could not start: {what}");
    show("Bacon could not start", &message(what));
    // Not a crash: the next launch has nothing to check after it.
    crate::crash_log::end_session();
    std::process::exit(1);
}

fn message(what: &str) -> String {
    let folder = crate::config::config_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|_| "Bacon's data folder".to_string());
    format!(
        "{what}\n\nYour notes have not been changed. They are in\n{folder}\nwith copies made \
         before updates in the “backups” folder there; details are in “logs”."
    )
}

#[cfg(windows)]
fn show(title: &str, text: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            owner: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    const ICON_ERROR: u32 = 0x10;
    const SET_FOREGROUND: u32 = 0x1_0000;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide(title));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call,
    // and a null owner is allowed.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            ICON_ERROR | SET_FOREGROUND,
        );
    }
}

#[cfg(not(windows))]
fn show(title: &str, text: &str) {
    eprintln!("{title}: {text}");
}
