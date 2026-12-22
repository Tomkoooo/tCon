//! Handlers of the [`Mode::File`](super::Mode::File) tools: they read and write `.tcon/` only.
use crate::agent::goal;
use serde_json::{Value, json};

use std::path::Path;

use super::{ToolError, root_of};
use crate::tasks::dashboard::{self, DashProject, Thresholds};
use crate::tasks::{self, BoardSettings, Task, TaskPatch};

fn fail(e: String) -> ToolError {
    ToolError::Failed(e)
}

fn s<'a>(args: &'a Value, k: &str) -> &'a str {
    args[k].as_str().unwrap_or("")
}

fn strings(args: &Value, k: &str) -> Option<Vec<String>> {
    args[k].as_array().map(|a| {
        a.iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    })
}

fn opt(args: &Value, k: &str) -> Option<String> {
    args[k].as_str().map(str::to_string)
}

fn summary(t: &Task) -> Value {
    json!({
        "id": t.id, "title": t.title, "status": t.status, "priority": t.priority,
        "agent": t.agent, "labels": t.labels, "depends": t.depends, "branch": t.branch,
        "updated": t.updated, "runner": t.runner(), "role": t.role(),
    })
}

fn patch_of(args: &Value) -> TaskPatch {
    TaskPatch {
        title: opt(args, "title"),
        status: opt(args, "status"),
        priority: opt(args, "priority"),
        labels: strings(args, "labels"),
        agent: opt(args, "agent"),
        branch: opt(args, "branch"),
        depends: strings(args, "depends"),
        description: opt(args, "description"),
        role: opt(args, "role"),
        log: opt(args, "log"),
        ..TaskPatch::default()
    }
}

fn task_json(t: &Task) -> Value {
    // `pane`, `session` and `worktree` are tCon's own bookkeeping; agents don't need them.
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        for k in ["paneId", "session", "extra"] {
            o.remove(k);
        }
        o.insert("runner".into(), json!(t.runner()));
        o.insert("role".into(), json!(t.role()));
    }
    v
}

const ACTIVE: [&str; 7] = [
    "queued",
    "planning",
    "running",
    "blocked",
    "interrupted",
    "limited",
    "failed",
];

/// `notify_settings_*`: host-wide, so no project is needed.
fn notify_settings(name: &str, args: &Value) -> Result<Value, ToolError> {
    use crate::notify_settings::{
        KINDS, Overrides, Quiet, kind_default, load_defaults, save_defaults,
    };
    let dir = dirs::home_dir()
        .ok_or_else(|| fail("no home folder".into()))?
        .join(".tcon");
    let mut cur = load_defaults(&dir);
    if name == "notify_settings_set" {
        if let Some(k) = args["kinds"].as_object() {
            for (kind, v) in k {
                if kind_default(kind).is_none() {
                    return Err(ToolError::Invalid(format!(
                        "unknown notification kind: {kind}"
                    )));
                }
                let on = v
                    .as_bool()
                    .ok_or_else(|| ToolError::Invalid(format!("{kind} must be true or false")))?;
                cur.kinds.insert(kind.clone(), on);
            }
        }
        if args.get("quiet").is_some() {
            cur.quiet = match &args["quiet"] {
                Value::Null => None,
                v => Some(serde_json::from_value::<Quiet>(v.clone()).map_err(|e| {
                    ToolError::Invalid(format!("quiet needs start, end and tz: {e}"))
                })?),
            };
        }
        let cur: Overrides = cur.cleaned();
        save_defaults(&dir, &cur).map_err(fail)?;
        return Ok(json!({ "defaults": cur }));
    }
    let kinds: Vec<Value> = KINDS
        .iter()
        .map(|k| json!({ "kind": k.kind, "label": k.label, "default": k.default, "on": cur.kinds.get(k.kind).copied().unwrap_or(k.default) }))
        .collect();
    Ok(json!({ "kinds": kinds, "quiet": cur.quiet }))
}

/// Machine-wide, so `root` is optional: with it the board's `heavyJobs` is the limit shown.
fn jobs_status(args: &Value) -> Result<Value, ToolError> {
    let home = dirs::home_dir().ok_or_else(|| fail("no home directory".into()))?;
    let st = crate::jobs::status(&crate::jobs::lock_dir(&home));
    let mut v = serde_json::to_value(st).map_err(|e| fail(e.to_string()))?;
    let board = root_of(args)
        .map(|r| tasks::load(&r).board.settings.heavy_jobs)
        .unwrap_or(0);
    v["limit"] = json!(crate::jobs::effective_limit(
        None,
        std::env::var(crate::jobs::ENV_LIMIT).ok().as_deref(),
        board
    ));
    Ok(v)
}

/// The host-level tools: the registry of projects served by remote and their clones.
fn host_tool(name: &str, args: &Value) -> Result<Value, ToolError> {
    use crate::checkout::{self, Layout, Registry};
    let home = dirs::home_dir().ok_or_else(|| fail("no home directory".into()))?;
    let (layout, reg) = (Layout::default_for(&home), Registry::default_for(&home));
    let one = |id: &str| -> Result<crate::repo::RepoRef, ToolError> {
        reg.find(id)
            .ok_or_else(|| fail(format!("no registered project {id}")))
    };
    let status = |id: &str| {
        let dir = layout.dir_of(id);
        checkout::status(&layout, id, &|b| checkout::pr_merged(&dir, b))
    };
    let dispose = |id: &str| {
        let dir = layout.dir_of(id);
        checkout::dispose(&layout, id, &|b| checkout::pr_merged(&dir, b))
            .map_err(|why| fail(format!("not deleted: {}", why.join("; "))))
    };
    match name {
        "code_status" => {
            let all = crate::freshen::Store::default_for(&home).load();
            let list: Vec<_> = all.into_values().collect();
            serde_json::to_value(list).map_err(|e| fail(e.to_string()))
        }
        "projects_list" => {
            let list: Vec<Value> = reg
                .load()
                .into_iter()
                .map(|r| {
                    let state = checkout::state(&layout, &r.id);
                    json!({"id": r.id, "name": r.name, "remote": r.remote,
                        "defaultBranch": r.default_branch, "checkout": state})
                })
                .collect();
            Ok(json!(list))
        }
        "project_register" => {
            let repo = crate::repo::from_remote(s(args, "remote"), args["name"].as_str(), false)
                .map_err(ToolError::Invalid)?;
            let repo = reg.add(repo).map_err(fail)?;
            std::fs::create_dir_all(layout.dir_of(&repo.id)).map_err(|e| fail(e.to_string()))?;
            Ok(
                json!({"id": repo.id, "name": repo.name, "remote": repo.remote,
                "root": layout.dir_of(&repo.id)}),
            )
        }
        "project_unregister" => {
            let id = one(s(args, "id"))?.id;
            dispose(&id)?;
            reg.remove(&id).map_err(fail)?;
            if args["deleteBoard"].as_bool() == Some(true) {
                let _ = std::fs::remove_dir_all(layout.dir_of(&id));
            }
            Ok(json!({"unregistered": id}))
        }
        "checkouts_list" => {
            let only = args["id"].as_str();
            let list: Vec<checkout::Status> = reg
                .load()
                .iter()
                .filter(|r| only.is_none_or(|i| i == r.id))
                .map(|r| status(&r.id))
                .collect();
            serde_json::to_value(list).map_err(|e| fail(e.to_string()))
        }
        _ => {
            let id = one(s(args, "id"))?.id;
            Ok(json!({"id": id, "disposed": dispose(&id)?}))
        }
    }
}

pub fn run(name: &str, args: &Value) -> Result<Value, ToolError> {
    if name.starts_with("notify_settings_") {
        return notify_settings(name, args);
    }
    if name == "jobs_status" {
        return jobs_status(args);
    }
    if super::is_host_tool(name) {
        return host_tool(name, args);
    }
    let root = root_of(args)?;
    match name {
        "code_update" => {
            let update = crate::freshen::may_update(&root);
            let f = crate::freshen::freshen(std::path::Path::new(&root), update);
            if let Some(home) = dirs::home_dir() {
                crate::freshen::Store::default_for(&home).record(&f);
            }
            serde_json::to_value(f).map_err(|e| fail(e.to_string()))
        }
        "dashboard_get" => {
            let roots = strings(args, "roots").unwrap_or_default();
            let roots = if roots.is_empty() { vec![root] } else { roots };
            let projects: Vec<DashProject> = roots
                .into_iter()
                .map(|r| DashProject {
                    name: r
                        .rsplit('/')
                        .find(|s| !s.is_empty())
                        .unwrap_or(&r)
                        .to_string(),
                    root: r,
                    color: None,
                    open: false,
                })
                .collect();
            let o = dashboard::dashboard(&projects, &Thresholds::default());
            serde_json::to_value(o).map_err(|e| fail(e.to_string()))
        }
        "tasks_list" => {
            let state = tasks::load(&root);
            let out: Vec<Value> = state
                .tasks
                .iter()
                .filter(|t| args["status"].as_str().is_none_or(|v| t.status == v))
                .filter(|t| args["agent"].as_str().is_none_or(|v| t.agent == v))
                .filter(|t| {
                    args["label"]
                        .as_str()
                        .is_none_or(|v| t.labels.iter().any(|l| l == v))
                })
                .filter(|t| args["open"].as_bool() != Some(true) || t.status != "done")
                .map(summary)
                .collect();
            Ok(json!(out))
        }
        "tasks_get" => {
            let id = s(args, "id");
            let (all, _) = tasks::read_tasks(&root);
            all.iter()
                .find(|t| t.id == id)
                .map(task_json)
                .ok_or_else(|| ToolError::Failed(format!("no task {id}")))
        }
        "tasks_create" => {
            let status = args["status"]
                .as_str()
                .filter(|x| !x.is_empty())
                .unwrap_or("inbox");
            let t = tasks::create(&root, s(args, "title"), s(args, "description"), status)
                .map_err(fail)?;
            let t = if args["priority"].is_string()
                || args["labels"].is_array()
                || args["role"].is_string()
            {
                let patch = TaskPatch {
                    priority: opt(args, "priority"),
                    labels: strings(args, "labels"),
                    role: opt(args, "role"),
                    ..TaskPatch::default()
                };
                tasks::update(&root, &t.id, patch).map_err(fail)?
            } else {
                t
            };
            Ok(task_json(&t))
        }
        "tasks_update" => {
            let t = tasks::update(&root, s(args, "id"), patch_of(args)).map_err(fail)?;
            Ok(task_json(&t))
        }
        "tasks_move" => {
            let index = args["index"].as_u64().unwrap_or(0) as usize;
            let state =
                tasks::move_task(&root, s(args, "id"), s(args, "column"), index).map_err(fail)?;
            let id = s(args, "id");
            Ok(state
                .tasks
                .iter()
                .find(|t| t.id == id)
                .map(summary)
                .unwrap_or(Value::Null))
        }
        "tasks_comment" => {
            let patch = TaskPatch {
                log: opt(args, "text"),
                ..TaskPatch::default()
            };
            let t = tasks::update(&root, s(args, "id"), patch).map_err(fail)?;
            Ok(task_json(&t))
        }
        "tasks_delete" => {
            tasks::delete(&root, s(args, "id")).map_err(fail)?;
            Ok(json!({"deleted": s(args, "id")}))
        }
        "queue_get" => {
            let st = tasks::load(&root);
            let running: Vec<Value> = st
                .tasks
                .iter()
                .filter(|t| ["running", "blocked", "planning"].contains(&t.agent.as_str()))
                .map(summary)
                .collect();
            let s = &st.board.settings;
            let now = crate::agent::window::now();
            let scheduled: Vec<&str> = st
                .tasks
                .iter()
                .filter(|t| !t.schedule().is_empty() && t.agent == "queued")
                .map(|t| t.id.as_str())
                .collect();
            // A card moved to Done while queued is not waiting any more.
            let queue: Vec<&String> = st
                .board
                .run_queue
                .iter()
                .filter(|id| !st.tasks.iter().any(|t| &t.id == *id && t.status == "done"))
                .collect();
            Ok(json!({
                "runners": st.tasks
                    .iter()
                    .filter(|t| t.agent == "queued" && !t.runner().is_empty())
                    .map(|t| (t.id.clone(), json!(t.runner())))
                    .collect::<serde_json::Map<_, _>>(),
                "scheduled": scheduled,
                "scheduleOpen": crate::agent::window::open_at(s, now),
                "scheduleWaits": crate::agent::window::waits(s, now),
                "queue": queue,
                "batch": st.board.batch,
                "paused": st.board.settings.paused,
                "maxAgents": st.board.settings.max_agents,
                "running": running,
            }))
        }
        "queue_account_get" => {
            let home = dirs::home_dir().ok_or_else(|| fail("no home directory".into()))?;
            Ok(crate::agent::accounts::describe(&home, &root))
        }
        "queue_account_set" => {
            let home = dirs::home_dir().ok_or_else(|| fail("no home directory".into()))?;
            crate::agent::accounts::pin_by_name(&home, &root, s(args, "account")).map_err(fail)
        }
        "plan_get" => plan_get(&root, args),
        "agent_status" => {
            let st = tasks::load(&root);
            let active: Vec<Value> = st
                .tasks
                .iter()
                .filter(|t| ACTIVE.contains(&t.agent.as_str()))
                .map(summary)
                .collect();
            Ok(json!({"paused": st.board.settings.paused, "agents": active}))
        }
        "graphify_status" | "graphify_set" | "graphify_build" => {
            let home = dirs::home_dir().ok_or_else(|| fail("no home directory".into()))?;
            let dir = Path::new(&root);
            let mut built = None;
            if name == "graphify_set" {
                let on = args["enabled"].as_bool().unwrap_or(false);
                crate::graphify::set_enabled(&home, dir, on).map_err(fail)?;
            } else if name == "graphify_build" {
                built = Some(crate::graphify::build(&home, dir).map_err(fail)?);
            }
            let mut v = serde_json::to_value(crate::graphify::status(&home, dir))
                .map_err(|e| fail(e.to_string()))?;
            if let Some(b) = built {
                v["built"] = json!(b);
            }
            Ok(v)
        }
        "board_settings_get" => {
            serde_json::to_value(tasks::load(&root).board.settings).map_err(|e| fail(e.to_string()))
        }
        "board_settings_set" => {
            let cur = tasks::load(&root).board.settings;
            let mut v = serde_json::to_value(&cur).map_err(|e| fail(e.to_string()))?;
            let known = v.as_object().cloned().unwrap_or_default();
            for (k, nv) in args["settings"].as_object().into_iter().flatten() {
                if goal::USER_ONLY_SETTINGS.contains(&k.as_str()) {
                    return Err(ToolError::Invalid(format!(
                        "`{k}` is only set by the user, in the app (Start queue)"
                    )));
                }
                if !known.contains_key(k) {
                    return Err(ToolError::Invalid(format!("unknown setting `{k}`")));
                }
                v[k] = nv.clone();
            }
            let next: BoardSettings = serde_json::from_value(v)
                .map_err(|e| ToolError::Invalid(format!("bad setting value: {e}")))?;
            let next = if args["settings"].get("autoRunner").is_some() {
                let mut next = next;
                next.auto_runner = match next.auto_runner.as_str() {
                    "" => String::new(),
                    a => crate::machine::resolve(a, &crate::machine::me()),
                };
                next
            } else {
                crate::machine::claim_automation(&cur, next, &crate::machine::me())
            };
            let board = tasks::save_settings(&root, next).map_err(fail)?;
            serde_json::to_value(board.settings).map_err(|e| fail(e.to_string()))
        }
        "review_status" => {
            use crate::agent::review_stage::{review_stage, review_summary};
            let state = tasks::load(&root);
            let cards: Vec<Value> = state
                .tasks
                .iter()
                .filter_map(|t| {
                    let stage = review_stage(&state, t);
                    (!stage.is_empty()).then(|| {
                        json!({"id": t.id, "title": t.title, "status": t.status, "stage": stage})
                    })
                })
                .collect();
            Ok(json!({"summary": review_summary(&state), "cards": cards}))
        }
        "review_start" | "ship_start" => {
            let on = args["stop"].as_bool() != Some(true);
            let old = tasks::load(&root).board.settings;
            let mut s = old.clone();
            if name == "review_start" {
                s.review_run = on;
            } else {
                s.ship_requested = on;
            }
            if !on {
                goal::end_goal(&mut s);
            }
            let s = crate::machine::claim_automation(&old, s, &crate::machine::me());
            let board = tasks::save_settings(&root, s).map_err(fail)?;
            Ok(json!({
                "reviewRun": board.settings.review_run,
                "shipRequested": board.settings.ship_requested,
                "note": "tCon (the app with this project open, or the host) starts the agent",
            }))
        }
        "worktrees_list" => {
            let home = dirs::home_dir().ok_or_else(|| fail("no home directory".into()))?;
            let sizes = args["sizes"].as_bool().unwrap_or(false);
            let list = crate::agent_worktree::list(&home, &root, sizes).map_err(fail)?;
            serde_json::to_value(list).map_err(|e| fail(e.to_string()))
        }
        "worktrees_clean" => {
            let home = dirs::home_dir().ok_or_else(|| fail("no home directory".into()))?;
            // Branches of agents that are alive or waiting stay.
            let keep: Vec<String> = tasks::load(&root)
                .tasks
                .iter()
                .filter(|t| {
                    !t.branch.is_empty()
                        && t.agent != "idle"
                        && t.agent != "done"
                        && !t.agent.is_empty()
                })
                .map(|t| t.branch.clone())
                .collect();
            let rep = crate::agent_worktree::clean_merged(&home, &root, &keep).map_err(fail)?;
            serde_json::to_value(rep).map_err(|e| fail(e.to_string()))
        }
        "sync_status" => serde_json::to_value(crate::sync::engine::status(Path::new(&root)))
            .map_err(|e| fail(e.to_string())),
        "sync_now" => {
            let r = crate::sync::remote::sync_now(
                Path::new(&root),
                args["byName"].as_bool() == Some(true),
            )
            .map_err(fail)?;
            serde_json::to_value(r).map_err(|e| fail(e.to_string()))
        }
        "sync_workspace_status" | "sync_workspace_push" | "sync_workspace_pull" => {
            let action = name.trim_start_matches("sync_workspace_");
            let r = crate::workspace::remote::run(
                Path::new(&root),
                action,
                args["yes"].as_bool() == Some(true),
            )
            .map_err(fail)?;
            serde_json::to_value(r).map_err(|e| fail(e.to_string()))
        }
        "sync_start" => {
            let mode = if s(args, "mode") == "plan" {
                "plan"
            } else {
                "work"
            };
            let r = crate::sync::remote::start_on_host(Path::new(&root), s(args, "id"), mode)
                .map_err(fail)?;
            serde_json::to_value(r).map_err(|e| fail(e.to_string()))
        }
        "sync_resolve" => {
            let choice = crate::sync::merge::Choice::parse(s(args, "keep"))
                .ok_or_else(|| ToolError::Invalid("keep must be mine, theirs or both".into()))?;
            crate::sync::engine::resolve_conflict(Path::new(&root), s(args, "id"), choice)
                .map_err(fail)?;
            Ok(json!({"resolved": s(args, "id")}))
        }
        "projects_match" => {
            let cfg = crate::sync::remote::load_config().ok_or_else(|| {
                fail("no host configured: run `tcon sync connect <https://host>`".into())
            })?;
            let me = crate::sync::matching::local_ref(Path::new(&root));
            let found = crate::sync::remote::HttpHost::new(cfg)
                .projects_match(&me, args["byName"].as_bool() == Some(true))
                .map_err(fail)?;
            Ok(json!({"project": me, "matches": found}))
        }
        _ => Err(ToolError::Unknown(format!("not a file tool: {name}"))),
    }
}

fn plan_get(root: &str, args: &Value) -> Result<Value, ToolError> {
    let dir = tasks::tcon_dir(root).join("plans");
    let mut plans: Vec<(String, Value)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension()?.to_str()? != "json" {
                return None;
            }
            let id = p.file_stem()?.to_str()?.to_string();
            let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
            Some((id, v))
        })
        .collect();
    // Directory order is not stable across platforms.
    plans.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(id) = args["id"].as_str() {
        return plans
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, v)| v)
            .ok_or_else(|| ToolError::Failed(format!("no plan {id}")));
    }
    Ok(Value::Array(
        plans
            .into_iter()
            .map(|(id, v)| json!({"id": id, "status": v["status"], "title": v["title"]}))
            .collect(),
    ))
}
