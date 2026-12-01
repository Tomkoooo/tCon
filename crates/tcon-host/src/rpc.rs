//! `POST /api/rpc/<command>`: an allowlist of commands, named and shaped like the desktop's
//! Tauri commands (`src/tasks/api.ts`). Anything not in [`COMMANDS`] is a 404.
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tcon_core::tasks::{self, BoardSettings, BulkOp, BulkResult, TaskPatch};

use crate::AppState;
use crate::error::ApiError;
use crate::runner::DEFAULT_TAIL;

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
    ("push_public_key", push_public_key),
    ("push_subscribe", push_subscribe),
    ("push_unsubscribe", push_unsubscribe),
    ("notify_test", notify_test),
    ("notify_settings_get", notify_settings_get),
    ("notify_settings_set", notify_settings_set),
    ("host_info", host_info),
    ("host_update", crate::selfupdate::host_update),
];

pub async fn rpc(
    State(st): State<Arc<AppState>>,
    Path(cmd): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let Some(&(_, handler)) = COMMANDS.iter().find(|(name, _)| *name == cmd) else {
        return Err(ApiError::not_found(format!("unknown command: {cmd}")));
    };
    let args: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::bad(format!("bad JSON: {e}")))?
    };
    // Board and tmux calls block (files, child processes): keep them off the async workers.
    let out = tokio::task::spawn_blocking(move || handler(&st, args))
        .await
        .map_err(|e| ApiError::bad(format!("command panicked: {e}")))??;
    Ok(Json(out))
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
fn agent_start(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: StartArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let info = st
        .runner
        .start(&root, &a.id, a.mode.as_deref().unwrap_or("work"))?;
    st.watchers.ensure(&root);
    to_json(info)
}
fn agent_stop(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: IdArgs = parse(v)?;
    let root = st.root(&a.root)?;
    let t = st.runner.stop(&root, &a.id)?;
    st.pump(&root, false);
    to_json(t)
}
fn agent_resume(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: ResumeArgs = parse(v)?;
    to_json(st.runner.resume(&st.root(&a.root)?, &a.id, a.prompt)?)
}
fn agent_status(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    to_json(st.runner.status(&st.root(&a.root)?))
}
fn agent_tail(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: TailArgs = parse(v)?;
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
    let mut projects = crate::projects::list(&st.work);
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
