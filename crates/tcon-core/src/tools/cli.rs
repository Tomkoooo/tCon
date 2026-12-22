//! The `tcon` command line: parses arguments into a registry call, runs it with
//! [`invoke`](super::invoke) and prints the result (human text, or JSON with `--json`).
//! The desktop binary calls [`is_cli`] and [`run`] before it starts the window.
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use super::{ToolError, registry};

const COMMANDS: &[&str] = &[
    "tasks",
    "task",
    "dashboard",
    "queue",
    "plan",
    "agent",
    "review",
    "ship",
    "settings",
    "worktrees",
    "job",
    "notify",
    "projects",
    "checkouts",
    "code",
    "skill",
    "graphify",
    "sync",
    "tools",
    "doctor",
    "call",
    "mcp",
    "help",
];

pub const USAGE: &str = "\
tcon: manage tCon boards, the run queue, plans and agents

  tcon tasks list [--status S] [--agent A] [--label L] [--open]
  tcon tasks get ID
  tcon tasks create TITLE [--description D] [--status S] [--priority P] [--labels a,b] [--role R]
  tcon tasks update ID [--title T] [--status S] [--priority P] [--labels a,b] [--depends T-1,T-2] [--agent A] [--role R] [--log TEXT]
  tcon tasks move ID COLUMN [--index N]
  tcon tasks comment ID TEXT...
  tcon tasks delete ID --confirm ID
  tcon dashboard [ROOT...]                 counts, needs-you list and attention across projects
  tcon queue [get]                         the run queue and what runs now
  tcon queue add ID... [--position end|front|priority] [--scheduled] [--runner this|host]
  tcon queue remove ID...    tcon queue reorder ID...
  tcon queue pause | resume | stop-after-current
  tcon queue account [NAME]                which Claude account the queue is pinned to; NAME pins it
                                           (default, a config dir or its folder name; `active` unpins)
  tcon agent send ID...                    send cards and their branches to the host
  tcon plan ID...                          start the planner on tasks
  tcon plan get [PLAN]    tcon plan approve PLAN
  tcon agent start|stop ID    tcon agent resume ID [--prompt TEXT]    tcon agent status
  tcon agent start ID [--runner this|host] [--take-over]    which machine; take a dead host's card
  tcon settings get | set KEY=VALUE...
  tcon review start|stop|status   tcon ship [start|stop]
  tcon worktrees list [--sizes] | clean --confirm clean
  tcon job [--label TEXT] -- COMMAND...   run a build/test/install when a heavy-job slot is free
  tcon job status                          who holds the slots and who waits
  tcon projects [list] | add REMOTE [--name N] | remove ID [--delete-board]   projects served by git remote
  tcon checkouts [list] [--id ID] | dispose ID                                 their on-demand clones
  tcon code [status] | update              is this machine's project code current (fetch, fast-forward only)
  tcon graphify [status] | on | off | build   code graph of this project
  tcon skill status | update
  tcon sync connect URL                    set the host, https:// or http:// (token: TCON_SYNC_TOKEN or stdin)
  tcon sync [status] | now [--by-name] | match [--by-name] | resolve ID mine|theirs|both
  tcon sync start ID [--plan]              start a card on the host (syncs first)
  tcon sync workspace status | push | pull [--yes]   copy a non-git workspace to and from the host
  tcon tools                               list every tool with its scope
  tcon doctor                              check skill, MCP, PATH and the app; prints the fixes
  tcon call TOOL [JSON]                    call any tool with JSON arguments
  tcon mcp                                 MCP server on stdio (for `claude mcp add`)

Options: --root PATH (default: the project of the current directory), --json (machine output).
Queue and agent commands need the tCon app or tcon-host running, plan commands the app; task and settings commands also work without it.
";

/// Is this argument list meant for the CLI (as opposed to a normal app launch)? Anything but the
/// app's own launch flags is: a mistyped command must print an error, never open a second app.
pub fn is_cli(args: &[String]) -> bool {
    args.first().is_some_and(|a| {
        // `-psn_…` is added by macOS to some Finder launches.
        !["--autostart", "--hidden"].contains(&a.as_str()) && !a.starts_with("-psn_")
    })
}

/// A bare `tcon` typed in a terminal wants the usage text. `arg0` is how the binary was called:
/// by name or through the `~/.local/bin/tcon` link. Finder, the Dock and `tauri dev` use the
/// binary's own path and still open the app.
pub fn is_bare_command(args: &[String], arg0: &str, terminal: bool) -> bool {
    args.is_empty() && terminal && (arg0 == "tcon" || arg0.ends_with("/.local/bin/tcon"))
}

struct Parsed {
    pos: Vec<String>,
    opts: HashMap<String, String>,
}

const FLAGS: &[&str] = &[
    "json",
    "open",
    "sizes",
    "help",
    "version",
    "by-name",
    "scheduled",
    "yes",
];

fn parse(args: &[String]) -> Result<Parsed, String> {
    let (mut pos, mut opts) = (vec![], HashMap::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(k) = a.strip_prefix("--") {
            if let Some((k, v)) = k.split_once('=') {
                opts.insert(k.to_string(), v.to_string());
            } else if FLAGS.contains(&k) {
                opts.insert(k.to_string(), "true".into());
            } else {
                let v = it.next().ok_or_else(|| format!("--{k} needs a value"))?;
                opts.insert(k.to_string(), v.clone());
            }
        } else {
            pos.push(a.clone());
        }
    }
    Ok(Parsed { pos, opts })
}

fn list(v: &str) -> Value {
    json!(
        v.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
    )
}

/// Turn the command words into `(tool, args)` (without `root`).
fn to_call(p: &Parsed) -> Result<(String, Value), String> {
    let w: Vec<&str> = p.pos.iter().map(String::as_str).collect();
    let rest = |n: usize| -> Vec<String> { p.pos.iter().skip(n).cloned().collect() };
    let need = |n: usize, what: &str| -> Result<String, String> {
        p.pos
            .get(n)
            .cloned()
            .ok_or_else(|| format!("missing {what}"))
    };
    let opt = |k: &str| p.opts.get(k).cloned();
    let mut args = json!({});
    let mut set = |k: &str, v: Value| args[k] = v;
    let tool = match w.as_slice() {
        ["tasks" | "task", "list"] | ["tasks" | "task"] => {
            for k in ["status", "agent", "label"] {
                if let Some(v) = opt(k) {
                    set(k, json!(v));
                }
            }
            if p.opts.contains_key("open") {
                set("open", json!(true));
            }
            "tasks_list"
        }
        ["tasks" | "task", "get", ..] => {
            set("id", json!(need(2, "task id")?));
            "tasks_get"
        }
        ["tasks" | "task", "create", ..] => {
            set("title", json!(need(2, "title")?));
            for k in ["description", "status", "priority", "role"] {
                if let Some(v) = opt(k) {
                    set(k, json!(v));
                }
            }
            if let Some(v) = opt("labels") {
                set("labels", list(&v));
            }
            "tasks_create"
        }
        ["tasks" | "task", "update", ..] => {
            set("id", json!(need(2, "task id")?));
            for k in [
                "title",
                "status",
                "priority",
                "agent",
                "branch",
                "role",
                "description",
                "log",
            ] {
                if let Some(v) = opt(k) {
                    set(k, json!(v));
                }
            }
            for k in ["labels", "depends"] {
                if let Some(v) = opt(k) {
                    set(k, list(&v));
                }
            }
            "tasks_update"
        }
        ["tasks" | "task", "move", ..] => {
            set("id", json!(need(2, "task id")?));
            set("column", json!(need(3, "column")?));
            if let Some(i) = opt("index") {
                set(
                    "index",
                    json!(i.parse::<u64>().map_err(|_| "--index must be a number")?),
                );
            }
            "tasks_move"
        }
        ["tasks" | "task", "comment", ..] => {
            set("id", json!(need(2, "task id")?));
            set("text", json!(rest(3).join(" ")));
            "tasks_comment"
        }
        ["tasks" | "task", "delete", ..] => {
            set("id", json!(need(2, "task id")?));
            set("confirm", json!(opt("confirm").unwrap_or_default()));
            "tasks_delete"
        }
        ["dashboard", ..] => {
            if w.len() > 1 {
                set("roots", json!(rest(1)));
            }
            "dashboard_get"
        }
        ["queue"] | ["queue", "get"] => "queue_get",
        ["queue", "add", ..] => {
            set("ids", json!(rest(2)));
            if let Some(v) = opt("position") {
                set("position", json!(v));
            }
            if p.opts.contains_key("scheduled") {
                set("scheduled", json!(true));
            }
            if let Some(v) = opt("runner") {
                set("runner", json!(v));
            }
            "queue_add"
        }
        ["queue", "remove", ..] => {
            set("ids", json!(rest(2)));
            "queue_remove"
        }
        ["queue", "reorder", ..] => {
            set("ids", json!(rest(2)));
            "queue_reorder"
        }
        ["queue", "account"] => "queue_account_get",
        ["queue", "account", ..] => {
            let name = need(2, "account")?;
            set("account", json!(if name == "active" { "" } else { &name }));
            "queue_account_set"
        }
        ["queue", "pause"] => "queue_pause",
        ["queue", "resume"] => "queue_resume",
        ["queue", "stop-after-current"] => "queue_stop_after_current",
        ["plan", "get", ..] => {
            if let Some(id) = p.pos.get(2) {
                set("id", json!(id));
            }
            "plan_get"
        }
        ["plan", "approve", ..] => {
            set("id", json!(need(2, "plan id")?));
            "plan_approve"
        }
        ["plan", _, ..] => {
            set("ids", json!(rest(1)));
            "plan_create"
        }
        ["agent", "start", ..] => {
            set("id", json!(need(2, "task id")?));
            if let Some(v) = opt("runner") {
                set("runner", json!(v));
            }
            if p.opts.contains_key("take-over") {
                set("takeOver", json!(true));
            }
            "agent_start"
        }
        ["agent", "send", _, ..] => {
            set("ids", json!(rest(2)));
            "agent_handoff"
        }
        ["agent", "stop", ..] => {
            set("id", json!(need(2, "task id")?));
            "agent_stop"
        }
        ["agent", "resume", ..] => {
            set("id", json!(need(2, "task id")?));
            if let Some(v) = opt("prompt") {
                set("prompt", json!(v));
            }
            "agent_resume"
        }
        ["agent"] | ["agent", "status"] => "agent_status",
        ["settings"] | ["settings", "get"] => "board_settings_get",
        ["settings", "set", ..] => {
            let mut m = serde_json::Map::new();
            for kv in rest(2) {
                let (k, v) = kv
                    .split_once('=')
                    .ok_or_else(|| format!("expected KEY=VALUE, got `{kv}`"))?;
                // 3, true, false and null are typed; everything else is a string.
                m.insert(
                    k.into(),
                    serde_json::from_str(v).unwrap_or_else(|_| json!(v)),
                );
            }
            set("settings", Value::Object(m));
            "board_settings_set"
        }
        ["review"] | ["review", "status"] => "review_status",
        ["review", "start"] => "review_start",
        ["review", "stop"] => {
            set("stop", json!(true));
            "review_start"
        }
        ["ship"] | ["ship", "start"] => "ship_start",
        ["ship", "stop"] => {
            set("stop", json!(true));
            "ship_start"
        }
        ["worktrees"] | ["worktrees", "list"] => {
            if p.opts.contains_key("sizes") {
                set("sizes", json!(true));
            }
            "worktrees_list"
        }
        ["worktrees", "clean"] => {
            set("confirm", json!(opt("confirm").unwrap_or_default()));
            "worktrees_clean"
        }
        ["notify"] | ["notify", "settings"] | ["notify", "get"] => "notify_settings_get",
        ["notify", "set", ..] => {
            let mut kinds = serde_json::Map::new();
            for kv in rest(2) {
                let (k, v) = kv
                    .split_once('=')
                    .ok_or_else(|| format!("expected KIND=true|false, got `{kv}`"))?;
                kinds.insert(k.into(), json!(v == "true"));
            }
            set("kinds", Value::Object(kinds));
            "notify_settings_set"
        }
        ["notify", "test"] => "notify_test",
        ["job" | "jobs"] | ["job" | "jobs", "status"] => "jobs_status",
        ["projects"] | ["projects", "list"] => "projects_list",
        ["projects", "add", ..] => {
            set("remote", json!(need(2, "git remote URL")?));
            if let Some(v) = opt("name") {
                set("name", json!(v));
            }
            "project_register"
        }
        ["projects", "remove", ..] => {
            set("id", json!(need(2, "project id")?));
            if p.opts.contains_key("delete-board") {
                set("deleteBoard", json!(true));
            }
            "project_unregister"
        }
        ["checkouts"] | ["checkouts", "list"] => {
            if let Some(v) = opt("id") {
                set("id", json!(v));
            }
            "checkouts_list"
        }
        ["checkouts", "dispose", ..] => {
            set("id", json!(need(2, "project id")?));
            "checkouts_dispose"
        }
        ["code"] | ["code", "status"] => "code_status",
        ["code", "update"] => "code_update",
        ["sync"] | ["sync", "status"] => "sync_status",
        ["sync", "now"] => {
            if p.opts.contains_key("by-name") {
                set("byName", json!(true));
            }
            "sync_now"
        }
        ["sync", "workspace", action @ ("status" | "push" | "pull")] => {
            if p.opts.contains_key("yes") {
                set("yes", json!(true));
            }
            match *action {
                "push" => "sync_workspace_push",
                "pull" => "sync_workspace_pull",
                _ => "sync_workspace_status",
            }
        }
        ["sync", "workspace"] => "sync_workspace_status",
        ["sync", "start", ..] => {
            set("id", json!(need(2, "task id")?));
            if p.opts.contains_key("plan") {
                set("mode", json!("plan"));
            }
            "sync_start"
        }
        ["sync", "resolve", ..] => {
            set("id", json!(need(2, "task id")?));
            set("keep", json!(need(3, "mine | theirs | both")?));
            "sync_resolve"
        }
        ["sync", "match"] => {
            if p.opts.contains_key("by-name") {
                set("byName", json!(true));
            }
            "projects_match"
        }
        ["graphify"] | ["graphify", "status"] => "graphify_status",
        ["graphify", "on" | "off"] => {
            set("enabled", json!(w[1] == "on"));
            "graphify_set"
        }
        ["graphify", "build"] => "graphify_build",
        ["skill"] | ["skill", "status"] => "skill_status",
        ["skill", "update"] => "skill_update",
        _ => return Err(format!("unknown command: tcon {}", w.join(" "))),
    };
    Ok((tool.to_string(), args))
}

fn line(t: &Value) -> String {
    let g = |k: &str| t[k].as_str().unwrap_or("").to_string();
    format!(
        "{:<7} {:<12} {:<7} {:<11} {}",
        g("id"),
        g("status"),
        g("priority"),
        g("agent"),
        g("title")
    )
}

/// Human output for the results people read most; everything else is pretty JSON.
fn human(tool: &str, v: &Value) -> String {
    let rows = |a: &Value| -> String {
        a.as_array()
            .map(|a| a.iter().map(line).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default()
    };
    match tool {
        "tasks_list" => {
            let r = rows(v);
            if r.is_empty() { "No tasks.".into() } else { r }
        }
        "agent_status" => {
            let r = rows(&v["agents"]);
            let head = if v["paused"].as_bool() == Some(true) {
                "Queue paused.\n"
            } else {
                ""
            };
            format!(
                "{head}{}",
                if r.is_empty() {
                    "No active agents.".into()
                } else {
                    r
                }
            )
        }
        "queue_get" => {
            let q: Vec<&str> = v["queue"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let run = rows(&v["running"]);
            format!(
                "Queue{}: {}\nRunning (max {}):\n{}",
                if v["paused"].as_bool() == Some(true) {
                    " (paused)"
                } else {
                    ""
                },
                if q.is_empty() {
                    "empty".into()
                } else {
                    q.join(", ")
                },
                v["maxAgents"],
                if run.is_empty() { "  none".into() } else { run }
            )
        }
        "jobs_status" => {
            let list = |k: &str, f: &dyn Fn(&Value) -> String| -> String {
                v[k].as_array()
                    .map(|a| a.iter().map(f).collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default()
            };
            let job = |j: &Value| format!("  {}", j["label"].as_str().unwrap_or(""));
            let run = list("running", &|j| match j["task"].as_str().unwrap_or("") {
                "" => job(j),
                t => format!("  {t}: {}", j["label"].as_str().unwrap_or("")),
            });
            let wait = list("waiting", &|j| job(j));
            format!(
                "Heavy-job slots: {}\nRunning:\n{}\nWaiting:\n{}",
                match v["limit"].as_u64() {
                    Some(0) | None => "no limit".to_string(),
                    Some(n) => n.to_string(),
                },
                if run.is_empty() { "  none".into() } else { run },
                if wait.is_empty() {
                    "  none".into()
                } else {
                    wait
                },
            )
        }
        "sync_workspace_status" | "sync_workspace_push" | "sync_workspace_pull" => {
            serde_json::from_value(v.clone())
                .map(|r| crate::workspace::remote::summary(&r))
                .unwrap_or_else(|_| v.to_string())
        }
        "sync_status" => {
            let list = |k: &str| -> String {
                v[k].as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default()
            };
            let mut s = format!("Sync: {}", v["state"].as_str().unwrap_or(""));
            if let Some(t) = v["lastSync"].as_str().filter(|t| !t.is_empty()) {
                s.push_str(&format!(" (last {t})"));
            }
            if let Some(t) = v["offlineSince"].as_str().filter(|t| !t.is_empty()) {
                s.push_str(&format!(", offline since {t}"));
            }
            for (k, label) in [("pending", "Waiting to send"), ("conflicts", "Conflicts")] {
                let l = list(k);
                if !l.is_empty() {
                    s.push_str(&format!("\n{label}: {l}"));
                }
            }
            if let Some(e) = v["lastError"].as_str().filter(|e| !e.is_empty()) {
                s.push_str(&format!("\nLast error: {e}"));
            }
            s
        }
        _ => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

/// Run the CLI; returns the exit code. Output goes to `out`, errors to `err`.
pub fn run(args: &[String], cwd: &Path, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    // `tcon job [--label L] -- cmd…`: its own argument syntax (everything after `--` is the command).
    // The global options may come first (`tcon --root X job -- cmd`).
    let mut job = 0;
    while let Some(a) = args.get(job) {
        job += match a.as_str() {
            "--json" => 1,
            "--root" => 2,
            _ => break,
        };
    }
    if args.get(job).is_some_and(|a| a == "job") && args.get(job + 1).is_some_and(|a| a != "status")
    {
        let home = dirs::home_dir().unwrap_or_default();
        return crate::jobs::run_cli(&args[job + 1..], cwd, out, err, &home);
    }
    let p = match parse(args) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "tcon: {e}");
            return 2;
        }
    };
    let first = p.pos.first().map(String::as_str).unwrap_or("");
    if args.iter().any(|a| a == "--version" || a == "-V") {
        let _ = writeln!(out, "tcon {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    // Before `--help`: `tcon nonsense --help` must say that there is no `nonsense`.
    if !["", "-h"].contains(&first) && !COMMANDS.contains(&first) {
        let _ = writeln!(err, "tcon: unknown command: tcon {first}\n\n{USAGE}");
        return 2;
    }
    if p.opts.contains_key("help")
        || matches!(first, "help" | "-h" | "")
        || args.iter().any(|a| a == "-h")
    {
        let _ = write!(out, "{USAGE}");
        return 0;
    }
    match first {
        "mcp" => {
            let stdin = std::io::stdin();
            return match super::mcp::serve(stdin.lock(), std::io::stdout(), cwd) {
                Ok(()) => 0,
                Err(e) => {
                    let _ = writeln!(err, "tcon mcp: {e}");
                    1
                }
            };
        }
        "doctor" => {
            let checks = super::doctor::run_checks(
                &p.opts.get("root").map_or(cwd.to_path_buf(), Into::into),
            );
            let _ = if p.opts.contains_key("json") {
                writeln!(
                    out,
                    "{}",
                    serde_json::to_string_pretty(&super::doctor::to_json(&checks))
                        .unwrap_or_default()
                )
            } else {
                write!(out, "{}", super::doctor::to_text(&checks))
            };
            return super::doctor::exit_code(&checks);
        }
        "sync" if p.pos.get(1).map(String::as_str) == Some("connect") => {
            let Some(url) = p.pos.get(2) else {
                let _ = writeln!(
                    err,
                    "tcon: missing host URL (https://host or http://host:port)"
                );
                return 2;
            };
            let token = std::env::var("TCON_SYNC_TOKEN").ok().or_else(|| {
                let mut l = String::new();
                std::io::stdin().read_line(&mut l).ok()?;
                Some(l.trim().to_string())
            });
            let token = token.unwrap_or_default();
            let url = match crate::sync::remote::normalize_url(url) {
                Ok(u) => u,
                Err(e) => {
                    let _ = writeln!(err, "tcon: {e}");
                    return 2;
                }
            };
            if token.is_empty() {
                let _ = writeln!(err, "tcon: need a token (TCON_SYNC_TOKEN or stdin)");
                return 2;
            }
            return match crate::sync::remote::save_config(&crate::sync::remote::HostConfig {
                url,
                token,
            }) {
                Ok(()) => {
                    let _ = writeln!(out, "Host saved. Run `tcon sync now` in a project.");
                    0
                }
                Err(e) => {
                    let _ = writeln!(err, "tcon: {e}");
                    1
                }
            };
        }
        "tools" => {
            for t in registry() {
                let _ = writeln!(
                    out,
                    "{:<26} {:<7} {:<5} {}",
                    t.name,
                    t.scope.as_str(),
                    if t.mode == super::Mode::Live {
                        "app"
                    } else {
                        "file"
                    },
                    t.description
                );
            }
            return 0;
        }
        _ => {}
    }
    let json_out = p.opts.contains_key("json");
    let call = if first == "call" {
        let tool = p.pos.get(1).cloned().ok_or("missing tool name");
        let a = p
            .pos
            .get(2)
            .map(|j| serde_json::from_str::<Value>(j).map_err(|e| format!("bad JSON: {e}")));
        match (tool, a) {
            (Ok(t), None) => Ok((t, json!({}))),
            (Ok(t), Some(Ok(a))) => Ok((t, a)),
            (Err(e), _) => Err(e.to_string()),
            (_, Some(Err(e))) => Err(e),
        }
    } else {
        to_call(&p)
    };
    let (tool, mut a) = match call {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "tcon: {e}\nRun `tcon help` for the commands.");
            return 2;
        }
    };
    if a.get("root").is_none() && !super::is_host_tool(&tool) {
        let root = p
            .opts
            .get("root")
            .cloned()
            .or_else(|| super::project_root(cwd));
        match root {
            Some(r) => a["root"] = json!(r),
            None if tool == "jobs_status" => {} // machine-wide: no project needed
            None => {
                let _ = writeln!(
                    err,
                    "tcon: not in a project (no .tcon/ or .git above {}); pass --root PATH",
                    cwd.display()
                );
                return 2;
            }
        }
    }
    match super::invoke(&tool, &a, "cli") {
        Ok(v) => {
            let text = if json_out {
                serde_json::to_string_pretty(&v).unwrap_or_default()
            } else {
                human(&tool, &v)
            };
            let _ = writeln!(out, "{text}");
            0
        }
        Err(e) => {
            if json_out {
                let _ = writeln!(
                    err,
                    "{}",
                    json!({"error": {"kind": e.kind(), "message": e.message()}})
                );
            } else {
                let _ = writeln!(err, "tcon: {e}");
            }
            if matches!(e, ToolError::NeedsApp(_)) {
                3
            } else {
                1
            }
        }
    }
}
