//! `tcon doctor`: the self-test for agents (and people). It checks the pieces an agent needs to
//! reach tCon (project, skill, `tcon` on PATH, MCP registration, the app's socket) and prints
//! the command that fixes each problem. It only reads: it never changes anything.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Warn => "warn",
            Level::Fail => "fail",
        }
    }
}

#[derive(Debug)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub detail: String,
    /// What to run or do to fix it (empty when ok).
    pub fix: String,
}

fn check(name: &'static str, level: Level, detail: impl Into<String>, fix: &str) -> Check {
    Check {
        name,
        level,
        detail: detail.into(),
        fix: fix.into(),
    }
}

fn router_check() -> Check {
    let Some(home) = dirs::home_dir() else {
        return check("router", Level::Warn, "no home folder", "");
    };
    let config: Vec<String> = claude_config_dir()
        .map(|c| c.to_string_lossy().into_owned())
        .into_iter()
        .collect();
    let st = crate::tasks::sync_router(&home, &config, false);
    let fix = "tcon skill update";
    if st.iter().all(|s| s.state == "off") {
        check("router", Level::Ok, "model routing is off", "")
    } else if st.iter().all(|s| s.state == "current") {
        check("router", Level::Ok, "model routing is installed", "")
    } else {
        check(
            "router",
            Level::Warn,
            "model routing is not up to date",
            fix,
        )
    }
}

/// `version` from a skill's frontmatter (top level or under `metadata:`).
pub fn skill_version(text: &str) -> Option<String> {
    let fm = text.strip_prefix("---\n")?;
    let end = fm.find("\n---").unwrap_or(fm.len());
    fm[..end].lines().find_map(|l| {
        let v = l
            .trim()
            .strip_prefix("version:")?
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        (!v.is_empty()).then(|| v.to_string())
    })
}

fn claude_config_dir() -> Option<PathBuf> {
    match std::env::var("CLAUDE_CONFIG_DIR") {
        Ok(d) if !d.is_empty() => Some(d.into()),
        _ => dirs::home_dir().map(|h| h.join(".claude")),
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn skill_check(config: Option<&Path>, project: Option<&Path>) -> Check {
    let want = env!("CARGO_PKG_VERSION");
    let fix = "tcon skill update (or Settings → Claude integration → Update all)";
    let mut candidates: Vec<PathBuf> = vec![];
    if let Some(p) = project {
        candidates.push(p.join(".claude/skills/tcon-tasks/SKILL.md"));
    }
    if let Some(c) = config {
        candidates.push(c.join("skills/tcon-tasks/SKILL.md"));
    }
    for f in &candidates {
        if let Ok(text) = std::fs::read_to_string(f) {
            return match skill_version(&text) {
                Some(v) if v == want => check("skill", Level::Ok, format!("tcon-tasks {v}"), ""),
                Some(v) => check(
                    "skill",
                    Level::Warn,
                    format!("tcon-tasks {v} installed, this tcon is {want}"),
                    fix,
                ),
                None => check("skill", Level::Warn, "installed without a version", fix),
            };
        }
    }
    check(
        "skill",
        Level::Fail,
        "the tcon-tasks skill is not installed",
        fix,
    )
}

fn mcp_check() -> Check {
    let fix = "claude mcp add --scope user tcon -- tcon mcp (or Settings → Claude integration → Add MCP server to Claude)";
    let Some(claude) = on_path("claude") else {
        return check(
            "mcp",
            Level::Warn,
            "the `claude` command is not on PATH, so MCP registration was not checked",
            "",
        );
    };
    let child = Command::new(claude)
        .args(["mcp", "get", "tcon"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return check(
            "mcp",
            Level::Warn,
            "could not run `claude mcp get tcon`",
            fix,
        );
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => {
                return check("mcp", Level::Ok, "the tcon MCP server is registered", "");
            }
            Ok(Some(_)) => {
                return check(
                    "mcp",
                    Level::Warn,
                    "the tcon MCP server is not registered",
                    fix,
                );
            }
            Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return check(
                    "mcp",
                    Level::Warn,
                    "`claude mcp get tcon` did not answer",
                    fix,
                );
            }
        }
    }
}

#[cfg(unix)]
fn socket_check() -> Check {
    let fix = "start tCon or tcon-host (agent and queue tools need one, plan tools the app; task tools work without)";
    let Some(dir) = super::ipc::run_dir() else {
        return check("app", Level::Warn, "no home folder", "");
    };
    let sock = dir.join("tcon.sock");
    match std::os::unix::net::UnixStream::connect(&sock) {
        Ok(_) => check(
            "app",
            Level::Ok,
            "tCon or tcon-host is running (socket reachable)",
            "",
        ),
        Err(_) if sock.exists() => check(
            "app",
            Level::Warn,
            "the socket file is there but nobody answers",
            "if tCon is open, wait a few seconds or use Settings → Claude integration → Restart socket; otherwise start tCon or tcon-host",
        ),
        Err(_) => check(
            "app",
            Level::Warn,
            "neither tCon nor tcon-host is running (no socket)",
            fix,
        ),
    }
}

#[cfg(not(unix))]
fn socket_check() -> Check {
    check(
        "app",
        Level::Warn,
        "the app socket is not available on this system yet; task tools still work",
        "",
    )
}

/// Run every check. `cwd` finds the project.
pub fn run_checks(cwd: &Path) -> Vec<Check> {
    let mut out = vec![];
    let root = super::project_root(cwd);
    match &root {
        Some(r) if Path::new(r).join(".tcon").is_dir() => {
            let proto = Path::new(r).join(".tcon/PROTOCOL.md").is_file();
            out.push(if proto {
                check("project", Level::Ok, format!("board at {r}"), "")
            } else {
                check(
                    "project",
                    Level::Warn,
                    format!("{r} has .tcon/ but no PROTOCOL.md"),
                    "open the project in tCon once, or run `tcon skill update`",
                )
            });
        }
        Some(r) => out.push(check(
            "project",
            Level::Warn,
            format!("{r} has no .tcon/ board"),
            "open the project in tCon and create the board, or pass --root PATH",
        )),
        None => out.push(check(
            "project",
            Level::Fail,
            format!("no project (no .tcon/ or .git above {})", cwd.display()),
            "cd into the project or pass --root PATH",
        )),
    }
    out.push(skill_check(
        claude_config_dir().as_deref(),
        root.as_deref().map(Path::new),
    ));
    out.push(router_check());
    out.push(match on_path("tcon") {
        Some(p) => check(
            "cli",
            Level::Ok,
            format!("tcon on PATH: {}", p.display()),
            "",
        ),
        None => check(
            "cli",
            Level::Warn,
            "`tcon` is not on PATH (this run used the app binary directly)",
            "Settings → Claude integration → Install, then add ~/.local/bin to PATH",
        ),
    });
    out.push(mcp_check());
    out.push(socket_check());
    out
}

pub fn to_json(checks: &[Check]) -> Value {
    let worst = checks
        .iter()
        .map(|c| c.level)
        .fold(Level::Ok, |a, b| match (a, b) {
            (Level::Fail, _) | (_, Level::Fail) => Level::Fail,
            (Level::Warn, _) | (_, Level::Warn) => Level::Warn,
            _ => Level::Ok,
        });
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "status": worst.as_str(),
        "checks": checks.iter().map(|c| json!({
            "name": c.name, "level": c.level.as_str(), "detail": c.detail, "fix": c.fix,
        })).collect::<Vec<_>>(),
    })
}

pub fn to_text(checks: &[Check]) -> String {
    let mut s = format!("tcon doctor ({})\n", env!("CARGO_PKG_VERSION"));
    for c in checks {
        let mark = match c.level {
            Level::Ok => "ok  ",
            Level::Warn => "warn",
            Level::Fail => "FAIL",
        };
        s += &format!("{mark} {:<8} {}\n", c.name, c.detail);
        if !c.fix.is_empty() {
            s += &format!("       fix: {}\n", c.fix);
        }
    }
    s
}

/// Exit code: 0 all ok (warnings included, they are advice), 1 when a check failed.
pub fn exit_code(checks: &[Check]) -> i32 {
    i32::from(checks.iter().any(|c| c.level == Level::Fail))
}
