//! `GET /api/term?root=…&id=…` (WebSocket): follow a task's terminal from another device.
//!
//! Needs the `terminal` scope (raw output can show anything, input is code execution).
//! On connect, and whenever the device fell behind, the host sends `{"type":"reset"}` and then
//! the last output of the pane (tcon-core keeps 256 KB per pane) as one binary frame, so the
//! screen isn't blank; live output follows as binary frames. A device that reads too slowly is
//! cut off the pane's tap and resynced this way: it loses old output, the pty never waits.
//!
//! The device is view-only until it sends `{"type":"control"}`; only the controlling device may
//! send `{"type":"input","data":…}` and `{"type":"resize","cols":…,"rows":…}`. `release` gives
//! control back. The person at the desktop always keeps the keyboard: their typing never goes
//! through this. Only the desktop app shares terminals (`404` on the headless host).
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::{Extension, body::Bytes};
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::devices::Scope;
use crate::error::ApiError;
use crate::remote::Caller;

/// Writing one frame to a device may take this long before the socket is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
/// Output chunks buffered between the pane's tap and the socket writer.
const QUEUE: usize = 64;

/// Which socket controls which pane.
#[derive(Default)]
pub struct Controls {
    holder: Mutex<HashMap<String, u64>>,
    next: std::sync::atomic::AtomicU64,
}

impl Controls {
    fn conn_id(&self) -> u64 {
        self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
    }
    pub fn take(&self, pane: &str, conn: u64) {
        self.holder.lock().insert(pane.to_string(), conn);
    }
    pub fn release(&self, pane: &str, conn: u64) {
        let mut h = self.holder.lock();
        if h.get(pane) == Some(&conn) {
            h.remove(pane);
        }
    }
    pub fn holds(&self, pane: &str, conn: u64) -> bool {
        self.holder.lock().get(pane) == Some(&conn)
    }
}

#[derive(Deserialize)]
pub struct TermQuery {
    root: String,
    id: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClientMsg {
    Control,
    Release,
    Input { data: String },
    Resize { cols: u16, rows: u16 },
}

pub async fn term(
    State(st): State<Arc<AppState>>,
    Extension(caller): Extension<Caller>,
    Query(q): Query<TermQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if !caller.scope.allows(Scope::Terminal) {
        return ApiError::forbidden("this device may not use terminals (needs the terminal scope)")
            .into_response();
    }
    let Some(desktop) = st.desktop.clone() else {
        return ApiError::not_found("terminals are shared by the desktop app only").into_response();
    };
    let root = match st.root(&q.root) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    let Some(task) = tcon_core::tasks::load(&root)
        .tasks
        .into_iter()
        .find(|t| t.id == q.id)
    else {
        return ApiError::not_found(format!("no task {}", q.id)).into_response();
    };
    let pane = task.pane_id;
    if pane.is_empty() || !desktop.pty().is_alive(&pane) {
        return ApiError::not_found(format!("{} has no open terminal", q.id)).into_response();
    }
    if let Some(r) = &st.remote {
        r.record(&caller, "terminal-attach", &format!("{} {}", root, q.id));
    }
    ws.on_upgrade(move |socket| run(socket, st, caller, pane))
}

async fn send_timeout<S>(sink: &mut S, msg: Message) -> bool
where
    S: futures_util::Sink<Message> + Unpin,
{
    matches!(
        tokio::time::timeout(WRITE_TIMEOUT, sink.send(msg)).await,
        Ok(Ok(()))
    )
}

fn text(v: Value) -> Message {
    Message::Text(v.to_string().into())
}

/// Forward a pane's tap (blocking std channel) into a bounded async queue. Ends when the tap is
/// cut off or the socket side is gone.
fn pump_tap(rx: std::sync::mpsc::Receiver<Vec<u8>>) -> tokio::sync::mpsc::Receiver<Vec<u8>> {
    let (tx, out) = tokio::sync::mpsc::channel::<Vec<u8>>(QUEUE);
    tokio::task::spawn_blocking(move || {
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(chunk) => match tx.try_send(chunk) {
                    Ok(()) => {}
                    // The socket writer is behind: stop, the device resyncs from a snapshot.
                    Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => return,
                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => return,
                },
                Err(RecvTimeoutError::Timeout) if tx.is_closed() => return,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    out
}

async fn run(socket: WebSocket, st: Arc<AppState>, caller: Caller, pane: String) {
    let Some(desktop) = st.desktop.clone() else {
        return;
    };
    let registered = st.remote.as_ref().map(|r| r.connect(&caller, "terminal"));
    let (_guard, mut kill) = match registered {
        Some((g, k)) => (Some(g), Some(k)),
        None => (None, None),
    };
    let conn = st.terms.conn_id();
    let (mut sink, mut stream) = socket.split();
    'attach: loop {
        let Some((snapshot, tap)) = desktop.pty().attach(&pane) else {
            let _ = send_timeout(&mut sink, text(json!({ "type": "exit" }))).await;
            break;
        };
        let mut out = pump_tap(tap);
        if !send_timeout(&mut sink, text(json!({ "type": "reset" }))).await
            || !send_timeout(&mut sink, Message::Binary(Bytes::from(snapshot))).await
        {
            break;
        }
        loop {
            let killed = async {
                match kill.as_mut() {
                    Some(k) => {
                        while k.changed().await.is_ok() {
                            if *k.borrow() {
                                return;
                            }
                        }
                        // Sender gone: the host is shutting down.
                    }
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = killed => {
                    let _ = send_timeout(&mut sink, Message::Close(None)).await;
                    break 'attach;
                }
                chunk = out.recv() => match chunk {
                    Some(c) => {
                        if !send_timeout(&mut sink, Message::Binary(Bytes::from(c))).await {
                            break 'attach;
                        }
                    }
                    // Cut off the tap (too slow) or the pane respawned / exited.
                    None => continue 'attach,
                },
                msg = stream.next() => {
                    let Some(Ok(msg)) = msg else { break 'attach };
                    let reply = match msg {
                        Message::Text(t) => handle(&st, desktop.pty(), &caller, &pane, conn, t.as_str()),
                        Message::Close(_) => break 'attach,
                        _ => None,
                    };
                    if let Some(r) = reply
                        && !send_timeout(&mut sink, text(r)).await
                    {
                        break 'attach;
                    }
                }
            }
        }
    }
    st.terms.release(&pane, conn);
}

/// Apply one client message; returns the reply, if any.
fn handle(
    st: &AppState,
    pty: &tcon_core::pty::PtyManager,
    caller: &Caller,
    pane: &str,
    conn: u64,
    raw: &str,
) -> Option<Value> {
    let msg: ClientMsg = match serde_json::from_str(raw) {
        Ok(m) => m,
        Err(e) => return Some(json!({ "type": "error", "message": format!("bad message: {e}") })),
    };
    let view_only = || {
        Some(json!({
            "type": "error",
            "message": "view-only: send {\"type\":\"control\"} first"
        }))
    };
    match msg {
        ClientMsg::Control => {
            st.terms.take(pane, conn);
            if let Some(r) = &st.remote {
                r.record(caller, "terminal-control", pane);
            }
            Some(json!({ "type": "control", "holder": true }))
        }
        ClientMsg::Release => {
            st.terms.release(pane, conn);
            Some(json!({ "type": "control", "holder": false }))
        }
        ClientMsg::Input { data } => {
            if !st.terms.holds(pane, conn) {
                return view_only();
            }
            pty.write(pane, data.as_bytes())
                .err()
                .map(|e| json!({ "type": "error", "message": e.to_string() }))
        }
        ClientMsg::Resize { cols, rows } => {
            if !st.terms.holds(pane, conn) {
                return view_only();
            }
            pty.resize(pane, cols, rows)
                .err()
                .map(|e| json!({ "type": "error", "message": e.to_string() }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_is_per_pane_and_only_the_holder_releases() {
        let c = Controls::default();
        c.take("p", 1);
        assert!(c.holds("p", 1));
        assert!(!c.holds("p", 2));
        assert!(!c.holds("q", 1));
        c.release("p", 2);
        assert!(c.holds("p", 1), "another socket can't release it");
        c.take("p", 2);
        assert!(!c.holds("p", 1), "taking control moves it");
        c.release("p", 2);
        assert!(!c.holds("p", 2));
    }
}
