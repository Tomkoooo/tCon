//! The `tcon` CLI / MCP side of the app (T-71): the local socket that serves the tool registry
//! (`tcon_core::tools`), the bridge that lets live tools reach the UI, and Settings → Claude
//! integration's "install the command" and "add the MCP server" actions.
//!
//! File tools run here in-process. Live tools (queue, plans, agents) are sent to the main
//! webview as a `tcon-tool` event; `src/tasks/toolBridge.ts` runs them with the same code the
//! buttons use and answers with the `tool_reply` command, so the UI stays the only owner of the
//! queue and the agent terminals.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use tcon_core::tools::{self, Mode, ToolError};

type Reply = Result<Value, String>;
static PENDING: Mutex<Option<HashMap<String, Sender<Reply>>>> = Mutex::new(None);

/// How long a live tool may take (an agent starting included).
const LIVE_TIMEOUT: Duration = Duration::from_secs(100);

/// Keeps the socket open for the app's lifetime.
pub struct SocketGuard {
    #[cfg(unix)]
    server: Option<tools::ipc::Server>,
    /// Why there is no server.
    #[cfg(unix)]
    error: Option<String>,
}

/// Start the socket (Unix only; Windows gets it with the named-pipe work in T-65).
pub fn start(app: tauri::AppHandle) -> SocketGuard {
    #[cfg(unix)]
    {
        use tcon_core::tools::ipc;
        let failed = |error: String| {
            eprintln!("tcon socket: {error}");
            SocketGuard {
                server: None,
                error: Some(error),
            }
        };
        let Some(dir) = ipc::run_dir() else {
            return failed("no home directory".into());
        };
        let sink = crate::events::TauriSink::new(app);
        let handler: ipc::Handler = std::sync::Arc::new(move |name, args| {
            let tool = tools::find(name).ok_or_else(|| ToolError::Unknown(name.into()))?;
            if tool.mode == Mode::File {
                return tools::execute_file(name, &args, "socket");
            }
            let res = live(&sink, name, &args);
            tools::audit("socket", name, &args, res.as_ref().err());
            res
        });
        match ipc::serve(&dir, handler) {
            Ok(server) => SocketGuard {
                server: Some(server),
                error: None,
            },
            Err(e) => failed(e.to_string()),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = app;
        SocketGuard {}
    }
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SocketStatus {
    /// `listening`, `otherOwner`, `error` or `unsupported`.
    pub state: &'static str,
    /// The error text when `state` is `error`.
    pub message: Option<String>,
}

#[cfg(unix)]
fn socket_status(state: tools::ipc::State) -> SocketStatus {
    use tools::ipc::State;
    let (state, message) = match state {
        State::Listening => ("listening", None),
        State::OtherOwner => ("otherOwner", None),
        State::Failed(e) => ("error", Some(e)),
    };
    SocketStatus { state, message }
}

impl SocketGuard {
    fn status(&self, restart: bool) -> SocketStatus {
        #[cfg(unix)]
        match &self.server {
            Some(s) => socket_status(if restart { s.restart() } else { s.state() }),
            None => SocketStatus {
                state: "error",
                message: self.error.clone(),
            },
        }
        #[cfg(not(unix))]
        {
            let _ = restart;
            SocketStatus {
                state: "unsupported",
                message: None,
            }
        }
    }
}

#[tauri::command]
pub fn integration_socket_status(socket: tauri::State<'_, SocketGuard>) -> SocketStatus {
    socket.status(false)
}

/// Close and reopen the CLI socket. UI only: a dead socket can't be reached by the CLI or MCP.
#[tauri::command]
pub fn integration_restart_socket(socket: tauri::State<'_, SocketGuard>) -> SocketStatus {
    socket.status(true)
}

#[cfg(unix)]
fn live(sink: &crate::events::Sink, name: &str, args: &Value) -> Result<Value, ToolError> {
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = channel();
    PENDING
        .lock()
        .get_or_insert_with(HashMap::new)
        .insert(id.clone(), tx);
    crate::events::emit_to_main(
        sink.as_ref(),
        "tcon-tool",
        &json!({"id": id, "tool": name, "args": args}),
    );
    let out = rx.recv_timeout(LIVE_TIMEOUT);
    if let Some(m) = PENDING.lock().as_mut() {
        m.remove(&id);
    }
    match out {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(ToolError::Failed(e)),
        Err(_) => Err(ToolError::Failed(
            "tCon didn't answer in time (is the window busy?)".into(),
        )),
    }
}

/// The UI's answer to a `tcon-tool` event.
#[tauri::command]
pub fn tool_reply(id: String, result: Option<Value>, error: Option<String>) {
    let tx = PENDING.lock().as_mut().and_then(|m| m.remove(&id));
    if let Some(tx) = tx {
        let _ = tx.send(match error {
            Some(e) => Err(e),
            None => Ok(result.unwrap_or(Value::Null)),
        });
    }
}

// ---------------- Settings → Claude integration ----------------

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CliStatus {
    /// `~/.local/bin/tcon`
    pub link: String,
    /// What the link points at now (None = missing or not a link).
    pub target: Option<String>,
    /// The running app's executable.
    pub exe: String,
    /// The link exists and points at this app.
    pub current: bool,
    /// Something else is at `link` (not a symlink): we never overwrite it.
    pub blocked: bool,
    /// `~/.local/bin` is on the login-shell PATH.
    pub on_path: bool,
    /// The socket is only served on Unix for now.
    pub supported: bool,
}

fn link_path(home: &Path) -> PathBuf {
    home.join(".local").join("bin").join("tcon")
}

fn status_in(home: &Path, exe: &Path, path_var: &str) -> CliStatus {
    let link = link_path(home);
    let meta = std::fs::symlink_metadata(&link).ok();
    let is_link = meta.as_ref().is_some_and(|m| m.file_type().is_symlink());
    let target = if is_link {
        std::fs::read_link(&link).ok()
    } else {
        None
    };
    let current = target.as_deref().is_some_and(|t| t == exe);
    let bin = home.join(".local").join("bin");
    CliStatus {
        link: link.to_string_lossy().into_owned(),
        target: target.map(|t| t.to_string_lossy().into_owned()),
        exe: exe.to_string_lossy().into_owned(),
        current,
        blocked: meta.is_some() && !is_link,
        on_path: path_var.split(':').any(|p| Path::new(p) == bin),
        supported: cfg!(unix),
    }
}

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn integration_cli_status() -> Result<CliStatus, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    Ok(status_in(&home, &exe()?, tcon_core::process::login_path()))
}

#[cfg(unix)]
fn install_link(home: &Path, exe: &Path) -> Result<(), String> {
    let link = link_path(home);
    std::fs::create_dir_all(link.parent().ok_or("bad path")?).map_err(|e| e.to_string())?;
    match std::fs::symlink_metadata(&link) {
        Ok(m) if m.file_type().is_symlink() => {
            std::fs::remove_file(&link).map_err(|e| e.to_string())?
        }
        Ok(_) => {
            return Err(format!(
                "{} exists and is not a link to tCon; move it away first",
                link.display()
            ));
        }
        Err(_) => {}
    }
    std::os::unix::fs::symlink(exe, &link).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn install_link(_home: &Path, _exe: &Path) -> Result<(), String> {
    Err("the tcon command is not available on this system yet".into())
}

/// Link `~/.local/bin/tcon` to this app (no sudo).
#[tauri::command]
pub fn integration_install_cli() -> Result<CliStatus, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    let exe = exe()?;
    install_link(&home, &exe)?;
    Ok(status_in(&home, &exe, tcon_core::process::login_path()))
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct McpResult {
    pub config_dir: String,
    pub ok: bool,
    pub message: String,
}

/// `claude mcp add --scope user tcon -- ~/.local/bin/tcon mcp` for each config dir ("" = the
/// default account), with `CLAUDE_CONFIG_DIR` set for the others. Installs the link first.
#[tauri::command]
pub async fn integration_install_mcp(config_dirs: Vec<String>) -> Result<Vec<McpResult>, String> {
    tauri::async_runtime::spawn_blocking(move || install_mcp(config_dirs))
        .await
        .map_err(|e| e.to_string())?
}

fn install_mcp(config_dirs: Vec<String>) -> Result<Vec<McpResult>, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    install_link(&home, &exe()?)?;
    let bin = link_path(&home).to_string_lossy().into_owned();
    let mut out = vec![];
    for dir in config_dirs {
        let mut env = HashMap::new();
        if !dir.is_empty() {
            env.insert("CLAUDE_CONFIG_DIR".to_string(), dir.clone());
        }
        let sh = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            tcon_core::process::run("claude", &args, None, &env)
        };
        // Re-adding replaces an older entry (e.g. after the app moved).
        let _ = sh(&["mcp", "remove", "--scope", "user", "tcon"]);
        let res = sh(&["mcp", "add", "--scope", "user", "tcon", "--", &bin, "mcp"]);
        out.push(match res {
            Ok(o) if o.ok => McpResult {
                config_dir: dir,
                ok: true,
                message: "Added".into(),
            },
            Ok(o) => McpResult {
                config_dir: dir,
                ok: false,
                message: first_line(if o.stderr.trim().is_empty() {
                    &o.stdout
                } else {
                    &o.stderr
                }),
            },
            Err(e) => McpResult {
                config_dir: dir,
                ok: false,
                message: e,
            },
        });
    }
    Ok(out)
}

fn first_line(s: &str) -> String {
    s.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("failed")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reports_link_state() {
        let home = std::env::temp_dir().join(format!("tcon-link-{}", uuid::Uuid::new_v4()));
        let exe = home.join("app").join("tcon");
        let none = status_in(&home, &exe, "/usr/bin");
        assert!(!none.current && !none.blocked && none.target.is_none() && !none.on_path);
        #[cfg(unix)]
        {
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, "x").unwrap();
            install_link(&home, &exe).unwrap();
            let s = status_in(
                &home,
                &exe,
                &format!("/x:{}", home.join(".local/bin").display()),
            );
            assert!(s.current && s.on_path && !s.blocked);
            // A real file is never replaced.
            std::fs::remove_file(link_path(&home)).unwrap();
            std::fs::write(link_path(&home), "mine").unwrap();
            assert!(status_in(&home, &exe, "").blocked);
            assert!(install_link(&home, &exe).is_err());
            assert_eq!(std::fs::read_to_string(link_path(&home)).unwrap(), "mine");
        }
        let _ = std::fs::remove_dir_all(home);
    }
}
