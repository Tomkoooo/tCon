//! `~/.tcon/agent-actions.log`: one line per tool call from the CLI, MCP or the socket.
//! It records who (source), which tool, which project and task ids, and the result; never
//! descriptions, comments or prompts.
use std::io::Write;

use serde_json::Value;

use super::ToolError;

pub fn log_path() -> Option<std::path::PathBuf> {
    // Unit tests must not write into the developer's real log.
    if cfg!(test) {
        return None;
    }
    if let Ok(p) = std::env::var("TCON_AUDIT_LOG")
        && !p.is_empty()
    {
        return Some(p.into());
    }
    dirs::home_dir().map(|h| h.join(".tcon").join("agent-actions.log"))
}

pub fn audit(source: &str, tool: &str, args: &Value, err: Option<&ToolError>) {
    let Some(path) = log_path() else { return };
    write_line(&path, source, tool, args, err);
}

pub(crate) fn write_line(
    path: &std::path::Path,
    source: &str,
    tool: &str,
    args: &Value,
    err: Option<&ToolError>,
) {
    let mut ids: Vec<String> = Vec::new();
    if let Some(id) = args["id"].as_str() {
        ids.push(id.into());
    }
    for i in args["ids"].as_array().into_iter().flatten() {
        if let Some(i) = i.as_str() {
            ids.push(i.into());
        }
    }
    let clean = |s: &str| s.replace(|c: char| c.is_control(), "?");
    let line = format!(
        "{} {source} {tool} root={} ids={} {}\n",
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        clean(args["root"].as_str().unwrap_or("-")),
        if ids.is_empty() {
            "-".into()
        } else {
            clean(&ids.join(","))
        },
        match err {
            None => "ok".to_string(),
            Some(e) => format!("error({})", e.kind()),
        }
    );
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}
