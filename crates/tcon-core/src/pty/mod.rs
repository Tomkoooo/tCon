//! PTY session manager: one portable-pty session per terminal pane.
//!
//! Tauri-free: output goes to a callback given at spawn time and state changes (program status,
//! cwd, usage-limit messages, dev-server URLs, exit) to a [`PtySink`], so the desktop app and a
//! headless host drive the same manager. Every session keeps the last [`RING_BYTES`] of its
//! output in a ring buffer ([`PtyManager::snapshot`]) for clients that attach later.
pub mod devurl;
pub mod ring;

use crate::limits::LimitScanner;
use crate::osc::{OscEvent, OscFilter, PROBE_REPLY};
use crate::platform::{self, ShellKind};
use parking_lot::Mutex;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

pub use ring::{RING_BYTES, Ring, TAP_CHUNKS};

/// Where PTY events go. The desktop plugs in Tauri events, a host a broadcaster.
pub trait PtySink: Send + Sync + 'static {
    /// Broadcast to every listener.
    fn emit(&self, event: &str, payload: Value);
    /// Deliver to the main UI only.
    fn emit_to_main(&self, event: &str, payload: Value);
}

/// Receives a chunk of terminal output; returns false when nobody listens any more.
pub type OutputFn = Box<dyn Fn(Vec<u8>) -> bool + Send>;

struct Session {
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    ring: Arc<Mutex<Ring>>,
}

/// Cheap to clone: every clone manages the same sessions (the desktop shares it with host mode).
#[derive(Default, Clone)]
pub struct PtyManager {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnOptions {
    pub pane_id: String,
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
    /// Extra environment (from the selected account profile); secret-looking names are dropped.
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// Command typed into the shell after start (e.g. "claude").
    pub startup_command: Option<String>,
    /// Value of `TERM_PROGRAM_VERSION`.
    #[serde(skip)]
    pub version: String,
}

/// Longest startup command typed into the shell as is. The command is written before the shell
/// has set up its line editor, while the tty is still in canonical mode, and macOS keeps only
/// MAX_CANON (1024) bytes of a pending line: a longer one (an agent's `claude '<prompt>'`) is
/// cut off, loses its closing quote and leaves the shell at a `quote>` prompt.
const MAX_TYPED_COMMAND: usize = 512;

/// The line to type for a startup command: the command itself when it's short, otherwise
/// a line that runs a private one-shot script (0600, deletes itself) holding it.
fn typed_startup_line(kind: ShellKind, cmd: &str, pane_id: &str) -> String {
    if cmd.len() <= MAX_TYPED_COMMAND {
        return cmd.to_string();
    }
    let written = dirs::home_dir()
        .ok_or_else(|| std::io::Error::other("no home directory"))
        .and_then(|home| platform::write_startup_script(kind, cmd, pane_id, &home));
    written.unwrap_or_else(|e| {
        eprintln!("tCon: couldn't write startup script: {e}");
        cmd.to_string()
    })
}

impl PtyManager {
    pub fn spawn(
        &self,
        sink: Arc<dyn PtySink>,
        opts: SpawnOptions,
        on_data: OutputFn,
    ) -> anyhow::Result<()> {
        let pty = native_pty_system();
        let pair = pty.openpty(PtySize {
            rows: opts.rows.max(2),
            cols: opts.cols.max(2),
            pixel_width: 0,
            pixel_height: 0,
        })?;

        let shell = platform::default_shell(dirs::home_dir().as_deref());
        let mut cmd = CommandBuilder::new(&shell.program);
        cmd.args(&shell.args);
        let cwd = if std::path::Path::new(&opts.cwd).is_dir() {
            opts.cwd.clone()
        } else {
            dirs::home_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| {
                    if cfg!(windows) {
                        "C:\\".into()
                    } else {
                        "/".into()
                    }
                })
        };
        cmd.cwd(&cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "tCon");
        cmd.env("TERM_PROGRAM_VERSION", &opts.version);
        cmd.env(
            "LANG",
            std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into()),
        );
        // The settings file `claude --settings` loads (src/claudeSessions.ts): a SessionStart
        // hook that runs this binary as `tcon --hook session-start`.
        if let (Some(home), Ok(exe)) = (dirs::home_dir(), std::env::current_exe())
            && let Ok(p) = platform::write_session_settings(&home, &exe)
        {
            cmd.env("TCON_SESSION_SETTINGS", p);
        }
        cmd.env_remove("CLAUDECODE"); // don't let nested sessions think they're inside Claude
        // Lets the SessionStart hook tCon passes to Claude record which pane a session runs in.
        cmd.env("TCON_PANE_ID", &opts.pane_id);
        // tCon's own launch/build variables (TAURI_*, npm_*, signing secrets) stay out of shells.
        for k in crate::env::inherited_vars_to_strip() {
            cmd.env_remove(k);
        }
        // tCon never injects secrets: the project env editor rejects them, and so does this.
        for (k, v) in opts
            .env
            .iter()
            .filter(|(k, _)| !crate::env::is_secret_env_name(k))
        {
            cmd.env(k, v);
        }

        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer: Arc<Mutex<Box<dyn Write + Send>>> =
            Arc::new(Mutex::new(pair.master.take_writer()?));
        let child = Arc::new(Mutex::new(child));

        if let Some(c) = opts
            .startup_command
            .as_ref()
            .filter(|c| !c.trim().is_empty())
        {
            let line = typed_startup_line(shell.kind, c.trim(), &opts.pane_id);
            let mut w = writer.lock();
            let _ = w.write_all(format!("{line}\r").as_bytes());
        }

        let ring = Arc::new(Mutex::new(Ring::default()));
        let ring2 = ring.clone();
        let sessions = self.sessions.clone();
        let pane_id = opts.pane_id.clone();
        let w2 = writer.clone();
        let child2 = child.clone();
        std::thread::Builder::new()
            .name(format!("pty-{pane_id}"))
            .spawn(move || {
                let mut filter = OscFilter::new();
                let mut dev_urls = devurl::DevUrlScanner::default();
                let mut limits = LimitScanner::default();
                let mut buf = vec![0u8; 64 * 1024];
                let mut events = Vec::new();
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            events.clear();
                            let out = filter.feed(&buf[..n], &mut events);
                            for ev in events.drain(..) {
                                match ev {
                                    OscEvent::Probe => {
                                        let mut w = w2.lock();
                                        let _ = w.write_all(PROBE_REPLY);
                                        let _ = w.flush();
                                    }
                                    OscEvent::Status(status) => {
                                        sink.emit(
                                            "pane-status",
                                            json!({ "paneId": pane_id, "status": status }),
                                        );
                                    }
                                    OscEvent::Cwd(cwd) => {
                                        sink.emit(
                                            "pane-cwd",
                                            json!({ "paneId": pane_id, "cwd": cwd }),
                                        );
                                    }
                                }
                            }
                            let scan = limits.feed(&out);
                            if let Some(usage) = scan.usage {
                                sink.emit_to_main(
                                    "pane-usage",
                                    json!({ "paneId": pane_id, "usage": usage }),
                                );
                            }
                            if let Some(hit) = scan.hit {
                                sink.emit_to_main(
                                    "pane-limit",
                                    json!({ "paneId": pane_id, "hit": hit }),
                                );
                            }
                            for url in dev_urls.feed(&out) {
                                sink.emit_to_main(
                                    "dev-server",
                                    json!({ "paneId": pane_id, "url": url }),
                                );
                            }
                            if !out.is_empty() {
                                ring2.lock().push(&out);
                                if !on_data(out) {
                                    break;
                                }
                            }
                        }
                    }
                }
                let code = child2.lock().wait().ok().map(|s| s.exit_code());
                let current;
                {
                    let mut sessions = sessions.lock();
                    // Only remove if the map still holds *this* session (not a respawn).
                    current = sessions
                        .get(&pane_id)
                        .is_some_and(|s| Arc::ptr_eq(&s.child, &child2));
                    if current {
                        sessions.remove(&pane_id);
                    }
                }
                // A replaced (respawned) session exiting must not mark the pane as exited.
                if current {
                    sink.emit("pane-exit", json!({ "paneId": pane_id, "code": code }));
                }
            })?;

        let old = self.sessions.lock().insert(
            opts.pane_id,
            Session {
                writer,
                master: pair.master,
                child,
                ring,
            },
        );
        if let Some(old) = old {
            let _ = old.child.lock().kill(); // respawn of a still-running pane
        }
        Ok(())
    }

    pub fn write(&self, pane_id: &str, data: &[u8]) -> anyhow::Result<()> {
        let w = self.sessions.lock().get(pane_id).map(|s| s.writer.clone());
        if let Some(w) = w {
            let mut w = w.lock();
            w.write_all(data)?;
            w.flush()?;
        }
        Ok(())
    }

    pub fn resize(&self, pane_id: &str, cols: u16, rows: u16) -> anyhow::Result<()> {
        if let Some(s) = self.sessions.lock().get(pane_id) {
            s.master.resize(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width: 0,
                pixel_height: 0,
            })?;
        }
        Ok(())
    }

    pub fn kill(&self, pane_id: &str) {
        if let Some(s) = self.sessions.lock().remove(pane_id) {
            let _ = s.child.lock().kill();
        }
    }

    /// The last output of a pane (up to [`RING_BYTES`]), for a client that attaches later.
    pub fn snapshot(&self, pane_id: &str) -> Option<Vec<u8>> {
        let ring = self.sessions.lock().get(pane_id)?.ring.clone();
        let bytes = ring.lock().contents();
        Some(bytes)
    }

    /// Follow a pane live: its last output (as [`snapshot`](Self::snapshot)) and a receiver for
    /// what comes after. A receiver that falls [`TAP_CHUNKS`] behind is cut off (the channel
    /// closes); attach again to resync. The pty itself never waits for a tap.
    pub fn attach(&self, pane_id: &str) -> Option<(Vec<u8>, std::sync::mpsc::Receiver<Vec<u8>>)> {
        let ring = self.sessions.lock().get(pane_id)?.ring.clone();
        let tapped = ring.lock().tap(TAP_CHUNKS);
        Some(tapped)
    }

    pub fn is_alive(&self, pane_id: &str) -> bool {
        self.sessions.lock().contains_key(pane_id)
    }

    pub fn kill_all(&self) {
        for (_, s) in self.sessions.lock().drain() {
            let _ = s.child.lock().kill();
        }
    }

    /// Name of the foreground process (e.g. "claude", "zsh") for tab titles.
    pub fn foreground_process(&self, pane_id: &str) -> Option<String> {
        let sessions = self.sessions.lock();
        let s = sessions.get(pane_id)?;
        // Unix: the terminal's foreground process group; Windows has none, use the shell itself.
        #[cfg(unix)]
        let group = s
            .master
            .process_group_leader()
            .and_then(|p| u32::try_from(p).ok());
        #[cfg(not(unix))]
        let group: Option<u32> = None;
        let pid = group.or_else(|| s.child.lock().process_id())?;
        platform::process_name(pid)
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    #[derive(Default)]
    struct Rec(Mutex<Vec<(String, Value)>>);
    impl PtySink for Rec {
        fn emit(&self, event: &str, payload: Value) {
            self.0.lock().push((event.into(), payload));
        }
        fn emit_to_main(&self, event: &str, payload: Value) {
            self.emit(event, payload);
        }
    }

    #[cfg(unix)]
    #[test]
    fn output_reaches_the_callback_the_ring_and_exit_is_reported() {
        let sink = Arc::new(Rec::default());
        let got = Arc::new(Mutex::new(Vec::<u8>::new()));
        let got2 = got.clone();
        let m = PtyManager::default();
        m.spawn(
            sink.clone(),
            SpawnOptions {
                pane_id: "t1".into(),
                cwd: "/".into(),
                cols: 80,
                rows: 24,
                env: HashMap::new(),
                startup_command: Some("echo tcon-pty-ok; exit".into()),
                version: "test".into(),
            },
            Box::new(move |d| {
                got2.lock().extend(d);
                true
            }),
        )
        .unwrap();
        for _ in 0..100 {
            if sink.0.lock().iter().any(|(e, _)| e == "pane-exit") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(sink.0.lock().iter().any(|(e, _)| e == "pane-exit"));
        assert!(String::from_utf8_lossy(&got.lock()).contains("tcon-pty-ok"));
        assert!(!m.is_alive("t1"));
    }

    #[test]
    fn short_commands_are_typed_as_is() {
        assert_eq!(
            typed_startup_line(ShellKind::Posix, "claude --continue", "p1"),
            "claude --continue"
        );
    }

    #[test]
    fn long_commands_go_through_a_self_deleting_script() {
        let cmd = format!("cd '/tmp' && claude '{}'", "x".repeat(2000));
        let line = typed_startup_line(ShellKind::Posix, &cmd, "pane-test");
        assert!(line.starts_with("source '") && line.len() < 200, "{line}");
        let path = line.trim_start_matches("source '").trim_end_matches('\'');
        let body = std::fs::read_to_string(path).unwrap();
        assert!(body.starts_with("rm -f -- ") && body.contains(&cmd));
        std::fs::remove_file(path).unwrap();
    }
}
