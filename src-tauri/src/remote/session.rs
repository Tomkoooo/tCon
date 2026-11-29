//! Host mode core: everything a connection does, without a socket.
//!
//! `server.rs` owns the listener and feeds text messages into [`Host::handle_text`]; replies and
//! pushes come out of the connection's [`Out`] queue. Keeping the socket out of here is what makes
//! the rules (signatures, scopes, replay, roots, terminal control) testable.
//!
//! Wire format, JSON text frames:
//! * device → host, signed: `{"device","counter","ts","sig","body"}` where `body` is the string
//!   `{"id":1,"cmd":"git_status","args":{…}}`. The signature covers the body's hash, the counter
//!   and the host key (see `auth::request_bytes`), so every message is authorized on its own.
//! * device → host, pairing (the only unsigned message): `{"pair": {device_public,name,proof,signature}}`.
//! * host → device: `{"id","ok":…}` / `{"id","err":"…"}` for requests, `{"event","payload"}` pushes,
//!   `{"pairing":"pending"|"approved"|"rejected",…}` for pairing.
//! * host → device, binary: `[pane id length: u8][pane id][terminal bytes]` ([`panes::frame`]).

use super::auth::{AuditLog, AuthError, Authenticator, Device, DeviceStore, HostIdentity, PairRequest, PairingManager, PairingOffer, PendingPairing, Scope};
use super::panes;
use crate::pty::PtyManager;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{broadcast, mpsc};

/// Largest accepted message (a request or a chunk of typed input).
pub const MAX_MESSAGE_BYTES: usize = 512 * 1024;
/// Failed authentications before the connection is dropped.
pub const MAX_AUTH_FAILURES: u32 = 5;
/// Events a device receives. Everything else the desktop emits stays on the desktop.
pub const FORWARDED_EVENTS: &[&str] = &["pane-status", "pane-cwd", "pane-exit", "fs-changed"];
/// Outgoing messages queued per connection before the producer waits (terminal output then lags).
pub const OUT_QUEUE: usize = 512;

/// What the socket writer sends.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Text(String),
    Binary(Vec<u8>),
    /// Close the connection (after the queued messages).
    Close,
}

#[derive(Deserialize)]
struct Envelope {
    device: String,
    counter: u64,
    ts: i64,
    sig: String,
    body: String,
}

#[derive(Deserialize)]
struct PairEnvelope {
    pair: PairRequest,
}

#[derive(Deserialize)]
struct Request {
    id: Value,
    cmd: String,
    #[serde(default)]
    args: Value,
}

/// Why a connection was told to go away.
#[derive(Clone, Debug, PartialEq)]
pub enum Kick {
    All,
    Device(String),
}

#[derive(Clone, Debug)]
pub enum PairOutcome {
    Approved { pending_id: String, device: Box<Device> },
    Rejected { pending_id: String },
}

/// One connection's state, owned by its socket task.
pub struct Conn {
    pub id: u64,
    pub out: mpsc::Sender<Out>,
    pub device: Option<Device>,
    pending_pairing: Option<String>,
    failures: u32,
    attached: HashMap<String, tokio::task::JoinHandle<()>>,
    events_task: Option<tokio::task::JoinHandle<()>>,
}

impl Conn {
    pub fn has_pending_pairing(&self) -> bool {
        self.pending_pairing.is_some()
    }
    pub fn new(id: u64, out: mpsc::Sender<Out>) -> Self {
        Self { id, out, device: None, pending_pairing: None, failures: 0, attached: HashMap::new(), events_task: None }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedDevice {
    pub conn: u64,
    pub device_id: String,
    pub name: String,
    pub scope: Scope,
    pub since: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PendingInfo {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub expires_at: i64,
}

impl From<&PendingPairing> for PendingInfo {
    fn from(p: &PendingPairing) -> Self {
        Self { id: p.id.clone(), name: p.name.clone(), fingerprint: p.device_fingerprint.clone(), expires_at: p.expires_at }
    }
}

pub type Notify = Arc<dyn Fn(&str, Value) + Send + Sync>;
pub type Roots = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

pub struct Host {
    identity: HostIdentity,
    store: Mutex<DeviceStore>,
    pairing: Mutex<PairingManager>,
    audit: AuditLog,
    pub pty: PtyManager,
    roots: Roots,
    notify: Notify,
    connected: Mutex<HashMap<u64, ConnectedDevice>>,
    controllers: Mutex<HashMap<String, u64>>,
    /// Ids of verified pairing requests waiting for the user (the manager can't list them).
    pending_ids: Mutex<Vec<String>>,
    next_conn: AtomicU64,
    kick: broadcast::Sender<Kick>,
    outcomes: broadcast::Sender<PairOutcome>,
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Host {
    pub fn new(identity: HostIdentity, store: DeviceStore, audit: AuditLog, pty: PtyManager, roots: Roots, notify: Notify) -> Arc<Self> {
        Arc::new(Self {
            identity,
            store: Mutex::new(store),
            pairing: Mutex::new(PairingManager::new()),
            audit,
            pty,
            roots,
            notify,
            connected: Mutex::new(HashMap::new()),
            controllers: Mutex::new(HashMap::new()),
            pending_ids: Mutex::new(Vec::new()),
            next_conn: AtomicU64::new(1),
            kick: broadcast::channel(16).0,
            outcomes: broadcast::channel(16).0,
        })
    }

    pub fn new_conn_id(&self) -> u64 {
        self.next_conn.fetch_add(1, Ordering::Relaxed)
    }

    pub fn fingerprint(&self) -> String {
        self.identity.fingerprint()
    }

    pub fn subscribe_kick(&self) -> broadcast::Receiver<Kick> {
        self.kick.subscribe()
    }

    fn audit(&self, device: Option<&Device>, action: &str, outcome: &str) {
        let _ = self.audit.record(now(), device, action, outcome);
    }

    fn announce(&self) {
        (self.notify)("remote-clients", json!(self.connected_list()));
    }

    // ───────── desktop-side API (Tauri commands call these) ─────────

    pub fn connected_list(&self) -> Vec<ConnectedDevice> {
        let mut v: Vec<_> = self.connected.lock().values().cloned().collect();
        v.sort_by_key(|c| c.conn);
        v
    }

    pub fn devices(&self) -> Vec<Device> {
        self.store.lock().list().into_iter().cloned().collect()
    }

    pub fn start_pairing(&self) -> Result<PairingOffer, AuthError> {
        let offer = self.pairing.lock().start_offer(&self.identity, now())?;
        self.audit(None, "pairing_offer", "started");
        Ok(offer)
    }

    pub fn cancel_pairing(&self) {
        self.pairing.lock().cancel_offer();
    }

    pub fn pending_pairings(&self) -> Vec<PendingInfo> {
        // Pending entries expire inside the manager; `pending(id)` filters nothing, so list through known ids.
        self.pending_ids.lock().iter().filter_map(|id| self.pairing.lock().pending(id).filter(|p| p.expires_at > now()).map(PendingInfo::from)).collect()
    }

    pub fn confirm_pairing(&self, id: &str, scope: Scope, code: Option<&str>, expires_in: Option<i64>, renew: bool) -> Result<Device, AuthError> {
        let t = now();
        let dev = {
            let mut store = self.store.lock();
            self.pairing.lock().confirm(id, scope, code, expires_in, renew, &mut store, t)?
        };
        self.pending_ids.lock().retain(|p| p != id);
        self.audit(Some(&dev), "pairing", &format!("approved scope={scope:?}"));
        let _ = self.outcomes.send(PairOutcome::Approved { pending_id: id.to_string(), device: Box::new(dev.clone()) });
        Ok(dev)
    }

    pub fn reject_pairing(&self, id: &str) {
        self.pairing.lock().reject(id);
        self.pending_ids.lock().retain(|p| p != id);
        self.audit(None, "pairing", "rejected");
        let _ = self.outcomes.send(PairOutcome::Rejected { pending_id: id.to_string() });
    }

    pub fn revoke(&self, id: &str) -> Result<(), AuthError> {
        self.store.lock().revoke(id)?;
        self.audit(self.store.lock().get(id), "revoke", "ok");
        let _ = self.kick.send(Kick::Device(id.to_string()));
        Ok(())
    }

    /// The kill switch: revoke every device and drop every open socket.
    pub fn disconnect_all(&self) -> Result<usize, AuthError> {
        let n = self.store.lock().revoke_all()?;
        self.audit(None, "disconnect_all", &format!("{n} devices"));
        let _ = self.kick.send(Kick::All);
        Ok(n)
    }

    /// Stop everything on this host (listener is stopping): drop all sockets, keep the pairings.
    pub fn close_all(&self) {
        let _ = self.kick.send(Kick::All);
    }

    // ───────── connection lifecycle ─────────

    /// Called by the socket task when the connection ends, whatever the reason.
    pub fn conn_closed(&self, conn: &mut Conn) {
        for (_, h) in conn.attached.drain() {
            h.abort();
        }
        if let Some(h) = conn.events_task.take() {
            h.abort();
        }
        self.controllers.lock().retain(|_, c| *c != conn.id);
        if let Some(id) = conn.pending_pairing.take() {
            self.pairing.lock().reject(&id);
            self.pending_ids.lock().retain(|p| *p != id);
        }
        if self.connected.lock().remove(&conn.id).is_some() {
            self.audit(conn.device.as_ref(), "disconnect", "ok");
            self.announce();
        }
    }

    /// Does this kick concern `conn`?
    pub fn kick_applies(&self, conn: &Conn, k: &Kick) -> bool {
        match k {
            Kick::All => true,
            Kick::Device(id) => conn.device.as_ref().is_some_and(|d| &d.id == id),
        }
    }

    /// The outcome of a pairing the connection is waiting for, as a message to the device.
    pub fn pairing_outcome(&self, conn: &mut Conn, o: &PairOutcome) -> Option<Out> {
        match o {
            PairOutcome::Approved { pending_id, device } if conn.pending_pairing.as_deref() == Some(pending_id) => {
                conn.pending_pairing = None;
                Some(Out::Text(json!({"pairing": "approved", "device": device.id, "scope": device.scope}).to_string()))
            }
            PairOutcome::Rejected { pending_id } if conn.pending_pairing.as_deref() == Some(pending_id) => {
                conn.pending_pairing = None;
                Some(Out::Text(json!({"pairing": "rejected"}).to_string()))
            }
            _ => None,
        }
    }

    pub fn subscribe_outcomes(&self) -> broadcast::Receiver<PairOutcome> {
        self.outcomes.subscribe()
    }

    // ───────── messages ─────────

    /// Handle one text frame. Returns `false` when the connection should be closed.
    pub async fn handle_text(self: &Arc<Self>, conn: &mut Conn, text: &str, t: i64) -> bool {
        if text.len() > MAX_MESSAGE_BYTES {
            self.reply_text(conn, json!({"err": "message too large"})).await;
            return false;
        }
        if let Ok(p) = serde_json::from_str::<PairEnvelope>(text) {
            return self.handle_pair(conn, p.pair, t).await;
        }
        let env: Envelope = match serde_json::from_str(text) {
            Ok(e) => e,
            Err(_) => return self.auth_failed(conn, json!(null), "malformed message").await,
        };
        let req: Request = match serde_json::from_str(&env.body) {
            Ok(r) => r,
            Err(_) => return self.auth_failed(conn, json!(null), "malformed request").await,
        };
        // The scope a command needs is fixed here, never taken from the message.
        let need = Self::scope_needed(&req.cmd);
        let signed = super::auth::SignedRequest { device_id: env.device, counter: env.counter, timestamp: env.ts, body: env.body.into_bytes(), signature: env.sig };
        let verified = {
            let mut store = self.store.lock();
            Authenticator::verify(&self.identity, &mut store, &signed, need, t)
        };
        let dev = match verified {
            Ok(d) => d,
            Err(e) => {
                // A device that is known but too weak keeps its connection; unknown/forged ones do not.
                let known = matches!(e, AuthError::Scope { .. });
                let dev = self.store.lock().get(&signed.device_id).cloned();
                self.audit(dev.as_ref(), &req.cmd, &format!("denied: {e}"));
                if known {
                    self.reply(conn, &req.id, Err(e.to_string())).await;
                    return true;
                }
                return self.auth_failed(conn, req.id, &e.to_string()).await;
            }
        };
        conn.failures = 0;
        self.bind_device(conn, &dev);
        if !matches!(req.cmd.as_str(), "pane.write" | "pane.resize") {
            self.audit(Some(&dev), &req.cmd, "ok");
        }
        let result = self.run(conn, &dev, &req.cmd, req.args).await;
        self.reply(conn, &req.id, result).await;
        true
    }

    /// Minimum scope for a command: the table in `remote.rs` for ordinary commands, the terminal
    /// scope for every `pane.*`, `view` for the host's own info, and the strongest for anything unknown.
    pub fn scope_needed(cmd: &str) -> Scope {
        if let Some(s) = crate::remote::scope_for(cmd) {
            return s;
        }
        match cmd {
            "host.info" | "projects.list" => Scope::View,
            _ => Scope::Terminal,
        }
    }

    fn bind_device(self: &Arc<Self>, conn: &mut Conn, dev: &Device) {
        let first = conn.device.is_none();
        conn.device = Some(dev.clone());
        if first {
            self.connected.lock().insert(conn.id, ConnectedDevice { conn: conn.id, device_id: dev.id.clone(), name: dev.name.clone(), scope: dev.scope, since: now() });
            self.audit(Some(dev), "connect", "ok");
            self.announce();
            conn.events_task = Some(self.spawn_event_forwarder(conn.out.clone()));
        }
    }

    fn spawn_event_forwarder(self: &Arc<Self>, out: mpsc::Sender<Out>) -> tokio::task::JoinHandle<()> {
        let host = self.clone();
        let mut rx = crate::events::tee().subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok((name, payload)) => {
                        if !FORWARDED_EVENTS.contains(&name.as_str()) {
                            continue;
                        }
                        // File events only for project folders the device may see.
                        if name == "fs-changed" {
                            let root = payload.get("root").and_then(Value::as_str).unwrap_or("");
                            if !host.path_allowed(root) {
                                continue;
                            }
                        }
                        if out.send(Out::Text(json!({"event": name, "payload": payload}).to_string())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        })
    }

    async fn auth_failed(&self, conn: &mut Conn, id: Value, msg: &str) -> bool {
        conn.failures += 1;
        self.reply(conn, &id, Err(format!("unauthorized: {msg}"))).await;
        conn.failures < MAX_AUTH_FAILURES
    }

    async fn reply_text(&self, conn: &Conn, v: Value) {
        let _ = conn.out.send(Out::Text(v.to_string())).await;
    }

    async fn reply(&self, conn: &Conn, id: &Value, r: Result<Value, String>) {
        let v = match r {
            Ok(ok) => json!({"id": id, "ok": ok}),
            Err(err) => json!({"id": id, "err": err}),
        };
        self.reply_text(conn, v).await;
    }

    async fn handle_pair(&self, conn: &mut Conn, req: PairRequest, t: i64) -> bool {
        let res = self.pairing.lock().handle_request(&self.identity, &req, t);
        match res {
            Ok(p) => {
                self.audit(None, "pairing", &format!("requested by {} ({})", p.name, p.device_fingerprint));
                if let Some(old) = conn.pending_pairing.replace(p.id.clone()) {
                    self.pairing.lock().reject(&old);
                    self.pending_ids.lock().retain(|x| *x != old);
                }
                self.pending_ids.lock().push(p.id.clone());
                // The device shows the code; the user types it on this machine to grant `terminal`.
                self.reply_text(conn, json!({"pairing": "pending", "id": p.id, "code": p.terminal_code, "hostFingerprint": self.fingerprint(), "expiresAt": p.expires_at})).await;
                (self.notify)("remote-pairing", json!(PendingInfo::from(&p)));
                true
            }
            Err(e) => {
                self.audit(None, "pairing", &format!("failed: {e}"));
                self.reply_text(conn, json!({"pairing": "error", "err": e.to_string()})).await;
                // Wrong secrets are rate limited by the manager; drop the socket on any failure.
                false
            }
        }
    }

    // ───────── commands ─────────

    fn project_roots(&self) -> Vec<String> {
        (self.roots)()
    }

    /// Is `path` inside a project folder this host exposes? Symlinks are resolved first, `..` is refused.
    pub fn path_allowed(&self, path: &str) -> bool {
        path_within(path, &self.project_roots())
    }

    async fn run(self: &Arc<Self>, conn: &mut Conn, dev: &Device, cmd: &str, args: Value) -> Result<Value, String> {
        match cmd {
            "host.info" => Ok(json!({"name": "tCon", "version": env!("CARGO_PKG_VERSION"), "fingerprint": self.fingerprint(), "scope": dev.scope})),
            "projects.list" => Ok(json!(self.project_roots())),
            "pane.list" => Ok(json!(self.pty.hub.list())),
            "pane.attach" => self.pane_attach(conn, &args).await,
            "pane.detach" => {
                let pane = str_arg(&args, "pane")?;
                if let Some(h) = conn.attached.remove(&pane) {
                    h.abort();
                }
                Ok(json!(true))
            }
            "pane.control" => {
                let pane = str_arg(&args, "pane")?;
                if !conn.attached.contains_key(&pane) {
                    return Err("attach to the pane first".into());
                }
                self.controllers.lock().insert(pane, conn.id);
                Ok(json!(true))
            }
            "pane.release" => {
                let pane = str_arg(&args, "pane")?;
                let mut c = self.controllers.lock();
                if c.get(&pane) == Some(&conn.id) {
                    c.remove(&pane);
                }
                Ok(json!(true))
            }
            "pane.write" => {
                let pane = self.controlled(conn, &args)?;
                let data = str_arg(&args, "data")?;
                self.pty.write(&pane, data.as_bytes()).map_err(|e| e.to_string())?;
                Ok(json!(true))
            }
            "pane.resize" => {
                let pane = self.controlled(conn, &args)?;
                let cols = args.get("cols").and_then(Value::as_u64).ok_or("cols missing")?.clamp(2, 1000) as u16;
                let rows = args.get("rows").and_then(Value::as_u64).ok_or("rows missing")?.clamp(2, 1000) as u16;
                self.pty.resize(&pane, cols, rows).map_err(|e| e.to_string())?;
                Ok(json!(true))
            }
            _ => {
                if !crate::remote::is_remote_command(cmd) {
                    return Err(format!("unknown command: {cmd}"));
                }
                for p in crate::remote::paths_of(&args) {
                    if !self.path_allowed(&p) {
                        return Err("that folder is not one of the projects shared by this host".into());
                    }
                }
                crate::remote::dispatch(cmd, args).await
            }
        }
    }

    /// The pane named in `args`, if this connection holds control of it.
    fn controlled(&self, conn: &Conn, args: &Value) -> Result<String, String> {
        let pane = str_arg(args, "pane")?;
        if self.controllers.lock().get(&pane) != Some(&conn.id) {
            return Err("this device is view-only for that pane: take control first".into());
        }
        Ok(pane)
    }

    async fn pane_attach(&self, conn: &mut Conn, args: &Value) -> Result<Value, String> {
        let pane = str_arg(args, "pane")?;
        if let Some(h) = conn.attached.remove(&pane) {
            h.abort();
        }
        let hub = self.pty.hub.clone();
        let attached = hub.attach(&pane).ok_or("no such terminal")?;
        let out = conn.out.clone();
        let id = pane.clone();
        let replay_len = attached.replay.len();
        // Replay first, then stream; both through the same queue so order is kept.
        let _ = out.send(Out::Binary(panes::frame(&pane, &attached.replay))).await;
        let handle = tokio::spawn(async move {
            let mut rx = attached.rx;
            loop {
                match rx.recv().await {
                    Ok(chunk) => {
                        if out.send(Out::Binary(panes::frame(&id, &chunk))).await.is_err() {
                            break;
                        }
                    }
                    // The device was too slow: old output is gone. Tell it and resync from the replay buffer.
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        let Some(again) = hub.attach(&id) else { break };
                        rx = again.rx;
                        let reset = json!({"event": "pane-reset", "payload": {"paneId": id, "skipped": n}}).to_string();
                        if out.send(Out::Text(reset)).await.is_err() || out.send(Out::Binary(panes::frame(&id, &again.replay))).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        let _ = out.send(Out::Text(json!({"event": "pane-exit", "payload": {"paneId": id}}).to_string())).await;
                        break;
                    }
                }
            }
        });
        conn.attached.insert(pane, handle);
        Ok(json!({"replayBytes": replay_len}))
    }
}

#[cfg(test)]
impl Host {
    pub fn host_public(&self) -> [u8; 32] {
        self.identity.public()
    }
}

fn str_arg(args: &Value, key: &str) -> Result<String, String> {
    args.get(key).and_then(Value::as_str).map(str::to_string).ok_or_else(|| format!("{key} missing"))
}

fn canonical_or_self(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Is `path` inside one of `roots`? Relative paths and `..` are refused; existing paths are
/// canonicalized so a symlink can't lead out of a project.
pub fn path_within(path: &str, roots: &[String]) -> bool {
    let p = Path::new(path);
    if !p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return false;
    }
    // A path that doesn't exist yet is judged by its nearest existing ancestor (still symlink-safe).
    let mut existing = p;
    while !existing.exists() {
        match existing.parent() {
            Some(parent) => existing = parent,
            None => return false,
        }
    }
    let rest = p.strip_prefix(existing).unwrap_or(Path::new(""));
    let full = canonical_or_self(existing).join(rest);
    roots.iter().any(|r| {
        let r = Path::new(r);
        r.is_absolute() && full.starts_with(canonical_or_self(r))
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::remote::auth::DeviceKey;
    use std::time::Duration;

    pub struct Rig {
        pub host: Arc<Host>,
        pub dir: PathBuf,
        pub events: Arc<Mutex<Vec<String>>>,
    }

    pub fn rig() -> Rig {
        let dir = std::env::temp_dir().join(format!("tcon-remote-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().into_owned();
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let host = Host::new(
            HostIdentity::generate(),
            DeviceStore::in_memory(),
            AuditLog::new(dir.join("audit.log")),
            PtyManager::default(),
            Arc::new(move || vec![root.clone()]),
            Arc::new(move |name, _| ev.lock().push(name.to_string())),
        );
        Rig { host, dir, events }
    }

    pub fn new_conn(host: &Host, cap: usize) -> (Conn, mpsc::Receiver<Out>) {
        let (tx, rx) = mpsc::channel(cap);
        (Conn::new(host.new_conn_id(), tx), rx)
    }

    /// Pair a fresh device with `scope` through the same path the socket uses.
    pub async fn pair(host: &Arc<Host>, scope: Scope) -> DeviceKey {
        let key = DeviceKey::generate();
        let offer = host.start_pairing().unwrap();
        let (mut c, mut rx) = new_conn(host, 8);
        let req = key.pair_request(&offer, "Test phone").unwrap();
        assert!(host.handle_text(&mut c, &json!({"pair": req}).to_string(), now()).await);
        let Some(Out::Text(t)) = rx.recv().await else { panic!("no reply") };
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["pairing"], "pending");
        let id = v["id"].as_str().unwrap().to_string();
        let code = v["code"].as_str().unwrap().to_string();
        host.confirm_pairing(&id, scope, Some(&code), None, false).unwrap();
        key
    }

    /// A signed message for `cmd`.
    pub fn signed(host: &Host, key: &mut DeviceKey, id: u64, cmd: &str, args: Value) -> String {
        let body = json!({"id": id, "cmd": cmd, "args": args}).to_string();
        let r = key.sign_request(&host.host_public(), body.as_bytes(), now());
        json!({"device": r.device_id, "counter": r.counter, "ts": r.timestamp, "sig": r.signature, "body": body}).to_string()
    }

    pub async fn call(host: &Arc<Host>, c: &mut Conn, rx: &mut mpsc::Receiver<Out>, key: &mut DeviceKey, cmd: &str, args: Value) -> Result<Value, String> {
        call_collect(host, c, rx, key, cmd, args).await.0
    }

    /// Like `call`, also returning the binary frames that arrived before the reply.
    pub async fn call_collect(host: &Arc<Host>, c: &mut Conn, rx: &mut mpsc::Receiver<Out>, key: &mut DeviceKey, cmd: &str, args: Value) -> (Result<Value, String>, Vec<Vec<u8>>) {
        let text = signed(host, key, 1, cmd, args);
        host.handle_text(c, &text, now()).await;
        let mut frames = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_secs(2), rx.recv()).await.expect("reply").expect("open") {
                Out::Binary(b) => frames.push(b),
                Out::Text(t) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    if v.get("id").is_some() {
                        let r = match v.get("err") {
                            Some(e) => Err(e.as_str().unwrap().to_string()),
                            None => Ok(v["ok"].clone()),
                        };
                        return (r, frames);
                    }
                }
                Out::Close => panic!("closed"),
            }
        }
    }

    #[tokio::test]
    async fn garbage_and_unsigned_messages_get_nothing_and_five_strikes_close() {
        let r = rig();
        let (mut c, mut rx) = new_conn(&r.host, 16);
        for i in 0..MAX_AUTH_FAILURES {
            let keep = r.host.handle_text(&mut c, "{not json", now()).await;
            assert_eq!(keep, i + 1 < MAX_AUTH_FAILURES);
        }
        let Some(Out::Text(t)) = rx.recv().await else { panic!() };
        assert!(t.contains("unauthorized"));
        // A request signed by a key nobody paired.
        let (mut c, mut rx) = new_conn(&r.host, 16);
        let mut stranger = DeviceKey::generate();
        let text = signed(&r.host, &mut stranger, 1, "host.info", json!({}));
        r.host.handle_text(&mut c, &text, now()).await;
        let Some(Out::Text(t)) = rx.recv().await else { panic!() };
        assert!(t.contains("unknown device"), "{t}");
        assert!(r.events.lock().is_empty(), "an unauthenticated device never shows up as connected");
    }

    #[tokio::test]
    async fn a_paired_device_can_call_and_a_replayed_message_is_refused() {
        let r = rig();
        let mut key = pair(&r.host, Scope::View).await;
        let (mut c, mut rx) = new_conn(&r.host, 16);
        let info = call(&r.host, &mut c, &mut rx, &mut key, "host.info", json!({})).await.unwrap();
        assert_eq!(info["fingerprint"], r.host.fingerprint());
        assert_eq!(r.host.connected_list().len(), 1);
        assert!(r.events.lock().contains(&"remote-clients".to_string()));
        // Same bytes again.
        let text = signed(&r.host, &mut key, 2, "host.info", json!({}));
        r.host.handle_text(&mut c, &text, now()).await;
        let _ = rx.recv().await;
        r.host.handle_text(&mut c, &text, now()).await;
        let Some(Out::Text(t)) = rx.recv().await else { panic!() };
        assert!(t.contains("replayed"), "{t}");
        r.host.conn_closed(&mut c);
        assert!(r.host.connected_list().is_empty());
    }

    #[tokio::test]
    async fn scopes_are_enforced_per_command() {
        let r = rig();
        let root = r.dir.to_string_lossy().into_owned();
        let mut view = pair(&r.host, Scope::View).await;
        let (mut c, mut rx) = new_conn(&r.host, 16);
        // view: reads yes, task changes and terminals no.
        assert!(call(&r.host, &mut c, &mut rx, &mut view, "fs_list_dir", json!({"path": root, "showHidden": false})).await.is_ok());
        let e = call(&r.host, &mut c, &mut rx, &mut view, "task_update", json!({"root": root, "id": "T-1", "patch": {"title": "x"}})).await.unwrap_err();
        assert!(e.contains("scope"), "{e}");
        let e = call(&r.host, &mut c, &mut rx, &mut view, "pane.list", json!({})).await.unwrap_err();
        assert!(e.contains("scope"), "{e}");
        // tasks: may update tasks, still no terminal.
        let mut tasks = pair(&r.host, Scope::Tasks).await;
        let (mut c2, mut rx2) = new_conn(&r.host, 16);
        let created = call(&r.host, &mut c2, &mut rx2, &mut tasks, "task_create", json!({"root": root, "title": "From the phone", "description": "", "status": "inbox"})).await;
        assert!(created.is_ok(), "{created:?}");
        assert!(call(&r.host, &mut c2, &mut rx2, &mut tasks, "pane.list", json!({})).await.unwrap_err().contains("scope"));
        // A device cannot name a stronger scope in the message: unknown commands need the strongest.
        let e = call(&r.host, &mut c2, &mut rx2, &mut tasks, "pty_spawn", json!({})).await.unwrap_err();
        assert!(e.contains("scope"), "{e}");
        let mut term = pair(&r.host, Scope::Terminal).await;
        let (mut c3, mut rx3) = new_conn(&r.host, 16);
        let e = call(&r.host, &mut c3, &mut rx3, &mut term, "pty_spawn", json!({})).await.unwrap_err();
        assert!(e.contains("unknown command"), "{e}");
        assert!(call(&r.host, &mut c3, &mut rx3, &mut term, "pane.list", json!({})).await.is_ok());
    }

    #[tokio::test]
    async fn paths_outside_the_projects_are_refused() {
        let r = rig();
        let mut key = pair(&r.host, Scope::View).await;
        let (mut c, mut rx) = new_conn(&r.host, 16);
        for path in ["/", "/etc", "relative/dir", &format!("{}/../..", r.dir.display())] {
            let e = call(&r.host, &mut c, &mut rx, &mut key, "fs_list_dir", json!({"path": path, "showHidden": false})).await.unwrap_err();
            assert!(e.contains("not one of the projects"), "{path}: {e}");
        }
        let e = call(&r.host, &mut c, &mut rx, &mut key, "git_status", json!({"path": "/tmp"})).await.unwrap_err();
        assert!(e.contains("not one of the projects"), "{e}");
    }

    #[test]
    fn symlinks_cannot_lead_out_of_a_project() {
        let dir = std::env::temp_dir().join(format!("tcon-roots-{}", uuid::Uuid::new_v4()));
        let inside = dir.join("proj");
        let outside = dir.join("secret");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, inside.join("link")).unwrap();
        let roots = vec![inside.to_string_lossy().into_owned()];
        assert!(path_within(&inside.to_string_lossy(), &roots));
        assert!(path_within(&inside.join("new/file.txt").to_string_lossy(), &roots), "not yet existing paths inside are fine");
        assert!(!path_within(&outside.to_string_lossy(), &roots));
        #[cfg(unix)]
        assert!(!path_within(&inside.join("link").to_string_lossy(), &roots));
        // A sibling that merely shares the prefix is not inside.
        assert!(!path_within(&format!("{}-evil", inside.display()), &roots));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pairing_waits_for_the_host_and_terminal_needs_the_typed_code() {
        let r = rig();
        let key = DeviceKey::generate();
        let offer = r.host.start_pairing().unwrap();
        let (mut c, mut rx) = new_conn(&r.host, 8);
        let mut outcomes = r.host.subscribe_outcomes();
        let req = key.pair_request(&offer, "Phone\u{7}\nname").unwrap();
        assert!(r.host.handle_text(&mut c, &json!({"pair": req}).to_string(), now()).await);
        let Some(Out::Text(t)) = rx.recv().await else { panic!() };
        let v: Value = serde_json::from_str(&t).unwrap();
        let id = v["id"].as_str().unwrap().to_string();
        let code = v["code"].as_str().unwrap().to_string();
        assert!(r.events.lock().contains(&"remote-pairing".to_string()));
        let pending = r.host.pending_pairings();
        assert_eq!(pending.len(), 1);
        assert!(!pending[0].name.contains('\u{7}'), "names are sanitized");
        // Not trusted yet: a signed request from the device is refused.
        let mut k2 = DeviceKey::generate();
        let (mut c2, mut rx2) = new_conn(&r.host, 8);
        let text = signed(&r.host, &mut k2, 1, "host.info", json!({}));
        r.host.handle_text(&mut c2, &text, now()).await;
        assert!(matches!(rx2.recv().await, Some(Out::Text(t)) if t.contains("unknown device")));
        // Terminal without the code fails, with it works; the waiting connection hears about it.
        assert_eq!(r.host.confirm_pairing(&id, Scope::Terminal, Some("000000x"), None, false).unwrap_err(), AuthError::BadConfirmCode);
        r.host.confirm_pairing(&id, Scope::Terminal, Some(&code), None, false).unwrap();
        let o = outcomes.recv().await.unwrap();
        let Some(Out::Text(t)) = r.host.pairing_outcome(&mut c, &o) else { panic!() };
        assert!(t.contains("approved") && t.contains("terminal"), "{t}");
        assert!(r.host.pending_pairings().is_empty());
        // The offer is single use.
        let other = DeviceKey::generate();
        let req = other.pair_request(&offer, "second").unwrap();
        let (mut c3, mut rx3) = new_conn(&r.host, 8);
        assert!(!r.host.handle_text(&mut c3, &json!({"pair": req}).to_string(), now()).await);
        assert!(matches!(rx3.recv().await, Some(Out::Text(t)) if t.contains("error")));
    }

    #[tokio::test]
    async fn terminals_are_view_only_until_control_is_taken_and_one_controller_at_a_time() {
        let r = rig();
        let mut key = pair(&r.host, Scope::Terminal).await;
        r.host.pty.hub.push("pane-1", b"$ hello");
        let (mut c, mut rx) = new_conn(&r.host, 32);
        assert_eq!(call(&r.host, &mut c, &mut rx, &mut key, "pane.list", json!({})).await.unwrap(), json!(["pane-1"]));
        assert!(call(&r.host, &mut c, &mut rx, &mut key, "pane.attach", json!({"pane": "nope"})).await.unwrap_err().contains("no such terminal"));
        // Replay first (a binary frame, queued before the reply), then live output.
        let (res, got) = call_collect(&r.host, &mut c, &mut rx, &mut key, "pane.attach", json!({"pane": "pane-1"})).await;
        res.unwrap();
        assert_eq!(got, vec![panes::frame("pane-1", b"$ hello")]);
        r.host.pty.hub.push("pane-1", b"\r\nlive");
        let Some(Out::Binary(b)) = tokio::time::timeout(Duration::from_secs(2), rx.recv()).await.unwrap() else { panic!() };
        assert_eq!(b, panes::frame("pane-1", b"\r\nlive"));
        // View-only: writing and resizing are refused.
        assert!(call(&r.host, &mut c, &mut rx, &mut key, "pane.write", json!({"pane": "pane-1", "data": "ls\r"})).await.unwrap_err().contains("view-only"));
        assert!(call(&r.host, &mut c, &mut rx, &mut key, "pane.resize", json!({"pane": "pane-1", "cols": 80, "rows": 24})).await.unwrap_err().contains("view-only"));
        call(&r.host, &mut c, &mut rx, &mut key, "pane.control", json!({"pane": "pane-1"})).await.unwrap();
        assert!(call(&r.host, &mut c, &mut rx, &mut key, "pane.write", json!({"pane": "pane-1", "data": "ls\r"})).await.is_ok());
        // A second device takes over: the first is view-only again.
        let mut key2 = pair(&r.host, Scope::Terminal).await;
        let (mut c2, mut rx2) = new_conn(&r.host, 32);
        call(&r.host, &mut c2, &mut rx2, &mut key2, "pane.attach", json!({"pane": "pane-1"})).await.unwrap();
        call(&r.host, &mut c2, &mut rx2, &mut key2, "pane.control", json!({"pane": "pane-1"})).await.unwrap();
        assert!(call(&r.host, &mut c, &mut rx, &mut key, "pane.write", json!({"pane": "pane-1", "data": "x"})).await.unwrap_err().contains("view-only"));
        // Control needs an attach, and ends with the connection.
        let (mut c3, mut rx3) = new_conn(&r.host, 32);
        let mut key3 = pair(&r.host, Scope::Terminal).await;
        assert!(call(&r.host, &mut c3, &mut rx3, &mut key3, "pane.control", json!({"pane": "pane-1"})).await.unwrap_err().contains("attach"));
        r.host.conn_closed(&mut c2);
        assert!(r.host.controllers.lock().is_empty());
        // The pane ending is announced.
        r.host.pty.hub.remove("pane-1");
        let mut saw_exit = false;
        for _ in 0..5 {
            if let Ok(Some(Out::Text(t))) = tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                saw_exit |= t.contains("pane-exit");
            }
        }
        assert!(saw_exit);
    }

    #[tokio::test]
    async fn a_device_that_stops_reading_loses_old_output_and_is_resynced_without_blocking_the_pty() {
        let r = rig();
        let mut key = pair(&r.host, Scope::Terminal).await;
        r.host.pty.hub.push("p", b"start");
        let (mut c, mut rx) = new_conn(&r.host, 4); // tiny queue, and nobody reads it
        let text = signed(&r.host, &mut key, 1, "pane.attach", json!({"pane": "p"}));
        let h = r.host.clone();
        // The reply needs queue room: read just it.
        let attach = tokio::spawn(async move {
            h.handle_text(&mut c, &text, now()).await;
            c
        });
        let mut first = Vec::new();
        while first.len() < 2 {
            first.push(rx.recv().await.unwrap());
        }
        let mut c = attach.await.unwrap();
        let started = std::time::Instant::now();
        for i in 0..(panes::QUEUE_CHUNKS * 4) {
            r.host.pty.hub.push("p", format!("line {i}\n").as_bytes());
        }
        assert!(started.elapsed() < Duration::from_secs(1), "pty output must never wait for a device");
        // Now the device reads again: it is told to reset and gets the replay buffer, then live output.
        let mut saw_reset = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !saw_reset && tokio::time::Instant::now() < deadline {
            if let Ok(Some(Out::Text(t))) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
                saw_reset |= t.contains("pane-reset");
            }
        }
        assert!(saw_reset, "a lagging device is resynchronized");
        r.host.conn_closed(&mut c);
    }

    #[tokio::test]
    async fn revoking_and_disconnect_all_close_connections_and_block_the_devices() {
        let r = rig();
        let mut key = pair(&r.host, Scope::View).await;
        let (mut c, mut rx) = new_conn(&r.host, 16);
        call(&r.host, &mut c, &mut rx, &mut key, "host.info", json!({})).await.unwrap();
        let mut kick = r.host.subscribe_kick();
        assert_eq!(r.host.disconnect_all().unwrap(), 1);
        let k = kick.recv().await.unwrap();
        assert!(r.host.kick_applies(&c, &k));
        // Even if the socket survived, the next message is refused.
        let e = call(&r.host, &mut c, &mut rx, &mut key, "host.info", json!({})).await.unwrap_err();
        assert!(e.contains("revoked"), "{e}");
        // One device only.
        let mut k2 = pair(&r.host, Scope::View).await;
        let (mut c2, mut rx2) = new_conn(&r.host, 16);
        call(&r.host, &mut c2, &mut rx2, &mut k2, "host.info", json!({})).await.unwrap();
        let id = c2.device.as_ref().unwrap().id.clone();
        r.host.revoke(&id).unwrap();
        assert!(r.host.kick_applies(&c2, &kick.recv().await.unwrap()));
        let (other, _rx) = new_conn(&r.host, 1);
        assert!(!r.host.kick_applies(&other, &Kick::Device(id)));
    }

    #[tokio::test]
    async fn every_action_lands_in_the_audit_log() {
        let r = rig();
        let mut key = pair(&r.host, Scope::View).await;
        let (mut c, mut rx) = new_conn(&r.host, 16);
        call(&r.host, &mut c, &mut rx, &mut key, "host.info", json!({})).await.unwrap();
        let _ = call(&r.host, &mut c, &mut rx, &mut key, "task_update", json!({})).await;
        let log = std::fs::read_to_string(r.dir.join("audit.log")).unwrap();
        assert!(log.contains("pairing") && log.contains("host.info") && log.contains("task_update") && log.contains("denied"), "{log}");
    }
}
