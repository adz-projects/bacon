//! Bacon MCP server entry point: a stdio executable other apps on the same
//! engine spawn (Kitty registers a private row pointing at this binary).

mod db;
mod engine;
mod server;

use rmcp::ServiceExt;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let server = server::BaconServer::new()
        .serve(rmcp::transport::stdio())
        .await?;
    server.waiting().await?;
    Ok(())
}
