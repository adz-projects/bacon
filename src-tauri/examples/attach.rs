use bigtiny2_client::discovery::{attach_or_spawn, DiscoveryConfig};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("debug").init();
    let exe = std::path::PathBuf::from(
        r"D:\Coding Projects\Kitty\Bacon\src-tauri\binaries\bigtiny2-daemon-x86_64-pc-windows-msvc.exe",
    );
    let dir = exe.parent().unwrap().to_path_buf();
    let path = std::env::var("PATH").unwrap_or_default();
    let env = vec![("PATH".to_string(), format!("{};{}", dir.display(), path))];
    println!("spawning {exe:?}");
    match attach_or_spawn(&DiscoveryConfig {
        daemon_binary: exe,
        daemon_args: vec![],
        min_api_version: 2,
        env,
    })
    .await
    {
        Ok(located) => println!(
            "OK port={} spawned={}",
            located.handshake.port, located.spawned_by_us
        ),
        Err(e) => println!("ERR {e}"),
    }
}
