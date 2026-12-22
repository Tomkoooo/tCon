//! The app's local socket: `<run dir>/tcon.sock` (mode 0600) and a per-start token in
//! `<run dir>/token` (mode 0600, run dir 0700). The CLI and MCP server read the token from the
//! file; it is never put in an environment or on a command line. One request per connection:
//! a JSON line `{"token", "tool", "args"}`, answered by `{"ok": true, "result"}` or
//! `{"ok": false, "error": {"kind", "message"}}`.
//!
//! The desktop app and `tcon-host` both serve it; `<run dir>/owner` says which. One process owns
//! the socket: a second one leaves a live socket alone (only the app takes it over from a host),
//! and a supervisor thread rebinds it when the files are gone or nobody answers.
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};

use super::ToolError;

const MAX_REQUEST: u64 = 1 << 20;

/// `~/.tcon/run` (or `$TCON_RUN_DIR`).
pub fn run_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("TCON_RUN_DIR")
        && !d.is_empty()
    {
        return Some(d.into());
    }
    dirs::home_dir().map(|h| h.join(".tcon").join("run"))
}

fn random_token() -> std::io::Result<String> {
    let mut b = [0u8; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Runs a tool call; the app plugs in its own (file tools in-process, live tools via the UI).
pub type Handler = Arc<dyn Fn(&str, Value) -> Result<Value, ToolError> + Send + Sync>;

/// How often a [`Server`] checks that its socket still answers.
const CHECK_EVERY: Duration = Duration::from_secs(3);

/// Who serves the socket.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    /// The desktop app: takes over from a host.
    App,
    /// `tcon-host`: only serves while nothing else does.
    Host,
}

/// Where this server's socket stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// We serve `tcon.sock`.
    Listening,
    /// Another running tCon serves it. We leave it alone and take over once it is gone.
    OtherOwner,
    /// Binding failed; retried at the next check.
    Failed(String),
}

/// The socket we bound. `ino` tells our socket file from one another process put there.
struct Bound {
    ino: (u64, u64),
    token: String,
    stop: Arc<AtomicBool>,
}

struct Socket {
    dir: PathBuf,
    owner: Owner,
    handler: Handler,
    bound: Option<Bound>,
    state: State,
}

fn inode(path: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

fn answers(sock: &Path) -> bool {
    UnixStream::connect(sock).is_ok()
}

impl Socket {
    /// Keep a healthy socket; otherwise bind (again), unless another process serves it.
    fn check(&mut self) {
        let sock = self.dir.join("tcon.sock");
        if let Some(b) = &self.bound
            && inode(&sock) == Some(b.ino)
            && fs::read_to_string(self.dir.join("token")).is_ok_and(|t| t == b.token)
            && answers(&sock)
        {
            self.state = State::Listening;
            return;
        }
        self.retire();
        let from_host = self.owner == Owner::App
            && fs::read_to_string(self.dir.join("owner")).is_ok_and(|o| o == "host");
        let state = if answers(&sock) && !from_host {
            State::OtherOwner
        } else {
            match self.bind() {
                Ok(()) => State::Listening,
                Err(e) => State::Failed(e.to_string()),
            }
        };
        if state != self.state && state != State::Listening {
            eprintln!("tcon socket: {state:?}");
        }
        self.state = state;
    }

    /// Remove a stale socket file, listen on a fresh one and write a new token.
    fn bind(&mut self) -> std::io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))?;
        let token = random_token()?;
        let sock = self.dir.join("tcon.sock");
        let _ = fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock)?;
        fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))?;
        let token_path = self.dir.join("token");
        let _ = fs::remove_file(&token_path);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&token_path)?
            .write_all(token.as_bytes())?;
        let owner = if self.owner == Owner::App {
            "app"
        } else {
            "host"
        };
        fs::write(self.dir.join("owner"), owner)?;
        let ino = inode(&sock).ok_or_else(|| std::io::Error::other("the socket file vanished"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let (handler, want, stopped) = (self.handler.clone(), token.clone(), stop.clone());
        std::thread::Builder::new()
            .name("tcon-ipc".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(conn) = conn else {
                        // E.g. out of file descriptors: don't spin.
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    };
                    let (handler, want) = (handler.clone(), want.clone());
                    let _ = std::thread::Builder::new()
                        .name("tcon-ipc-conn".into())
                        .spawn(move || handle(conn, &want, &handler));
                }
            })?;
        self.bound = Some(Bound { ino, token, stop });
        Ok(())
    }

    /// Stop our listener. Files are removed only while they are still ours.
    fn retire(&mut self) {
        let Some(b) = self.bound.take() else { return };
        let sock = self.dir.join("tcon.sock");
        if inode(&sock) != Some(b.ino) {
            // Unreachable now: its thread stays blocked until the app ends.
            return;
        }
        b.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&sock); // wakes the accept loop so it ends
        let _ = fs::remove_file(&sock);
        let _ = fs::remove_file(self.dir.join("owner"));
        let token = self.dir.join("token");
        if fs::read_to_string(&token).is_ok_and(|t| t == b.token) {
            let _ = fs::remove_file(token);
        }
    }
}

fn lock(s: &Mutex<Socket>) -> MutexGuard<'_, Socket> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Serves the socket and repairs it when it stops answering; dropping it removes the socket
/// and the token if they are still ours.
pub struct Server {
    socket: Arc<Mutex<Socket>>,
    /// Dropping the sender ends the supervisor thread.
    stop: Option<Sender<()>>,
    supervisor: Option<JoinHandle<()>>,
}

impl Server {
    pub fn state(&self) -> State {
        lock(&self.socket).state.clone()
    }

    /// Check (and repair) now instead of waiting for the supervisor.
    pub fn check(&self) -> State {
        let mut s = lock(&self.socket);
        s.check();
        s.state.clone()
    }

    /// Close our socket and open a new one (new token). Never takes a socket that another
    /// running tCon serves.
    pub fn restart(&self) -> State {
        let mut s = lock(&self.socket);
        s.retire();
        s.check();
        s.state.clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(t) = self.supervisor.take() {
            let _ = t.join();
        }
        lock(&self.socket).retire();
    }
}

/// Serve the socket as the desktop app.
pub fn serve(dir: &Path, handler: Handler) -> std::io::Result<Server> {
    serve_every(dir, handler, CHECK_EVERY)
}

/// Serve the socket as `owner`.
pub fn serve_as(dir: &Path, owner: Owner, handler: Handler) -> std::io::Result<Server> {
    start(dir, owner, handler, CHECK_EVERY)
}

/// [`serve`] with its own check interval (tests use a short one).
pub fn serve_every(dir: &Path, handler: Handler, every: Duration) -> std::io::Result<Server> {
    start(dir, Owner::App, handler, every)
}

fn start(dir: &Path, owner: Owner, handler: Handler, every: Duration) -> std::io::Result<Server> {
    let socket = Arc::new(Mutex::new(Socket {
        dir: dir.into(),
        owner,
        handler,
        bound: None,
        state: State::Listening,
    }));
    lock(&socket).check();
    let (stop, stopped) = channel::<()>();
    let watched = socket.clone();
    let supervisor = std::thread::Builder::new()
        .name("tcon-ipc-watch".into())
        .spawn(move || {
            while stopped.recv_timeout(every) == Err(RecvTimeoutError::Timeout) {
                lock(&watched).check();
            }
        })?;
    Ok(Server {
        socket,
        stop: Some(stop),
        supervisor: Some(supervisor),
    })
}

fn reply(conn: &mut UnixStream, v: Value) {
    let _ = conn.write_all(format!("{v}\n").as_bytes());
}

fn err(kind: &str, message: &str) -> Value {
    json!({"ok": false, "error": {"kind": kind, "message": message}})
}

fn handle(mut conn: UnixStream, token: &str, handler: &Handler) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    let read = BufReader::new(&conn).take(MAX_REQUEST).read_line(&mut line);
    if read.is_err() || !line.ends_with('\n') {
        return reply(&mut conn, err("invalid", "no complete request"));
    }
    let Ok(req) = serde_json::from_str::<Value>(&line) else {
        return reply(&mut conn, err("invalid", "bad JSON"));
    };
    if !same(
        req["token"].as_str().unwrap_or("").as_bytes(),
        token.as_bytes(),
    ) {
        return reply(&mut conn, err("unauthorized", "wrong token"));
    }
    let tool = req["tool"].as_str().unwrap_or("");
    let args = req.get("args").cloned().unwrap_or_else(|| json!({}));
    // Allowlist, schema and `confirm` are checked here, before anything reaches the handler.
    let res = super::check_call(tool, &args).and_then(|_| handler(tool, args));
    reply(
        &mut conn,
        match res {
            Ok(v) => json!({"ok": true, "result": v}),
            Err(e) => err(e.kind(), e.message()),
        },
    );
}

pub enum CallError {
    /// No app is listening (no socket, no token, connection refused).
    Unavailable,
    Tool(ToolError),
}

/// Call a tool in the running app.
pub fn call(dir: &Path, tool: &str, args: &Value) -> Result<Value, CallError> {
    let token = fs::read_to_string(dir.join("token")).map_err(|_| CallError::Unavailable)?;
    let mut conn =
        UnixStream::connect(dir.join("tcon.sock")).map_err(|_| CallError::Unavailable)?;
    // Live tools can take a while (an agent starting); the app answers when done.
    let _ = conn.set_read_timeout(Some(Duration::from_secs(120)));
    let _ = conn.set_write_timeout(Some(Duration::from_secs(5)));
    let io = |_| CallError::Tool(ToolError::Failed("the connection to tCon broke".into()));
    let req = json!({"token": token.trim(), "tool": tool, "args": args});
    conn.write_all(format!("{req}\n").as_bytes()).map_err(io)?;
    let mut line = String::new();
    BufReader::new(&conn).read_line(&mut line).map_err(io)?;
    let v: Value = serde_json::from_str(&line)
        .map_err(|_| CallError::Tool(ToolError::Failed("bad reply from tCon".into())))?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v["result"].clone())
    } else {
        let kind = v["error"]["kind"].as_str().unwrap_or("failed");
        let msg = v["error"]["message"]
            .as_str()
            .unwrap_or("failed")
            .to_string();
        if kind == "unauthorized" {
            return Err(CallError::Unavailable);
        }
        Err(CallError::Tool(ToolError::from_kind(kind, msg)))
    }
}
