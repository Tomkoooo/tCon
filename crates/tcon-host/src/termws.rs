//! `GET /api/term/ws?id=<tmux session>&cols=&rows=`: a terminal over a WebSocket. The host runs
//! `tmux attach` in a PTY and pipes it: binary frames are raw input/output bytes, text frames
//! from the client are JSON control messages (`{"type":"resize","cols":80,"rows":24}`). Closing
//! the socket only drops the attach client; the tmux session (and Claude in it) lives on.
//! The `/api` guard has already checked the token and the `Origin` header.
use std::io::{Read, Write};
use std::sync::Arc;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::AppState;
use crate::error::ApiError;
use crate::runner::Runner;
use crate::term::valid_id;

#[derive(Deserialize)]
pub struct WsQuery {
    id: String,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
}

/// A tmux client attached to one session through a PTY.
struct Attach {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    out: mpsc::Receiver<Vec<u8>>,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(2, 500),
        rows: rows.clamp(2, 200),
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Attach {
    fn spawn(runner: &Runner, id: &str, cols: u16, rows: u16) -> Result<Self, String> {
        let mut cmd = CommandBuilder::new("tmux");
        if let Some(s) = &runner.tmux_socket {
            cmd.args(["-L", s]);
        }
        // A phone and a desktop can share a session: size it to the client that typed last
        // (tmux >= 3.0; an older tmux just ignores the failure).
        let _ = runner.tmux(&[
            "set-option",
            "-t",
            &format!("={id}"),
            "window-size",
            "latest",
        ]);
        cmd.args(["attach-session", "-t", &format!("={id}")]);
        Self::spawn_command(cmd, cols, rows)
    }

    fn spawn_command(mut cmd: CommandBuilder, cols: u16, rows: u16) -> Result<Self, String> {
        // Like agents, the attach client never sees secrets or tCon's build variables.
        for (k, _) in std::env::vars_os() {
            if let Some(k) = k.to_str()
                && (tcon_core::env::is_secret_env_name(k)
                    || tcon_core::env::is_build_env_name(k)
                    || k == "CLAUDECODE")
            {
                cmd.env_remove(k);
            }
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|e| e.to_string())?;
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("can't attach: {e}"))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let (tx, out) = mpsc::channel(64);
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.blocking_send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            writer,
            master: pair.master,
            child,
            out,
        })
    }
}

impl Drop for Attach {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub async fn ws(
    State(st): State<Arc<AppState>>,
    Query(q): Query<WsQuery>,
    // Checked last, so a bad id or a switched-off host answers with its own error.
    up: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, ApiError> {
    if !st.terminals {
        return Err(ApiError::forbidden("terminals are turned off on this host"));
    }
    if !valid_id(&q.id) {
        return Err(ApiError::bad("bad terminal id"));
    }
    let id = q.id.clone();
    let s = st.clone();
    let alive = tokio::task::spawn_blocking(move || s.runner.alive(&id))
        .await
        .unwrap_or(false);
    if !alive {
        return Err(ApiError::not_found(format!("no terminal {}", q.id)));
    }
    let up = up.map_err(|e| ApiError::bad(e.to_string()))?;
    let (cols, rows) = (q.cols.unwrap_or(80), q.rows.unwrap_or(24));
    Ok(up.on_upgrade(move |sock| bridge(st, q.id, cols, rows, sock)))
}

async fn bridge(st: Arc<AppState>, id: String, cols: u16, rows: u16, mut sock: WebSocket) {
    let s = st.clone();
    let spawned = tokio::task::spawn_blocking(move || Attach::spawn(&s.runner, &id, cols, rows))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    let mut att = match spawned {
        Ok(a) => a,
        Err(e) => {
            let _ = sock
                .send(Message::Close(Some(CloseFrame {
                    code: 1011,
                    reason: e.chars().take(100).collect::<String>().into(),
                })))
                .await;
            return;
        }
    };
    pump(&mut att, &mut sock).await;
    // `att` drops here: the tmux client is killed, the session stays.
}

async fn pump(att: &mut Attach, sock: &mut WebSocket) {
    loop {
        tokio::select! {
            out = att.out.recv() => match out {
                Some(bytes) => {
                    if sock.send(Message::Binary(bytes.into())).await.is_err() {
                        return;
                    }
                }
                // tmux exited: the session ended or was closed.
                None => {
                    let _ = sock
                        .send(Message::Close(Some(CloseFrame {
                            code: 1000,
                            reason: "terminal ended".into(),
                        })))
                        .await;
                    return;
                }
            },
            msg = sock.recv() => match msg {
                Some(Ok(Message::Binary(b))) => {
                    if att.writer.write_all(&b).and_then(|_| att.writer.flush()).is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Text(t))) => control(att, t.as_str()),
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {} // ping/pong are answered by axum
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Control {
    Resize { cols: u16, rows: u16 },
    Ping,
}

fn control(att: &mut Attach, text: &str) {
    if let Ok(Control::Resize { cols, rows }) = serde_json::from_str(text) {
        let _ = att.master.resize(size(cols, rows));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(size(0, 0).cols, 2);
        assert_eq!(size(9999, 9999).rows, 200);
    }

    #[test]
    fn control_messages_parse() {
        let c: Control = serde_json::from_str(r#"{"type":"resize","cols":90,"rows":30}"#).unwrap();
        assert!(matches!(c, Control::Resize { cols: 90, rows: 30 }));
        assert!(serde_json::from_str::<Control>(r#"{"type":"ping"}"#).is_ok());
        assert!(serde_json::from_str::<Control>("garbage").is_err());
    }

    /// The bridge moves bytes both ways through a PTY (a stand-in for `tmux attach`).
    #[tokio::test]
    async fn pty_round_trip() {
        let mut cmd = CommandBuilder::new("cat");
        cmd.env("X", "1");
        let mut a = Attach::spawn_command(cmd, 80, 24).unwrap();
        a.writer.write_all(b"hello\n").unwrap();
        a.writer.flush().unwrap();
        let mut got = Vec::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while !String::from_utf8_lossy(&got).contains("hello")
            && tokio::time::Instant::now() < deadline
        {
            if let Ok(Some(b)) =
                tokio::time::timeout(std::time::Duration::from_millis(200), a.out.recv()).await
            {
                got.extend(b);
            }
        }
        assert!(String::from_utf8_lossy(&got).contains("hello"));
        a.master.resize(size(100, 30)).unwrap();
    }
}
