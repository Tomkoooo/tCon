//! Paired devices on the HTTP API (host mode, `docs/remote-security.md`).
//!
//! The pairing and key model is [`devices`](crate::devices) (T-41). Over HTTP it works like this:
//!
//! 1. The host shows a pairing link (`tcon-pair:v1:<host key>.<secret>`). The device sends
//!    `POST /api/pair` with its [`PairRequest`]; the host user approves it and picks a scope.
//! 2. The device opens a session: `POST /api/session` with a request signed by its key
//!    ([`SessionRequest`]). It gets a random session token that carries the device's scope and
//!    expires after [`SESSION_TTL_SECS`]. Every later call uses that token like the host token
//!    (`Authorization: Bearer …`, or `?token=` for the event stream and the terminal socket).
//!    Signing once per session, not per HTTP request, keeps the strictly increasing counter
//!    meaningful while a browser sends requests in parallel.
//! 3. Revoking a device (or "Disconnect all") drops its sessions and closes its open streams.
//!
//! The host token (`~/.tcon/host-token`) stays the owner's key with full access.
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::devices::{
    AuditLog, AuthError, Authenticator, Device, DeviceStore, HostIdentity, PairRequest,
    PairingManager, PairingOffer, PendingPairing, Scope, SignedRequest,
};

/// A session token is valid this long; the device signs a new session request after that.
pub const SESSION_TTL_SECS: i64 = 12 * 60 * 60;
/// What a device signs to open a session (the host key, counter and time are bound in too).
pub const SESSION_BODY: &[u8] = b"tcon-session-v1";
/// Open sessions per device; the oldest goes when a device opens more.
const MAX_SESSIONS_PER_DEVICE: usize = 4;

/// Who is calling: the owner (host token) or a paired device with its scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    /// `"owner"` for the host token, else the device id.
    pub who: String,
    pub name: String,
    pub scope: Scope,
}

impl Caller {
    pub fn owner() -> Self {
        Self {
            who: "owner".into(),
            name: "Host token".into(),
            scope: Scope::Terminal,
        }
    }
    pub fn is_device(&self) -> bool {
        self.who != "owner"
    }
}

/// `POST /api/session` body: a [`SignedRequest`] over [`SESSION_BODY`].
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SessionRequest {
    pub device_id: String,
    pub counter: u64,
    pub timestamp: i64,
    pub signature: String,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SessionGrant {
    pub token: String,
    pub scope: Scope,
    pub expires_at: i64,
}

/// A pending pairing as the host UI shows it (no key material).
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingInfo {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    /// Typed back on the host to grant the `terminal` scope.
    pub terminal_code: String,
    pub expires_at: i64,
}

impl From<&PendingPairing> for PendingInfo {
    fn from(p: &PendingPairing) -> Self {
        Self {
            id: p.id.clone(),
            name: p.name.clone(),
            fingerprint: p.device_fingerprint.clone(),
            terminal_code: p.terminal_code.clone(),
            expires_at: p.expires_at,
        }
    }
}

/// An open event stream or terminal socket.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub id: u64,
    pub who: String,
    pub name: String,
    /// `events` or `terminal`.
    pub kind: &'static str,
    pub since: i64,
}

struct Session {
    device: String,
    name: String,
    scope: Scope,
    expires_at: i64,
}

struct Client {
    info: ClientInfo,
    kill: watch::Sender<bool>,
}

/// Called when connected clients or pending pairings change (the desktop refreshes its chip).
pub type OnChange = Box<dyn Fn() + Send + Sync>;

pub struct Remote {
    identity: HostIdentity,
    store: Mutex<DeviceStore>,
    pairing: Mutex<PairingManager>,
    audit: AuditLog,
    sessions: Mutex<HashMap<String, Session>>,
    clients: Mutex<HashMap<u64, Client>>,
    next_client: AtomicU64,
    on_change: Option<OnChange>,
    /// Added to the clock (tests).
    pub skew_secs: std::sync::atomic::AtomicI64,
}

fn random_token() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("OS random number generator unavailable");
    hex::encode(b)
}

impl Remote {
    pub fn new(
        identity: HostIdentity,
        store: DeviceStore,
        audit: AuditLog,
        on_change: Option<OnChange>,
    ) -> Arc<Self> {
        Arc::new(Self {
            identity,
            store: Mutex::new(store),
            pairing: Mutex::new(PairingManager::new()),
            audit,
            sessions: Default::default(),
            clients: Default::default(),
            next_client: AtomicU64::new(1),
            on_change,
            skew_secs: Default::default(),
        })
    }

    pub fn now(&self) -> i64 {
        chrono::Utc::now().timestamp() + self.skew_secs.load(Ordering::Relaxed)
    }

    fn changed(&self) {
        if let Some(f) = &self.on_change {
            f();
        }
    }

    fn audit(&self, device: Option<&Device>, action: &str, outcome: &str) {
        let _ = self.audit.record(self.now(), device, action, outcome);
    }

    pub fn fingerprint(&self) -> String {
        self.identity.fingerprint()
    }

    pub fn host_public(&self) -> [u8; 32] {
        self.identity.public()
    }

    // ── pairing (host UI side) ──

    pub fn start_pairing(&self) -> Result<PairingOffer, AuthError> {
        self.pairing.lock().start_offer(&self.identity, self.now())
    }

    pub fn cancel_pairing(&self) {
        self.pairing.lock().cancel_offer();
    }

    pub fn pending(&self) -> Vec<PendingInfo> {
        let now = self.now();
        let pm = self.pairing.lock();
        let mut v: Vec<PendingInfo> = pm
            .pending_list()
            .into_iter()
            .filter(|p| p.expires_at > now)
            .map(PendingInfo::from)
            .collect();
        v.sort_by_key(|p| p.expires_at);
        v
    }

    pub fn confirm(
        &self,
        id: &str,
        scope: Scope,
        code: Option<&str>,
        expires_in: Option<i64>,
        renew: bool,
    ) -> Result<Device, AuthError> {
        let now = self.now();
        let mut store = self.store.lock();
        let r = self
            .pairing
            .lock()
            .confirm(id, scope, code, expires_in, renew, &mut store, now);
        drop(store);
        match &r {
            Ok(d) => self.audit(Some(d), "pair", &format!("approved scope={scope:?}")),
            Err(e) => self.audit(None, "pair", &format!("confirm failed: {e}")),
        }
        self.changed();
        r
    }

    pub fn reject(&self, id: &str) {
        self.pairing.lock().reject(id);
        self.audit(None, "pair", "rejected");
        self.changed();
    }

    // ── pairing (device side, unauthenticated) ──

    /// `POST /api/pair`. On success the device waits for the host user's approval.
    pub fn pair_request(&self, req: &PairRequest) -> Result<PendingInfo, AuthError> {
        let r = self
            .pairing
            .lock()
            .handle_request(&self.identity, req, self.now());
        match &r {
            Ok(p) => self.audit(
                None,
                "pair",
                &format!("request from {} ({})", p.name, p.device_fingerprint),
            ),
            Err(e) => self.audit(None, "pair", &format!("refused: {e}")),
        }
        self.changed();
        r.map(|p| PendingInfo::from(&p))
    }

    /// `POST /api/session`: verify the signed request and hand out a session token.
    pub fn open_session(&self, req: &SessionRequest) -> Result<SessionGrant, AuthError> {
        let now = self.now();
        let signed = SignedRequest {
            device_id: req.device_id.clone(),
            counter: req.counter,
            timestamp: req.timestamp,
            body: SESSION_BODY.to_vec(),
            signature: req.signature.clone(),
        };
        let r = Authenticator::verify(
            &self.identity,
            &mut self.store.lock(),
            &signed,
            Scope::View,
            now,
        );
        let dev = match r {
            Ok(d) => d,
            Err(e) => {
                self.audit(None, "session", &format!("refused: {e}"));
                return Err(e);
            }
        };
        let token = random_token();
        let expires_at = match dev.expires_at {
            Some(t) => t.min(now + SESSION_TTL_SECS),
            None => now + SESSION_TTL_SECS,
        };
        let mut sessions = self.sessions.lock();
        sessions.retain(|_, s| s.expires_at > now);
        let mut mine: Vec<(String, i64)> = sessions
            .iter()
            .filter(|(_, s)| s.device == dev.id)
            .map(|(t, s)| (t.clone(), s.expires_at))
            .collect();
        mine.sort_by_key(|(_, e)| *e);
        while mine.len() >= MAX_SESSIONS_PER_DEVICE {
            let (t, _) = mine.remove(0);
            sessions.remove(&t);
        }
        sessions.insert(
            token.clone(),
            Session {
                device: dev.id.clone(),
                name: dev.name.clone(),
                scope: dev.scope,
                expires_at,
            },
        );
        drop(sessions);
        self.audit(Some(&dev), "session", "opened");
        Ok(SessionGrant {
            token,
            scope: dev.scope,
            expires_at,
        })
    }

    /// The caller behind a session token, if it is valid.
    pub fn session(&self, token: &str) -> Option<Caller> {
        let now = self.now();
        let sessions = self.sessions.lock();
        let s = sessions.get(token).filter(|s| s.expires_at > now)?;
        Some(Caller {
            who: s.device.clone(),
            name: s.name.clone(),
            scope: s.scope,
        })
    }

    /// Note an authorized device action in the audit log.
    pub fn record(&self, caller: &Caller, action: &str, outcome: &str) {
        if !caller.is_device() {
            return;
        }
        let dev = self.store.lock().get(&caller.who).cloned();
        self.audit(dev.as_ref(), action, outcome);
    }

    // ── devices ──

    pub fn devices(&self) -> Vec<Device> {
        self.store.lock().list().into_iter().cloned().collect()
    }

    /// Revoke one device: its sessions end and its open streams close.
    pub fn revoke(&self, id: &str) -> Result<(), AuthError> {
        self.store.lock().revoke(id)?;
        self.sessions.lock().retain(|_, s| s.device != id);
        self.kick(|c| c.who == id);
        self.audit(None, "revoke", id);
        self.changed();
        Ok(())
    }

    /// Forget a revoked device for good.
    pub fn remove(&self, id: &str) -> Result<(), AuthError> {
        self.revoke(id).ok();
        self.store.lock().remove(id)?;
        self.changed();
        Ok(())
    }

    /// "Disconnect all": revoke every device and close every open stream, the owner's too.
    pub fn disconnect_all(&self) -> Result<usize, AuthError> {
        let n = self.store.lock().revoke_all()?;
        self.sessions.lock().clear();
        self.kick(|_| true);
        self.audit(None, "disconnect-all", &format!("{n} devices revoked"));
        self.changed();
        Ok(n)
    }

    // ── open streams ──

    /// Register an open stream. Keep the returned guard alive while it runs; the receiver turns
    /// `true` when the stream must close (revoked, Disconnect all).
    pub fn connect(
        self: &Arc<Self>,
        caller: &Caller,
        kind: &'static str,
    ) -> (ClientGuard, watch::Receiver<bool>) {
        let id = self.next_client.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(false);
        self.clients.lock().insert(
            id,
            Client {
                info: ClientInfo {
                    id,
                    who: caller.who.clone(),
                    name: caller.name.clone(),
                    kind,
                    since: self.now(),
                },
                kill: tx,
            },
        );
        self.changed();
        (
            ClientGuard {
                id,
                remote: self.clone(),
            },
            rx,
        )
    }

    pub fn clients(&self) -> Vec<ClientInfo> {
        let mut v: Vec<ClientInfo> = self
            .clients
            .lock()
            .values()
            .map(|c| c.info.clone())
            .collect();
        v.sort_by_key(|c| c.id);
        v
    }

    fn kick(&self, pred: impl Fn(&ClientInfo) -> bool) {
        for c in self.clients.lock().values().filter(|c| pred(&c.info)) {
            let _ = c.kill.send(true);
        }
    }
}

/// Removes its stream from the list when dropped.
pub struct ClientGuard {
    id: u64,
    remote: Arc<Remote>,
}

impl ClientGuard {
    pub fn id(&self) -> u64 {
        self.id
    }
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.remote.clients.lock().remove(&self.id);
        self.remote.changed();
    }
}

/// Scope a device needs for an rpc command; `None` = not reachable by devices at all.
pub fn scope_for(cmd: &str) -> Option<Scope> {
    Some(match cmd {
        "tasks_load"
        | "agent_status"
        | "agent_queue_preview"
        | "dashboard_get"
        | "host_info"
        | "checkout_status"
        | "code_status"
        | "handoff_probe"
        | "sync_manifest"
        | "sync_status"
        | "projects_match"
        | "notify_settings_get"
        | "push_public_key" => Scope::View,
        "tasks_init"
        | "task_create"
        | "task_update"
        | "task_move"
        | "task_delete"
        | "task_bulk"
        | "tasks_set_queue"
        | "agent_start"
        | "agent_stop"
        | "agent_resume"
        | "queue_pump"
        | "sync_pull"
        | "sync_push"
        | "handoff_receive"
        | "checkout_dispose"
        | "code_update"
        | "notify_settings_set"
        | "notify_test"
        | "push_subscribe"
        | "push_unsubscribe" => Scope::Tasks,
        // Raw terminal text, typing into a terminal or an agent, and board settings that hold
        // shell commands (worktree setup). Registering a project clones a repository and
        // updating the host replaces its program: both run code on the host.
        "agent_tail"
        | "agent_watch"
        | "agent_answer"
        | "agent_prompt"
        | "term_open"
        | "term_close"
        | "term_list"
        | "term_send"
        | "tasks_save_settings"
        | "project_register"
        | "project_unregister"
        | "host_update"
        // Which Claude account agents spend, and the config dirs of the others.
        | "queue_account_get"
        | "queue_account_set"
        // Reads and writes any file of a workspace and clones repositories.
        | "workspace_create"
        | "workspace_scan"
        | "workspace_read"
        | "workspace_write"
        | "workspace_clone" => Scope::Terminal,
        _ => return None,
    })
}

/// Fields of a task patch a device may set. Branch, worktree, pane, session, PR and plan keys
/// decide where an agent runs and what it resumes, so only the desktop sets them; `agent` is
/// limited to queueing and unqueueing (the desktop's run queue starts the agent), and `schedule`
/// to "window" or "" (`paused` picks a session to resume).
const DEVICE_PATCH_FIELDS: &[&str] = &[
    "title",
    "status",
    "priority",
    "labels",
    "description",
    "log",
    "agent",
    "schedule",
];

/// Check a patch a device sends (`task_update`, each op of `task_bulk`).
pub fn check_device_patch(patch: &serde_json::Value) -> Result<(), String> {
    let Some(obj) = patch.as_object() else {
        return Err("patch must be an object".into());
    };
    for k in obj.keys() {
        if !DEVICE_PATCH_FIELDS.contains(&k.as_str()) {
            return Err(format!("a paired device can't set {k}"));
        }
    }
    if let Some(v) = obj.get("schedule")
        && !matches!(v.as_str(), Some("" | "window"))
    {
        return Err("a paired device may only set schedule to window or empty".into());
    }
    if let Some(a) = obj.get("agent").and_then(|v| v.as_str())
        && a != "queued"
        && a != "idle"
    {
        return Err(format!(
            "a paired device may only set agent to queued or idle, not {a}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceKey;
    use serde_json::json;

    fn remote() -> Arc<Remote> {
        let dir = std::env::temp_dir().join(format!("tcon-remote-{}", uuid::Uuid::new_v4()));
        Remote::new(
            HostIdentity::generate(),
            DeviceStore::in_memory(),
            AuditLog::new(dir.join("audit.log")),
            None,
        )
    }

    /// Pair a device with `scope` and open a session. Returns the key and the session token.
    pub(crate) fn paired(r: &Remote, scope: Scope) -> (DeviceKey, String) {
        let mut dk = DeviceKey::generate();
        let offer = r.start_pairing().unwrap();
        let pending = r
            .pair_request(&dk.pair_request(&offer, "Phone").unwrap())
            .unwrap();
        let code = (scope == Scope::Terminal).then_some(pending.terminal_code.as_str());
        r.confirm(&pending.id, scope, code, None, false).unwrap();
        let s = dk.sign_request(&r.host_public(), SESSION_BODY, r.now());
        let g = r
            .open_session(&SessionRequest {
                device_id: s.device_id,
                counter: s.counter,
                timestamp: s.timestamp,
                signature: s.signature,
            })
            .unwrap();
        (dk, g.token)
    }

    #[test]
    fn pair_then_session_carries_the_scope() {
        let r = remote();
        let (dk, token) = paired(&r, Scope::Tasks);
        let c = r.session(&token).unwrap();
        assert_eq!(c.who, dk.id());
        assert_eq!(c.scope, Scope::Tasks);
        assert!(c.is_device());
        assert!(r.session("nope").is_none());
    }

    #[test]
    fn a_session_request_cannot_be_replayed_or_forged() {
        let r = remote();
        let (mut dk, _) = paired(&r, Scope::View);
        let s = dk.sign_request(&r.host_public(), SESSION_BODY, r.now());
        let req = SessionRequest {
            device_id: s.device_id,
            counter: s.counter,
            timestamp: s.timestamp,
            signature: s.signature,
        };
        assert!(r.open_session(&req).is_ok());
        assert!(matches!(r.open_session(&req), Err(AuthError::Replay)));
        // Signed over another body: refused.
        let s = dk.sign_request(&r.host_public(), b"something else", r.now());
        let forged = SessionRequest {
            device_id: s.device_id,
            counter: s.counter,
            timestamp: s.timestamp,
            signature: s.signature,
        };
        assert!(matches!(
            r.open_session(&forged),
            Err(AuthError::BadSignature)
        ));
        // A device that was never paired.
        let mut stranger = DeviceKey::generate();
        let s = stranger.sign_request(&r.host_public(), SESSION_BODY, r.now());
        let req = SessionRequest {
            device_id: s.device_id,
            counter: s.counter,
            timestamp: s.timestamp,
            signature: s.signature,
        };
        assert!(matches!(
            r.open_session(&req),
            Err(AuthError::UnknownDevice)
        ));
    }

    #[test]
    fn revoke_ends_sessions_and_kicks_streams() {
        let r = remote();
        let (dk, token) = paired(&r, Scope::Tasks);
        let (_other_dk, other) = paired(&r, Scope::View);
        let caller = r.session(&token).unwrap();
        let (guard, mut kill) = r.connect(&caller, "events");
        let (_g2, kill2) = r.connect(&r.session(&other).unwrap(), "events");
        assert_eq!(r.clients().len(), 2);
        r.revoke(&dk.id()).unwrap();
        assert!(r.session(&token).is_none());
        assert!(*kill.borrow_and_update());
        assert!(!*kill2.borrow(), "other devices stay connected");
        drop(guard);
        assert_eq!(r.clients().len(), 1);
        assert_eq!(r.disconnect_all().unwrap(), 1);
        assert!(r.session(&other).is_none());
        assert!(*kill2.borrow());
    }

    #[test]
    fn sessions_expire() {
        let r = remote();
        let (_, token) = paired(&r, Scope::View);
        r.skew_secs.store(SESSION_TTL_SECS + 1, Ordering::Relaxed);
        assert!(r.session(&token).is_none());
    }

    #[test]
    fn scopes_per_command() {
        assert_eq!(scope_for("tasks_load"), Some(Scope::View));
        assert_eq!(scope_for("task_update"), Some(Scope::Tasks));
        assert_eq!(scope_for("agent_tail"), Some(Scope::Terminal));
        assert_eq!(scope_for("tasks_save_settings"), Some(Scope::Terminal));
        assert_eq!(scope_for("pty_write"), None);
        for (cmd, _) in crate::rpc::COMMANDS {
            assert!(scope_for(cmd).is_some(), "{cmd} needs a scope");
        }
    }

    #[test]
    fn device_patches_cannot_steer_an_agent() {
        assert!(check_device_patch(&json!({"title": "x", "agent": "queued"})).is_ok());
        assert!(check_device_patch(&json!({"agent": "running"})).is_err());
        for field in ["worktree", "branch", "session", "paneId", "depends", "pr"] {
            assert!(
                check_device_patch(&json!({ field: "x" })).is_err(),
                "{field} must not be settable by a device"
            );
        }
    }
}
