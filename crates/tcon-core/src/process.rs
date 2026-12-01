//! Running external CLIs (git, claude) with the user's login-shell PATH.
//! GUI apps on macOS start with a minimal PATH, so we resolve the real one once.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use serde::Serialize;

/// The user's login-shell PATH (resolved once), plus common install locations.
pub fn login_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        // Windows GUI apps get the full user PATH already; there is no login shell to ask.
        if cfg!(windows) {
            return std::env::var("PATH").unwrap_or_default();
        }
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let out = Command::new(shell)
            .args(["-l", "-c", "printf '%s' \"$PATH\""])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let mut path = out
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if path.is_empty() {
            path = std::env::var("PATH").unwrap_or_default();
        }
        // Common install locations, in case the login shell didn't add them.
        let home = dirs::home_dir().unwrap_or_default();
        for extra in [
            home.join(".local/bin"),
            home.join(".claude/local"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ] {
            let s = extra.to_string_lossy().to_string();
            if !path.split(':').any(|p| p == s) {
                path.push(':');
                path.push_str(&s);
            }
        }
        path
    })
}

/// Find `bin` on [`login_path`].
pub fn which(bin: &str) -> Option<PathBuf> {
    let sep = if cfg!(windows) { ';' } else { ':' };
    // On Windows a program is `bin.exe`, `bin.cmd` (npm shims) and so on.
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    login_path()
        .split(sep)
        .filter(|d| !d.is_empty())
        .find_map(|d| {
            exts.iter()
                .map(|e| Path::new(d).join(format!("{bin}{e}")))
                .find(|p| p.is_file())
        })
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CmdOutput {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Run `bin` with the login PATH, no stdin, and tCon's own build/launch variables removed.
pub fn run(
    bin: &str,
    args: &[String],
    cwd: Option<&str>,
    env: &HashMap<String, String>,
) -> Result<CmdOutput, String> {
    let exe = which(bin).ok_or_else(|| format!("`{bin}` not found on PATH"))?;
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .env("PATH", login_path())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("CLAUDECODE")
        .stdin(Stdio::null());
    for k in crate::env::inherited_vars_to_strip() {
        cmd.env_remove(k);
    }
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    Ok(CmdOutput {
        ok: out.status.success(),
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// Run git and turn a non-zero exit into an error carrying git's message.
pub fn git(cwd: &str, args: &[&str]) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let out = run("git", &args, Some(cwd), &HashMap::new())?;
    if out.ok {
        Ok(format!("{}{}", out.stdout, out.stderr).trim().to_string())
    } else {
        let msg = if out.stderr.trim().is_empty() {
            out.stdout
        } else {
            out.stderr
        };
        Err(msg.trim().to_string())
    }
}
