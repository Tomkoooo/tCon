//! Network reachability probe: lets the task runner tell "Claude exited because the network is
//! gone" from a real failure. Done in Rust (the webview CSP allows no extra connect hosts).
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const PROBE_HOST: &str = "api.anthropic.com:443";

/// True when a TCP connection to the Claude API can be opened within a few seconds.
#[tauri::command]
pub async fn net_check() -> bool {
    tauri::async_runtime::spawn_blocking(|| {
        let Ok(addrs) = PROBE_HOST.to_socket_addrs() else {
            return false;
        };
        addrs
            .into_iter()
            .any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(4)).is_ok())
    })
    .await
    .unwrap_or(false)
}
