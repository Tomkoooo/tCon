//! `GET /api/term/ws?id=<tmux session>&cols=&rows=`: a terminal over a WebSocket. The host runs
//! `tmux attach` in a PTY and pipes it: binary frames are raw input/output bytes, text frames
//! from the client are JSON control messages (`{"type":"resize","cols":80,"rows":24}`,
//! `{"type":"scroll","lines":10}`, see [`Scroller`]). Closing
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
    let target = id.clone();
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
    let mut scroller = Scroller::new(st.clone(), target);
    pump(&mut att, &mut sock, &mut scroller).await;
    // Not left in copy mode: whatever types into the session next would be swallowed by it.
    scroller.leave().await;
    // `att` drops here: the tmux client is killed, the session stays.
}

async fn pump(att: &mut Attach, sock: &mut WebSocket, scroller: &mut Scroller) {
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
                    scroller.leave().await;
                    if att.writer.write_all(&b).and_then(|_| att.writer.flush()).is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Text(t))) => match serde_json::from_str(t.as_str()) {
                    Ok(Control::Resize { cols, rows }) => {
                        let _ = att.master.resize(size(cols, rows));
                    }
                    Ok(Control::Scroll { lines }) => scroller.scroll(lines).await,
                    Ok(Control::Ping) | Err(_) => {}
                },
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
    Scroll { lines: i32 },
    Ping,
}

/// Lines one scroll message may move.
const MAX_SCROLL: i32 = 200;
/// Lines one notch of a mouse wheel moves in most full-screen apps.
const WHEEL_LINES: i32 = 3;

/// What a swipe does in a session, decided by what runs in its pane.
#[derive(Debug, PartialEq)]
enum Scroll {
    /// Plain output: move through tmux's history in copy mode.
    History,
    /// A full-screen app that reads the mouse: wheel notches.
    Wheel,
    /// A full-screen app without mouse support (a pager, an editor): arrow keys.
    Arrows,
}

/// `flags` = `#{pane_in_mode} #{alternate_on} #{mouse_any_flag}`.
fn scroll_kind(flags: &str) -> Scroll {
    let f: Vec<bool> = flags.split_whitespace().map(|x| x == "1").collect();
    match f[..] {
        [false, true, true] => Scroll::Wheel,
        [false, true, false] => Scroll::Arrows,
        _ => Scroll::History,
    }
}

/// The tmux commands for one swipe of `lines` (positive = back to older output).
fn scroll_commands(kind: Scroll, target: &str, lines: i32) -> Vec<Vec<String>> {
    let lines = lines.clamp(-MAX_SCROLL, MAX_SCROLL);
    if lines == 0 {
        return vec![];
    }
    let up = lines > 0;
    let n = lines.unsigned_abs();
    let cmd = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    match kind {
        Scroll::History => {
            let dir = if up { "scroll-up" } else { "scroll-down" };
            // `-e`: copy mode ends by itself at the bottom. Scrolling down outside of it does
            // nothing, so only an upward swipe enters it.
            let mut out = vec![];
            if up {
                out.push(cmd(&["copy-mode", "-e", "-t", target]));
            }
            out.push(cmd(&[
                "send-keys",
                "-t",
                target,
                "-X",
                "-N",
                &n.to_string(),
                dir,
            ]));
            out
        }
        Scroll::Wheel => {
            // SGR mouse report: button 64 = wheel up, 65 = wheel down.
            let notch = format!("\x1b[<{};1;1M", if up { 64 } else { 65 });
            let notches = n.div_ceil(WHEEL_LINES as u32) as usize;
            vec![cmd(&[
                "send-keys",
                "-t",
                target,
                "-l",
                &notch.repeat(notches),
            ])]
        }
        Scroll::Arrows => {
            let key = if up { "Up" } else { "Down" };
            vec![cmd(&["send-keys", "-t", target, "-N", &n.to_string(), key])]
        }
    }
}

/// Scrolls one session through tmux. The attach client draws on the alternate screen, so the
/// browser's terminal has no scrollback of its own to swipe through.
struct Scroller {
    st: Arc<AppState>,
    /// `=<session>:`
    target: String,
    /// The pane may be in copy mode because of us.
    in_history: bool,
}

impl Scroller {
    fn new(st: Arc<AppState>, id: String) -> Self {
        Self {
            st,
            target: format!("={id}:"),
            in_history: false,
        }
    }

    async fn scroll(&mut self, lines: i32) {
        let (st, target) = (self.st.clone(), self.target.clone());
        let history = tokio::task::spawn_blocking(move || {
            let flags = st
                .runner
                .tmux_ok(&[
                    "display-message",
                    "-p",
                    "-t",
                    &target,
                    "#{pane_in_mode} #{alternate_on} #{mouse_any_flag}",
                ])
                .unwrap_or_default();
            let kind = scroll_kind(&flags);
            let history = kind == Scroll::History;
            for c in scroll_commands(kind, &target, lines) {
                let args: Vec<&str> = c.iter().map(String::as_str).collect();
                let _ = st.runner.tmux(&args);
            }
            history
        })
        .await
        .unwrap_or(false);
        self.in_history |= history && lines > 0;
    }

    /// Before typed input: back to the live screen, or copy mode would swallow the keys.
    async fn leave(&mut self) {
        if !std::mem::take(&mut self.in_history) {
            return;
        }
        let (st, target) = (self.st.clone(), self.target.clone());
        // Fails harmlessly when a swipe back down already ended copy mode.
        let _ = tokio::task::spawn_blocking(move || {
            st.runner
                .tmux(&["send-keys", "-t", &target, "-X", "cancel"])
        })
        .await;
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
        let s: Control = serde_json::from_str(r#"{"type":"scroll","lines":-4}"#).unwrap();
        assert!(matches!(s, Control::Scroll { lines: -4 }));
        assert!(serde_json::from_str::<Control>("garbage").is_err());
    }

    #[test]
    fn swipes_scroll_what_runs_in_the_pane() {
        assert_eq!(scroll_kind("0 0 0\n"), Scroll::History);
        assert_eq!(scroll_kind("1 1 1"), Scroll::History);
        assert_eq!(scroll_kind("0 1 1"), Scroll::Wheel);
        assert_eq!(scroll_kind("0 1 0"), Scroll::Arrows);

        let up = scroll_commands(Scroll::History, "=s:", 5);
        assert_eq!(up[0], ["copy-mode", "-e", "-t", "=s:"]);
        assert_eq!(up[1].last().unwrap(), "scroll-up");
        let down = scroll_commands(Scroll::History, "=s:", -5);
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].last().unwrap(), "scroll-down");
        assert_eq!(
            scroll_commands(Scroll::Wheel, "=s:", 4)[0][4],
            "\x1b[<64;1;1M".repeat(2)
        );
        assert_eq!(scroll_commands(Scroll::Arrows, "=s:", 9999)[0][4], "200");
        assert!(scroll_commands(Scroll::Arrows, "=s:", 0).is_empty());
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
