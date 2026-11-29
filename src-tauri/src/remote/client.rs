//! Remote workspace client (T-44): open a project that lives on another tCon.
//!
//! The webview never opens a network connection (CSP). It keeps calling `invoke`; when a call's
//! arguments name a path like `tcon-remote://<hostId>/Users/me/project`, `src/transport.ts` sends
//! it to [`remote_call`] instead, which signs it with this device's key and sends it to the host
//! over the T-42 protocol (`docs/host-api.md`, `remote/session.rs`). Paths in the reply are
//! prefixed again, so the rest of the UI only ever sees virtual paths.
//!
//! * [`HostStore`]: paired hosts and this device's key per host, `~/.tcon/remote/hosts.json` (0600).
//!   The key never reaches the webview.
//! * [`HostLink`]: one task per host: connect, signed calls, latency (WebSocket ping), reconnect with
//!   backoff, terminals re-attach (the host replays its buffer). A revoked device stops retrying.
//! * [`ClientHub`]: pairing, the links, and the routing rules.
//!
//! Routing: [`route`] says for every registered command whether it runs on the host, is a no-op
//! for remote folders, or stays on this machine. A test fails when a new command is not classified.

use super::auth::{DeviceKey, PairingOffer, Scope, device_id};
use super::session::{MAX_MESSAGE_BYTES, now};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

/// Virtual path prefix of everything that lives on a host.
pub const SCHEME: &str = "tcon-remote://";
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(5);
const MAX_BACKOFF_SECS: u64 = 30;
/// A restarted client continues at least this far above the last counter it saved.
const COUNTER_GAP: u64 = 1024;
const SAVE_EVERY: u64 = 256;

/// Result keys whose absolute string values are host paths (and so get the prefix back).
const PATH_KEYS: &[&str] = &["path", "root", "worktree", "paths"];

// ───────────────────────────── routing ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Runs on the host.
    Host,
    /// Nothing to do for a remote folder (the host already watches and pushes events).
    Noop,
    /// Stays on this machine: clipboard, dialogs, window, updater, settings, accounts, browser, …
    Local,
}

/// Commands that never leave this machine (everything registered that is not `Host` or `Noop`).
/// New commands must be added here or to `REMOTE_COMMANDS`; `every_command_is_routed` checks it.
#[cfg(test)]
const LOCAL_COMMANDS: &[&str] = &[
    "app_set_icon", "app_icon_preview", "clipboard_file_paths", "claude_pane_sessions", "claude_forget_panes",
    "claude_copy_session", "task_worktree_add", "task_worktree_remove", "task_worktree_merge", "task_worktree_pr",
    "task_integrate_prepare", "task_integrate_land", "pty_spawn", "pty_write", "pty_resize", "pty_kill", "pty_foreground",
    "recent_list", "recent_touch", "recent_pin", "recent_remove", "profiles_list", "profile_save", "profile_delete",
    "setting_get", "setting_set", "home_dir", "claude_auth_status", "claude_auth_logout", "account_prepare_dir",
    "security_audit", "security_fix_permissions", "security_keychain_acl", "themes_scan", "theme_load", "icon_theme_load",
    "theme_asset", "config_init", "config_read", "config_write", "fs_create_project_dir", "net_check", "tasks_init",
    "task_move", "task_delete", "tasks_save_settings", "tasks_install_skill", "tasks_refresh_skill", "tasks_set_queue",
    "task_bulk", "background_apply", "background_status", "background_check_shortcut", "quick_toggle", "tray_refresh",
    "quick_projects", "quick_hide", "quick_open", "quick_start_drag", "quick_reset_position", "browser_info",
    "browser_create", "browser_set_bounds", "browser_navigate", "browser_action", "browser_url", "browser_close",
    "browser_clear_data", "chrome_status", "chrome_launch", "chrome_tabs", "chrome_open", "chrome_activate",
    "chrome_close", "chrome_link_native_hosts", "browser_import_sources", "browser_import", "remote_apply",
    "remote_status", "remote_pair_start", "remote_pair_cancel", "remote_pair_pending", "remote_pair_confirm",
    "remote_pair_reject", "remote_devices", "remote_revoke", "remote_disconnect_all", "keepawake_set",
    // This client's own commands.
    "remote_call", "remote_hosts", "remote_host_pair", "remote_host_pair_cancel", "remote_host_connect",
    "remote_host_disconnect", "remote_host_forget", "remote_host_projects", "remote_pane_list", "remote_pane_attach",
    "remote_pane_detach", "remote_pane_control", "remote_pane_write", "remote_pane_resize",
];

pub fn route(cmd: &str) -> Route {
    if matches!(cmd, "fs_watch" | "fs_unwatch") {
        Route::Noop
    } else if super::is_remote_command(cmd) {
        Route::Host
    } else {
        Route::Local
    }
}

// ───────────────────────────── virtual paths ─────────────────────────────

pub fn remote_path(host: &str, path: &str) -> String {
    format!("{SCHEME}{host}{path}")
}

/// `tcon-remote://abc/Users/me/p` → `("abc", "/Users/me/p")`.
pub fn split_remote(p: &str) -> Option<(&str, &str)> {
    let rest = p.strip_prefix(SCHEME)?;
    let i = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(i);
    (!host.is_empty()).then_some((host, if path.is_empty() { "/" } else { path }))
}

/// Replace every virtual path in `args` by the host's own path. Returns the host id (all paths of
/// one call must name the same host).
pub fn strip_args(args: &mut Value) -> Result<Option<String>, String> {
    fn walk(v: &mut Value, host: &mut Option<String>) -> Result<(), String> {
        match v {
            Value::String(s) => {
                if let Some((h, path)) = split_remote(s).map(|(h, p)| (h.to_string(), p.to_string())) {
                    match host {
                        Some(x) if *x != h => return Err("a call cannot mix two hosts".into()),
                        _ => *host = Some(h),
                    }
                    *s = path;
                }
            }
            Value::Array(a) => a.iter_mut().try_for_each(|x| walk(x, host))?,
            Value::Object(o) => o.values_mut().try_for_each(|x| walk(x, host))?,
            _ => {}
        }
        Ok(())
    }
    let mut host = None;
    walk(args, &mut host)?;
    Ok(host)
}

/// Prefix the host's absolute paths in a reply or an event, so they are virtual paths here.
pub fn prefix_paths(v: &mut Value, host: &str) {
    fn fix(s: &mut Value, host: &str) {
        match s {
            Value::String(p) if p.starts_with('/') => *p = remote_path(host, p),
            Value::Array(a) => a.iter_mut().for_each(|x| fix(x, host)),
            _ => {}
        }
    }
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if PATH_KEYS.contains(&k.as_str()) {
                    fix(x, host);
                } else {
                    prefix_paths(x, host);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| prefix_paths(x, host)),
        _ => {}
    }
}

/// `100.64.0.2:7878`, `ws://host:7878`, `ws://host:7878/ws` → `ws://host:7878/ws`.
pub fn normalize_url(input: &str) -> Result<String, String> {
    let t = input.trim();
    if t.starts_with("wss://") || t.starts_with("https://") {
        return Err("TLS connections are not supported yet: use a Tailscale or LAN address (ws://)".into());
    }
    let rest = t.strip_prefix("ws://").or_else(|| t.strip_prefix("http://")).unwrap_or(t);
    let (authority, path) = rest.split_once('/').map(|(a, p)| (a, format!("/{p}"))).unwrap_or((rest, String::new()));
    if authority.is_empty() || authority.contains(char::is_whitespace) || authority.contains('@') {
        return Err("enter the host's address, like 100.64.0.2:7878".into());
    }
    let path = if path.is_empty() || path == "/" { "/ws".to_string() } else { path };
    Ok(format!("ws://{authority}{path}"))
}

// ───────────────────────────── stored hosts ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRecord {
    pub id: String,
    pub name: String,
    pub url: String,
    /// Host public key (base64url), pinned at pairing.
    pub host_public: String,
    /// This device's private key for that host. Never leaves Rust.
    pub device_secret: String,
    pub counter: u64,
    #[serde(default)]
    pub scope: Option<Scope>,
    /// Connect automatically (off after "Disconnect").
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

pub struct HostStore {
    path: PathBuf,
    hosts: Mutex<Vec<HostRecord>>,
}

impl HostStore {
    pub fn load(path: PathBuf) -> Self {
        let hosts = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { path, hosts: Mutex::new(hosts) }
    }

    pub fn list(&self) -> Vec<HostRecord> {
        self.hosts.lock().clone()
    }

    pub fn get(&self, id: &str) -> Option<HostRecord> {
        self.hosts.lock().iter().find(|h| h.id == id).cloned()
    }

    pub fn put(&self, rec: HostRecord) -> Result<(), String> {
        let mut v = self.hosts.lock();
        match v.iter_mut().find(|h| h.id == rec.id) {
            Some(h) => *h = rec,
            None => v.push(rec),
        }
        Self::write(&self.path, &v)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut v = self.hosts.lock();
        v.retain(|h| h.id != id);
        Self::write(&self.path, &v)
    }

    fn write(path: &PathBuf, v: &[HostRecord]) -> Result<(), String> {
        use std::io::Write;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("json.tmp");
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
        o.open(&tmp).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }
}

// ───────────────────────────── one connection ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    Connecting,
    Online,
    Reconnecting,
    /// The host refused this device (revoked, expired, unknown): stop trying.
    Denied,
    Offline,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkStatus {
    pub state: LinkState,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;
/// Terminal bytes from the host: (host id, pane id, bytes).
pub type PaneSink = Arc<dyn Fn(&str, &str, Vec<u8>) + Send + Sync>;

enum End {
    Closed,
    Denied(String),
}

pub struct HostLink {
    id: String,
    url: String,
    host_public: [u8; 32],
    rec: Mutex<HostRecord>,
    key: Mutex<DeviceKey>,
    store: Arc<HostStore>,
    status: Mutex<LinkStatus>,
    tx: Mutex<Option<mpsc::Sender<Message>>>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    next_id: AtomicU64,
    /// Terminals to re-attach after a reconnect.
    attached: Mutex<Vec<String>>,
    reached_online: AtomicBool,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    emit: Emit,
    sink: PaneSink,
}

impl HostLink {
    fn new(rec: HostRecord, store: Arc<HostStore>, emit: Emit, sink: PaneSink) -> Result<Arc<Self>, String> {
        let host_public: [u8; 32] = B64.decode(&rec.host_public).ok().and_then(|v| v.try_into().ok()).ok_or("stored host key is damaged")?;
        let mut key = DeviceKey::from_secret(&rec.device_secret, rec.counter).map_err(|e| e.to_string())?;
        // Continue above anything the host has seen, even if the last save was a while ago.
        key.raise_counter((rec.counter + COUNTER_GAP).max(now() as u64 * 1000));
        Ok(Arc::new(Self {
            id: rec.id.clone(),
            url: rec.url.clone(),
            host_public,
            key: Mutex::new(key),
            rec: Mutex::new(rec),
            store,
            status: Mutex::new(LinkStatus { state: LinkState::Offline, latency_ms: None, error: None }),
            tx: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            attached: Mutex::new(Vec::new()),
            reached_online: AtomicBool::new(false),
            task: Mutex::new(None),
            emit,
            sink,
        }))
    }

    pub fn status(&self) -> LinkStatus {
        self.status.lock().clone()
    }

    pub fn record(&self) -> HostRecord {
        self.rec.lock().clone()
    }

    fn set_status(&self, state: LinkState, error: Option<String>) {
        let mut s = self.status.lock();
        if s.state == state && s.error == error {
            return;
        }
        s.state = state;
        s.error = error;
        if state != LinkState::Online {
            s.latency_ms = None;
        }
        drop(s);
        (self.emit)("remote-hosts-changed", json!({"hostId": self.id}));
    }

    fn set_latency(&self, ms: u64) {
        self.status.lock().latency_ms = Some(ms);
        (self.emit)("remote-hosts-changed", json!({"hostId": self.id}));
    }

    fn persist(&self) {
        let mut rec = self.rec.lock();
        rec.counter = self.key.lock().counter();
        let _ = self.store.put(rec.clone());
    }

    /// Start (or restart) the connection loop.
    pub fn start(self: &Arc<Self>) {
        self.stop_task();
        self.rec.lock().enabled = true;
        self.persist();
        self.set_status(LinkState::Connecting, None);
        let me = self.clone();
        *self.task.lock() = Some(tokio::spawn(async move { me.run().await }));
    }

    /// Stop for good (until `start`): "Disconnect".
    pub fn stop(&self, remember: bool) {
        self.stop_task();
        self.fail_pending("disconnected");
        *self.tx.lock() = None;
        if remember {
            self.rec.lock().enabled = false;
            self.persist();
        }
        self.set_status(LinkState::Offline, None);
    }

    fn stop_task(&self) {
        if let Some(t) = self.task.lock().take() {
            t.abort();
        }
    }

    fn fail_pending(&self, why: &str) {
        for (_, tx) in self.pending.lock().drain() {
            let _ = tx.send(Err(why.to_string()));
        }
    }

    async fn run(self: Arc<Self>) {
        let mut backoff = 1u64;
        loop {
            let ended = self.session().await;
            *self.tx.lock() = None;
            self.fail_pending("connection to the host was lost");
            if self.reached_online.swap(false, Ordering::Relaxed) {
                backoff = 1;
            }
            match ended {
                Ok(End::Denied(why)) => {
                    self.set_status(LinkState::Denied, Some(why));
                    return;
                }
                Ok(End::Closed) => self.set_status(LinkState::Reconnecting, Some("connection closed".into())),
                Err(e) => self.set_status(LinkState::Reconnecting, Some(e)),
            }
            tokio::time::sleep(Duration::from_secs(backoff)).await;
            backoff = (backoff * 2).min(MAX_BACKOFF_SECS);
        }
    }

    async fn session(self: &Arc<Self>) -> Result<End, String> {
        let (ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(self.url.as_str()))
            .await
            .map_err(|_| "the host did not answer".to_string())?
            .map_err(|e| format!("cannot reach the host: {e}"))?;
        let (mut sink, mut stream) = ws.split();
        let (tx, mut rx) = mpsc::channel::<Message>(256);
        *self.tx.lock() = Some(tx);
        let (denied_tx, mut denied_rx) = mpsc::channel::<String>(1);

        // Verify the device right away (host.info), then bring the terminals back.
        let me = self.clone();
        let verify = tokio::spawn(async move {
            match me.call("host.info", json!({})).await {
                Ok(info) => {
                    if let Some(s) = info.get("scope").and_then(|s| serde_json::from_value::<Scope>(s.clone()).ok()) {
                        let mut rec = me.rec.lock();
                        rec.scope = Some(s);
                    }
                    me.persist();
                    me.reached_online.store(true, Ordering::Relaxed);
                    me.set_status(LinkState::Online, None);
                    let panes = me.attached.lock().clone();
                    for p in panes {
                        (me.emit)("remote-pane-reset", json!({"hostId": me.id, "pane": p}));
                        let _ = me.call("pane.attach", json!({"pane": p})).await;
                    }
                }
                Err(e) if e.starts_with("unauthorized") => {
                    let _ = denied_tx.send(e).await;
                }
                Err(_) => {}
            }
        });

        let mut ping = tokio::time::interval(PING_EVERY);
        let mut ping_sent: Option<Instant> = None;
        let result = loop {
            tokio::select! {
                Some(m) = rx.recv() => {
                    if sink.send(m).await.is_err() { break Ok(End::Closed) }
                }
                m = stream.next() => match m {
                    Some(Ok(Message::Text(t))) => self.on_text(t.as_str()),
                    Some(Ok(Message::Binary(b))) => self.on_binary(&b),
                    Some(Ok(Message::Pong(_))) => {
                        if let Some(t) = ping_sent.take() { self.set_latency(t.elapsed().as_millis() as u64) }
                    }
                    Some(Ok(Message::Close(_))) | None => break Ok(End::Closed),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => break Err(format!("connection error: {e}")),
                },
                _ = ping.tick() => {
                    ping_sent = Some(Instant::now());
                    if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break Ok(End::Closed) }
                }
                Some(why) = denied_rx.recv() => break Ok(End::Denied(why)),
            }
        };
        verify.abort();
        let _ = sink.close().await;
        result
    }

    fn on_text(&self, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        if let Some(id) = v.get("id").and_then(Value::as_u64) {
            let r = match v.get("err").and_then(Value::as_str) {
                Some(e) => Err(e.to_string()),
                None => Ok(v.get("ok").cloned().unwrap_or(Value::Null)),
            };
            if let Some(tx) = self.pending.lock().remove(&id) {
                let _ = tx.send(r);
            }
        } else if let Some(name) = v.get("event").and_then(Value::as_str) {
            let mut payload = v.get("payload").cloned().unwrap_or(Value::Null);
            if name == "fs-changed" {
                // Same event the local watcher emits, for the virtual folder.
                prefix_paths(&mut payload, &self.id);
                (self.emit)("fs-changed", payload);
            } else if name.starts_with("pane-") {
                (self.emit)("remote-pane-event", json!({"hostId": self.id, "event": name, "payload": payload}));
            }
        }
    }

    fn on_binary(&self, b: &[u8]) {
        let Some((&n, rest)) = b.split_first() else { return };
        let n = n as usize;
        if rest.len() < n {
            return;
        }
        if let Ok(pane) = std::str::from_utf8(&rest[..n]) {
            (self.sink)(&self.id, pane, rest[n..].to_vec());
        }
    }

    /// Signed request to the host, answered or failed within [`CALL_TIMEOUT`].
    pub async fn call(&self, cmd: &str, args: Value) -> Result<Value, String> {
        let tx = self.tx.lock().clone().ok_or("not connected to the host (reconnecting…)")?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({"id": id, "cmd": cmd, "args": args}).to_string();
        if body.len() > MAX_MESSAGE_BYTES - 1024 {
            return Err("too large to send to the host in one message".into());
        }
        let (req, counter) = {
            let mut k = self.key.lock();
            let r = k.sign_request(&self.host_public, body.as_bytes(), now());
            (r, k.counter())
        };
        if counter % SAVE_EVERY == 0 {
            self.persist();
        }
        let env = json!({"device": req.device_id, "counter": req.counter, "ts": req.timestamp, "sig": req.signature, "body": body});
        let (done_tx, done_rx) = oneshot::channel();
        self.pending.lock().insert(id, done_tx);
        if tx.send(Message::text(env.to_string())).await.is_err() {
            self.pending.lock().remove(&id);
            return Err("not connected to the host (reconnecting…)".into());
        }
        match tokio::time::timeout(CALL_TIMEOUT, done_rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("connection to the host was lost".into()),
            Err(_) => {
                self.pending.lock().remove(&id);
                Err("the host did not answer in time".into())
            }
        }
    }

    fn remember_pane(&self, pane: &str, attached: bool) {
        let mut v = self.attached.lock();
        v.retain(|p| p != pane);
        if attached {
            v.push(pane.to_string());
        }
    }
}

// ───────────────────────────── the hub ─────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub fingerprint: String,
    pub scope: Option<Scope>,
    pub enabled: bool,
    #[serde(flatten)]
    pub status: LinkStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairStarted {
    /// Shown here; typed on the host to grant `terminal` access.
    pub code: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairProgress {
    pub name: String,
    pub url: String,
    pub code: String,
    /// `waiting` | `approved` | `rejected` | `error`
    pub state: &'static str,
    pub error: Option<String>,
    pub host_id: Option<String>,
}

pub struct ClientHub {
    store: Arc<HostStore>,
    links: Mutex<HashMap<String, Arc<HostLink>>>,
    pairing: Mutex<Option<PairProgress>>,
    pair_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    emit: Emit,
    sink: PaneSink,
}

impl ClientHub {
    pub fn new(path: PathBuf, emit: Emit, sink: PaneSink) -> Arc<Self> {
        Arc::new(Self {
            store: Arc::new(HostStore::load(path)),
            links: Mutex::new(HashMap::new()),
            pairing: Mutex::new(None),
            pair_task: Mutex::new(None),
            emit,
            sink,
        })
    }

    /// The link for a stored host, created on first use. Enabled hosts connect automatically.
    fn link(self: &Arc<Self>, id: &str) -> Result<Arc<HostLink>, String> {
        if let Some(l) = self.links.lock().get(id) {
            return Ok(l.clone());
        }
        let rec = self.store.get(id).ok_or("this host is not paired (any more)")?;
        let enabled = rec.enabled;
        let link = HostLink::new(rec, self.store.clone(), self.emit.clone(), self.sink.clone())?;
        self.links.lock().insert(id.to_string(), link.clone());
        if enabled {
            link.start();
        }
        Ok(link)
    }

    pub fn hosts(self: &Arc<Self>) -> Vec<HostInfo> {
        self.store
            .list()
            .into_iter()
            .filter_map(|r| {
                let link = self.link(&r.id).ok()?;
                let rec = link.record();
                let fingerprint = B64.decode(&rec.host_public).ok().and_then(|v| <[u8; 32]>::try_from(v).ok()).map(|p| device_id(&p)).unwrap_or_default();
                Some(HostInfo { id: rec.id, name: rec.name, url: rec.url, fingerprint, scope: rec.scope, enabled: rec.enabled, status: link.status() })
            })
            .collect()
    }

    pub fn pairing(&self) -> Option<PairProgress> {
        self.pairing.lock().clone()
    }

    pub fn connect(self: &Arc<Self>, id: &str) -> Result<(), String> {
        self.link(id)?.start();
        Ok(())
    }

    pub fn disconnect(self: &Arc<Self>, id: &str) -> Result<(), String> {
        self.link(id)?.stop(true);
        Ok(())
    }

    /// Remove the host and this device's key. (The host keeps listing the device until revoked there.)
    pub fn forget(self: &Arc<Self>, id: &str) -> Result<(), String> {
        if let Some(l) = self.links.lock().remove(id) {
            l.stop(false);
        }
        self.store.remove(id)?;
        (self.emit)("remote-hosts-changed", json!({"hostId": id}));
        Ok(())
    }

    /// Run a command on the host named by the virtual paths in `args`.
    pub async fn call(self: &Arc<Self>, cmd: &str, mut args: Value) -> Result<Value, String> {
        let route = route(cmd);
        let host = strip_args(&mut args)?.ok_or("this call names no remote folder")?;
        match route {
            Route::Noop => {
                // Restoring a remote project reaches here first: this is what brings the connection up.
                let _ = self.link(&host);
                return Ok(Value::Null);
            }
            Route::Local => return Err(format!("{cmd} is not available on a remote host yet")),
            Route::Host => {}
        }
        let mut out = self.link(&host)?.call(cmd, args).await?;
        prefix_paths(&mut out, &host);
        Ok(out)
    }

    /// Host-level calls without a folder: `host.info`, `projects.list`, `pane.*`.
    pub async fn host_call(self: &Arc<Self>, host: &str, cmd: &str, args: Value) -> Result<Value, String> {
        if !(cmd == "host.info" || cmd == "projects.list" || cmd.starts_with("pane.")) {
            return Err(format!("unknown host command {cmd}"));
        }
        let link = self.link(host)?;
        let r = link.call(cmd, args.clone()).await?;
        match cmd {
            "pane.attach" => link.remember_pane(args.get("pane").and_then(Value::as_str).unwrap_or(""), true),
            "pane.detach" => link.remember_pane(args.get("pane").and_then(Value::as_str).unwrap_or(""), false),
            _ => {}
        }
        Ok(r)
    }

    /// Folders the host shares, as virtual paths.
    pub async fn projects(self: &Arc<Self>, host: &str) -> Result<Vec<String>, String> {
        let v = self.host_call(host, "projects.list", json!({})).await?;
        let roots: Vec<String> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        Ok(roots.into_iter().map(|p| remote_path(host, &p)).collect())
    }

    // ───────── pairing ─────────

    pub fn cancel_pairing(&self) {
        if let Some(t) = self.pair_task.lock().take() {
            t.abort();
        }
        *self.pairing.lock() = None;
        (self.emit)("remote-hosts-changed", json!({}));
    }

    /// Pair with a host: `link` is what the host shows (`tcon-pair:v1:…`), `address` where to reach it.
    /// Returns once the host shows the approval dialog; approval completes in the background
    /// ([`pairing`] reports it, `remote-hosts-changed` is emitted).
    pub async fn pair(self: &Arc<Self>, link: &str, address: &str, name: &str) -> Result<PairStarted, String> {
        let url = normalize_url(address)?;
        let offer = PairingOffer::from_link(link.trim(), 0).map_err(|_| "that is not a tCon pairing link".to_string())?;
        let host_pub: [u8; 32] = B64.decode(&offer.host_public).ok().and_then(|v| v.try_into().ok()).ok_or("damaged pairing link")?;
        let key = DeviceKey::generate();
        let device_name = {
            let n = name.trim();
            if n.is_empty() { "tCon desktop".to_string() } else { n.chars().take(40).collect() }
        };
        let req = key.pair_request(&offer, &device_name).map_err(|e| e.to_string())?;
        let (mut ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(url.as_str()))
            .await
            .map_err(|_| "the host did not answer".to_string())?
            .map_err(|e| format!("cannot reach the host: {e}"))?;
        ws.send(Message::text(json!({"pair": req}).to_string())).await.map_err(|e| e.to_string())?;

        // First answer: pending (with the code) or an error.
        let first = read_pairing(&mut ws, CONNECT_TIMEOUT).await?;
        let code = match first.get("pairing").and_then(Value::as_str) {
            Some("pending") => first.get("code").and_then(Value::as_str).unwrap_or("").to_string(),
            _ => return Err(first.get("err").and_then(Value::as_str).unwrap_or("the host refused the pairing").to_string()),
        };
        let fingerprint = device_id(&host_pub);
        // The host must be the one in the link.
        if first.get("hostFingerprint").and_then(Value::as_str).is_some_and(|f| f != fingerprint) {
            return Err("this host's identity does not match the pairing link".into());
        }
        let id = fingerprint[..12].to_string();
        let progress = PairProgress { name: device_name.clone(), url: url.clone(), code: code.clone(), state: "waiting", error: None, host_id: None };
        *self.pairing.lock() = Some(progress.clone());
        (self.emit)("remote-hosts-changed", json!({}));

        let hub = self.clone();
        let host_name = if name.trim().is_empty() { url.trim_start_matches("ws://").trim_end_matches("/ws").to_string() } else { device_name };
        let task = tokio::spawn(async move {
            let outcome = read_pairing(&mut ws, Duration::from_secs(super::auth::PENDING_TTL_SECS as u64 + 10)).await;
            let mut p = progress;
            match outcome {
                Ok(v) if v.get("pairing").and_then(Value::as_str) == Some("approved") => {
                    let scope = v.get("scope").and_then(|s| serde_json::from_value::<Scope>(s.clone()).ok());
                    let rec = HostRecord {
                        id: id.clone(),
                        name: host_name,
                        url: p.url.clone(),
                        host_public: offer.host_public.clone(),
                        device_secret: key.secret_b64(),
                        counter: 0,
                        scope,
                        enabled: true,
                    };
                    match hub.store.put(rec) {
                        Ok(()) => {
                            hub.links.lock().remove(&id);
                            let _ = hub.connect(&id);
                            p.state = "approved";
                            p.host_id = Some(id);
                        }
                        Err(e) => {
                            p.state = "error";
                            p.error = Some(e);
                        }
                    }
                }
                Ok(v) if v.get("pairing").and_then(Value::as_str) == Some("rejected") => {
                    p.state = "rejected";
                    p.error = Some("the host declined this device".into());
                }
                Ok(_) => {
                    p.state = "error";
                    p.error = Some("unexpected answer from the host".into());
                }
                Err(e) => {
                    p.state = "error";
                    p.error = Some(e);
                }
            }
            *hub.pairing.lock() = Some(p);
            (hub.emit)("remote-hosts-changed", json!({}));
        });
        if let Some(old) = self.pair_task.lock().replace(task) {
            old.abort();
        }
        Ok(PairStarted { code, fingerprint })
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Next text message with a `pairing` field.
async fn read_pairing(ws: &mut Ws, wait: Duration) -> Result<Value, String> {
    let fut = async {
        while let Some(m) = ws.next().await {
            match m {
                Ok(Message::Text(t)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(t.as_str()) {
                        if v.get("pairing").is_some() {
                            return Ok(v);
                        }
                    }
                }
                Ok(Message::Close(_)) => break,
                Err(e) => return Err(format!("connection error: {e}")),
                _ => {}
            }
        }
        Err("the host closed the connection".to_string())
    };
    tokio::time::timeout(wait, fut).await.map_err(|_| "no answer from the host in time".to_string())?
}

// ───────────────────────────── Tauri commands ─────────────────────────────

use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, State};

/// Managed state: created at startup.
pub struct ClientState {
    pub hub: Arc<ClientHub>,
    /// Terminal channels by `(host id, pane id)`.
    panes: Arc<Mutex<HashMap<(String, String), Channel>>>,
}

impl ClientState {
    pub fn new(app: &AppHandle) -> Self {
        let panes: Arc<Mutex<HashMap<(String, String), Channel>>> = Arc::default();
        let emit_app = app.clone();
        let emit: Emit = Arc::new(move |event, payload| {
            let _ = emit_app.emit(event, payload);
        });
        let map = panes.clone();
        let sink: PaneSink = Arc::new(move |host, pane, data| {
            if let Some(ch) = map.lock().get(&(host.to_string(), pane.to_string())) {
                let _ = ch.send(InvokeResponseBody::Raw(data));
            }
        });
        let path = crate::themes::tcon_dir().join("remote").join("hosts.json");
        Self { hub: ClientHub::new(path, emit, sink), panes }
    }
}

/// Run a command on the host named by the remote folder in `args` (`src/transport.ts` calls this).
#[tauri::command]
pub async fn remote_call(state: State<'_, ClientState>, cmd: String, args: Value) -> Result<Value, String> {
    state.hub.call(&cmd, args).await
}

#[tauri::command]
pub fn remote_hosts(state: State<'_, ClientState>) -> Value {
    json!({"hosts": state.hub.hosts(), "pairing": state.hub.pairing()})
}

#[tauri::command]
pub async fn remote_host_pair(state: State<'_, ClientState>, link: String, address: String, name: String) -> Result<PairStarted, String> {
    state.hub.pair(&link, &address, &name).await
}

#[tauri::command]
pub fn remote_host_pair_cancel(state: State<'_, ClientState>) {
    state.hub.cancel_pairing();
}

#[tauri::command]
pub fn remote_host_connect(state: State<'_, ClientState>, id: String) -> Result<(), String> {
    state.hub.connect(&id)
}

#[tauri::command]
pub fn remote_host_disconnect(state: State<'_, ClientState>, id: String) -> Result<(), String> {
    state.hub.disconnect(&id)
}

#[tauri::command]
pub fn remote_host_forget(state: State<'_, ClientState>, id: String) -> Result<(), String> {
    state.hub.forget(&id)
}

/// Folders the host shares (virtual paths), for "Open remote project".
#[tauri::command]
pub async fn remote_host_projects(state: State<'_, ClientState>, id: String) -> Result<Vec<String>, String> {
    state.hub.projects(&id).await
}

/// The host's terminals (ids), to attach to.
#[tauri::command]
pub async fn remote_pane_list(state: State<'_, ClientState>, id: String) -> Result<Value, String> {
    state.hub.host_call(&id, "pane.list", json!({})).await
}

/// Attach to a host terminal: the host replays its buffer, then streams into `on_data`.
#[tauri::command]
pub async fn remote_pane_attach(state: State<'_, ClientState>, id: String, pane: String, on_data: Channel) -> Result<Value, String> {
    state.panes.lock().insert((id.clone(), pane.clone()), on_data);
    let r = state.hub.host_call(&id, "pane.attach", json!({"pane": pane})).await;
    if r.is_err() {
        state.panes.lock().remove(&(id, pane));
    }
    r
}

#[tauri::command]
pub async fn remote_pane_detach(state: State<'_, ClientState>, id: String, pane: String) -> Result<Value, String> {
    state.panes.lock().remove(&(id.clone(), pane.clone()));
    state.hub.host_call(&id, "pane.detach", json!({"pane": pane})).await
}

#[tauri::command]
pub async fn remote_pane_control(state: State<'_, ClientState>, id: String, pane: String, take: bool) -> Result<Value, String> {
    state.hub.host_call(&id, if take { "pane.control" } else { "pane.release" }, json!({"pane": pane})).await
}

#[tauri::command]
pub async fn remote_pane_write(state: State<'_, ClientState>, id: String, pane: String, data: String) -> Result<Value, String> {
    state.hub.host_call(&id, "pane.write", json!({"pane": pane, "data": data})).await
}

#[tauri::command]
pub async fn remote_pane_resize(state: State<'_, ClientState>, id: String, pane: String, cols: u16, rows: u16) -> Result<Value, String> {
    state.hub.host_call(&id, "pane.resize", json!({"pane": pane, "cols": cols, "rows": rows})).await
}

/// App exit: close every connection.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<ClientState>() {
        for l in state.hub.links.lock().values() {
            l.stop_task();
        }
    }
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::commands::tests::registered;
    use crate::remote::server::{Assets, Bind, start};
    use crate::remote::session::tests::rig;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn every_command_is_routed() {
        let reg = registered();
        for c in &reg {
            let local = LOCAL_COMMANDS.contains(&c.as_str());
            let host = matches!(route(c), Route::Host | Route::Noop);
            assert!(local ^ host, "{c} must be classified exactly once: LOCAL_COMMANDS here, or REMOTE_COMMANDS (remote/commands.rs)");
        }
        for c in LOCAL_COMMANDS {
            assert!(reg.iter().any(|r| r == c), "stale LOCAL_COMMANDS entry {c}");
        }
        for c in super::super::commands::REMOTE_COMMANDS {
            assert_eq!(route(c), Route::Host, "{c}");
        }
        assert_eq!(route("fs_watch"), Route::Noop);
        assert_eq!(route("pty_spawn"), Route::Local);
    }

    #[test]
    fn virtual_paths_round_trip() {
        assert_eq!(split_remote("tcon-remote://ab12/Users/me/p"), Some(("ab12", "/Users/me/p")));
        assert_eq!(split_remote("tcon-remote://ab12"), Some(("ab12", "/")));
        assert_eq!(split_remote("/Users/me"), None);
        assert_eq!(split_remote("tcon-remote:///x"), None);

        let mut args = json!({"path": "tcon-remote://h1/a/b", "opts": {"x": ["tcon-remote://h1/c", "plain"]}, "n": 3});
        assert_eq!(strip_args(&mut args).unwrap().as_deref(), Some("h1"));
        assert_eq!(args, json!({"path": "/a/b", "opts": {"x": ["/c", "plain"]}, "n": 3}));
        let mut mixed = json!({"a": "tcon-remote://h1/x", "b": "tcon-remote://h2/y"});
        assert!(strip_args(&mut mixed).is_err());
        let mut local = json!({"path": "/local"});
        assert_eq!(strip_args(&mut local).unwrap(), None);

        let mut reply = json!([{"name": "f", "path": "/a/b/f", "isDir": false}, {"root": "/a/b", "files": [{"path": "src/x.rs"}], "paths": ["/a/b/y"], "note": "/not/a/path"}]);
        prefix_paths(&mut reply, "h1");
        assert_eq!(reply[0]["path"], "tcon-remote://h1/a/b/f");
        assert_eq!(reply[1]["root"], "tcon-remote://h1/a/b");
        assert_eq!(reply[1]["files"][0]["path"], "src/x.rs", "relative paths stay");
        assert_eq!(reply[1]["paths"][0], "tcon-remote://h1/a/b/y");
        assert_eq!(reply[1]["note"], "/not/a/path", "only path-like keys are rewritten");
    }

    #[test]
    fn addresses_are_normalized() {
        assert_eq!(normalize_url("100.64.0.2:7878").unwrap(), "ws://100.64.0.2:7878/ws");
        assert_eq!(normalize_url(" ws://mac.ts.net:7878 ").unwrap(), "ws://mac.ts.net:7878/ws");
        assert_eq!(normalize_url("ws://h:1/ws").unwrap(), "ws://h:1/ws");
        assert!(normalize_url("wss://h").unwrap_err().contains("TLS"));
        assert!(normalize_url("").is_err());
        assert!(normalize_url("user@host").is_err());
    }

    #[test]
    fn host_store_keeps_keys_private_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("tcon-hosts-{}", uuid::Uuid::new_v4()));
        let path = dir.join("hosts.json");
        let store = HostStore::load(path.clone());
        let key = DeviceKey::generate();
        let rec = HostRecord { id: "h1".into(), name: "Mac".into(), url: "ws://x:1/ws".into(), host_public: "p".into(), device_secret: key.secret_b64(), counter: 5, scope: Some(Scope::View), enabled: true };
        store.put(rec).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let again = HostStore::load(path);
        assert_eq!(again.get("h1").unwrap().counter, 5);
        again.remove("h1").unwrap();
        assert!(again.get("h1").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn assets() -> Assets {
        Arc::new(|_: &str| None)
    }

    async fn until<F: Fn() -> bool>(what: &str, f: F) {
        for _ in 0..200 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("timed out waiting for {what}");
    }

    /// A real host on a real socket, a real client: pair, list projects, read and write a file,
    /// get paths back as virtual paths, be refused outside the shared folder, and be cut off on revoke.
    #[tokio::test]
    async fn client_talks_to_a_host_end_to_end() {
        let r = rig();
        let run = start(r.host.clone(), Bind::Loopback, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, assets()).await.unwrap();
        let dir = std::env::temp_dir().join(format!("tcon-client-{}", uuid::Uuid::new_v4()));
        // The rig shares its own temp folder as the project.
        let proj = r.dir.clone();
        std::fs::write(proj.join("a.txt"), "hello").unwrap();
        let proj_s = proj.to_string_lossy().into_owned();

        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let ev = events.clone();
        let emit: Emit = Arc::new(move |e, _| ev.lock().push(e.to_string()));
        let sink: PaneSink = Arc::new(|_, _, _| {});
        let hub = ClientHub::new(dir.join("hosts.json"), emit, sink);

        // Pair: the host user approves the pending device (here with the terminal scope).
        let offer = r.host.start_pairing().unwrap();
        let started = hub.pair(&offer.to_link(), &run.addr.to_string(), "Test laptop").await.unwrap();
        assert!(!started.code.is_empty());
        let pending = r.host.pending_pairings();
        assert_eq!(pending.len(), 1);
        r.host.confirm_pairing(&pending[0].id, Scope::Terminal, Some(&started.code), None, false).unwrap();
        until("pairing", || hub.pairing().is_some_and(|p| p.state == "approved")).await;
        let id = hub.pairing().unwrap().host_id.unwrap();
        until("online", || hub.hosts().iter().any(|h| h.id == id && h.status.state == LinkState::Online)).await;
        assert_eq!(hub.hosts()[0].scope, Some(Scope::Terminal));
        assert_eq!(hub.hosts()[0].name, "Test laptop");

        // Projects come back as virtual paths.
        let projects = hub.projects(&id).await.unwrap();
        assert!(projects.contains(&remote_path(&id, &proj_s)), "{projects:?}");

        // List, read, write through the routed call; replies carry virtual paths.
        let root = remote_path(&id, &proj_s);
        let listing = hub.call("fs_list_dir", json!({"path": root, "showHidden": false})).await.unwrap();
        let entry = listing.as_array().unwrap().iter().find(|e| e["name"] == "a.txt").expect("a.txt listed");
        assert!(entry["path"].as_str().unwrap().starts_with(&format!("tcon-remote://{id}/")), "{entry}");
        let file = entry["path"].as_str().unwrap().to_string();
        assert_eq!(hub.call("fs_read_text", json!({"path": file})).await.unwrap()["content"], "hello");
        hub.call("fs_write_text", json!({"path": file, "content": "changed"})).await.unwrap();
        assert_eq!(std::fs::read_to_string(proj.join("a.txt")).unwrap(), "changed");

        // Outside the shared folder, local-only commands and unknown commands are refused.
        let outside = remote_path(&id, &std::env::temp_dir().to_string_lossy());
        assert!(hub.call("fs_list_dir", json!({"path": outside, "showHidden": false})).await.unwrap_err().contains("not one of the projects"));
        assert!(hub.call("pty_spawn", json!({"path": root})).await.unwrap_err().contains("not available on a remote host"));
        assert!(hub.call("setting_get", json!({"path": root})).await.is_err());
        assert_eq!(hub.call("fs_watch", json!({"root": root})).await.unwrap(), Value::Null);
        assert!(hub.call("fs_list_dir", json!({"path": "/local"})).await.is_err(), "needs a remote folder");

        // The host revokes the device: the client reports it and stops retrying.
        r.host.revoke(&r.host.devices()[0].id).unwrap();
        let _ = hub.call("fs_list_dir", json!({"path": root, "showHidden": false})).await;
        until("denied", || hub.hosts()[0].status.state == LinkState::Denied).await;
        assert!(events.lock().iter().any(|e| e == "remote-hosts-changed"));

        // The key is stored for the next start, and forgetting removes it.
        assert!(HostStore::load(dir.join("hosts.json")).get(&id).is_some());
        hub.forget(&id).unwrap();
        assert!(hub.hosts().is_empty());
        assert!(HostStore::load(dir.join("hosts.json")).get(&id).is_none());
        run.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_wrong_link_or_an_unreachable_host_gives_a_clear_error() {
        let dir = std::env::temp_dir().join(format!("tcon-client-{}", uuid::Uuid::new_v4()));
        let hub = ClientHub::new(dir.join("hosts.json"), Arc::new(|_, _| {}), Arc::new(|_, _, _| {}));
        assert!(hub.pair("nonsense", "127.0.0.1:1", "x").await.unwrap_err().contains("pairing link"));
        let offer = super::super::auth::PairingOffer { host_public: B64.encode([7u8; 32]), secret: B64.encode([1u8; 32]), expires_at: 0 };
        assert!(hub.pair(&offer.to_link(), "127.0.0.1:1", "x").await.unwrap_err().contains("cannot reach"));
        assert!(hub.pair(&offer.to_link(), "wss://x", "x").await.unwrap_err().contains("TLS"));
    }

    #[tokio::test]
    async fn the_link_reconnects_after_the_host_goes_away() {
        let r = rig();
        let run = start(r.host.clone(), Bind::Loopback, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, assets()).await.unwrap();
        let addr = run.addr;
        let dir = std::env::temp_dir().join(format!("tcon-client-{}", uuid::Uuid::new_v4()));
        let hub = ClientHub::new(dir.join("hosts.json"), Arc::new(|_, _| {}), Arc::new(|_, _, _| {}));
        let offer = r.host.start_pairing().unwrap();
        let started = hub.pair(&offer.to_link(), &addr.to_string(), "Laptop").await.unwrap();
        let pending = r.host.pending_pairings();
        r.host.confirm_pairing(&pending[0].id, Scope::View, Some(&started.code), None, false).unwrap();
        until("online", || hub.hosts().first().is_some_and(|h| h.status.state == LinkState::Online)).await;
        run.stop();
        until("reconnecting", || hub.hosts()[0].status.state == LinkState::Reconnecting).await;
        // Calls fail with a readable message instead of hanging.
        let err = hub.host_call(&hub.hosts()[0].id, "projects.list", json!({})).await.unwrap_err();
        assert!(err.contains("reconnecting") || err.contains("lost"), "{err}");
        // Back on the same port: the link comes back by itself.
        let again = start(r.host.clone(), Bind::Loopback, IpAddr::V4(Ipv4Addr::LOCALHOST), addr.port(), assets()).await.unwrap();
        until("online again", || hub.hosts()[0].status.state == LinkState::Online).await;
        again.stop();
        let _ = std::fs::remove_dir_all(dir);
    }
}
