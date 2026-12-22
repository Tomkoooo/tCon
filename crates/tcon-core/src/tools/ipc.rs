//! The app's local socket: `<run dir>/tcon.sock` (mode 0600) and a per-start token in
//! `<run dir>/token` (mode 0600, run dir 0700). The CLI and MCP server read the token from the
//! file; it is never put in an environment or on a command line. One request per connection:
//! a JSON line `{"token", "tool", "args"}`, answered by `{"ok": true, "result"}` or
//! `{"ok": false, "error": {"kind", "message"}}`.
//!
//! The desktop app and `tcon-host` both serve it, through an [`Endpoint`]: `<run dir>/owner`
//! says which, the app has priority, and nobody removes files another server wrote.
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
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

/// Keeps the socket open; dropping it removes the socket and the token, unless another server
/// has taken them over since.
pub struct Server {
    dir: PathBuf,
    token: String,
}

impl Server {
    /// The files in the run folder are still this server's.
    pub fn is_current(&self) -> bool {
        self.dir.join("tcon.sock").exists()
            && fs::read_to_string(self.dir.join("token")).is_ok_and(|t| t == self.token)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.is_current() {
            for f in ["tcon.sock", "token", "owner"] {
                let _ = fs::remove_file(self.dir.join(f));
            }
        }
    }
}

/// Who serves the socket.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    /// The desktop app: takes over when it starts, and from a host.
    App,
    /// `tcon-host`: only serves while nothing else does.
    Host,
}

/// A socket that is kept: call [`Endpoint::ensure`] now and then, so it comes back after the
/// process that had taken it over exits.
pub struct Endpoint {
    dir: PathBuf,
    owner: Owner,
    handler: Handler,
    server: Mutex<Option<Server>>,
}

impl Endpoint {
    pub fn new(dir: &Path, owner: Owner, handler: Handler) -> Self {
        let e = Self {
            dir: dir.into(),
            owner,
            handler,
            server: Mutex::new(None),
        };
        // A starting app is the newest one: it takes the socket whoever had it.
        if owner == Owner::App {
            *e.lock() = e.serve().ok();
        } else {
            e.ensure();
        }
        e
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Server>> {
        self.server.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn serve(&self) -> std::io::Result<Server> {
        let server = serve(&self.dir, self.handler.clone())?;
        let name = if self.owner == Owner::App {
            "app"
        } else {
            "host"
        };
        fs::write(self.dir.join("owner"), name)?;
        Ok(server)
    }

    /// Serve again if the socket is free (or, for the app, held by a host). True when this
    /// endpoint owns it afterwards.
    pub fn ensure(&self) -> bool {
        let mut server = self.lock();
        if server.as_ref().is_some_and(Server::is_current) {
            return true;
        }
        let taken = UnixStream::connect(self.dir.join("tcon.sock")).is_ok();
        let from_host = self.owner == Owner::App
            && fs::read_to_string(self.dir.join("owner")).is_ok_and(|o| o == "host");
        if taken && !from_host {
            return false;
        }
        *server = self.serve().ok();
        server.is_some()
    }
}

pub fn serve(dir: &Path, handler: Handler) -> std::io::Result<Server> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let token = random_token()?;
    let token_path = dir.join("token");
    let _ = fs::remove_file(&token_path);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&token_path)?
        .write_all(token.as_bytes())?;
    let sock = dir.join("tcon.sock");
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock)?;
    let secret = token.clone();
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))?;
    std::thread::Builder::new()
        .name("tcon-ipc".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let (handler, token) = (handler.clone(), secret.clone());
                let _ = std::thread::Builder::new()
                    .name("tcon-ipc-conn".into())
                    .spawn(move || handle(conn, &token, &handler));
            }
        })?;
    Ok(Server {
        dir: dir.into(),
        token,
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
