//! What survives a crash. A release build on Windows has no console, so
//! tracing's stdout went nowhere and a panic (which exits without a Windows
//! error report) left no trace at all. Warnings and errors are now also
//! written to `%APPDATA%/Bacon/logs/bacon.log`, and a panic is appended to
//! `logs/crash.log` with its thread, place and a backtrace before the default
//! hook runs.
//!
//! `bacon.log` also takes breadcrumbs (see [`BREADCRUMB`]), and
//! `logs/running` marks a run in progress, so a run that crashed, hung or was
//! killed is noticed at the next launch.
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

/// The tracing target of breadcrumbs: short lines saying what the app was
/// doing (a window opened, a dialog shown, an IPC command started), written
/// to `bacon.log` at INFO so the last lines before a native crash, which
/// leaves no panic and no log line of its own, show where it was.
pub const BREADCRUMB: &str = "breadcrumb";

/// `crumb!("window {label} opened")`: one breadcrumb line. Never put note
/// text, titles, paths or secrets in one: names and counts only.
macro_rules! crumb {
    ($($arg:tt)*) => {
        tracing::info!(target: $crate::crash_log::BREADCRUMB, $($arg)*)
    };
}
pub(crate) use crumb;

/// Tracing to stdout (as before) and, when the logs folder can be made, its
/// warnings, errors and breadcrumbs to `bacon.log`; then the panic hook.
/// Lines carry the thread name and id, so they can be matched to the
/// threads of a crash dump.
pub fn init() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "bacon_lib=info,warn".into())
        .add_directive(
            format!("{BREADCRUMB}=info")
                .parse()
                .expect("a valid directive"),
        );
    let file = logs_dir().and_then(|dir| open_rolled(&dir, "bacon.log"));
    match file {
        Some(file) => {
            let to_file = Mutex::new(file).with_filter(|meta: &tracing::Metadata<'_>| {
                *meta.level() <= tracing::Level::WARN || meta.target() == BREADCRUMB
            });
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_thread_names(true)
                .with_thread_ids(true)
                .with_writer(std::io::stdout.and(to_file))
                .init();
        }
        None => tracing_subscriber::fmt().with_env_filter(filter).init(),
    }
    install_panic_hook();
}

/// The IPC command run in progress: its name and how many more times it
/// came straight after the first.
static LAST_COMMAND: Mutex<(String, u32)> = Mutex::new((String::new(), 0));

/// A breadcrumb for every IPC command as it arrives. A command repeated back
/// to back (spellcheck while typing) is written once, then counted, and the
/// count is written when another command comes.
pub fn command_started(name: &str) {
    let mut last = LAST_COMMAND.lock().unwrap_or_else(|e| e.into_inner());
    for line in next_command(&mut last, name) {
        crumb!("{line}");
    }
}

/// Flush any pending repeated-command count (so a crash or exit mid-burst
/// does not drop the trailing `(+N more)` line).
pub fn flush_command() {
    let mut last = LAST_COMMAND.lock().unwrap_or_else(|e| e.into_inner());
    if last.1 > 0 {
        let name = std::mem::take(&mut last.0);
        let count = last.1;
        last.1 = 0;
        crumb!("ipc {name} (+{count} more)");
    }
}

/// The lines to write for `name` arriving after `last`. Pure, for tests.
fn next_command(last: &mut (String, u32), name: &str) -> Vec<String> {
    if last.0 == name {
        last.1 += 1;
        return Vec::new();
    }
    let mut lines = Vec::new();
    if last.1 > 0 {
        lines.push(format!("ipc {} (+{} more)", last.0, last.1));
    }
    *last = (name.to_string(), 0);
    lines.push(format!("ipc {name}"));
    lines
}

static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// How long this run has lasted.
pub fn uptime() -> std::time::Duration {
    STARTED.get_or_init(std::time::Instant::now).elapsed()
}

/// `logs/running`: written at launch, removed at a clean exit. Found at the
/// next launch, the previous run crashed, hung or was killed.
const RUNNING_MARKER: &str = "running";

/// What the marker says about the run that wrote it.
fn marker_text(version: &str, pid: u32, started: &str) -> String {
    format!("Bacon {version} · pid {pid} · started {started}\n")
}

/// Called once per launch, from setup (after the single-instance plugin has
/// sent a second launch away, so only the running instance gets here).
/// Logs whether the previous run ended cleanly and writes this run's marker.
/// Returns true when it did not, so the caller can check the database.
pub fn begin_session() -> bool {
    uptime();
    let started = chrono::Local::now().to_rfc3339();
    let pid = std::process::id();
    crumb!(
        "launch: Bacon {} · pid {pid} · {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH
    );
    let Some(dir) = logs_dir() else {
        return false;
    };
    let path = dir.join(RUNNING_MARKER);
    let unclean = match std::fs::read_to_string(&path) {
        Ok(previous) => {
            tracing::warn!(
                "the previous run did not exit cleanly (crash, hang or kill): {}",
                previous.trim()
            );
            true
        }
        Err(_) => false,
    };
    let _ = std::fs::write(&path, marker_text(env!("CARGO_PKG_VERSION"), pid, &started));
    unclean
}

/// A clean exit: flush any trailing command count and remove the marker.
pub fn end_session() {
    flush_command();
    crumb!("exit: clean");
    if let Some(dir) = logs_dir() {
        let _ = std::fs::remove_file(dir.join(RUNNING_MARKER));
    }
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        flush_command();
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
    fn repeated_commands_are_written_once_then_counted() {
        let mut last = (String::new(), 0);
        assert_eq!(next_command(&mut last, "spellcheck"), ["ipc spellcheck"]);
        assert!(next_command(&mut last, "spellcheck").is_empty());
        assert!(next_command(&mut last, "spellcheck").is_empty());
        assert_eq!(
            next_command(&mut last, "get_note"),
            ["ipc spellcheck (+2 more)", "ipc get_note"]
        );
        assert_eq!(next_command(&mut last, "spellcheck"), ["ipc spellcheck"]);
    }

    #[test]
    fn the_marker_names_version_pid_and_start() {
        assert_eq!(
            marker_text("0.3.5", 42, "2026-12-18T09:00:00-05:00"),
            "Bacon 0.3.5 · pid 42 · started 2026-12-18T09:00:00-05:00\n"
        );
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
