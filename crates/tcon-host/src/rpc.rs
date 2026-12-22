//! `POST /api/rpc/<command>`: an allowlist of commands, named and shaped like the desktop's
//! Tauri commands (`src/tasks/api.ts`). Anything not in [`COMMANDS`] is a 404, except, in the
//! desktop app, the read commands it adds ([`crate::desktop::Desktop::extra_scope`]).
//!
//! Paired devices need the scope [`crate::remote::scope_for`] names, may only set a few task
//! fields ([`crate::remote::check_device_patch`]), and every change they make is audited.
use std::collections::HashSet;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tcon_core::agent::accounts;
use tcon_core::agent::memory;
use tcon_core::agent::pump::{self, AgentLauncher};
use tcon_core::sync;
use tcon_core::sync::engine::{DirRemote, PushFile, Remote};
use tcon_core::sync::matching::ProjectRef;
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
    ("dashboard_get", dashboard_get),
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
    ("agent_watch", agent_watch),
    ("queue_pump", queue_pump),
    ("agent_queue_preview", agent_queue_preview),
    ("push_public_key", push_public_key),
    ("push_subscribe", push_subscribe),
    ("push_unsubscribe", push_unsubscribe),
    ("notify_test", notify_test),
    ("notify_settings_get", notify_settings_get),
    ("notify_settings_set", notify_settings_set),
    ("host_info", host_info),
    ("host_update", crate::selfupdate::host_update),
    ("term_open", term_open),
    ("term_list", term_list),
    ("term_close", term_close),
    ("term_send", term_send),
    ("agent_prompt", agent_prompt),
    ("agent_answer", agent_answer),
    ("handoff_probe", handoff_probe),
    ("handoff_receive", handoff_receive),
    ("sync_manifest", sync_manifest),
    ("sync_pull", sync_pull),
    ("sync_push", sync_push),
    ("sync_status", sync_status),
    ("projects_match", projects_match),
    ("workspace_create", crate::workspace::create),
    ("workspace_scan", crate::workspace::scan),
    ("workspace_read", crate::workspace::read),
    ("workspace_write", crate::workspace::write),
    ("workspace_clone", crate::workspace::clone),
    ("project_register", project_register),
    ("project_unregister", project_unregister),
    ("checkout_status", checkout_status),
    ("checkout_dispose", checkout_dispose),
    ("code_status", code_status),
    ("code_update", code_update),
    ("queue_account_get", queue_account_get),
    ("queue_account_set", queue_account_set),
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

pub(crate) fn parse<T: DeserializeOwned>(v: Value) -> Result<T, ApiError> {
    serde_json::from_value(v).map_err(|e| ApiError::bad(format!("bad arguments: {e}")))
}

pub(crate) fn to_json<T: serde::Serialize>(v: T) -> Result<Value, ApiError> {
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
    /// Take a card another machine holds (it can't finish it).
    #[serde(default, rename = "takeOver")]
    take_over: bool,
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
    let mut patch = a.patch;
    // Queued through this machine's API (a phone, a remote window): it runs here.
    if queues && patch.runner.is_none() {
        patch.runner = Some(st.machine());
    }
    let t = tasks::update(&root, &a.id, patch)?;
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
    let old = tasks::load(&root).board.settings;
    let settings = tcon_core::machine::claim_automation(&old, a.settings, &st.machine());
    let board = tasks::save_settings(&root, settings)?;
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

/// Refuse to touch a card another machine is working, unless the caller takes it over.
fn mine_only(st: &AppState, root: &str, id: &str, take_over: bool) -> Result<(), ApiError> {
    let me = st.machine();
    if take_over {
        tcon_core::machine::take_over(root, id, &me)?;
    } else if let Some(why) = tasks::load(root)
        .tasks
        .iter()
        .find(|t| t.id == id)
        .and_then(|t| tcon_core::machine::refuse_elsewhere(t, &me))
    {
        return Err(ApiError::bad(why));
    }
    Ok(())
}

fn agent_start(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: StartArgs = parse(v)?;
    let root = st.root(&a.root)?;
    if st.desktop.is_none() {
        mine_only(st, &root, &a.id, a.take_over)?;
    }
    if let Some(d) = &st.desktop {
        let mode = a.mode.unwrap_or_else(|| "work".into());
        d.agent(&root, &a.id, AgentAction::Start { mode })?;
        return handed_over(&root, &a.id);
    }
    let info = st
        .runner
        .start_by_hand(&root, &a.id, a.mode.as_deref().unwrap_or("work"))?;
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
    // Taking a card out of the shared queue is fine; another machine's agent is not ours.
    if tasks::load(&root)
        .tasks
        .iter()
        .any(|t| t.id == a.id && t.agent != "queued")
    {
        mine_only(st, &root, &a.id, false)?;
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
    let root = st.root(&a.root)?;
    mine_only(st, &root, &a.id, false)?;
    let info = st.runner.resume(&root, &a.id, a.prompt)?;
    st.runner.unschedule(&root, &a.id)?;
    to_json(info)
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
/// Watch a card's agent output: `agent.output` events for 20 s (renew to keep them coming).
/// Returns the current tail right away ("" when no agent runs).
fn agent_watch(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: IdArgs = parse(v)?;
    let root = st.root(&a.root)?;
    st.watches.renew(&root, &a.id);
    let text = st
        .runner
        .tail(&root, &a.id, crate::watch::OUTPUT_LINES)
        .unwrap_or_default();
    // the client has this text now; the next event only comes when it changes
    st.watches.changed(&(root.clone(), a.id.clone()), &text);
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

/// Why the queue is in this order and why tasks wait; starts nothing.
fn agent_queue_preview(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let state = tasks::load(&root);
    let live: HashSet<String> = match &st.desktop {
        Some(d) => state
            .tasks
            .iter()
            .filter(|t| !t.pane_id.is_empty() && d.pty().is_alive(&t.pane_id))
            .map(|t| t.id.clone())
            .collect(),
        None => st.runner.live(&root),
    };
    let mut preview = pump::queue_preview(&state, &live, &st.machine());
    // The host's memory guard holds the whole queue: say that instead of the scheduler's reason.
    if st.desktop.is_none()
        && let Some(why) = st
            .runner
            .memory()
            .and_then(|m| memory::hold_reason(state.board.settings.min_free_mem_mb, m))
    {
        preview.waiting = preview
            .order
            .iter()
            .map(|id| (id.clone(), why.clone()))
            .collect();
    }
    to_json(preview)
}

// ---- notifications (docs/host-api.md "Notifications") ----

/// The VAPID public key a browser subscribes with (the key pair is created on first use).
fn push_public_key(st: &AppState, _v: Value) -> Result<Value, ApiError> {
    let key = st.notifier.vapid().map_err(ApiError::bad)?.public_key();
    Ok(json!({ "key": key }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscribeArgs {
    endpoint: String,
    keys: SubscribeKeys,
    #[serde(default)]
    label: String,
    #[serde(default)]
    settings: crate::notify::Overrides,
}
#[derive(Deserialize)]
struct SubscribeKeys {
    p256dh: String,
    auth: String,
}
/// Register this device for pushes (`PushSubscription.toJSON()` plus a label and settings).
/// Returns the device id; the endpoint is never sent back.
fn push_subscribe(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: SubscribeArgs = parse(v)?;
    let device = st
        .notifier
        .subscribe(crate::push::Subscription {
            endpoint: a.endpoint,
            p256dh: a.keys.p256dh,
            auth: a.keys.auth,
            label: a.label,
            settings: a.settings,
        })
        .map_err(ApiError::bad)?;
    Ok(json!({ "device": device }))
}
#[derive(Deserialize)]
struct EndpointArgs {
    endpoint: String,
}
fn push_unsubscribe(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: EndpointArgs = parse(v)?;
    let removed = st
        .notifier
        .unsubscribe(&a.endpoint)
        .map_err(ApiError::bad)?;
    Ok(json!({ "removed": removed }))
}
/// A test notification to every device and open app, whatever their settings.
fn notify_test(st: &AppState, _v: Value) -> Result<Value, ApiError> {
    Ok(json!({ "pushed": st.notifier.test() }))
}

#[derive(Deserialize)]
struct DeviceArgs {
    #[serde(default)]
    device: Option<String>,
}
fn notify_settings_get(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: DeviceArgs = parse(v)?;
    let devices: Vec<Value> = st
        .notifier
        .subscriptions()
        .iter()
        .map(|s| json!({ "id": s.id(), "label": s.label, "settings": s.settings }))
        .collect();
    let own = a.device.as_ref().and_then(|d| {
        devices
            .iter()
            .find(|x| x["id"] == d.as_str())
            .map(|x| x["settings"].clone())
    });
    let kinds: Vec<Value> = crate::notify::KINDS
        .iter()
        .map(|k| json!({ "kind": k.kind, "label": k.label, "default": k.default }))
        .collect();
    Ok(
        json!({ "kinds": kinds, "defaults": st.notifier.defaults(), "devices": devices, "device": own }),
    )
}
#[derive(Deserialize)]
struct SettingsSetArgs {
    /// A device id; without it the host's defaults change.
    #[serde(default)]
    device: Option<String>,
    /// Kinds to turn on or off; the others stay as they are.
    #[serde(default)]
    kinds: std::collections::BTreeMap<String, bool>,
    /// Quiet hours; `null` clears them, absent keeps them.
    #[serde(default, deserialize_with = "some_or_null")]
    quiet: Option<Option<crate::notify::Quiet>>,
}
fn some_or_null<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}
fn notify_settings_set(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: SettingsSetArgs = parse(v)?;
    if let Some(bad) = a
        .kinds
        .keys()
        .find(|k| crate::notify::kind_default(k).is_none())
    {
        return Err(ApiError::bad(format!("unknown notification kind: {bad}")));
    }
    let mut o = match &a.device {
        Some(d) => st
            .notifier
            .subscriptions()
            .into_iter()
            .find(|s| &s.id() == d)
            .map(|s| s.settings)
            .ok_or_else(|| ApiError::not_found(format!("no such device: {d}")))?,
        None => st.notifier.defaults(),
    };
    o.kinds.extend(a.kinds);
    if let Some(q) = a.quiet {
        o.quiet = q;
    }
    match &a.device {
        Some(d) => {
            st.notifier
                .set_device(d, o.clone())
                .map_err(ApiError::bad)?;
        }
        None => st.notifier.set_defaults(o.clone()).map_err(ApiError::bad)?,
    }
    Ok(json!({ "settings": o.cleaned() }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DashboardArgs {
    /// Projects to include (default: every project of the work folder).
    #[serde(default)]
    roots: Option<Vec<String>>,
    #[serde(default)]
    thresholds: Option<tcon_core::tasks::dashboard::Thresholds>,
}
/// The cross-project dashboard: the same numbers as the desktop's Dashboard tab (one
/// implementation in `tcon_core::tasks::dashboard`).
fn dashboard_get(st: &AppState, v: Value) -> Result<Value, ApiError> {
    use tcon_core::tasks::dashboard::{self, DashProject};
    let a: DashboardArgs = parse(v)?;
    let mut projects = st.projects();
    if let Some(roots) = a.roots {
        let wanted = roots
            .iter()
            .map(|r| st.root(r))
            .collect::<Result<Vec<_>, _>>()?;
        projects.retain(|p| wanted.contains(&p.root));
    }
    let projects: Vec<DashProject> = projects
        .into_iter()
        .map(|p| DashProject {
            root: p.root,
            name: p.name,
            color: None,
            open: false,
        })
        .collect();
    to_json(dashboard::dashboard(
        &projects,
        &a.thresholds.unwrap_or_default(),
    ))
}

/// Versions and update state (the same as `GET /api/info`).
fn host_info(st: &AppState, _: Value) -> Result<Value, ApiError> {
    Ok(st.info())
}

// ---------- Terminals and answers (docs/host-api.md "Terminals") ----------

fn terminals(st: &AppState) -> Result<(), ApiError> {
    if st.terminals {
        Ok(())
    } else {
        Err(ApiError::forbidden("terminals are turned off on this host"))
    }
}

#[derive(Deserialize)]
struct TermOpenArgs {
    root: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    resume: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    account: Option<String>,
}
/// Start a shell or a Claude session in a project; returns its `TermInfo`.
fn term_open(st: &AppState, v: Value) -> Result<Value, ApiError> {
    terminals(st)?;
    let a: TermOpenArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let t = st.runner.term_open(
        &root,
        a.kind.as_deref().unwrap_or("shell"),
        a.resume.as_deref(),
        a.model.as_deref(),
        a.account.as_deref(),
    )?;
    to_json(t)
}
/// The project's terminals and agent sessions, and the Claude accounts a new session may use.
fn term_list(st: &AppState, v: Value) -> Result<Value, ApiError> {
    terminals(st)?;
    let a: RootArgs = parse(v)?;
    let root = st.root(&a.root)?;
    Ok(json!({
        "terminals": st.runner.term_list(&root),
        "accounts": tcon_core::agent::accounts::host_accounts(&st.runner.home),
    }))
}
#[derive(Deserialize)]
struct TermIdArgs {
    root: String,
    id: String,
}
fn term_close(st: &AppState, v: Value) -> Result<Value, ApiError> {
    terminals(st)?;
    let a: TermIdArgs = parse(v)?;
    st.runner.term_close(&st.root(&a.root)?, &a.id)?;
    Ok(Value::Null)
}
#[derive(Deserialize)]
struct TermSendArgs {
    root: String,
    id: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    keys: Vec<String>,
}
/// Type literal `text` and/or named `keys` (Enter, Escape, Tab, Up, C-c …) into a terminal.
fn term_send(st: &AppState, v: Value) -> Result<Value, ApiError> {
    terminals(st)?;
    let a: TermSendArgs = parse(v)?;
    st.runner
        .term_send(&st.root(&a.root)?, &a.id, &a.text, &a.keys)?;
    Ok(Value::Null)
}
/// The prompt (question + options) an agent waits on right now, or `null`.
fn agent_prompt(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: IdArgs = parse(v)?;
    to_json(st.runner.agent_prompt(&st.root(&a.root)?, &a.id)?)
}
#[derive(Deserialize)]
struct AnswerArgs {
    root: String,
    id: String,
    answer: String,
}
/// `allow` / `deny` the prompt on screen, or type any other `answer` plus Enter.
fn agent_answer(st: &AppState, v: Value) -> Result<Value, ApiError> {
    terminals(st)?;
    let a: AnswerArgs = parse(v)?;
    st.runner
        .agent_answer(&st.root(&a.root)?, &a.id, &a.answer)?;
    Ok(Value::Null)
}

// ---- two-way board sync (docs/sync.md): the host is a file store with a stale-write check ----

fn sync_remote(st: &AppState, root: &str) -> Result<DirRemote, ApiError> {
    Ok(DirRemote {
        root: st.root(root)?.into(),
    })
}
fn sync_manifest(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    to_json(
        sync_remote(st, &a.root)?
            .manifest()
            .map_err(ApiError::bad)?,
    )
}
#[derive(Deserialize)]
struct PullArgs {
    root: String,
    paths: Vec<String>,
}
fn sync_pull(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: PullArgs = parse(v)?;
    to_json(
        sync_remote(st, &a.root)?
            .pull(&a.paths)
            .map_err(ApiError::bad)?,
    )
}
#[derive(Deserialize)]
struct PushArgs {
    root: String,
    files: Vec<PushFile>,
}
fn sync_push(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: PushArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let res = sync_remote(st, &a.root)?
        .push(&a.files)
        .map_err(ApiError::bad)?;
    if res.iter().any(|r| r.status == "ok") {
        st.watchers.ensure(&root);
    }
    to_json(res)
}
/// Tips this checkout already has, so a handoff sends only what is missing.
fn handoff_probe(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    let root = st.root(&a.root)?;
    Ok(json!({"have": sync::handoff::probe(&root)}))
}

#[derive(Deserialize)]
struct HandoffArgs {
    root: String,
    branches: Vec<sync::handoff::Branch>,
    /// Base64 git bundle; absent when this checkout has the commits already.
    #[serde(default)]
    bundle: Option<String>,
}
/// The task branches of cards sent to this host (fast-forward only).
fn handoff_receive(st: &AppState, v: Value) -> Result<Value, ApiError> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let a: HandoffArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let bundle = a
        .bundle
        .map(|b| STANDARD.decode(b))
        .transpose()
        .map_err(|e| ApiError::bad(format!("bad bundle: {e}")))?;
    sync::handoff::receive(&root, &a.branches, bundle.as_deref()).map_err(ApiError::bad)?;
    Ok(Value::Null)
}

fn sync_status(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let files = sync::engine::local_manifest(std::path::Path::new(&root));
    Ok(json!({
        "root": root,
        "remote": sync::matching::git_remote(std::path::Path::new(&root)),
        "files": files.len(),
    }))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MatchArgs {
    name: String,
    #[serde(default)]
    remote: Option<String>,
    #[serde(default)]
    by_name: bool,
}
/// The host's projects that are the same project as the caller's (same git remote, or the same
/// folder name when `byName`), whatever their paths.
fn projects_match(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: MatchArgs = parse(v)?;
    let me = ProjectRef {
        name: a.name,
        root: String::new(),
        remote: a.remote,
    };
    // A registered project's folder holds only its board: its remote is the registered one.
    let (registered, folders): (Vec<_>, Vec<_>) =
        st.projects().into_iter().partition(|p| p.remote.is_some());
    let refs = |list: Vec<crate::projects::Project>| -> Vec<ProjectRef> {
        list.into_iter()
            .map(|p| ProjectRef {
                remote: p
                    .remote
                    .or_else(|| sync::matching::git_remote(std::path::Path::new(&p.root))),
                name: p.name,
                root: p.root,
            })
            .collect()
    };
    // A clone in the work folder wins over a registration of the same repository.
    let (folders, registered) = (refs(folders), refs(registered));
    let mut found = sync::matching::find_match(&me, &folders, a.by_name);
    if found.is_empty() {
        found = sync::matching::find_match(&me, &registered, a.by_name);
    }
    to_json(found)
}

#[derive(Deserialize)]
struct RegisterArgs {
    remote: String,
    #[serde(default)]
    name: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnregisterArgs {
    id: String,
    #[serde(default)]
    delete_board: bool,
}
#[derive(Deserialize)]
struct CheckoutArgs {
    #[serde(default)]
    id: Option<String>,
}

/// Serve a project by its git remote: no clone is made now, only its board folder.
fn project_register(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RegisterArgs = parse(v)?;
    let repo =
        tcon_core::repo::from_remote(&a.remote, a.name.as_deref(), st.checkouts.allow_local)?;
    let repo = st.checkouts.registry.add(repo)?;
    let dir = st.checkouts.layout.dir_of(&repo.id);
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::bad(e.to_string()))?;
    let root = dir.to_string_lossy().into_owned();
    st.watchers.ensure(&root);
    // Open apps reload their project list.
    st.bus.send(crate::events::resync());
    Ok(json!({ "id": repo.id, "name": repo.name, "remote": repo.remote, "root": root }))
}

/// Stop serving a project. Refuses while an agent uses its clone or the clone holds unpushed
/// work; the board stays on disk unless `deleteBoard`.
fn project_unregister(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: UnregisterArgs = parse(v)?;
    if st.checkouts.registry.find(&a.id).is_none() {
        return Err(ApiError::not_found(format!(
            "no registered project {}",
            a.id
        )));
    }
    st.dispose_checkout(&a.id)
        .map_err(|why| ApiError::conflict(why.join("; ")))?;
    st.checkouts.registry.remove(&a.id)?;
    if a.delete_board {
        let _ = std::fs::remove_dir_all(st.checkouts.layout.dir_of(&a.id));
    }
    Ok(Value::Null)
}

fn checkout_status(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: CheckoutArgs = parse(v)?;
    let c = &st.checkouts;
    let list: Vec<_> = c
        .registry
        .load()
        .into_iter()
        .filter(|r| a.id.as_ref().is_none_or(|id| *id == r.id))
        .map(|r| {
            let dir = c.layout.dir_of(&r.id);
            tcon_core::checkout::status(&c.layout, &r.id, &|b| {
                tcon_core::checkout::pr_merged(&dir, b)
            })
        })
        .collect();
    to_json(list)
}

/// The last code check of every project (headless host).
fn code_status(st: &AppState, _: Value) -> Result<Value, ApiError> {
    let list: Vec<_> = st.projects().into_iter().filter_map(|p| p.code).collect();
    to_json(list)
}

#[derive(Deserialize)]
struct CodeArgs {
    root: String,
}

/// Fetch and fast-forward one project now.
fn code_update(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: CodeArgs = parse(v)?;
    let root = st.root(&a.root)?;
    match st.check_code(&root) {
        Some(f) => to_json(f),
        None => Err(ApiError::bad(
            "only a tcon-host server updates project code",
        )),
    }
}

/// Delete a project's clone now. It never deletes unpushed or uncommitted work, or a clone an
/// agent is using; the answer then lists why (409).
fn checkout_dispose(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: CheckoutArgs = parse(v)?;
    let id = a.id.ok_or_else(|| ApiError::bad("missing id"))?;
    if st.checkouts.registry.find(&id).is_none() {
        return Err(ApiError::not_found(format!("no registered project {id}")));
    }
    match st.dispose_checkout(&id) {
        Ok(removed) => Ok(json!({ "disposed": removed })),
        Err(why) => Err(ApiError::conflict(why.join("; "))),
    }
}

#[derive(Deserialize)]
struct AccountArgs {
    root: String,
    account: String,
}
/// The account the board is pinned to on this host, and the accounts it knows.
fn queue_account_get(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    Ok(accounts::describe(&st.runner.home, &st.root(&a.root)?))
}
fn queue_account_set(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: AccountArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let out = accounts::pin_by_name(&st.runner.home, &root, &a.account).map_err(ApiError::bad)?;
    st.pump(&root, false);
    Ok(out)
}
