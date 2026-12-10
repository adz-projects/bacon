//! Bacon MCP server entry point: a stdio executable other apps on the same
//! engine spawn (Kitty registers a private row pointing at this binary).

mod db;
mod engine;
mod server;

use std::io::Write;

use rmcp::ServiceExt;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    install_panic_hook();
    let result = run().await;
    if let Err(e) = &result {
        // The client only sees the pipe close; say why where it can be found.
        crash_note(&format!("bacon-mcp stopped with an error: {e:#}"));
    }
    result
}

async fn run() -> anyhow::Result<()> {
    let server = server::BaconServer::new()
        .serve(rmcp::transport::stdio())
        .await?;
    server.waiting().await?;
    Ok(())
}

/// A panic is appended to `%APPDATA%/Bacon/logs/bacon-mcp-crash.log` before the
/// default hook prints it to stderr (which the MCP client logs). Never stdout:
/// that is the protocol channel.
fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        crash_note(&format!(
            "panic in thread '{}': {info}\n{}",
            thread.name().unwrap_or("unnamed"),
            std::backtrace::Backtrace::force_capture()
        ));
        default(info);
    }));
}

fn crash_note(text: &str) {
    let Some(dir) = dirs::config_dir().map(|d| d.join("Bacon").join("logs")) else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("bacon-mcp-crash.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 5 * 1024 * 1024) {
        let _ = std::fs::rename(&path, dir.join("bacon-mcp-crash.log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            f,
            "==== {} · bacon-mcp {}\n{text}\n",
            chrono::Local::now().to_rfc3339(),
            env!("CARGO_PKG_VERSION")
        );
    }
}
