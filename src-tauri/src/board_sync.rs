//! Live board sync with a tcon-host (T-104): keeps the boards of the projects open in the window
//! in step with the host without anyone typing `tcon sync now`.
//!
//! * A local change under `.tcon/` (only paths `is_syncable_path` allows) syncs that project
//!   1.5 s later.
//! * The host's `board-changed` events (`GET /api/events`) sync the matching project at once.
//! * After (re)connecting, and every few minutes as a safety net, every project syncs.
//!
//! The merge, renumbering and offline handling are the core's (`tcon_core::sync`); this module
//! only decides when to run it. The token stays in `~/.tcon/sync-host.json` (0600) and never
//! reaches the webview: status snapshots carry the URL only.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tcon_core::sync::remote::{self, HostConfig, HttpHost};

/// A local edit waits this long, so a burst of writes syncs once.
const LOCAL_DELAY: Duration = Duration::from_millis(1500);
/// Full round over every project while the event stream is up / down.
const SAFETY_NET_LIVE: Duration = Duration::from_secs(300);
const SAFETY_NET_POLL: Duration = Duration::from_secs(60);
const RETRY_OFFLINE: Duration = Duration::from_secs(30);
const RETRY_NOT_ON_HOST: Duration = Duration::from_secs(600);
const EVENT: &str = "board-sync";
/// A host that doesn't answer this long is worth a notification.
const UNREACHABLE_AFTER: Duration = Duration::from_secs(300);
/// How often projects without a board are checked for a new one.
const NEW_BOARDS: Duration = Duration::from_secs(5);
/// The host's notifications, passed on to the window.
const NOTIFY_EVENT: &str = "host-notify";

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSync {
    pub root: String,
    /// `waiting` (not synced yet), `syncing`, `in-sync`, `pending`, `conflicts`, `offline`,
    /// `not-on-host` or `error`.
    pub state: String,
    pub last_sync: String,
    pub error: String,
    pub conflicts: Vec<String>,
    /// Not a git repository: its files only reach the host by workspace sync.
    pub workspace: bool,
    #[serde(skip)]
    host_root: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// A host is set (`tcon sync connect` or Settings → Sync).
    pub configured: bool,
    pub url: String,
    pub enabled: bool,
    /// The live event stream from the host is open.
    pub connected: bool,
    pub error: String,
    pub projects: Vec<ProjectSync>,
}

#[derive(Default)]
struct Shared {
    /// Projects open in the window or recently used, with a board or not (yet).
    all: Vec<String>,
    /// The open ones: only these are registered on a host that doesn't have them.
    open: Vec<String>,
    /// Of `all`, those that have a board: the ones that sync.
    roots: Vec<String>,
    /// root → when to sync it.
    due: HashMap<String, Instant>,
    projects: HashMap<String, ProjectSync>,
    connected: bool,
    error: String,
}

pub struct BoardSync {
    app: AppHandle,
    shared: Mutex<Shared>,
    enabled: AtomicBool,
    /// `sync.registerProjects`.
    register: AtomicBool,
    /// Bumped when the host changes, so the event stream reconnects.
    generation: AtomicU64,
    wake: Mutex<mpsc::Sender<()>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
}

impl BoardSync {
    pub fn start(app: AppHandle) -> Arc<Self> {
        let (tx, rx) = mpsc::channel();
        let me = Arc::new(Self {
            app,
            shared: Mutex::new(Shared::default()),
            // Off until the window reports its projects and the setting.
            enabled: AtomicBool::new(false),
            register: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            wake: Mutex::new(tx),
            watcher: Mutex::new(None),
        });
        let w = me.clone();
        std::thread::Builder::new()
            .name("board-sync".into())
            .spawn(move || w.worker(rx))
            .ok();
        let e = me.clone();
        std::thread::Builder::new()
            .name("board-sync-events".into())
            .spawn(move || e.follow_events())
            .ok();
        me
    }

    fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> Snapshot {
        let cfg = remote::load_config();
        let sh = self.shared.lock();
        Snapshot {
            configured: cfg.is_some(),
            url: cfg.map(|c| c.url).unwrap_or_default(),
            enabled: self.enabled(),
            connected: sh.connected,
            error: sh.error.clone(),
            projects: sh
                .roots
                .iter()
                .filter_map(|r| sh.projects.get(r).cloned())
                .collect(),
        }
    }

    fn emit(&self) {
        let _ = self.app.emit(EVENT, self.snapshot());
    }

    fn mark(&self, root: &str, after: Duration) {
        let at = Instant::now() + after;
        {
            let mut sh = self.shared.lock();
            if !sh.roots.iter().any(|r| r == root) {
                return;
            }
            let e = sh.due.entry(root.to_string()).or_insert(at);
            if at < *e {
                *e = at;
            }
        }
        let _ = self.wake.lock().send(());
    }

    fn mark_all(&self, after: Duration) {
        let roots = self.shared.lock().roots.clone();
        for r in roots {
            self.mark(&r, after);
        }
    }

    /// The projects open in the window, the recent ones, and the settings.
    pub fn set(
        self: &Arc<Self>,
        open: Vec<String>,
        recent: Vec<String>,
        enabled: bool,
        register: bool,
    ) {
        let was = self.enabled.swap(enabled, Ordering::Relaxed);
        let registers = !self.register.swap(register, Ordering::Relaxed) && register;
        {
            let mut sh = self.shared.lock();
            sh.all = open.clone();
            sh.all
                .extend(recent.into_iter().filter(|r| !open.contains(r)));
            sh.open = open;
        }
        let changed = self.refresh_roots();
        if enabled && (changed || !was || registers) {
            self.mark_all(Duration::ZERO);
        }
        self.emit();
    }

    /// Take the projects that have a board by now (a new project gets one later). True when the
    /// list changed; the new ones are marked for a sync.
    fn refresh_roots(self: &Arc<Self>) -> bool {
        let added: Vec<String>;
        let roots = {
            let mut sh = self.shared.lock();
            let roots: Vec<String> = sh
                .all
                .iter()
                .filter(|r| Path::new(r).join(".tcon").join("tasks").is_dir())
                // A closed project only keeps a sync it already had: an old second clone in
                // the recent list must not start pushing its cards to the host.
                .filter(|r| {
                    sh.open.contains(r)
                        || !tcon_core::sync::engine::load_state(Path::new(r))
                            .host_root
                            .is_empty()
                })
                .cloned()
                .collect();
            if sh.roots == roots {
                return false;
            }
            added = roots
                .iter()
                .filter(|r| !sh.roots.contains(r))
                .cloned()
                .collect();
            sh.roots = roots.clone();
            sh.due.retain(|r, _| roots.contains(r));
            for r in &roots {
                sh.projects.entry(r.clone()).or_insert_with(|| ProjectSync {
                    root: r.clone(),
                    state: "waiting".into(),
                    host_root: tcon_core::sync::engine::load_state(Path::new(r)).host_root,
                    ..Default::default()
                });
            }
            roots
        };
        self.rewatch(&roots);
        for r in added {
            self.mark(&r, Duration::ZERO);
        }
        true
    }

    /// Watch `.tcon/` of every project; a syncable change marks its project.
    fn rewatch(self: &Arc<Self>, roots: &[String]) {
        let me = Arc::downgrade(self);
        let list: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
        let handler = {
            let list = list.clone();
            move |res: notify::Result<notify::Event>| {
                let Ok(ev) = res else { return };
                let Some(this) = me.upgrade() else { return };
                for p in &ev.paths {
                    let Some(root) = list.iter().find(|r| p.starts_with(r)) else {
                        continue;
                    };
                    let Ok(rel) = p.strip_prefix(root) else {
                        continue;
                    };
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    if tcon_core::sync::is_syncable_path(&rel) && this.enabled() {
                        this.mark(&root.to_string_lossy(), LOCAL_DELAY);
                    }
                }
            }
        };
        let mut slot = self.watcher.lock();
        *slot = None;
        let Ok(mut w) = notify::recommended_watcher(handler) else {
            return;
        };
        for r in &list {
            let _ = w.watch(&r.join(".tcon"), RecursiveMode::Recursive);
        }
        *slot = Some(w);
    }

    fn worker(self: &Arc<Self>, rx: mpsc::Receiver<()>) {
        let mut last_round = Instant::now();
        let mut last_look = Instant::now();
        loop {
            let _ = rx.recv_timeout(Duration::from_millis(500));
            if !self.enabled() || remote::load_config().is_none() {
                continue;
            }
            if last_look.elapsed() >= NEW_BOARDS {
                last_look = Instant::now();
                if self.refresh_roots() {
                    self.emit();
                }
            }
            let every = if self.shared.lock().connected {
                SAFETY_NET_LIVE
            } else {
                SAFETY_NET_POLL
            };
            if last_round.elapsed() >= every {
                last_round = Instant::now();
                self.mark_all(Duration::ZERO);
            }
            let now = Instant::now();
            let ready: Vec<String> = {
                let mut sh = self.shared.lock();
                let ready: Vec<String> = sh
                    .due
                    .iter()
                    .filter(|(_, t)| **t <= now)
                    .map(|(r, _)| r.clone())
                    .collect();
                for r in &ready {
                    sh.due.remove(r);
                }
                ready
            };
            for root in ready {
                self.sync_one(&root);
            }
        }
    }

    fn set_project(&self, root: &str, f: impl FnOnce(&mut ProjectSync)) {
        if let Some(p) = self.shared.lock().projects.get_mut(root) {
            f(p);
        }
        self.emit();
    }

    fn sync_one(&self, root: &str) {
        self.set_project(root, |p| p.state = "syncing".into());
        let path = Path::new(root);
        let mut res = remote::sync_now(path, false);
        // A project the host doesn't know yet: register it by its git remote, then sync.
        let open = self.shared.lock().open.iter().any(|r| r == root);
        if open
            && self.register.load(Ordering::Relaxed)
            && res.as_ref().is_err_and(|e| remote::is_not_on_host(e))
        {
            res = match remote::register_on_host(path) {
                Ok(()) => remote::sync_now(path, false),
                Err(why) => res.map_err(|e| format!("{e}. Registering it failed: {why}")),
            };
        }
        let st = tcon_core::sync::engine::status(path);
        let retry = match &res {
            Ok(_) => None,
            Err(e) if is_offline(e) => Some(RETRY_OFFLINE),
            Err(e) if remote::is_not_on_host(e) => Some(RETRY_NOT_ON_HOST),
            Err(_) => Some(SAFETY_NET_LIVE),
        };
        self.set_project(root, |p| {
            p.host_root = st.host_root.clone();
            p.last_sync = st.last_sync.clone();
            p.conflicts = st.conflicts.clone();
            p.workspace = tcon_core::workspace::is_workspace(path);
            match &res {
                Ok(_) => {
                    p.error.clear();
                    p.state = if !st.conflicts.is_empty() {
                        "conflicts"
                    } else if st.pending.is_empty() {
                        "in-sync"
                    } else {
                        "pending"
                    }
                    .into();
                }
                Err(e) => {
                    p.error = e.clone();
                    p.state = if is_offline(e) {
                        "offline"
                    } else if remote::is_not_on_host(e) {
                        "not-on-host"
                    } else {
                        "error"
                    }
                    .into();
                }
            }
        });
        if let Some(after) = retry {
            self.mark(root, after);
        }
    }

    /// Follow the host's events; `board-changed` for a project we have syncs it right away.
    fn follow_events(&self) {
        let mut backoff = Duration::from_secs(2);
        let mut last_id: Option<String> = None;
        let mut last_url = String::new();
        // The last catch-up round; a stream that drops at once must not sync everything every 2 s.
        let mut last_full: Option<Instant> = None;
        // Since when the host can't be reached, and whether the window was told.
        let mut down: Option<Instant> = None;
        let mut told = false;
        loop {
            if !self.enabled() || remote::load_config().is_none() {
                (down, told) = (None, false);
            } else if !told && down.is_some_and(|t| t.elapsed() >= UNREACHABLE_AFTER) {
                told = true;
                self.notify_window("hostUnreachable", "tCon host unreachable", &format!(
                    "No answer for {} minutes: agents there may need you without being able to say so.",
                    UNREACHABLE_AFTER.as_secs() / 60
                ));
            }
            let cfg = match remote::load_config() {
                Some(c) if self.enabled() => c,
                _ => {
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }
            };
            if cfg.url != last_url {
                last_url = cfg.url.clone();
                last_id = None;
            }
            let generation = self.generation.load(Ordering::Relaxed);
            match HttpHost::new(cfg).events(last_id.as_deref()) {
                Ok(mut stream) => {
                    (down, told) = (None, false);
                    {
                        let mut sh = self.shared.lock();
                        sh.connected = true;
                        sh.error.clear();
                    }
                    let up = Instant::now();
                    // Catch up on what changed while we were away (not again within 30 s).
                    if last_full.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
                        last_full = Some(up);
                        self.mark_all(Duration::ZERO);
                    }
                    self.emit();
                    while self.enabled() && self.generation.load(Ordering::Relaxed) == generation {
                        match stream.read() {
                            Ok(Some(ev)) => {
                                if ev.id.is_some() {
                                    last_id = ev.id.clone();
                                }
                                self.on_event(&ev.event, &ev.data);
                            }
                            Ok(None) => {}
                            Err(e) => {
                                self.shared.lock().error = e;
                                break;
                            }
                        }
                    }
                    self.shared.lock().connected = false;
                    self.emit();
                    // Only a stream that stayed up a while counts as healthy (a proxy that closes
                    // event streams at once keeps backing off instead of reconnecting every 2 s).
                    if up.elapsed() >= Duration::from_secs(30) {
                        backoff = Duration::from_secs(2);
                    }
                }
                Err(e) => {
                    down.get_or_insert_with(Instant::now);
                    let mut sh = self.shared.lock();
                    let changed = sh.connected || sh.error != e;
                    sh.connected = false;
                    sh.error = e;
                    drop(sh);
                    if changed {
                        self.emit();
                    }
                }
            }
            if self.generation.load(Ordering::Relaxed) == generation {
                std::thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(60));
            }
        }
    }

    /// The window already notifies about this one: an agent change on the board of an open
    /// project, which sync brings here.
    fn board_reports(&self, v: &serde_json::Value) -> bool {
        let (Some(kind), Some(host_root)) = (v["kind"].as_str(), v["root"].as_str()) else {
            return false;
        };
        let open = self.shared.lock().open.clone();
        is_agent_change(kind)
            && open
                .iter()
                .any(|r| tcon_core::sync::engine::load_state(Path::new(r)).host_root == host_root)
    }

    fn notify_window(&self, kind: &str, title: &str, body: &str) {
        let v = serde_json::json!({"kind": kind, "title": title, "body": body});
        let _ = self.app.emit(NOTIFY_EVENT, v);
    }

    fn on_event(&self, event: &str, data: &str) {
        match event {
            "board-changed" => {
                let host_root = serde_json::from_str::<serde_json::Value>(data)
                    .ok()
                    .and_then(|v| v["root"].as_str().map(str::to_string))
                    .unwrap_or_default();
                let mine: Vec<String> = self
                    .shared
                    .lock()
                    .projects
                    .values()
                    .filter(|p| !p.host_root.is_empty() && p.host_root == host_root)
                    .map(|p| p.root.clone())
                    .collect();
                for r in mine {
                    self.mark(&r, Duration::from_millis(300));
                }
            }
            "resync" => self.mark_all(Duration::ZERO),
            // Only work that runs on the host: the desktop notifies about its own agents itself.
            "notify" => {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(data)
                    && v["host"] == true
                    && !self.board_reports(&v)
                {
                    let _ = self.app.emit(NOTIFY_EVENT, v);
                }
            }
            _ => {}
        }
    }

    /// The host changed: reconnect the event stream and sync everything.
    fn host_changed(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        {
            let mut sh = self.shared.lock();
            sh.connected = false;
            sh.error.clear();
            for p in sh.projects.values_mut() {
                p.state = "waiting".into();
                p.error.clear();
            }
        }
        self.mark_all(Duration::ZERO);
        self.emit();
    }
}

fn is_offline(e: &str) -> bool {
    e.contains("unreachable") || e.contains("resolve") || e.contains("read failed")
}

/// The notification kinds the window raises itself from a card's `agent` value.
fn is_agent_change(kind: &str) -> bool {
    matches!(
        kind,
        "agentBlocked" | "agentFailed" | "agentFinished" | "agentInterrupted"
    )
}

pub type BoardSyncState = Arc<BoardSync>;

#[tauri::command]
pub fn board_sync_set(
    state: State<'_, BoardSyncState>,
    roots: Vec<String>,
    recent: Vec<String>,
    enabled: bool,
    register: bool,
) -> Snapshot {
    state.inner().set(roots, recent, enabled, register);
    state.snapshot()
}

#[tauri::command]
pub fn board_sync_status(state: State<'_, BoardSyncState>) -> Snapshot {
    state.snapshot()
}

/// Sync one project (or all) now.
#[tauri::command]
pub fn board_sync_now(state: State<'_, BoardSyncState>, root: Option<String>) {
    match root {
        Some(r) => state.mark(&r, Duration::ZERO),
        None => state.mark_all(Duration::ZERO),
    }
}

/// Sync a project, then start one of its cards on the host.
#[tauri::command]
pub async fn board_sync_start(
    root: String,
    id: String,
    mode: String,
) -> Result<remote::HostStart, String> {
    tauri::async_runtime::spawn_blocking(move || {
        remote::start_on_host(Path::new(&root), &id, &mode)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Move cards and their task branches to the host (`tcon_core::sync::handoff`).
#[tauri::command]
pub async fn board_sync_handoff(
    root: String,
    ids: Vec<String>,
) -> Result<tcon_core::sync::handoff::Sent, String> {
    tauri::async_runtime::spawn_blocking(move || {
        tcon_core::sync::handoff::send(Path::new(&root), &ids)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Set the host after checking the URL and the token against it. The token is written to
/// `~/.tcon/sync-host.json` (0600) and never returned.
#[tauri::command]
pub async fn board_sync_connect(
    state: State<'_, BoardSyncState>,
    url: String,
    token: String,
) -> Result<Snapshot, String> {
    let url = remote::normalize_url(&url)?;
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("paste the host's token (`tcon-host token` on the host)".into());
    }
    let cfg = HostConfig { url, token };
    let check = cfg.clone();
    tauri::async_runtime::spawn_blocking(move || {
        HttpHost::new(check).rpc(
            "projects_match",
            &serde_json::json!({"name": "", "byName": false}),
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    remote::save_config(&cfg)?;
    state.host_changed();
    Ok(state.snapshot())
}

/// Forget the host. Boards stay as they are; `tcon sync connect` sets it again.
#[tauri::command]
pub fn board_sync_disconnect(state: State<'_, BoardSyncState>) -> Result<Snapshot, String> {
    remote::remove_config()?;
    state.host_changed();
    Ok(state.snapshot())
}
