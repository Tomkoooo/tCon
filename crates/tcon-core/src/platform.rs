//! Everything that differs between Unix and Windows, behind small helpers: which shell a
//! terminal starts, how a long startup command is handed to it, which process is in the
//! foreground, how a directory is linked, and the `tcon --hook` entry point Claude Code's
//! SessionStart hook runs (no `sh` one-liner needed on any OS).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The families of shell syntax tCon has to speak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    /// sh, bash, zsh, fish: `'…'` quoting, `source file`.
    Posix,
    /// pwsh / powershell.exe: `'…'` quoting with `''` for a quote, `. file.ps1`.
    PowerShell,
    /// cmd.exe, the last resort on Windows.
    Cmd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shell {
    pub program: String,
    pub args: Vec<String>,
    pub kind: ShellKind,
}

impl Shell {
    pub fn from_program(program: &str) -> Shell {
        let base = program
            .trim_matches('"')
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program);
        let name = base
            .rsplit_once('.')
            .map_or(base, |(n, _)| n)
            .to_lowercase();
        match name.as_str() {
            "pwsh" | "powershell" => Shell {
                program: program.to_string(),
                args: vec!["-NoLogo".into()],
                kind: ShellKind::PowerShell,
            },
            "cmd" => Shell {
                program: program.to_string(),
                args: vec![],
                kind: ShellKind::Cmd,
            },
            _ => Shell {
                program: program.to_string(),
                args: vec!["-l".into()],
                kind: ShellKind::Posix,
            },
        }
    }
}

/// `terminal.shell` from `~/.tcon/settings.json` (a program name or path), if set.
pub fn shell_override(home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(home.join(".tcon").join("settings.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let s = v.get("terminal.shell")?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Is `name` an executable on PATH (Windows: also tries `.exe`)?
pub fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for cand in [name.to_string(), format!("{name}.exe")] {
            let p = dir.join(&cand);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// The shell a new terminal runs: the setting, else `$SHELL` (Unix; zsh fallback), else on
/// Windows PowerShell 7 if installed, then Windows PowerShell, then `cmd.exe`.
pub fn default_shell(home: Option<&Path>) -> Shell {
    if let Some(s) = home.and_then(shell_override) {
        return Shell::from_program(&s);
    }
    if cfg!(windows) {
        for cand in ["pwsh", "powershell"] {
            if let Some(p) = on_path(cand) {
                return Shell::from_program(&p.to_string_lossy());
            }
        }
        let cmd = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        return Shell::from_program(&cmd);
    }
    Shell::from_program(&std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into()))
}

/// Quote one word for `kind`.
pub fn quote(kind: ShellKind, s: &str) -> String {
    match kind {
        ShellKind::Posix => format!("'{}'", s.replace('\'', "'\\''")),
        ShellKind::PowerShell => format!("'{}'", s.replace('\'', "''")),
        ShellKind::Cmd => format!("\"{}\"", s.replace('"', "\"\"")),
    }
}

/// Write `cmd` to a private one-shot script in `~/.tcon/run` and return the line to type that
/// runs it. The script deletes itself, so no prompt text lingers on disk.
pub fn write_startup_script(
    kind: ShellKind,
    cmd: &str,
    pane_id: &str,
    home: &Path,
) -> std::io::Result<String> {
    let dir = home.join(".tcon").join("run");
    create_private_dir(&dir)?;
    let safe: String = pane_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(64)
        .collect();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ext = match kind {
        ShellKind::Posix => "sh",
        ShellKind::PowerShell => "ps1",
        ShellKind::Cmd => "cmd",
    };
    let path = dir.join(format!("start-{safe}-{nonce:x}.{ext}"));
    let mut f = open_private_new(&path)?;
    let p = path.to_string_lossy();
    let line = match kind {
        // The script removes itself first; the shell keeps reading it from the open file.
        ShellKind::Posix => {
            writeln!(f, "rm -f -- {}", quote(kind, &p))?;
            writeln!(f, "{cmd}")?;
            format!("source {}", quote(kind, &p))
        }
        ShellKind::PowerShell => {
            writeln!(f, "Remove-Item -LiteralPath {} -Force", quote(kind, &p))?;
            writeln!(f, "{cmd}")?;
            format!(". {}", quote(kind, &p))
        }
        // cmd re-reads a batch file as it runs, so it can't delete itself first.
        ShellKind::Cmd => {
            writeln!(f, "@echo off")?;
            writeln!(f, "{cmd}")?;
            writeln!(f, "(goto) 2>nul & del \"%~f0\"")?;
            format!("call {}", quote(kind, &p))
        }
    };
    Ok(line)
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        // The user profile folder is already private to the user on Windows.
        std::fs::create_dir_all(dir)
    }
}

fn open_private_new(path: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

/// Name of the process `pid` (without path, a leading `-` of a login shell, or `.exe`).
pub fn process_name(pid: u32) -> Option<String> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut sys = System::new();
    let pid = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let name = sys.process(pid)?.name().to_string_lossy().into_owned();
    Some(clean_process_name(&name)).filter(|n| !n.is_empty())
}

fn clean_process_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let base = base.trim_start_matches('-');
    base.strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".EXE"))
        .unwrap_or(base)
        .to_string()
}

/// Link directory `dst` to `src`: a symlink on Unix, a directory junction on Windows (no
/// admin rights or developer mode needed).
pub fn link_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(src, dst)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let st = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dst)
            .arg(src)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if st.success() {
            Ok(())
        } else {
            Err(std::io::Error::other("mklink /J failed"))
        }
    }
}

/// Write the settings file Claude Code is started with (`--settings`): a SessionStart hook
/// that runs this very binary as `tcon --hook session-start`. Returns its path.
pub fn write_session_settings(home: &Path, exe: &Path) -> std::io::Result<PathBuf> {
    let dir = home.join(".tcon").join("run");
    create_private_dir(&dir)?;
    // Claude runs hooks through a POSIX shell (Git Bash on Windows): forward slashes, quoted.
    let exe = exe.to_string_lossy().replace('\\', "/");
    let command = format!("\"{}\" --hook session-start", exe.replace('"', ""));
    let json = serde_json::json!({
        "hooks": { "SessionStart": [{ "hooks": [{ "type": "command", "command": command }] }] }
    });
    let path = dir.join("session-settings.json");
    let text = serde_json::to_string(&json)?;
    // Only rewrite when it changed (several panes spawn at once).
    if std::fs::read_to_string(&path).ok().as_deref() != Some(&text) {
        let tmp = dir.join(format!("session-settings.{}.tmp", std::process::id()));
        std::fs::write(&tmp, &text)?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(path)
}

/// `tcon --hook <name>`: handle a Claude Code hook. `session-start` copies the hook's JSON
/// from stdin to `~/.tcon/sessions/<TCON_PANE_ID>.json`. Returns the process exit code.
pub fn run_hook(name: &str) -> i32 {
    match name {
        "session-start" => {
            let Some(home) = dirs::home_dir() else {
                return 1;
            };
            let mut input = Vec::new();
            let read = std::io::stdin().read_to_end(&mut input).is_ok();
            let hook: serde_json::Value = serde_json::from_slice(&input).unwrap_or_default();
            // Claude adds a SessionStart hook's stdout to the session's context.
            let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
            if let Some(rules) = crate::tasks::router_context(&home, config.as_deref()) {
                print!("{rules}");
            }
            use crate::graphify::session;
            if let Some(graph) = session::context(&home, config.as_deref(), &hook) {
                print!("{graph}");
            }
            session::refresh_in_background(&home, &hook);
            let Ok(pane) = std::env::var("TCON_PANE_ID") else {
                return 0;
            };
            if !crate::sessions::valid_pane_id(&pane) {
                return 0;
            }
            if !read {
                return 1;
            }
            let dir = crate::sessions::sessions_dir(&home);
            if std::fs::create_dir_all(&dir).is_err() {
                return 1;
            }
            i32::from(std::fs::write(dir.join(format!("{pane}.json")), input).is_err())
        }
        // Started detached by `session-start`, in the project it should build.
        "graphify-build" => {
            let (Some(home), Ok(dir)) = (dirs::home_dir(), std::env::current_dir()) else {
                return 1;
            };
            i32::from(crate::graphify::build(&home, &dir).is_err())
        }
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_kinds_and_quoting() {
        assert_eq!(Shell::from_program("/bin/zsh").kind, ShellKind::Posix);
        assert_eq!(
            Shell::from_program(r"C:\Program Files\PowerShell\7\pwsh.exe").kind,
            ShellKind::PowerShell
        );
        assert_eq!(
            Shell::from_program(r"C:\Windows\System32\cmd.exe").kind,
            ShellKind::Cmd
        );
        assert_eq!(quote(ShellKind::Posix, "a'b"), r"'a'\''b'");
        assert_eq!(quote(ShellKind::PowerShell, "a'b"), "'a''b'");
        assert_eq!(quote(ShellKind::Cmd, "a b"), "\"a b\"");
    }

    #[test]
    fn process_names_are_cleaned() {
        assert_eq!(clean_process_name("-zsh"), "zsh");
        assert_eq!(clean_process_name("/bin/zsh"), "zsh");
        assert_eq!(clean_process_name(r"C:\x\claude.exe"), "claude");
        assert!(process_name(std::process::id()).is_some());
    }

    #[test]
    fn startup_scripts_per_shell() {
        let home = std::env::temp_dir().join(format!("tcon-plat-{}", std::process::id()));
        for kind in [ShellKind::Posix, ShellKind::PowerShell, ShellKind::Cmd] {
            let line = write_startup_script(kind, "claude 'hi'", "pane-1", &home).unwrap();
            let path = line
                .split_once(' ')
                .unwrap()
                .1
                .trim_matches(['\'', '"'])
                .to_string();
            let body = std::fs::read_to_string(&path).unwrap();
            assert!(body.contains("claude 'hi'"), "{kind:?}: {body}");
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn session_settings_point_at_the_binary() {
        let home = std::env::temp_dir().join(format!("tcon-hook-{}", std::process::id()));
        let p =
            write_session_settings(&home, Path::new(r"C:\Program Files\tCon\tcon.exe")).unwrap();
        let text = std::fs::read_to_string(p).unwrap();
        assert!(
            text.contains("C:/Program Files/tCon/tcon.exe\\\" --hook session-start"),
            "{text}"
        );
        std::fs::remove_dir_all(&home).unwrap();
    }
}
