//! The app's local socket: `<run dir>/tcon.sock` (mode 0600) and a per-start token in
//! `<run dir>/token` (mode 0600, run dir 0700). The CLI and MCP server read the token from the
//! file; it is never put in an environment or on a command line. One request per connection:
//! a JSON line `{"token", "tool", "args"}`, answered by `{"ok": true, "result"}` or
//! `{"ok": false, "error": {"kind", "message"}}`.
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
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

/// Keeps the socket open; dropping it removes the socket and the token.
pub struct Server {
    dir: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.dir.join("tcon.sock"));
        let _ = fs::remove_file(self.dir.join("token"));
    }
}

pub fn serve(dir: &Path, handler: Handler) -> std::io::Result<Server> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let sock = dir.join("tcon.sock");
    // Another tCon is serving: leave its socket and token alone. A dead app's socket refuses.
    if UnixStream::connect(&sock).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            "another tCon is already listening",
        ));
    }
    let token = random_token()?;
    let token_path = dir.join("token");
    let _ = fs::remove_file(&token_path);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&token_path)?
        .write_all(token.as_bytes())?;
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock)?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))?;
    std::thread::Builder::new()
        .name("tcon-ipc".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let (handler, token) = (handler.clone(), token.clone());
                let _ = std::thread::Builder::new()
                    .name("tcon-ipc-conn".into())
                    .spawn(move || handle(conn, &token, &handler));
            }
        })?;
    Ok(Server { dir: dir.into() })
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
