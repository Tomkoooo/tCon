//! Host mode (T-42): let this tCon be controlled from another device.
//!
//! * `commands`: the allowlist of commands a device may call, their scopes, dispatch (T-40).
//! * `auth`: keys, pairing, scopes, replay protection, audit log (T-41, `docs/remote-security.md`).
//! * `session`: the protocol and every rule, without a socket (tested without one).
//! * `server`: the axum listener (`/ws` + the app's web assets), Host/Origin checks, limits.
//! * `panes`: the tap on every terminal's output (replay buffer, bounded fan-out).
//! * `client`: the other direction (T-44): open a project that lives on another tCon.
//! * `keepawake`: hold the computer awake while agents run.
//!
//! This file is the glue to the desktop app: the listener's lifecycle and the Tauri commands the
//! settings UI uses (pairing approvals, devices, "Disconnect all"). Those commands are desktop-only
//! and listed in `NEVER_REMOTE`. Nothing runs until the user turns on `remote.enabled`.

// The reference client (`DeviceKey`) and a few store helpers serve tests and the relay/PWA work (T-43/T-45).
#[allow(dead_code)]
pub mod auth;
pub mod client;
pub mod commands;
pub mod keepawake;
pub mod panes;
pub mod server;
pub mod session;

pub use commands::{dispatch, is_remote_command, paths_of, scope_for};
use auth::{AuditLog, Device, DeviceStore, HostIdentity, Scope};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use server::{Bind, Running};
use session::{ConnectedDevice, Host, PendingInfo};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub const DEFAULT_PORT: u16 = 7878;

#[derive(Default)]
pub struct RemoteState {
    host: Mutex<Option<Arc<Host>>>,
    running: Mutex<Option<Running>>,
    error: Mutex<Option<String>>,
    pub keepawake: keepawake::KeepAwake,
}

impl RemoteState {
    /// The host, created on first use (this also creates the host key file).
    fn host(&self, app: &AppHandle) -> Result<Arc<Host>, String> {
        let mut slot = self.host.lock();
        if let Some(h) = slot.as_ref() {
            return Ok(h.clone());
        }
        let dir = crate::themes::tcon_dir().join("remote");
        let identity = HostIdentity::load_or_create(&dir.join("host.key")).map_err(|e| e.to_string())?;
        let store = DeviceStore::load(&dir.join("devices.json")).map_err(|e| e.to_string())?;
        let audit = AuditLog::new(crate::themes::tcon_dir().join("remote-audit.log"));
        let pty = app.state::<crate::pty::PtyManager>().inner().clone();
        let roots_app = app.clone();
        let roots: session::Roots = Arc::new(move || project_roots(&roots_app));
        let notify_app = app.clone();
        let notify: session::Notify = Arc::new(move |event, payload| {
            let _ = notify_app.emit(event, payload);
        });
        let host = Host::new(identity, store, audit, pty, roots, notify);
        *slot = Some(host.clone());
        Ok(host)
    }

    fn stop(&self) {
        if let Some(r) = self.running.lock().take() {
            r.stop();
        }
    }
}

/// Folders a device may look into: the projects in the recent list plus the agent worktrees.
fn project_roots(app: &AppHandle) -> Vec<String> {
    let mut v: Vec<String> = app.try_state::<crate::db::Db>().and_then(|db| db.recent(200).ok()).map(|r| r.into_iter().map(|p| p.path).collect()).unwrap_or_default();
    v.push(crate::themes::tcon_dir().join("worktrees").to_string_lossy().into_owned());
    v
}

fn web_assets(app: &AppHandle) -> server::Assets {
    let app = app.clone();
    Arc::new(move |path: &str| {
        let key = if path == "/" { "/index.html" } else { path };
        app.asset_resolver().get(key.to_string()).map(|a| (a.bytes, a.mime_type, a.csp_header.map(|h| h.to_string())))
    })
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
        Self { id: d.id, name: d.name, scope: d.scope, created: d.created, last_seen: d.last_seen, expires_at: d.expires_at, revoked: d.revoked }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    listening: bool,
    /// `host:port` the listener is bound to.
    address: Option<String>,
    bind: Option<&'static str>,
    error: Option<String>,
    fingerprint: Option<String>,
    keep_awake: bool,
    connected: Vec<ConnectedDevice>,
    pending: Vec<PendingInfo>,
    devices: Vec<DeviceInfo>,
}

fn status_of(state: &RemoteState) -> RemoteStatus {
    let host = state.host.lock().clone();
    let (address, bind) = match state.running.lock().as_ref() {
        Some(r) => (Some(r.addr.to_string()), Some(match r.bind {
            Bind::Loopback => "loopback",
            Bind::Tailnet => "tailnet",
            Bind::Lan => "lan",
        })),
        None => (None, None),
    };
    RemoteStatus {
        listening: address.is_some(),
        address,
        bind,
        error: state.error.lock().clone(),
        fingerprint: host.as_ref().map(|h| h.fingerprint()),
        keep_awake: state.keepawake.is_active(),
        connected: host.as_ref().map(|h| h.connected_list()).unwrap_or_default(),
        pending: host.as_ref().map(|h| h.pending_pairings()).unwrap_or_default(),
        devices: host.as_ref().map(|h| h.devices().into_iter().map(DeviceInfo::from).collect()).unwrap_or_default(),
    }
}

/// Apply `remote.*` settings: start, stop or move the listener. Errors are reported in the status.
#[tauri::command]
pub async fn remote_apply(app: AppHandle, state: State<'_, RemoteState>, input: RemoteInput) -> Result<RemoteStatus, String> {
    let bind = Bind::parse(input.bind.as_deref().unwrap_or("loopback"));
    let port = input.port.filter(|p| *p >= 1024).unwrap_or(DEFAULT_PORT);
    let enabled = input.enabled.unwrap_or(false);
    // Unchanged? Keep the sockets.
    if let Some(r) = state.running.lock().as_ref() {
        if enabled && r.bind == bind && r.addr.port() == port {
            return Ok(status_of(&state));
        }
    }
    state.stop();
    *state.error.lock() = None;
    if enabled {
        let res = async {
            let host = state.host(&app)?;
            let ip = server::bind_ip(bind, server::tailscale_ipv4)?;
            server::start(host, bind, ip, port, web_assets(&app)).await
        }
        .await;
        match res {
            Ok(r) => *state.running.lock() = Some(r),
            Err(e) => *state.error.lock() = Some(e),
        }
    }
    Ok(status_of(&state))
}

#[tauri::command]
pub fn remote_status(state: State<'_, RemoteState>) -> RemoteStatus {
    status_of(&state)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairOffer {
    link: String,
    /// Where the device connects (`ws://…/ws`).
    url: String,
    expires_at: i64,
    fingerprint: String,
}

#[tauri::command]
pub fn remote_pair_start(app: AppHandle, state: State<'_, RemoteState>) -> Result<PairOffer, String> {
    let addr = state.running.lock().as_ref().map(|r| r.addr).ok_or("Turn on remote access first.")?;
    let host = state.host(&app)?;
    let offer = host.start_pairing().map_err(|e| e.to_string())?;
    Ok(PairOffer { link: offer.to_link(), url: format!("ws://{addr}/ws"), expires_at: offer.expires_at, fingerprint: host.fingerprint() })
}

#[tauri::command]
pub fn remote_pair_cancel(state: State<'_, RemoteState>) {
    if let Some(h) = state.host.lock().as_ref() {
        h.cancel_pairing();
    }
}

#[tauri::command]
pub fn remote_pair_pending(state: State<'_, RemoteState>) -> Vec<PendingInfo> {
    state.host.lock().as_ref().map(|h| h.pending_pairings()).unwrap_or_default()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn remote_pair_confirm(
    app: AppHandle,
    state: State<'_, RemoteState>,
    id: String,
    scope: Scope,
    code: Option<String>,
    expires_in: Option<i64>,
    renew: Option<bool>,
) -> Result<DeviceInfo, String> {
    let host = state.host(&app)?;
    host.confirm_pairing(&id, scope, code.as_deref(), expires_in.filter(|s| *s > 0), renew.unwrap_or(false)).map(DeviceInfo::from).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remote_pair_reject(state: State<'_, RemoteState>, id: String) {
    if let Some(h) = state.host.lock().as_ref() {
        h.reject_pairing(&id);
    }
}

#[tauri::command]
pub fn remote_devices(app: AppHandle, state: State<'_, RemoteState>) -> Result<Vec<DeviceInfo>, String> {
    Ok(state.host(&app)?.devices().into_iter().map(DeviceInfo::from).collect())
}

#[tauri::command]
pub fn remote_revoke(app: AppHandle, state: State<'_, RemoteState>, id: String) -> Result<(), String> {
    state.host(&app)?.revoke(&id).map_err(|e| e.to_string())
}

/// Revoke every device and drop every open connection. Returns how many devices were revoked.
#[tauri::command]
pub fn remote_disconnect_all(app: AppHandle, state: State<'_, RemoteState>) -> Result<usize, String> {
    state.host(&app)?.disconnect_all().map_err(|e| e.to_string())
}

/// Hold (or release) the "don't sleep" assertion. Returns whether it is held.
#[tauri::command]
pub fn keepawake_set(state: State<'_, RemoteState>, active: bool) -> bool {
    state.keepawake.set(active)
}

/// App exit: drop sockets and release the sleep assertion.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<RemoteState>() {
        state.stop();
        state.keepawake.set(false);
    }
}
