//! Remote workspace client (T-44): open a project that lives on another tCon.
//!
//! The other tCon runs host mode (T-42): `tcon-host` embedded in the desktop app, with an HTTP API
//! and an SSE event stream (`docs/host-api.md`). This module is its desktop client.
//!
//! The webview never opens a network connection (CSP). It keeps calling `invoke`; when a call's
//! arguments name a path like `tcon-remote://<hostId>/Users/me/project`, the desktop transport
//! (`src/transportTauri.ts`) sends it to [`remote_call`] instead, which runs it on the host with
//! this device's session and prefixes host paths in the reply again. The rest of the UI only ever
//! sees virtual paths.
//!
//! * [`HostStore`]: paired hosts and this device's key per host, `~/.tcon/remote/hosts.json` (0600).
//!   The key never reaches the webview.
//! * [`HostLink`]: one per host. Opens a session (signed with the device key, 12 h), runs calls,
//!   follows `GET /api/events` and re-emits board changes as local `fs-changed` events, measures
//!   latency, and reconnects with backoff. A revoked device stops retrying.
//! * [`route`]: for every registered command, whether it runs on the host, is a no-op for a
//!   remote folder, or stays on this machine. A test fails when a new command isn't classified.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use futures_util::StreamExt;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tcon_host::devices::{DeviceKey, PairingOffer, Scope, device_id};
use tcon_host::remote::{SESSION_BODY, SessionRequest};

/// Virtual path prefix of everything that lives on a host.
pub const SCHEME: &str = "tcon-remote://";
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The host sends a keep-alive every 15 s; nothing for this long means the link is dead.
const STREAM_IDLE: Duration = Duration::from_secs(45);
const PING_EVERY: Duration = Duration::from_secs(10);
const MAX_BACKOFF_SECS: u64 = 30;
/// How often a waiting pairing asks the host whether it was approved.
const APPROVAL_POLL: Duration = Duration::from_secs(2);

/// Result keys whose absolute string values are host paths (and so get the prefix back).
const PATH_KEYS: &[&str] = &["path", "root", "worktree", "paths"];
/// Argument keys never rewritten (file contents may contain anything).
const OPAQUE_KEYS: &[&str] = &["content"];

// ───────────────────────────── routing ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Runs on the host.
    Host,
    /// Nothing to do for a remote folder (the host watches it and pushes events).
    Noop,
    /// Stays on this machine: clipboard, dialogs, window, updater, settings, accounts, terminals, …
    Local,
}

/// Desktop commands that do nothing for a remote folder (they answer `null`).
const NOOP_COMMANDS: &[&str] = &["fs_watch", "fs_unwatch", "recent_touch"];
/// Desktop reads with nothing to show for a remote folder yet (they answer `[]`): plans and
/// agent worktrees live on the host, which doesn't serve them (yet).
const EMPTY_COMMANDS: &[&str] = &["plans_load", "task_worktree_list"];

/// Commands the host serves: tcon-host's board and agent API plus the desktop's read (and, with
/// the `terminal` scope, write) commands (`crate::remote`).
pub fn host_command(cmd: &str) -> bool {
    tcon_host::rpc::COMMANDS.iter().any(|(c, _)| *c == cmd) || super::is_remote_command(cmd)
}

pub fn route(cmd: &str) -> Route {
    if NOOP_COMMANDS.contains(&cmd) || EMPTY_COMMANDS.contains(&cmd) {
        Route::Noop
    } else if host_command(cmd) {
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
                if let Some((h, path)) =
                    split_remote(s).map(|(h, p)| (h.to_string(), p.to_string()))
                {
                    match host {
                        Some(x) if *x != h => return Err("a call can't mix two hosts".into()),
                        _ => *host = Some(h),
                    }
                    *s = path;
                }
            }
            Value::Array(a) => a.iter_mut().try_for_each(|x| walk(x, host))?,
            Value::Object(o) => o
                .iter_mut()
                .filter(|(k, _)| !OPAQUE_KEYS.contains(&k.as_str()))
                .try_for_each(|(_, x)| walk(x, host))?,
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

/// Blank the host's terminal ids (`paneId`) in a reply. They name panes on the host, not here:
/// left in, this desktop's agent runtime would take a running host agent for one whose terminal
/// closed. Devices can't patch `paneId` anyway (tcon-host's device patch rules).
pub fn hide_host_panes(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if k == "paneId" && x.is_string() {
                    *x = Value::String(String::new());
                } else {
                    hide_host_panes(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(hide_host_panes),
        _ => {}
    }
}

/// `100.64.0.2:7878`, `http://host:7878/` → `http://host:7878`. https works too (e.g. `tailscale serve`).
pub fn normalize_url(input: &str) -> Result<String, String> {
    let t = input.trim();
    let (scheme, rest) = if let Some(r) = t.strip_prefix("https://") {
        ("https", r)
    } else {
        ("http", t.strip_prefix("http://").unwrap_or(t))
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty()
        || authority.contains(char::is_whitespace)
        || authority.contains('@')
        || authority.contains(['?', '#'])
    {
        return Err("Enter the host's address, like 100.64.0.2:7878.".into());
    }
    Ok(format!("{scheme}://{authority}"))
}

/// Short id of a host in virtual paths: the start of its key fingerprint.
pub fn host_id(host_public: &[u8; 32]) -> String {
    device_id(host_public)[..12].to_string()
}

// ───────────────────────────── server-sent events ─────────────────────────────

/// Splits an SSE byte stream into `(event, data)` pairs. Comments (keep-alives) are dropped.
#[derive(Default)]
pub struct SseParser {
    buf: String,
}

impl SseParser {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<(String, String)> {
        self.buf
            .push_str(&String::from_utf8_lossy(chunk).replace("\r\n", "\n"));
        let mut out = Vec::new();
        while let Some(i) = self.buf.find("\n\n") {
            let block: String = self.buf.drain(..i + 2).collect();
            let mut event = String::from("message");
            let mut data: Vec<&str> = Vec::new();
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    event = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("data:") {
                    data.push(v.strip_prefix(' ').unwrap_or(v));
                }
            }
            if !data.is_empty() {
                out.push((event, data.join("\n")));
            }
        }
        out
    }
}

/// A host event as local events: board and agent changes become `fs-changed` for the board's
/// folder, which the board, file tree and git panel already listen to.
pub fn local_events(host: &str, name: &str, data: &Value) -> Vec<(&'static str, Value)> {
    match name {
        "board-changed" | "agent" => {
            let Some(root) = data.get("root").and_then(Value::as_str) else {
                return vec![];
            };
            let root = remote_path(host, root);
            vec![(
                "fs-changed",
                json!({ "root": root, "paths": [format!("{root}/.tcon")], "git": false }),
            )]
        }
        _ => vec![],
    }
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
    /// Last signed counter (strictly increasing on the host).
    pub counter: u64,
    #[serde(default)]
    pub scope: Option<Scope>,
    /// Waiting for the host user to approve the pairing.
    #[serde(default)]
    pub pending: bool,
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
        let hosts: Vec<HostRecord> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        // A pairing that was still waiting when the app quit has expired by now.
        let hosts = hosts.into_iter().filter(|h| !h.pending).collect();
        Self {
            path,
            hosts: Mutex::new(hosts),
        }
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

    pub fn update(&self, id: &str, f: impl FnOnce(&mut HostRecord)) -> Result<(), String> {
        let mut v = self.hosts.lock();
        if let Some(h) = v.iter_mut().find(|h| h.id == id) {
            f(h);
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
        let _ = std::fs::remove_file(&tmp);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
        o.open(&tmp)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }
}

// ───────────────────────────── one host ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    /// Waiting for the host user to approve this device.
    Pairing,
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

#[derive(Debug)]
enum Fail {
    /// The host doesn't accept this device (not approved yet, revoked, expired).
    Denied(String),
    /// Network trouble or a host error; worth retrying.
    Other(String),
}

impl Fail {
    fn text(self) -> String {
        match self {
            Fail::Denied(m) | Fail::Other(m) => m,
        }
    }
}

async fn error_text(res: reqwest::Response) -> String {
    let status = res.status();
    match res.json::<Value>().await {
        Ok(v) => v
            .get("error")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| status.to_string()),
        Err(_) => status.to_string(),
    }
}

fn net_error(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "the host didn't answer in time".into()
    } else if e.is_connect() {
        "can't reach the host".into()
    } else {
        format!("connection failed: {e}")
    }
}

pub struct HostLink {
    id: String,
    base: String,
    host_public: [u8; 32],
    key: Mutex<DeviceKey>,
    store: Arc<HostStore>,
    /// Session token; the async lock keeps two calls from opening two sessions.
    token: tokio::sync::Mutex<Option<String>>,
    status: Mutex<LinkStatus>,
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    emit: Emit,
    http: reqwest::Client,
    stream: reqwest::Client,
}

impl HostLink {
    fn new(rec: &HostRecord, hub: &ClientHub) -> Result<Arc<Self>, String> {
        let host_public: [u8; 32] = B64
            .decode(&rec.host_public)
            .ok()
            .and_then(|v| v.try_into().ok())
            .ok_or("stored host key is damaged")?;
        let key =
            DeviceKey::from_secret(&rec.device_secret, rec.counter).map_err(|e| e.to_string())?;
        Ok(Arc::new(Self {
            id: rec.id.clone(),
            base: rec.url.clone(),
            host_public,
            key: Mutex::new(key),
            store: hub.store.clone(),
            token: Default::default(),
            status: Mutex::new(LinkStatus {
                state: if rec.pending {
                    LinkState::Pairing
                } else {
                    LinkState::Offline
                },
                latency_ms: None,
                error: None,
            }),
            task: Mutex::new(None),
            emit: hub.emit.clone(),
            http: hub.http.clone(),
            stream: hub.stream.clone(),
        }))
    }

    pub fn status(&self) -> LinkStatus {
        self.status.lock().clone()
    }

    fn set(&self, state: LinkState, error: Option<String>) {
        {
            let mut s = self.status.lock();
            if s.state == state && s.error == error {
                return;
            }
            s.state = state;
            s.error = error;
            if state != LinkState::Online {
                s.latency_ms = None;
            }
        }
        (self.emit)("remote-hosts-changed", Value::Null);
    }

    /// Sign a session request; the counter is saved before it is sent.
    fn sign_session(&self) -> Result<SessionRequest, String> {
        let now = chrono::Utc::now().timestamp();
        let (signed, counter) = {
            let mut k = self.key.lock();
            let s = k.sign_request(&self.host_public, SESSION_BODY, now);
            (s, k.counter())
        };
        self.store.update(&self.id, |r| r.counter = counter)?;
        Ok(SessionRequest {
            device_id: signed.device_id,
            counter: signed.counter,
            timestamp: signed.timestamp,
            signature: signed.signature,
        })
    }

    /// A session token, opening a new session when there is none (or `renew`).
    async fn session(&self, renew: bool) -> Result<String, Fail> {
        let mut slot = self.token.lock().await;
        if let (Some(t), false) = (slot.as_ref(), renew) {
            return Ok(t.clone());
        }
        *slot = None;
        let req = self.sign_session().map_err(Fail::Other)?;
        let res = self
            .http
            .post(format!("{}/api/session", self.base))
            .json(&req)
            .send()
            .await
            .map_err(|e| Fail::Other(net_error(e)))?;
        let status = res.status().as_u16();
        if !res.status().is_success() {
            let msg = error_text(res).await;
            return Err(match status {
                // 403: not approved (yet); 401: revoked, expired, bad signature or clock;
                // 404: the host turned pairing off. None of these heal by retrying.
                401 | 403 | 404 => Fail::Denied(msg),
                _ => Fail::Other(msg),
            });
        }
        #[derive(Deserialize)]
        struct Grant {
            token: String,
            scope: Scope,
        }
        let g: Grant = res
            .json()
            .await
            .map_err(|e| Fail::Other(format!("bad session reply: {e}")))?;
        let _ = self.store.update(&self.id, |r| {
            r.scope = Some(g.scope);
            r.pending = false;
        });
        *slot = Some(g.token.clone());
        Ok(g.token)
    }

    async fn send(&self, cmd: &str, args: &Value, token: &str) -> Result<reqwest::Response, Fail> {
        self.http
            .post(format!("{}/api/rpc/{cmd}", self.base))
            .bearer_auth(token)
            .json(args)
            .send()
            .await
            .map_err(|e| Fail::Other(net_error(e)))
    }

    /// Run a host command with host paths; the reply keeps host paths.
    async fn call_raw(&self, cmd: &str, args: &Value) -> Result<Value, Fail> {
        let token = self.session(false).await?;
        let mut res = self.send(cmd, args, &token).await?;
        if res.status().as_u16() == 401 {
            // The session expired or the host restarted: sign in again once.
            let token = self.session(true).await?;
            res = self.send(cmd, args, &token).await?;
        }
        if !res.status().is_success() {
            return Err(Fail::Other(error_text(res).await));
        }
        res.json()
            .await
            .map_err(|e| Fail::Other(format!("bad reply: {e}")))
    }

    pub async fn call(&self, cmd: &str, args: &Value) -> Result<Value, String> {
        match self.call_raw(cmd, args).await {
            Ok(mut v) => {
                prefix_paths(&mut v, &self.id);
                hide_host_panes(&mut v);
                Ok(v)
            }
            Err(Fail::Denied(m)) => {
                self.set(LinkState::Denied, Some(m.clone()));
                Err(m)
            }
            Err(Fail::Other(m)) => Err(m),
        }
    }

    /// The host's projects as `{ name, root }` with virtual roots.
    pub async fn projects(&self) -> Result<Value, String> {
        let token = self.session(false).await.map_err(Fail::text)?;
        let res = self
            .http
            .get(format!("{}/api/projects", self.base))
            .bearer_auth(&token)
            .send()
            .await
            .map_err(net_error)?;
        if !res.status().is_success() {
            if res.status().as_u16() == 401 {
                *self.token.lock().await = None;
            }
            return Err(error_text(res).await);
        }
        let mut v: Value = res.json().await.map_err(|e| e.to_string())?;
        prefix_paths(&mut v, &self.id);
        Ok(v)
    }

    /// Start following the host (events, latency, reconnects) unless that already runs.
    pub fn ensure_running(self: &Arc<Self>) {
        let mut task = self.task.lock();
        if task.is_some() {
            return;
        }
        let me = self.clone();
        *task = Some(tauri::async_runtime::spawn(async move { me.run().await }));
    }

    pub fn stop(&self) {
        if let Some(t) = self.task.lock().take() {
            t.abort();
        }
        self.set(LinkState::Offline, None);
    }

    async fn run(self: Arc<Self>) {
        let mut attempt: u32 = 0;
        loop {
            let last_error = self.status().error;
            self.set(
                if attempt == 0 {
                    LinkState::Connecting
                } else {
                    LinkState::Reconnecting
                },
                last_error,
            );
            match self.follow().await {
                Err(Fail::Denied(m)) => {
                    self.set(LinkState::Denied, Some(m));
                    *self.task.lock() = None;
                    return;
                }
                Ok(()) => attempt = 0,
                Err(Fail::Other(m)) => {
                    // A link that was up starts its backoff again from the shortest delay.
                    if self.status().state == LinkState::Online {
                        attempt = 0;
                    }
                    self.set(LinkState::Reconnecting, Some(m));
                    attempt += 1;
                }
            }
            let secs = 1u64 << attempt.min(5);
            tokio::time::sleep(Duration::from_secs(secs.min(MAX_BACKOFF_SECS))).await;
        }
    }

    /// One connection of the event stream, until it drops. `Ok` = it was up for a while.
    async fn follow(&self) -> Result<(), Fail> {
        let mut renewed = false;
        let res = loop {
            let token = self.session(renewed).await?;
            let res = self
                .stream
                // The token is hex, so it needs no escaping.
                .get(format!("{}/api/events?token={token}", self.base))
                .send()
                .await
                .map_err(|e| Fail::Other(net_error(e)))?;
            match res.status().as_u16() {
                401 if !renewed => renewed = true,
                403 => return Err(Fail::Denied(error_text(res).await)),
                s if (200..300).contains(&s) => break res,
                _ => return Err(Fail::Other(error_text(res).await)),
            }
        };
        self.set(LinkState::Online, None);
        // Changes may have happened while the link was down: every open board reloads.
        if let Ok(Value::Array(list)) = self.projects().await {
            for p in list {
                if let Some(root) = p.get("root").and_then(Value::as_str) {
                    (self.emit)(
                        "fs-changed",
                        json!({ "root": root, "paths": [], "git": true }),
                    );
                }
            }
        }
        let mut body = res.bytes_stream();
        let mut parser = SseParser::default();
        let mut ping = tokio::time::interval(PING_EVERY);
        loop {
            tokio::select! {
                chunk = body.next() => match chunk {
                    Some(Ok(bytes)) => {
                        for (name, data) in parser.feed(&bytes) {
                            let data: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
                            for (ev, payload) in local_events(&self.id, &name, &data) {
                                (self.emit)(ev, payload);
                            }
                        }
                    }
                    Some(Err(e)) => return Err(Fail::Other(net_error(e))),
                    None => return Err(Fail::Other("the host closed the connection".into())),
                },
                _ = ping.tick() => {
                    // A host that went away doesn't always close the stream: the ping notices.
                    if let Err(e) = self.measure().await {
                        return Err(Fail::Other(e));
                    }
                }
            }
        }
    }

    /// Time a small request. Only an unreachable host is an error; a host error isn't.
    async fn measure(&self) -> Result<(), String> {
        let start = Instant::now();
        let res = self
            .http
            .get(format!("{}/api/projects", self.base))
            .bearer_auth(self.token.lock().await.clone().unwrap_or_default())
            .timeout(PING_EVERY)
            .send()
            .await
            .map_err(net_error)?;
        drop(res);
        self.status.lock().latency_ms = Some(start.elapsed().as_millis() as u64);
        (self.emit)("remote-hosts-changed", Value::Null);
        Ok(())
    }

    /// After pairing: ask until the host user approved (or rejected) this device.
    async fn wait_for_approval(self: Arc<Self>, until: i64) {
        loop {
            match self.session(true).await {
                Ok(_) => {
                    self.set(LinkState::Offline, None);
                    self.ensure_running();
                    return;
                }
                Err(Fail::Denied(_)) | Err(Fail::Other(_))
                    if chrono::Utc::now().timestamp() < until => {}
                Err(e) => {
                    let _ = self.store.remove(&self.id);
                    self.set(
                        LinkState::Denied,
                        Some(format!("Pairing wasn't approved in time ({})", e.text())),
                    );
                    return;
                }
            }
            tokio::time::sleep(APPROVAL_POLL).await;
        }
    }
}

// ───────────────────────────── all hosts ─────────────────────────────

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
    pub host_id: String,
    /// The host's key fingerprint: compare it with Settings → Remote on the host.
    pub host_fingerprint: String,
    /// This device as the host shows it in its "Pair …?" dialog.
    pub device_fingerprint: String,
    pub expires_at: i64,
}

pub struct ClientHub {
    store: Arc<HostStore>,
    links: Mutex<HashMap<String, Arc<HostLink>>>,
    emit: Emit,
    http: reqwest::Client,
    stream: reqwest::Client,
}

impl ClientHub {
    pub fn new(store: HostStore, emit: Emit) -> Self {
        // reqwest is built without a TLS crypto provider (like tauri-plugin-updater, which does
        // the same); whoever comes first installs ring, the other call is a no-op.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(CALL_TIMEOUT)
            .build()
            .expect("http client");
        let stream = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(STREAM_IDLE)
            .build()
            .expect("http client");
        Self {
            store: Arc::new(store),
            links: Default::default(),
            emit,
            http,
            stream,
        }
    }

    fn link(&self, id: &str) -> Result<Arc<HostLink>, String> {
        if let Some(l) = self.links.lock().get(id) {
            return Ok(l.clone());
        }
        let rec = self.store.get(id).ok_or(
            "This remote host isn't paired anymore. Pair it again in Settings → Remote hosts.",
        )?;
        let link = HostLink::new(&rec, self)?;
        self.links.lock().insert(id.to_string(), link.clone());
        Ok(link)
    }

    pub fn hosts(&self) -> Vec<HostInfo> {
        self.store
            .list()
            .into_iter()
            .map(|r| {
                let status =
                    self.links
                        .lock()
                        .get(&r.id)
                        .map(|l| l.status())
                        .unwrap_or(LinkStatus {
                            state: if r.pending {
                                LinkState::Pairing
                            } else {
                                LinkState::Offline
                            },
                            latency_ms: None,
                            error: None,
                        });
                let fingerprint = B64
                    .decode(&r.host_public)
                    .ok()
                    .and_then(|v| <[u8; 32]>::try_from(v).ok())
                    .map(|k| device_id(&k))
                    .unwrap_or_default();
                HostInfo {
                    id: r.id,
                    name: r.name,
                    url: r.url,
                    fingerprint,
                    scope: r.scope,
                    enabled: r.enabled,
                    status,
                }
            })
            .collect()
    }

    /// Answer a pairing link from the host (Settings → Remote → Create pairing link).
    pub async fn pair(&self, address: &str, link: &str, name: &str) -> Result<PairStarted, String> {
        let url = normalize_url(address)?;
        let offer = PairingOffer::from_link(link.trim(), 0)
            .map_err(|_| "That isn't a tCon pairing link (it starts with tcon-pair:v1:).")?;
        let host_public: [u8; 32] = B64
            .decode(&offer.host_public)
            .ok()
            .and_then(|v| v.try_into().ok())
            .ok_or("The pairing link is damaged.")?;
        let id = host_id(&host_public);
        let name = if name.trim().is_empty() {
            "tCon desktop"
        } else {
            name.trim()
        };
        let key = DeviceKey::generate();
        let req = key.pair_request(&offer, name).map_err(|e| e.to_string())?;
        let res = self
            .http
            .post(format!("{url}/api/pair"))
            .json(&req)
            .send()
            .await
            .map_err(net_error)?;
        if !res.status().is_success() {
            return Err(error_text(res).await);
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Pending {
            fingerprint: String,
            expires_at: i64,
        }
        let p: Pending = res.json().await.map_err(|e| e.to_string())?;
        // Re-pairing replaces the old record (and its link).
        self.forget(&id).ok();
        let host_name = url
            .split("://")
            .nth(1)
            .and_then(|a| a.rsplit_once(':').map(|(h, _)| h).or(Some(a)))
            .unwrap_or("host")
            .to_string();
        let rec = HostRecord {
            id: id.clone(),
            name: host_name,
            url,
            host_public: offer.host_public.clone(),
            device_secret: key.secret_b64(),
            counter: key.counter(),
            scope: None,
            pending: true,
            enabled: true,
        };
        self.store.put(rec)?;
        let link = self.link(&id)?;
        (self.emit)("remote-hosts-changed", Value::Null);
        tauri::async_runtime::spawn(link.wait_for_approval(p.expires_at + 5));
        Ok(PairStarted {
            host_id: id,
            host_fingerprint: device_id(&host_public),
            device_fingerprint: p.fingerprint,
            expires_at: p.expires_at,
        })
    }

    pub fn connect(&self, id: &str) -> Result<(), String> {
        self.store.update(id, |r| r.enabled = true)?;
        let link = self.link(id)?;
        if link.status().state == LinkState::Denied {
            // Try again from scratch (the user may have re-approved the device).
            link.stop();
        }
        link.ensure_running();
        Ok(())
    }

    pub fn disconnect(&self, id: &str) -> Result<(), String> {
        self.store.update(id, |r| r.enabled = false)?;
        if let Some(l) = self.links.lock().get(id) {
            l.stop();
        }
        (self.emit)("remote-hosts-changed", Value::Null);
        Ok(())
    }

    pub fn forget(&self, id: &str) -> Result<(), String> {
        if let Some(l) = self.links.lock().remove(id) {
            l.stop();
        }
        self.store.remove(id)?;
        (self.emit)("remote-hosts-changed", Value::Null);
        Ok(())
    }

    pub async fn projects(&self, id: &str) -> Result<Value, String> {
        let link = self.link(id)?;
        link.ensure_running();
        link.projects().await
    }

    /// Run a desktop command whose arguments name a remote folder.
    pub async fn call(&self, cmd: &str, mut args: Value) -> Result<Value, String> {
        let host = strip_args(&mut args)?.ok_or("no remote path in this call")?;
        let link = self.link(&host)?;
        match route(cmd) {
            Route::Noop => {
                if self.store.get(&host).is_some_and(|r| r.enabled) {
                    link.ensure_running();
                }
                Ok(if EMPTY_COMMANDS.contains(&cmd) {
                    json!([])
                } else {
                    Value::Null
                })
            }
            Route::Local => Err(format!(
                "{cmd} isn't available for projects on another tCon yet"
            )),
            Route::Host => {
                if self.store.get(&host).is_some_and(|r| r.enabled) {
                    link.ensure_running();
                }
                link.call(cmd, &args).await
            }
        }
    }

    pub fn shutdown(&self) {
        for l in self.links.lock().values() {
            if let Some(t) = l.task.lock().take() {
                t.abort();
            }
        }
    }
}

// ───────────────────────────── Tauri commands ─────────────────────────────

pub struct ClientState(pub ClientHub);

impl ClientState {
    pub fn new(app: tauri::AppHandle) -> Self {
        use tauri::Emitter;
        let path = crate::themes::tcon_dir().join("remote").join("hosts.json");
        let emit: Emit = Arc::new(move |ev, payload| {
            let _ = app.emit_to("main", ev, payload);
        });
        Self(ClientHub::new(HostStore::load(path), emit))
    }
}

type St<'a> = tauri::State<'a, ClientState>;

#[tauri::command]
pub async fn remote_call(state: St<'_>, cmd: String, args: Value) -> Result<Value, String> {
    state.0.call(&cmd, args).await
}

#[tauri::command]
pub fn remote_hosts(state: St<'_>) -> Vec<HostInfo> {
    state.0.hosts()
}

#[tauri::command]
pub async fn remote_host_pair(
    state: St<'_>,
    address: String,
    link: String,
    name: String,
) -> Result<PairStarted, String> {
    state.0.pair(&address, &link, &name).await
}

#[tauri::command]
pub fn remote_host_connect(state: St<'_>, id: String) -> Result<(), String> {
    state.0.connect(&id)
}

#[tauri::command]
pub fn remote_host_disconnect(state: St<'_>, id: String) -> Result<(), String> {
    state.0.disconnect(&id)
}

#[tauri::command]
pub fn remote_host_forget(state: St<'_>, id: String) -> Result<(), String> {
    state.0.forget(&id)
}

#[tauri::command]
pub async fn remote_host_projects(state: St<'_>, id: String) -> Result<Value, String> {
    state.0.projects(&id).await
}

#[cfg(test)]
mod tests;
