//! The listener: one axum server, one WebSocket endpoint (`/ws`), the app's own web assets for
//! everything else. All protocol rules live in `session.rs`; this file only owns sockets.
//!
//! Hardening (docs/remote-security.md): off by default, loopback unless asked, plain `ws://` is
//! never offered on the LAN, `Host` and `Origin` are checked on every request (DNS rebinding and
//! cross-site WebSocket hijacking), connection count and message size are capped, and a socket
//! that doesn't authenticate in time is dropped.

use super::session::{Conn, Host, MAX_MESSAGE_BYTES, OUT_QUEUE, Out, now};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc, oneshot};

/// Simultaneous sockets (devices × tabs). Pairing attempts count too.
pub const MAX_CONNECTIONS: usize = 16;
/// A socket that has neither authenticated nor started pairing must do so within this time.
pub const AUTH_DEADLINE: Duration = Duration::from_secs(30);
/// Writing one message to a device may take this long before the socket is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

/// Which interface the listener binds to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    Loopback,
    /// The Tailscale address: the hop is WireGuard-encrypted, and every message is signed on top.
    Tailnet,
    /// Plain LAN: refused until the end-to-end channel exists (docs/remote-security.md, T-43).
    Lan,
}

impl Bind {
    pub fn parse(s: &str) -> Bind {
        match s {
            "tailnet" => Bind::Tailnet,
            "lan" => Bind::Lan,
            _ => Bind::Loopback,
        }
    }
}

/// The address to listen on for `bind`, or why that isn't possible.
pub fn bind_ip(bind: Bind, tailscale_ip: impl FnOnce() -> Option<Ipv4Addr>) -> Result<IpAddr, String> {
    match bind {
        Bind::Loopback => Ok(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        Bind::Tailnet => tailscale_ip().map(IpAddr::V4).ok_or_else(|| "Tailscale isn't running (no tailnet address found). Start Tailscale, or use loopback.".to_string()),
        Bind::Lan => Err("LAN access needs the end-to-end encrypted channel, which isn't built yet. Use your tailnet instead (it is already encrypted).".to_string()),
    }
}

/// `tailscale ip -4` (CLI in PATH, or the macOS app's bundled one), only if it is a 100.64.0.0/10 address.
pub fn tailscale_ipv4() -> Option<Ipv4Addr> {
    for bin in ["tailscale", "/Applications/Tailscale.app/Contents/MacOS/Tailscale"] {
        let Ok(out) = std::process::Command::new(bin).args(["ip", "-4"]).output() else { continue };
        if !out.status.success() {
            continue;
        }
        if let Some(ip) = String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.trim().parse::<Ipv4Addr>().ok()) {
            if is_cgnat(ip) {
                return Some(ip);
            }
        }
    }
    None
}

fn is_cgnat(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

// ───────────────────────────── Host / Origin ─────────────────────────────

/// Split `host:port` / `[::1]:port` into the host part.
fn host_part(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    authority.rsplit_once(':').map_or(authority, |(h, port)| if port.chars().all(|c| c.is_ascii_digit()) { h } else { authority })
}

/// Names the `Host` header may carry. Anything else (an attacker's domain pointing at this IP) is
/// refused: that is what stops DNS rebinding. Names a web page can't register are fine: loopback,
/// the bound IP, MagicDNS names (`*.ts.net`) and single-label names on a tailnet.
pub fn host_allowed(authority: &str, bind: Bind, ip: IpAddr) -> bool {
    let h = host_part(authority).to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    if matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1") || h == ip.to_string() {
        return true;
    }
    bind == Bind::Tailnet && (h.ends_with(".ts.net") || (!h.contains('.') && !h.contains(':')))
}

/// `Origin`, when a browser sends one, must be this very host: another site's page can't open the socket.
/// Native clients send none.
pub fn origin_allowed(origin: Option<&str>, authority: &str) -> bool {
    let Some(o) = origin else { return true };
    let Some(rest) = o.strip_prefix("http://").or_else(|| o.strip_prefix("https://")) else { return false };
    rest.eq_ignore_ascii_case(authority)
}

struct AppState {
    host: Arc<Host>,
    bind: Bind,
    ip: IpAddr,
    slots: Arc<Semaphore>,
    assets: Assets,
}

/// Web assets of the app, for serving the UI from the same origin (`connect-src 'self'`).
pub type Assets = Arc<dyn Fn(&str) -> Option<(Vec<u8>, String, Option<String>)> + Send + Sync>;

fn guard(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    let authority = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !host_allowed(authority, state.bind, state.ip) {
        return Err((StatusCode::FORBIDDEN, "unknown host").into_response());
    }
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if !origin_allowed(origin, authority) {
        return Err((StatusCode::FORBIDDEN, "origin not allowed").into_response());
    }
    Ok(())
}

async fn ws_route(State(st): State<Arc<AppState>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let Ok(permit) = st.slots.clone().try_acquire_owned() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "too many connections").into_response();
    };
    let host = st.host.clone();
    ws.max_message_size(MAX_MESSAGE_BYTES).max_frame_size(MAX_MESSAGE_BYTES).on_upgrade(move |socket| async move {
        socket_task(socket, host).await;
        drop(permit);
    })
}

async fn asset_route(State(st): State<Arc<AppState>>, headers: HeaderMap, uri: Uri) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    // A folder URL serves its index page (the phone app lives at `/pwa/`).
    let folder = uri.path().ends_with('/').then(|| format!("{}index.html", uri.path()));
    let path = folder.as_deref().unwrap_or(uri.path());
    // Exact asset, or the app shell for client-side routes. Never anything outside the bundle.
    let hit = (st.assets)(path).or_else(|| if path.rsplit('/').next().is_some_and(|f| f.contains('.')) { None } else { (st.assets)("/index.html") });
    match hit {
        Some((bytes, mime, csp)) => {
            let mut r = ([(header::CONTENT_TYPE, mime), (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()), (header::CACHE_CONTROL, "no-cache".to_string())], bytes).into_response();
            if let Some(csp) = csp.and_then(|c| c.parse().ok()) {
                r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, csp);
            }
            r
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn socket_task(socket: WebSocket, host: Arc<Host>) {
    let (mut tx, mut rx) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<Out>(OUT_QUEUE);
    let mut conn = Conn::new(host.new_conn_id(), out_tx);

    let writer = tokio::spawn(async move {
        while let Some(o) = out_rx.recv().await {
            let msg = match o {
                Out::Text(s) => Message::Text(s.into()),
                Out::Binary(b) => Message::Binary(b.into()),
                Out::Close => break,
            };
            // A device that stops reading must not hold anything up: give up on it.
            if !matches!(tokio::time::timeout(WRITE_TIMEOUT, tx.send(msg)).await, Ok(Ok(()))) {
                break;
            }
        }
        let _ = tx.close().await;
    });

    let mut kick = host.subscribe_kick();
    let mut outcomes = host.subscribe_outcomes();
    let deadline = tokio::time::sleep(AUTH_DEADLINE);
    tokio::pin!(deadline);
    let mut waiting_for_pairing = false;
    loop {
        tokio::select! {
            msg = rx.next() => match msg {
                Some(Ok(Message::Text(t))) => {
                    if !host.handle_text(&mut conn, t.as_str(), now()).await { break; }
                    if !waiting_for_pairing && conn.device.is_none() && conn.has_pending_pairing() {
                        // The user needs time to approve on the host: stretch the deadline once.
                        waiting_for_pairing = true;
                        deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(super::auth::PENDING_TTL_SECS as u64 + 10));
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                // Binary frames from devices aren't part of the protocol.
                Some(Ok(Message::Binary(_))) | Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
            },
            k = kick.recv() => match k {
                Ok(k) => if host.kick_applies(&conn, &k) { break },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break, // can't tell what was missed: safest to drop
                Err(_) => break,
            },
            o = outcomes.recv() => {
                if let Ok(o) = o {
                    if let Some(m) = host.pairing_outcome(&mut conn, &o) { let _ = conn.out.send(m).await; }
                }
            }
            _ = &mut deadline, if conn.device.is_none() => break,
        }
    }
    host.conn_closed(&mut conn);
    let _ = conn.out.send(Out::Close).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
}

// ───────────────────────────── running server ─────────────────────────────

pub struct Running {
    pub addr: SocketAddr,
    pub bind: Bind,
    shutdown: Option<oneshot::Sender<()>>,
    task: tauri::async_runtime::JoinHandle<()>,
    host: Arc<Host>,
}

impl Running {
    pub fn stop(mut self) {
        // Drop the sockets first (graceful shutdown would wait for them), then stop accepting.
        self.host.close_all();
        if let Some(s) = self.shutdown.take() {
            let _ = s.send(());
        }
        let task = self.task;
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            task.abort();
        });
    }
}

fn router(state: Arc<AppState>) -> Router {
    Router::new().route("/ws", get(ws_route)).fallback(get(asset_route)).with_state(state)
}

/// Bind and serve. `port` 0 picks a free one (tests).
pub async fn start(host: Arc<Host>, bind: Bind, ip: IpAddr, port: u16, assets: Assets) -> Result<Running, String> {
    let listener = tokio::net::TcpListener::bind(SocketAddr::new(ip, port)).await.map_err(|e| format!("can't listen on {ip}:{port}: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let state = Arc::new(AppState { host: host.clone(), bind, ip, slots: Arc::new(Semaphore::new(MAX_CONNECTIONS)), assets });
    let (tx, rx) = oneshot::channel::<()>();
    let task = tauri::async_runtime::spawn(async move {
        let _ = axum::serve(listener, router(state)).with_graceful_shutdown(async move { let _ = rx.await; }).await;
    });
    Ok(Running { addr, bind, shutdown: Some(tx), task, host })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};

    #[test]
    fn lan_is_refused_and_tailnet_needs_tailscale() {
        assert_eq!(bind_ip(Bind::Loopback, || None).unwrap(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert!(bind_ip(Bind::Lan, || Some(Ipv4Addr::new(100, 64, 0, 1))).unwrap_err().contains("encrypted"));
        assert!(bind_ip(Bind::Tailnet, || None).is_err());
        assert_eq!(bind_ip(Bind::Tailnet, || Some(Ipv4Addr::new(100, 101, 102, 103))).unwrap().to_string(), "100.101.102.103");
        assert_eq!(Bind::parse("tailnet"), Bind::Tailnet);
        assert_eq!(Bind::parse("whatever"), Bind::Loopback, "unknown values fall back to the safe mode");
    }

    #[test]
    fn only_cgnat_addresses_count_as_tailnet() {
        assert!(is_cgnat(Ipv4Addr::new(100, 64, 1, 1)));
        assert!(is_cgnat(Ipv4Addr::new(100, 127, 1, 1)));
        assert!(!is_cgnat(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_cgnat(Ipv4Addr::new(192, 168, 0, 5)));
    }

    #[test]
    fn host_header_blocks_dns_rebinding() {
        let lo = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(host_allowed("localhost:7878", Bind::Loopback, lo));
        assert!(host_allowed("127.0.0.1:7878", Bind::Loopback, lo));
        assert!(host_allowed("[::1]:7878", Bind::Loopback, lo));
        assert!(!host_allowed("evil.example:7878", Bind::Loopback, lo));
        assert!(!host_allowed("", Bind::Loopback, lo));
        let ts = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 9));
        assert!(host_allowed("100.64.0.9:7878", Bind::Tailnet, ts));
        assert!(host_allowed("mac.tail1234.ts.net", Bind::Tailnet, ts));
        assert!(host_allowed("mac:7878", Bind::Tailnet, ts));
        assert!(!host_allowed("evil.example", Bind::Tailnet, ts));
        assert!(!host_allowed("mac.evil.example", Bind::Tailnet, ts));
        // Loopback mode never accepts tailnet-style names.
        assert!(!host_allowed("mac.tail1234.ts.net", Bind::Loopback, lo));
    }

    #[test]
    fn origin_must_be_the_host_itself() {
        assert!(origin_allowed(None, "localhost:7878"));
        assert!(origin_allowed(Some("http://localhost:7878"), "localhost:7878"));
        assert!(origin_allowed(Some("https://mac.ts.net"), "mac.ts.net"));
        assert!(!origin_allowed(Some("https://evil.example"), "localhost:7878"));
        assert!(!origin_allowed(Some("null"), "localhost:7878"));
        assert!(!origin_allowed(Some("http://localhost:9999"), "localhost:7878"));
    }

    use crate::remote::auth::{DeviceKey, Scope};
    use crate::remote::session::tests::{rig, signed};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    fn no_assets() -> Assets {
        Arc::new(|p: &str| match p {
            "/index.html" => Some((b"<html>app</html>".to_vec(), "text/html".to_string(), None)),
            "/pwa/index.html" => Some((b"<html>phone</html>".to_vec(), "text/html".to_string(), None)),
            _ => None,
        })
    }

    async fn http_get(addr: SocketAddr, host: &str, path: &str) -> String {
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    /// Real sockets: pair over a WebSocket, call, then be kicked by "Disconnect all".
    #[tokio::test]
    async fn websocket_end_to_end() {
        let r = rig();
        let run = start(r.host.clone(), Bind::Loopback, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, no_assets()).await.unwrap();
        let url = format!("ws://{}/ws", run.addr);

        // Host / Origin checks happen before the upgrade.
        let mut bad_host = url.as_str().into_client_request().unwrap();
        bad_host.headers_mut().insert("host", "evil.example".parse().unwrap());
        assert!(tokio_tungstenite::connect_async(bad_host).await.is_err(), "rebinding host refused");
        let mut bad_origin = url.as_str().into_client_request().unwrap();
        bad_origin.headers_mut().insert("origin", "https://evil.example".parse().unwrap());
        assert!(tokio_tungstenite::connect_async(bad_origin).await.is_err(), "foreign origin refused");
        let mut same_origin = url.as_str().into_client_request().unwrap();
        same_origin.headers_mut().insert("origin", format!("http://{}", run.addr).parse().unwrap());
        assert!(tokio_tungstenite::connect_async(same_origin).await.is_ok(), "the app's own origin is fine");

        // Pair.
        let (mut ws, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
        let mut key = DeviceKey::generate();
        let offer = r.host.start_pairing().unwrap();
        let req = key.pair_request(&offer, "e2e phone").unwrap();
        ws.send(tokio_tungstenite::tungstenite::Message::text(json!({"pair": req}).to_string())).await.unwrap();
        let msg = ws.next().await.unwrap().unwrap().into_text().unwrap();
        let v: Value = serde_json::from_str(msg.as_str()).unwrap();
        assert_eq!(v["pairing"], "pending");
        r.host.confirm_pairing(v["id"].as_str().unwrap(), Scope::View, None, None, false).unwrap();
        let msg = ws.next().await.unwrap().unwrap().into_text().unwrap();
        assert!(msg.as_str().contains("approved"), "{msg}");

        // Signed call over the socket.
        ws.send(tokio_tungstenite::tungstenite::Message::text(signed(&r.host, &mut key, 7, "host.info", json!({})))).await.unwrap();
        let reply = loop {
            let m = ws.next().await.unwrap().unwrap().into_text().unwrap();
            let v: Value = serde_json::from_str(m.as_str()).unwrap();
            if v.get("id").is_some() { break v }
        };
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["ok"]["fingerprint"], r.host.fingerprint());
        assert_eq!(r.host.connected_list().len(), 1);

        // The web app is served from the same origin, with the same Host rules.
        let ok = http_get(run.addr, &run.addr.to_string(), "/some/route").await;
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("<html>app</html>"), "{ok}");
        let phone = http_get(run.addr, &run.addr.to_string(), "/pwa/").await;
        assert!(phone.starts_with("HTTP/1.1 200") && phone.contains("<html>phone</html>"), "the phone app is served at /pwa/: {phone}");
        assert!(http_get(run.addr, "evil.example", "/").await.starts_with("HTTP/1.1 403"));
        assert!(http_get(run.addr, &run.addr.to_string(), "/missing.js").await.starts_with("HTTP/1.1 404"));

        // Disconnect all: the socket closes and the device is revoked.
        assert_eq!(r.host.disconnect_all().unwrap(), 1);
        let end = tokio::time::timeout(Duration::from_secs(3), async {
            while let Some(m) = ws.next().await {
                if m.is_err() || matches!(m, Ok(tokio_tungstenite::tungstenite::Message::Close(_))) { break }
            }
        })
        .await;
        assert!(end.is_ok(), "the socket must be closed");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(r.host.connected_list().is_empty());
        run.stop();
    }

    #[tokio::test]
    async fn an_unauthenticated_socket_is_dropped_and_connections_are_capped() {
        let r = rig();
        let run = start(r.host.clone(), Bind::Loopback, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, no_assets()).await.unwrap();
        let url = format!("ws://{}/ws", run.addr);
        // Oversized message closes the connection.
        let (mut ws, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
        let _ = ws.send(tokio_tungstenite::tungstenite::Message::text("x".repeat(MAX_MESSAGE_BYTES + 10))).await;
        let end = tokio::time::timeout(Duration::from_secs(3), async { while let Some(Ok(m)) = ws.next().await { if m.is_close() { break } } }).await;
        assert!(end.is_ok());
        // Fill every slot; the next one is refused.
        let mut held = Vec::new();
        for _ in 0..MAX_CONNECTIONS {
            held.push(tokio_tungstenite::connect_async(url.as_str()).await.unwrap().0);
        }
        assert!(tokio_tungstenite::connect_async(url.as_str()).await.is_err(), "over the limit");
        drop(held);
        run.stop();
    }
}
