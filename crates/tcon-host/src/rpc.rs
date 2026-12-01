//! `POST /api/rpc/<command>`: an allowlist of commands, named and shaped like the desktop's
//! Tauri commands (`src/tasks/api.ts`). Anything not in [`COMMANDS`] is a 404, except, in the
//! desktop app, the read commands it adds ([`crate::desktop::Desktop::extra_scope`]).
//!
//! Paired devices need the scope [`crate::remote::scope_for`] names, may only set a few task
//! fields ([`crate::remote::check_device_patch`]), and every change they make is audited.
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tcon_core::tasks::{self, BoardSettings, BulkOp, BulkResult, TaskPatch};

use crate::AppState;
use crate::desktop::AgentAction;
use crate::devices::Scope;
use crate::error::ApiError;
use crate::remote::{Caller, check_device_patch, scope_for};
use crate::runner::{AgentInfo, DEFAULT_TAIL, MAX_TAIL};

type Handler = fn(&AppState, Value) -> Result<Value, ApiError>;

/// The only commands the host runs.
pub const COMMANDS: &[(&str, Handler)] = &[
    ("tasks_load", tasks_load),
    ("tasks_init", tasks_init),
    ("task_create", task_create),
    ("task_update", task_update),
    ("task_move", task_move),
    ("task_delete", task_delete),
    ("task_bulk", task_bulk),
    ("tasks_set_queue", tasks_set_queue),
    ("tasks_save_settings", tasks_save_settings),
    ("agent_start", agent_start),
    ("agent_stop", agent_stop),
    ("agent_resume", agent_resume),
    ("agent_status", agent_status),
    ("agent_tail", agent_tail),
    ("queue_pump", queue_pump),
];

pub async fn rpc(
    State(st): State<Arc<AppState>>,
    Extension(caller): Extension<Caller>,
    Path(cmd): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let builtin = COMMANDS
        .iter()
        .find(|(name, _)| *name == cmd)
        .map(|&(_, h)| h);
    let extra = match (&builtin, &st.desktop) {
        (None, Some(d)) => d.extra_scope(&cmd),
        _ => None,
    };
    if builtin.is_none() && extra.is_none() {
        return Err(ApiError::not_found(format!("unknown command: {cmd}")));
    }
    let args: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::bad(format!("bad JSON: {e}")))?
    };
    if caller.is_device() {
        let need = extra
            .or_else(|| scope_for(&cmd))
            .ok_or_else(|| ApiError::not_found(format!("unknown command: {cmd}")))?;
        if !caller.scope.allows(need) {
            return Err(ApiError::forbidden(format!(
                "this device's access ({:?}) doesn't allow {cmd}",
                caller.scope
            )));
        }
        check_device_args(&cmd, &args).map_err(ApiError::forbidden)?;
        if need >= Scope::Tasks
            && let Some(r) = &st.remote
        {
            let what = args
                .get("id")
                .and_then(Value::as_str)
                .map(|id| format!("{cmd} {id}"))
                .unwrap_or_else(|| cmd.clone());
            r.record(&caller, &what, "allowed");
        }
    }
    let Some(handler) = builtin else {
        // A desktop read command: every path it names must be inside an open project.
        let d = st
            .desktop
            .clone()
            .expect("extra commands come from the desktop");
        for key in ["path", "root"] {
            if let Some(p) = args.get(key).and_then(Value::as_str) {
                st.root(p)?;
            }
        }
        return d.call(&cmd, args).await.map(Json).map_err(ApiError::bad);
    };
    // Board and tmux calls block (files, child processes): keep them off the async workers.
    let out = tokio::task::spawn_blocking(move || handler(&st, args))
        .await
        .map_err(|e| ApiError::bad(format!("command panicked: {e}")))??;
    Ok(Json(out))
}

/// What a device may put into task patches (see [`check_device_patch`]).
fn check_device_args(cmd: &str, args: &Value) -> Result<(), String> {
    match cmd {
        "task_update" => check_device_patch(args.get("patch").unwrap_or(&Value::Null)),
        "task_bulk" => {
            for op in args
                .get("ops")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                if let Some(p) = op.get("patch").filter(|p| !p.is_null()) {
                    check_device_patch(p)?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn parse<T: DeserializeOwned>(v: Value) -> Result<T, ApiError> {
    serde_json::from_value(v).map_err(|e| ApiError::bad(format!("bad arguments: {e}")))
}

fn to_json<T: serde::Serialize>(v: T) -> Result<Value, ApiError> {
    serde_json::to_value(v).map_err(|e| ApiError::bad(e.to_string()))
}

#[derive(Deserialize)]
struct RootArgs {
    root: String,
}
#[derive(Deserialize)]
struct IdArgs {
    root: String,
    id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateArgs {
    root: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    status: String,
}
#[derive(Deserialize)]
struct UpdateArgs {
    root: String,
    id: String,
    patch: TaskPatch,
}
#[derive(Deserialize)]
struct MoveArgs {
    root: String,
    id: String,
    column: String,
    #[serde(default)]
    index: usize,
}
#[derive(Deserialize)]
struct BulkArgs {
    root: String,
    ops: Vec<BulkOp>,
}
#[derive(Deserialize)]
struct QueueArgs {
    root: String,
    queue: Vec<String>,
    #[serde(default)]
    batch: Option<Vec<String>>,
}
#[derive(Deserialize)]
struct SettingsArgs {
    root: String,
    settings: BoardSettings,
}
#[derive(Deserialize)]
struct StartArgs {
    root: String,
    id: String,
    #[serde(default)]
    mode: Option<String>,
}
#[derive(Deserialize)]
struct ResumeArgs {
    root: String,
    id: String,
    #[serde(default)]
    prompt: Option<String>,
}
#[derive(Deserialize)]
struct TailArgs {
    root: String,
    id: String,
    #[serde(default)]
    lines: Option<usize>,
}

fn tasks_load(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    let root = st.root(&a.root)?;
    to_json(tasks::load(&root))
}
fn tasks_init(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let state = tasks::init(&root)?;
    st.watchers.ensure(&root);
    to_json(state)
}
fn task_create(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: CreateArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let status = if a.status.is_empty() {
        "inbox"
    } else {
        &a.status
    };
    let t = tasks::create(&root, &a.title, &a.description, status)?;
    st.watchers.ensure(&root);
    to_json(t)
}
fn task_update(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: UpdateArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let queues = a.patch.agent.as_deref() == Some("queued");
    let t = tasks::update(&root, &a.id, a.patch)?;
    if queues {
        st.pump(&root, false);
    }
    to_json(t)
}
fn task_move(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: MoveArgs = parse(v)?;
    to_json(tasks::move_task(
        &st.root(&a.root)?,
        &a.id,
        &a.column,
        a.index,
    )?)
}
fn task_delete(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: IdArgs = parse(v)?;
    tasks::delete(&st.root(&a.root)?, &a.id)?;
    Ok(Value::Null)
}
fn task_bulk(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: BulkArgs = parse(v)?;
    let (state, failed) = tasks::bulk(&st.root(&a.root)?, a.ops)?;
    to_json(BulkResult { state, failed })
}
fn tasks_set_queue(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: QueueArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let board = tasks::set_queue(&root, a.queue, a.batch)?;
    st.pump(&root, false);
    to_json(board)
}
fn tasks_save_settings(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: SettingsArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let board = tasks::save_settings(&root, a.settings)?;
    st.pump(&root, false);
    to_json(board)
}
/// The desktop took the request; the board's file watcher reports what happens.
fn handed_over(root: &str, id: &str) -> Result<Value, ApiError> {
    let t = tasks::load(root)
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no task {id}")))?;
    to_json(AgentInfo {
        id: t.id,
        tmux: String::new(),
        alive: false,
        agent: t.agent,
        session: t.session,
    })
}

fn agent_start(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: StartArgs = parse(v)?;
    let root = st.root(&a.root)?;
    if let Some(d) = &st.desktop {
        let mode = a.mode.unwrap_or_else(|| "work".into());
        d.agent(&root, &a.id, AgentAction::Start { mode })?;
        return handed_over(&root, &a.id);
    }
    let info = st
        .runner
        .start(&root, &a.id, a.mode.as_deref().unwrap_or("work"))?;
    st.watchers.ensure(&root);
    to_json(info)
}
fn agent_stop(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: IdArgs = parse(v)?;
    let root = st.root(&a.root)?;
    if let Some(d) = &st.desktop {
        d.agent(&root, &a.id, AgentAction::Stop)?;
        let t = tasks::load(&root).tasks.into_iter().find(|t| t.id == a.id);
        return to_json(t.ok_or_else(|| ApiError::not_found(format!("no task {}", a.id)))?);
    }
    let t = st.runner.stop(&root, &a.id)?;
    st.pump(&root, false);
    to_json(t)
}
fn agent_resume(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: ResumeArgs = parse(v)?;
    if let Some(d) = &st.desktop {
        let root = st.root(&a.root)?;
        d.agent(&root, &a.id, AgentAction::Resume { prompt: a.prompt })?;
        return handed_over(&root, &a.id);
    }
    to_json(st.runner.resume(&st.root(&a.root)?, &a.id, a.prompt)?)
}
fn agent_status(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    if let Some(d) = &st.desktop {
        let root = st.root(&a.root)?;
        let list: Vec<AgentInfo> = tasks::load(&root)
            .tasks
            .into_iter()
            .filter(|t| !t.pane_id.is_empty())
            .map(|t| AgentInfo {
                alive: d.pty().is_alive(&t.pane_id),
                id: t.id,
                tmux: String::new(),
                agent: t.agent,
                session: t.session,
            })
            .collect();
        return to_json(list);
    }
    to_json(st.runner.status(&st.root(&a.root)?))
}
fn agent_tail(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: TailArgs = parse(v)?;
    if let Some(d) = &st.desktop {
        let root = st.root(&a.root)?;
        let t = tasks::load(&root)
            .tasks
            .into_iter()
            .find(|t| t.id == a.id)
            .ok_or_else(|| ApiError::not_found(format!("no task {}", a.id)))?;
        let bytes = d
            .pty()
            .snapshot(&t.pane_id)
            .ok_or_else(|| ApiError::bad(format!("{} has no open terminal", a.id)))?;
        let text = tcon_core::ansi::strip_ansi(&String::from_utf8_lossy(&bytes));
        let n = a.lines.unwrap_or(DEFAULT_TAIL).clamp(1, MAX_TAIL);
        let lines: Vec<&str> = text.lines().collect();
        let tail = lines[lines.len().saturating_sub(n)..].join("\n");
        return Ok(json!({ "text": tail.trim_end() }));
    }
    let text = st
        .runner
        .tail(&st.root(&a.root)?, &a.id, a.lines.unwrap_or(DEFAULT_TAIL))?;
    Ok(json!({ "text": text }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PumpArgs {
    root: String,
    /// "Start next only": start one task although the queue is paused.
    #[serde(default)]
    one_shot: bool,
}
/// Start what the run queue allows now; returns what started, what failed and why the rest waits.
fn queue_pump(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: PumpArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let r = st.pump(&root, a.one_shot);
    st.watchers.ensure(&root);
    Ok(json!({ "started": r.started, "failed": r.failed, "waiting": r.waiting }))
}
