//! What survives a crash. A release build on Windows has no console, so
//! tracing's stdout went nowhere and a panic (which exits without a Windows
//! error report) left no trace at all. Warnings and errors are now also
//! written to `%APPDATA%/Bacon/logs/bacon.log`, and a panic is appended to
//! `logs/crash.log` with its thread, place and a backtrace before the default
//! hook runs.
//!
//! Neither file ever holds note text or secrets: only what `tracing` already
//! logs (user-safe by convention) and the panic message.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::fmt::writer::MakeWriterExt;

/// The log rolls over to `bacon.log.1` once it passes this size.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

fn logs_dir() -> Option<PathBuf> {
    let dir = crate::config::config_dir().ok()?.join("logs");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Opens `name` in `dir` for appending, rolling it over first when too big.
fn open_rolled(dir: &Path, name: &str) -> Option<File> {
    let path = dir.join(name);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&path, dir.join(format!("{name}.1")));
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// Tracing to stdout (as before) and, when the logs folder can be made, its
/// warnings and errors to `bacon.log`; then the panic hook.
pub fn init() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "bacon_lib=info,warn".into());
    let file = logs_dir().and_then(|dir| open_rolled(&dir, "bacon.log"));
    match file {
        Some(file) => {
            let writer = std::io::stdout.and(Mutex::new(file).with_max_level(tracing::Level::WARN));
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(writer)
                .init();
        }
        None => tracing_subscriber::fmt().with_env_filter(filter).init(),
    }
    install_panic_hook();
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let report = panic_report(
            &chrono::Local::now().to_rfc3339(),
            thread.name().unwrap_or("unnamed"),
            &info.to_string(),
            &std::backtrace::Backtrace::force_capture().to_string(),
        );
        if let Some(mut file) = logs_dir().and_then(|dir| open_rolled(&dir, "crash.log")) {
            let _ = file.write_all(report.as_bytes());
            let _ = file.sync_all();
        }
        tracing::error!(thread = thread.name().unwrap_or("unnamed"), "panic: {info}");
        default(info);
    }));
}

/// One crash.log entry. Pure, for tests.
fn panic_report(when: &str, thread: &str, info: &str, backtrace: &str) -> String {
    format!(
        "==== {when} · Bacon {} · thread '{thread}'\n{info}\n{backtrace}\n",
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_version_thread_place_and_backtrace() {
        let r = panic_report(
            "2026-12-10T09:00:00-05:00",
            "main",
            "panicked at src/x.rs:1:1:\nboom",
            "0: bacon::x",
        );
        assert!(
            r.starts_with("==== 2026-12-10T09:00:00-05:00 · Bacon "),
            "{r}"
        );
        assert!(r.contains("thread 'main'"), "{r}");
        assert!(r.contains("src/x.rs:1:1"), "{r}");
        assert!(r.contains("0: bacon::x"), "{r}");
    }

    #[test]
    fn a_big_log_rolls_over_before_opening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bacon.log");
        std::fs::write(&path, vec![b'x'; (MAX_LOG_BYTES + 1) as usize]).unwrap();
        let mut f = open_rolled(dir.path(), "bacon.log").unwrap();
        f.write_all(b"fresh").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"fresh");
        assert!(dir.path().join("bacon.log.1").is_file());
    }
}
