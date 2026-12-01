//! Minimal relay for hosts that cannot be reached directly (T-43 spike, design reference).
//!
//! Both sides connect OUTBOUND over WebSocket (so it works through any NAT / HTTPS proxy):
//!   host   : GET /host/<host-key>     one connection, stays open
//!   client : GET /client/<host-key>   one connection per phone/laptop
//! The relay never looks inside a frame. Client -> host frames get a 4-byte big-endian session id
//! prepended; host -> client frames must start with that id and are routed by it. Session lifecycle is told
//! to the host with text frames `open:<id>` / `close:<id>`. Payloads are end-to-end encrypted by T-41, so
//! the relay only ever sees ciphertext and sizes. Nothing is logged except counts.
//!
//! The host key is a public key (hex). The relay cannot prove who owns it, so a second host with the same
//! key is refused while the first is connected; an impostor can disturb availability but cannot read or
//! forge traffic because the end-to-end handshake (T-41) fails. Use `RELAY_MAX_HOSTS` / `RELAY_MAX_CLIENTS` to bound memory.
use axum::{
    extract::{ws::{Message, WebSocket, WebSocketUpgrade}, Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    Router,
};
use futures_util::{SinkExt, StreamExt};
use std::{
    collections::HashMap,
    sync::{atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed}, Arc, Mutex},
};
use tokio::sync::mpsc;

type Tx = mpsc::Sender<Message>;

struct Host {
    tx: Tx,
    clients: HashMap<u32, Tx>,
    next_id: u32,
}

#[derive(Default)]
struct Stats {
    hosts: AtomicUsize,
    clients: AtomicUsize,
    frames: AtomicU64,
    bytes: AtomicU64,
}

#[derive(Clone)]
struct App {
    hosts: Arc<Mutex<HashMap<String, Host>>>,
    stats: Arc<Stats>,
    max_hosts: usize,
    max_clients: usize,
}

fn env_num(k: &str, d: usize) -> usize {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let app = App {
        hosts: Default::default(),
        stats: Default::default(),
        max_hosts: env_num("RELAY_MAX_HOSTS", 1000),
        max_clients: env_num("RELAY_MAX_CLIENTS", 5000),
    };
    let router = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/stats", get(stats))
        .route("/host/{key}", get(host_ws))
        .route("/client/{key}", get(client_ws))
        .with_state(app);
    let addr = std::env::var("RELAY_ADDR").unwrap_or("127.0.0.1:8787".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("relay listening on {addr}");
    axum::serve(listener, router).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}

async fn stats(State(a): State<App>) -> String {
    format!(
        "{{\"hosts\":{},\"clients\":{},\"frames\":{},\"bytes\":{}}}",
        a.stats.hosts.load(Relaxed), a.stats.clients.load(Relaxed), a.stats.frames.load(Relaxed), a.stats.bytes.load(Relaxed)
    )
}

fn valid_key(k: &str) -> bool {
    (16..=128).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_hexdigit())
}

async fn host_ws(ws: WebSocketUpgrade, Path(key): Path<String>, State(a): State<App>) -> impl IntoResponse {
    if !valid_key(&key) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    {
        let hosts = a.hosts.lock().unwrap();
        if hosts.contains_key(&key) {
            return StatusCode::CONFLICT.into_response();
        }
        if hosts.len() >= a.max_hosts {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    ws.max_message_size(1 << 20).on_upgrade(move |s| run_host(s, key, a)).into_response()
}

async fn run_host(sock: WebSocket, key: String, a: App) {
    let (mut sink, mut stream) = sock.split();
    let (tx, mut rx) = mpsc::channel::<Message>(256);
    a.hosts.lock().unwrap().insert(key.clone(), Host { tx, clients: HashMap::new(), next_id: 1 });
    a.stats.hosts.fetch_add(1, Relaxed);
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if sink.send(m).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(msg)) = stream.next().await {
        if let Message::Binary(b) = msg {
            if b.len() < 4 {
                continue;
            }
            let id = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
            let target = a.hosts.lock().unwrap().get(&key).and_then(|h| h.clients.get(&id).cloned());
            if let Some(t) = target {
                a.stats.frames.fetch_add(1, Relaxed);
                a.stats.bytes.fetch_add(b.len() as u64, Relaxed);
                // try_send: a slow phone must not stall the host or other clients; the frame is dropped
                // (the E2E layer above retransmits / resyncs the terminal).
                let _ = t.try_send(Message::Binary(b.slice(4..)));
            }
        }
    }
    let host = a.hosts.lock().unwrap().remove(&key);
    a.stats.hosts.fetch_sub(1, Relaxed);
    if let Some(h) = host {
        for (_, c) in h.clients {
            let _ = c.try_send(Message::Close(None)); // host gone: clients reconnect and wait
        }
    }
    writer.abort();
}

async fn client_ws(ws: WebSocketUpgrade, Path(key): Path<String>, State(a): State<App>) -> impl IntoResponse {
    if !valid_key(&key) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if a.stats.clients.load(Relaxed) >= a.max_clients {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if !a.hosts.lock().unwrap().contains_key(&key) {
        return StatusCode::NOT_FOUND.into_response(); // host offline: tell the app right away
    }
    ws.max_message_size(1 << 20).on_upgrade(move |s| run_client(s, key, a)).into_response()
}

async fn run_client(sock: WebSocket, key: String, a: App) {
    let (mut sink, mut stream) = sock.split();
    let (tx, mut rx) = mpsc::channel::<Message>(256);
    let (id, host_tx) = {
        let mut hosts = a.hosts.lock().unwrap();
        let Some(h) = hosts.get_mut(&key) else { return };
        let id = h.next_id;
        h.next_id = h.next_id.wrapping_add(1).max(1);
        h.clients.insert(id, tx);
        (id, h.tx.clone())
    };
    a.stats.clients.fetch_add(1, Relaxed);
    let _ = host_tx.send(Message::Text(format!("open:{id}").into())).await;
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            let close = matches!(m, Message::Close(_));
            if sink.send(m).await.is_err() || close {
                break;
            }
        }
    });
    while let Some(Ok(msg)) = stream.next().await {
        if let Message::Binary(b) = msg {
            a.stats.frames.fetch_add(1, Relaxed);
            a.stats.bytes.fetch_add(b.len() as u64, Relaxed);
            let mut framed = Vec::with_capacity(b.len() + 4);
            framed.extend_from_slice(&id.to_be_bytes());
            framed.extend_from_slice(&b);
            if host_tx.send(Message::Binary(framed.into())).await.is_err() {
                break;
            }
        }
    }
    if let Some(h) = a.hosts.lock().unwrap().get_mut(&key) {
        h.clients.remove(&id);
    }
    a.stats.clients.fetch_sub(1, Relaxed);
    let _ = host_tx.send(Message::Text(format!("close:{id}").into())).await;
    writer.abort();
}
