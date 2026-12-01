//! Host mode (T-42): let this tCon be controlled from another device.
//!
//! The server is `tcon-host` (the same one that runs headless), embedded with the desktop as its
//! backend ([`DesktopBackend`]): the projects open in the window, agents started by the desktop's
//! own run queue, terminals from the desktop's PTY manager. Pairing, scopes and sessions are
//! `tcon_host::remote`; this file is the lifecycle and the Tauri commands the settings page uses.
//! Those commands are desktop-only (listed in `NEVER_REMOTE`). Nothing listens until the user
//! turns on `remote.enabled`.
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};
use tcon_core::pty::PtyManager;
use tcon_host::desktop::{AgentAction, BoxFuture, Desktop};
use tcon_host::devices::{AuditLog, Device, DeviceStore, HostIdentity, Scope};
use tcon_host::listen::{self, Bind, HostRule, Running};
use tcon_host::remote::{ClientInfo, PendingInfo, Remote};
use tcon_host::{AppState, Options};

use super::keepawake::KeepAwake;

pub const DEFAULT_PORT: u16 = 7878;

/// The desktop side of the embedded host.
struct DesktopBackend {
    app: AppHandle,
    pty: PtyManager,
    projects: Arc<Mutex<Vec<String>>>,
}

impl Desktop for DesktopBackend {
    fn projects(&self) -> Vec<String> {
        self.projects.lock().clone()
    }

    /// The main window runs agents (src/remote/bridge.ts → src/tasks/agent.ts).
    fn agent(&self, root: &str, id: &str, action: AgentAction) -> Result<(), String> {
        let mut payload = serde_json::to_value(&action).map_err(|e| e.to_string())?;
        payload["root"] = json!(root);
        payload["id"] = json!(id);
        self.app
            .emit_to("main", "remote-agent", payload)
            .map_err(|e| e.to_string())
    }

    fn pty(&self) -> &PtyManager {
        &self.pty
    }

    fn extra_scope(&self, cmd: &str) -> Option<Scope> {
        super::is_remote_command(cmd).then_some(Scope::View)
    }

    fn call(&self, cmd: &str, args: Value) -> BoxFuture<Result<Value, String>> {
        let cmd = cmd.to_string();
        Box::pin(async move { super::dispatch(&cmd, args).await })
    }
}

#[derive(Default)]
pub struct RemoteState {
    remote: Mutex<Option<Arc<Remote>>>,
    running: Mutex<Option<(Running, Bind)>>,
    error: Mutex<Option<String>>,
    web: Mutex<bool>,
    /// Folders of the projects open in the window (pushed by the bridge).
    projects: Arc<Mutex<Vec<String>>>,
    pub keepawake: KeepAwake,
}

impl RemoteState {
    /// Pairing state, created on first use (this also creates the host key file).
    fn remote(&self, app: &AppHandle) -> Result<Arc<Remote>, String> {
        let mut slot = self.remote.lock();
        if let Some(r) = slot.as_ref() {
            return Ok(r.clone());
        }
        let dir = crate::themes::tcon_dir().join("remote");
        let identity =
            HostIdentity::load_or_create(&dir.join("host.key")).map_err(|e| e.to_string())?;
        let store = DeviceStore::load(&dir.join("devices.json")).map_err(|e| e.to_string())?;
        let audit = AuditLog::new(crate::themes::tcon_dir().join("remote-audit.log"));
        let notify = app.clone();
        let on_change = Box::new(move || {
            let _ = notify.emit_to("main", "remote-changed", ());
        });
        let r = Remote::new(identity, store, audit, Some(on_change));
        *slot = Some(r.clone());
        Ok(r)
    }

    fn stop(&self) {
        if let Some((r, _)) = self.running.lock().take() {
            r.stop();
        }
    }
}

/// The phone web app's files: bundled next to the app (`pwa/`), or `dist-pwa/` of this checkout
/// in a dev build. Without them the host serves the API only.
fn web_dir(app: &AppHandle) -> Option<PathBuf> {
    let bundled = app.path().resource_dir().ok().map(|d| d.join("pwa"));
    let dev = cfg!(debug_assertions)
        .then(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dist-pwa"));
    [bundled, dev]
        .into_iter()
        .flatten()
        .find(|d| d.join("index.html").is_file())
}

// ───────────────────────────── commands (desktop UI only) ─────────────────────────────

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoteInput {
    pub enabled: Option<bool>,
    pub bind: Option<String>,
    pub port: Option<u16>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    id: String,
    name: String,
    scope: Scope,
    created: i64,
    last_seen: i64,
    expires_at: Option<i64>,
    revoked: bool,
}

impl From<Device> for DeviceInfo {
    fn from(d: Device) -> Self {
        Self {
            id: d.id,
            name: d.name,
            scope: d.scope,
            created: d.created,
            last_seen: d.last_seen,
            expires_at: d.expires_at,
            revoked: d.revoked,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    listening: bool,
    /// `http://host:port` the listener is reachable at.
    address: Option<String>,
    bind: Option<Bind>,
    error: Option<String>,
    fingerprint: Option<String>,
    /// The phone web app is served too (else the API only).
    web: bool,
    keep_awake: bool,
    connected: Vec<ClientInfo>,
    pending: Vec<PendingInfo>,
    devices: Vec<DeviceInfo>,
}

fn status_of(state: &RemoteState) -> RemoteStatus {
    let remote = state.remote.lock().clone();
    let (address, bind) = match state.running.lock().as_ref() {
        Some((r, b)) => (Some(format!("http://{}", r.addr)), Some(*b)),
        None => (None, None),
    };
    RemoteStatus {
        listening: address.is_some(),
        address,
        bind,
        error: state.error.lock().clone(),
        fingerprint: remote.as_ref().map(|r| r.fingerprint()),
        web: *state.web.lock(),
        keep_awake: state.keepawake.is_active(),
        connected: remote.as_ref().map(|r| r.clients()).unwrap_or_default(),
        pending: remote.as_ref().map(|r| r.pending()).unwrap_or_default(),
        devices: remote
            .as_ref()
            .map(|r| r.devices().into_iter().map(DeviceInfo::from).collect())
            .unwrap_or_default(),
    }
}

async fn start(app: &AppHandle, state: &RemoteState, bind: Bind, port: u16) -> Result<(), String> {
    let remote = state.remote(app)?;
    let ip = listen::bind_ip(bind, listen::tailscale_ipv4)?;
    let (token, _) = tcon_host::token::load_or_create(&tcon_host::token::default_path())?;
    let home = dirs::home_dir().unwrap_or_default();
    let backend = Arc::new(DesktopBackend {
        app: app.clone(),
        pty: app.state::<PtyManager>().inner().clone(),
        projects: state.projects.clone(),
    });
    let st = AppState::new(Options {
        work: home.clone(),
        token,
        home,
        claude: "claude".into(),
        desktop: Some(backend),
        remote: Some(remote),
        host_rule: Some(HostRule { bind, ip }),
        ..Default::default()
    })?;
    let web = web_dir(app);
    *state.web.lock() = web.is_some();
    let running = listen::serve(st, SocketAddr::new(ip, port), web).await?;
    *state.running.lock() = Some((running, bind));
    Ok(())
}

/// Apply `remote.*` settings: start, stop or move the listener. Errors are reported in the status.
#[tauri::command]
pub async fn remote_apply(
    app: AppHandle,
    state: State<'_, RemoteState>,
    input: RemoteInput,
) -> Result<RemoteStatus, String> {
    let bind = Bind::parse(input.bind.as_deref().unwrap_or("loopback"));
    let port = input.port.filter(|p| *p >= 1024).unwrap_or(DEFAULT_PORT);
    let enabled = input.enabled.unwrap_or(false);
    // Unchanged? Keep the connections.
    if let Some((r, b)) = state.running.lock().as_ref()
        && enabled
        && *b == bind
        && r.addr.port() == port
    {
        return Ok(status_of(&state));
    }
    state.stop();
    *state.error.lock() = None;
    if enabled && let Err(e) = start(&app, &state, bind, port).await {
        *state.error.lock() = Some(e);
    }
    Ok(status_of(&state))
}

#[tauri::command]
pub fn remote_status(state: State<'_, RemoteState>) -> RemoteStatus {
    status_of(&state)
}

/// The projects open in the window: the only ones a device sees.
#[tauri::command]
pub fn remote_set_projects(state: State<'_, RemoteState>, roots: Vec<String>) {
    *state.projects.lock() = roots;
}

/// The owner's host token (`~/.tcon/host-token`, shared with a headless tcon-host): full access,
/// for the phone web app's sign-in. Paired devices don't need it.
#[tauri::command]
pub fn remote_token() -> Result<String, String> {
    tcon_host::token::load_or_create(&tcon_host::token::default_path()).map(|(t, _)| t)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairOffer {
    link: String,
    /// Where the device connects.
    url: String,
    expires_at: i64,
    fingerprint: String,
}

#[tauri::command]
pub fn remote_pair_start(
    app: AppHandle,
    state: State<'_, RemoteState>,
) -> Result<PairOffer, String> {
    let addr = state
        .running
        .lock()
        .as_ref()
        .map(|(r, _)| r.addr)
        .ok_or("Turn on remote access first.")?;
    let remote = state.remote(&app)?;
    let offer = remote.start_pairing().map_err(|e| e.to_string())?;
    Ok(PairOffer {
        link: offer.to_link(),
        url: format!("http://{addr}"),
        expires_at: offer.expires_at,
        fingerprint: remote.fingerprint(),
    })
}

#[tauri::command]
pub fn remote_pair_cancel(state: State<'_, RemoteState>) {
    if let Some(r) = state.remote.lock().as_ref() {
        r.cancel_pairing();
    }
}

#[tauri::command]
pub fn remote_pair_confirm(
    app: AppHandle,
    state: State<'_, RemoteState>,
    id: String,
    scope: Scope,
    code: Option<String>,
    expires_in: Option<i64>,
    renew: Option<bool>,
) -> Result<DeviceInfo, String> {
    state
        .remote(&app)?
        .confirm(
            &id,
            scope,
            code.as_deref(),
            expires_in.filter(|s| *s > 0),
            renew.unwrap_or(false),
        )
        .map(DeviceInfo::from)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remote_pair_reject(state: State<'_, RemoteState>, id: String) {
    if let Some(r) = state.remote.lock().as_ref() {
        r.reject(&id);
    }
}

#[tauri::command]
pub fn remote_revoke(
    app: AppHandle,
    state: State<'_, RemoteState>,
    id: String,
) -> Result<(), String> {
    state.remote(&app)?.revoke(&id).map_err(|e| e.to_string())
}

/// Forget a revoked device.
#[tauri::command]
pub fn remote_forget(
    app: AppHandle,
    state: State<'_, RemoteState>,
    id: String,
) -> Result<(), String> {
    state.remote(&app)?.remove(&id).map_err(|e| e.to_string())
}

/// Revoke every device and close every open connection. Returns how many devices were revoked.
#[tauri::command]
pub fn remote_disconnect_all(
    app: AppHandle,
    state: State<'_, RemoteState>,
) -> Result<usize, String> {
    state
        .remote(&app)?
        .disconnect_all()
        .map_err(|e| e.to_string())
}

/// Hold (or release) the "don't sleep" assertion. Returns whether it is held.
#[tauri::command]
pub fn keepawake_set(state: State<'_, RemoteState>, active: bool) -> bool {
    state.keepawake.set(active)
}

/// App exit: close the listener and release the sleep assertion.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<RemoteState>() {
        state.stop();
        state.keepawake.set(false);
    }
}
