//! `tcon mcp`: a Model Context Protocol server over stdio (newline-delimited JSON-RPC). It
//! exposes the registry's tools; a call without `root` uses the project of the working directory.
use std::io::{BufRead, Write};

use serde_json::{Value, json};

use super::{ToolError, registry};

const PROTOCOL: &str = "2025-06-18";

/// Answer one JSON-RPC message; `None` for notifications.
pub fn handle(
    msg: &Value,
    cwd: &std::path::Path,
    call: &dyn Fn(&str, &Value) -> Result<Value, ToolError>,
) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let ok = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
    let fail = |code: i64, m: &str| json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}});
    Some(match msg["method"].as_str().unwrap_or("") {
        "initialize" => ok(json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "tcon", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Manage tCon task boards: tasks, the run queue, plans and agents. `root` defaults to the project of the working directory.",
        })),
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({"tools": registry().iter().map(|t| json!({
            "name": t.name,
            "description": format!("{} [{}{}]", t.description, t.scope.as_str(),
                if t.mode == super::Mode::Live { ", needs the tCon app" } else { "" }),
            "inputSchema": t.schema,
        })).collect::<Vec<_>>()})),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or("");
            let mut args = msg["params"]
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if args.is_object()
                && args.get("root").is_none()
                && let Some(r) = super::project_root(cwd)
            {
                args["root"] = json!(r);
            }
            match call(name, &args) {
                Ok(v) => ok(
                    json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}]}),
                ),
                Err(e) => {
                    ok(json!({"isError": true, "content": [{"type": "text", "text": e.message()}]}))
                }
            }
        }
        m => fail(-32601, &format!("method not found: {m}")),
    })
}

pub fn serve(
    input: impl BufRead,
    mut out: impl Write,
    cwd: &std::path::Path,
) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg, cwd, &|n, a| super::invoke(n, a, "mcp")),
            Err(_) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}),
            ),
        };
        if let Some(r) = reply {
            writeln!(out, "{r}")?;
            out.flush()?;
        }
    }
    Ok(())
}
