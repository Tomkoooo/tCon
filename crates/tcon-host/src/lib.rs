//! tcon-host: tCon's headless server. It serves the task boards of the projects under a work
//! folder over HTTP (`docs/host-api.md`), pushes live changes as Server-Sent Events, and runs
//! Claude agents in tmux, so agents work without the desktop app.
//!
//! - [`rpc`]: `POST /api/rpc/<command>`, the command allowlist.
//! - [`auth`]: bearer token, `Origin` check, failed-login rate limit.
//! - [`events`]: file watcher → `board-changed`, agent changes → `agent`.
//! - [`runner`]: tmux sessions for agents (start, stop, resume, tail, reaper).
//! - [`devices`], [`remote`]: paired devices (keys, scopes, sessions), `docs/remote-security.md`.
//! - [`desktop`], [`listen`], [`desktop_term`]: host mode inside the desktop app (its projects, agents
//!   and terminals; loopback / tailnet listener; terminal sharing over a WebSocket).
//! - [`term`], [`termws`]: terminals in tmux, attached over a WebSocket; answering agents.
//! - [`watch`]: live terminal output of the agents whose card a client has open.
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::Json;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use futures_util::{Stream, StreamExt};
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::{ServeDir, ServeFile};

pub mod appearance;
pub mod auth;
pub mod desktop;
pub mod desktop_term;
pub mod devices;
pub mod error;
pub mod events;
pub mod limits;
pub mod listen;
pub mod notify;
pub mod projects;
pub mod push;
pub mod remote;
pub mod rpc;
pub mod runner;
pub mod selfupdate;
pub mod term;
pub mod termws;
pub mod token;
#[cfg(unix)]
pub mod tools;
pub mod update;
pub mod watch;
mod workspace;

use error::ApiError;
use events::{Bus, Watchers};
use runner::{BusSink, Runner};
use tcon_core::agent::pump::{self, PumpReport};
use tcon_core::agent::window::{self, Closer};
use tcon_core::freshen::{Freshness, Store};

/// How often watched agents' terminals are tailed for `agent.output`.
pub const OUTPUT_EVERY: Duration = Duration::from_secs(1);

/// How often the reaper checks host agents (and picks up new projects to watch).
pub const REAP_EVERY: Duration = Duration::from_secs(30);

pub struct AppState {
    /// Canonical work folder; every `root` must be inside it.
    pub work: PathBuf,
    pub token: String,
    pub allow_origins: Vec<String>,
    /// Terminals (`/api/term/ws`, `term_*`) are served; `--no-terminals` turns them off.
    pub terminals: bool,
    pub limiter: auth::Limiter,
    pub bus: Bus,
    pub watchers: Arc<Watchers>,
    pub runner: Runner,
    pub watches: watch::Watches,
    /// Notifications and Web Push (`notify`, `push`).
    pub notifier: Arc<notify::Notifier>,
    /// One pump at a time, so two triggers never start the same task twice.
    pub limits: limits::Limits,
    /// Home folder (`~/.tcon/settings.json` lives under it).
    pub home: PathBuf,
    asked_resume: parking_lot::Mutex<std::collections::HashSet<String>>,
    /// Tasks `restore` already tried to resume automatically (once per run).
    tried_resume: parking_lot::Mutex<std::collections::HashSet<String>>,
    pump_lock: parking_lot::Mutex<()>,
    /// Scheduled agents told to save because their window closed.
    closer: parking_lot::Mutex<Closer>,
    /// The `tcon` socket, once [`AppState::serve_tools`] ran.
    #[cfg(unix)]
    socket: std::sync::OnceLock<tcon_core::tools::ipc::Server>,
    review: tcon_core::agent::review::ReviewDriver,
    /// Host mode in the desktop app: projects, agents and terminals come from there.
    pub desktop: Option<desktop::DesktopRef>,
    /// Paired devices (pairing endpoints and session tokens); `None` = host token only.
    pub remote: Option<Arc<remote::Remote>>,
    /// `Host` header rule of a desktop listener (DNS rebinding).
    pub host_rule: Option<listen::HostRule>,
    /// Who controls which shared terminal.
    pub terms: desktop_term::Controls,
    /// The served phone app (`--web`); its `version.json` is reported by `/api/info`.
    pub web: Option<PathBuf>,
    /// Self-update setup; None when this host can't update itself (see `update`).
    pub update: Option<update::Config>,
    pub update_state: parking_lot::Mutex<update::UpdateState>,
    /// Registered (by remote) projects and their on-demand clones.
    pub checkouts: projects::Checkouts,
    pub checkout_ttl: Option<Duration>,
}

#[derive(Default)]
pub struct Options {
    pub work: PathBuf,
    pub token: String,
    pub allow_origins: Vec<String>,
    pub terminals: bool,
    pub tmux_socket: Option<String>,
    pub claude: String,
    pub home: PathBuf,
    pub desktop: Option<desktop::DesktopRef>,
    pub remote: Option<Arc<remote::Remote>>,
    pub host_rule: Option<listen::HostRule>,
    pub web: Option<PathBuf>,
    pub update: Option<update::Config>,
    /// Folder for on-demand clones of registered projects (default `~/.tcon/checkouts`).
    pub checkouts: Option<PathBuf>,
    /// Delete a clone this long after its last agent ended; `None` keeps clones.
    pub checkout_ttl: Option<Duration>,
    /// Accept local paths as project remotes (tests, single machine).
    pub allow_local_remotes: bool,
    /// This binary, so agents and terminals start Claude with its SessionStart hook.
    pub hook_exe: Option<PathBuf>,
}

impl AppState {
    pub fn new(o: Options) -> Result<Arc<Self>, String> {
        let work = o
            .work
            .canonicalize()
            .map_err(|e| format!("work folder {}: {e}", o.work.display()))?;
        let layout = match o.checkouts {
            Some(dir) => tcon_core::checkout::Layout::new(dir),
            None => tcon_core::checkout::Layout::default_for(&o.home),
        };
        std::fs::create_dir_all(&layout.checkouts)
            .map_err(|e| format!("checkouts folder {}: {e}", layout.checkouts.display()))?;
        let layout = tcon_core::checkout::Layout::new(
            layout.checkouts.canonicalize().map_err(|e| e.to_string())?,
        );
        let checkouts = projects::Checkouts {
            layout,
            registry: tcon_core::checkout::Registry::default_for(&o.home),
            allow_local: o.allow_local_remotes,
        };
        let bus = events::bus();
        let notifier = Arc::new(notify::Notifier::new(o.home.join(".tcon"), bus.clone()));
        let watchers = Watchers::start(bus.clone());
        let mut runner = Runner::new(o.tmux_socket, o.claude, o.home.clone(), bus.clone());
        runner.checkouts = Some(checkouts.clone());
        runner.hook_exe = o.hook_exe;
        Ok(Arc::new(Self {
            work,
            token: o.token,
            allow_origins: o.allow_origins,
            terminals: o.terminals,
            limiter: auth::Limiter::default(),
            bus,
            watchers,
            runner,
            watches: Default::default(),
            notifier,
            limits: limits::Limits::new(o.home.clone()),
            home: o.home,
            asked_resume: Default::default(),
            tried_resume: Default::default(),
            pump_lock: parking_lot::Mutex::new(()),
            closer: Default::default(),
            #[cfg(unix)]
            socket: Default::default(),
            review: Default::default(),
            desktop: o.desktop,
            remote: o.remote,
            host_rule: o.host_rule,
            terms: Default::default(),
            web: o.web,
            update: o.update,
            update_state: parking_lot::Mutex::new(update::UpdateState {
                state: "idle".into(),
                ..Default::default()
            }),
            checkouts,
            checkout_ttl: o.checkout_ttl,
        }))
    }

    /// The projects clients may use: the work folder's, or the desktop's open projects.
    pub fn projects(&self) -> Vec<projects::Project> {
        match &self.desktop {
            Some(d) => projects::from_list(&d.projects()),
            None => {
                let mut list = projects::list_all(&self.work, &self.checkouts);
                let mut code = Store::default_for(&self.home).load();
                for p in &mut list {
                    p.code = code.remove(&p.root);
                }
                list
            }
        }
    }

    /// Check one project's code now: fetch and fast-forward, or (registered and not cloned)
    /// see that the remote answers. Never in the desktop app: those folders are the user's.
    pub fn check_code(&self, root: &str) -> Option<Freshness> {
        if self.desktop.is_some() {
            return None;
        }
        let dir = Path::new(root);
        let registered = self.checkouts.repo_of(root);
        let f = match &registered {
            Some(repo) if !dir.join(".git").exists() => {
                tcon_core::freshen::probe(root, &repo.remote)
            }
            _ => tcon_core::freshen::freshen(dir, tcon_core::freshen::may_update(root)),
        };
        self.runner.record_code(&f);
        Some(f)
    }

    /// The periodic check of every project (`--fetch-every`).
    pub fn sweep_code(&self) {
        if self.desktop.is_some() {
            return;
        }
        let roots: Vec<String> = self.projects().into_iter().map(|p| p.root).collect();
        Store::default_for(&self.home).retain(&roots);
        for root in roots {
            self.check_code(&root);
        }
    }

    /// Check a client-supplied project root (see [`projects::resolve_root`]).
    pub fn root(&self, root: &str) -> Result<String, ApiError> {
        match &self.desktop {
            Some(d) => projects::resolve_in_list(&d.projects(), root),
            None => projects::resolve_root(&self.work, &self.checkouts, root),
        }
    }

    /// Watch every project's board (the desktop listener calls this; the headless host's
    /// [`sweep`](Self::sweep) does it too).
    pub fn watch_projects(&self) {
        for p in self.projects() {
            self.watchers.ensure(&p.root);
        }
    }

    /// Watch every project and reap host agents whose tmux session ended.
    pub fn sweep(&self) {
        for p in self.projects() {
            self.watchers.ensure(&p.root);
            let mut gone = self.runner.reap(&p.root);
            self.runner.reap_terminals(&p.root, term::IDLE_REAP);
            gone.extend(self.reconcile(&p.root));
            self.restore(&p.root, Some(&gone));
            self.limits.scan(&self.runner, &p.root);
            self.limits.resume_due(&self.runner, &p.root);
            self.schedule_tick(&p.root);
            self.pump(&p.root, false);
        }
        self.sweep_checkouts();
    }

    /// Scheduled agents whose time window closed: tell them to save, and after the grace time
    /// stop them and queue them for the next window. The desktop app does this itself.
    pub fn schedule_tick(&self, root: &str) {
        use tcon_core::agent::pump::AgentLauncher;
        if self.desktop.is_some() {
            return;
        }
        let state = tcon_core::tasks::load(root);
        // Cards with a desktop terminal are the desktop's.
        let tasks: Vec<_> = state
            .tasks
            .into_iter()
            .filter(|t| t.pane_id.is_empty() || t.pane_id.starts_with(runner::PANE_PREFIX))
            .filter(|t| tcon_core::machine::runs_here(t.runner(), &self.machine()))
            .collect();
        if tasks.iter().all(|t| t.schedule().is_empty()) {
            return;
        }
        let s = &state.board.settings;
        let steps = self.closer.lock().steps(
            root,
            &tasks,
            window::open_at(s, window::now()),
            &self.runner.live(root),
            i64::from(s.schedule_grace_min) * 60_000,
            self.limits.now_ms(),
        );
        for step in steps {
            match step {
                window::Step::Warn(id) => {
                    // Text typed into a permission prompt would answer it.
                    if matches!(self.runner.agent_prompt(root, &id), Ok(None)) {
                        let msg = window::save_message(s.schedule_grace_min);
                        let _ = self.runner.nudge(root, &id, &msg);
                    }
                }
                window::Step::Stop(id) | window::Step::Park(id) => {
                    let _ = self.runner.park(root, &id);
                }
            }
        }
    }

    /// Release the leases of agents that ended, then delete clones that stayed idle past the
    /// TTL and hold nothing unpushed (`checkout::dispose` refuses otherwise).
    pub fn sweep_checkouts(&self) {
        use tcon_core::agent::pump::AgentLauncher;
        let c = &self.checkouts;
        for r in c.registry.load() {
            let root = c.layout.dir_of(&r.id);
            let live = self.runner.live(&root.to_string_lossy());
            for key in tcon_core::checkout::leases(&c.layout, &r.id) {
                // A fresh lease may be ahead of its tmux session by a moment.
                if !live.contains(&key)
                    && tcon_core::checkout::lease_age(&c.layout, &r.id, &key) > 60
                {
                    tcon_core::checkout::release(&c.layout, &r.id, &key);
                }
            }
            let Some(ttl) = self.checkout_ttl else {
                continue;
            };
            if tcon_core::checkout::state(&c.layout, &r.id) != tcon_core::checkout::State::Present {
                continue;
            }
            if tcon_core::checkout::status_idle(&c.layout, &r.id) >= ttl.as_secs() {
                let _ = self.dispose_checkout(&r.id);
            }
        }
    }

    /// Delete the clone of a registered project if that loses nothing.
    pub fn dispose_checkout(&self, id: &str) -> Result<bool, Vec<String>> {
        let dir = self.checkouts.layout.dir_of(id);
        tcon_core::checkout::dispose(&self.checkouts.layout, id, &|b| {
            tcon_core::checkout::pr_merged(&dir, b)
        })
    }

    /// Continue interrupted agents (host restarted, tmux server gone) when the board's
    /// `resumeInterrupted` is `auto`; with `ask` they stay `interrupted` for a person (or agent)
    /// to resume, and an `agent.interrupted` event says so once. Each task is tried once per run.
    /// `only` limits it to those ids (the sweep: what it just found dead).
    pub fn restore(&self, root: &str, only: Option<&[String]>) -> Vec<String> {
        use tcon_core::agent::pump::AgentLauncher;
        let state = tcon_core::tasks::load(root);
        let auto = state.board.settings.resume_interrupted == "auto";
        let asked = if auto {
            &self.tried_resume
        } else {
            &self.asked_resume
        }
        .lock()
        .clone();
        let ids = tcon_core::agent::restore::restorable(
            &state,
            &self.runner.live(root),
            &asked,
            &self.machine(),
        );
        let mut resumed = vec![];
        for id in ids {
            if only.is_some_and(|o| !o.contains(&id)) {
                continue;
            }
            // Scheduled cards run unattended: never wait for someone to say resume.
            let scheduled = state
                .tasks
                .iter()
                .any(|t| t.id == id && !t.schedule().is_empty());
            if auto || scheduled {
                self.tried_resume.lock().insert(id.clone());
                if self.runner.resume(root, &id, None).is_ok() {
                    resumed.push(id);
                }
            } else {
                self.asked_resume.lock().insert(id.clone());
                let _ = self.bus.send(events::HostEvent {
                    name: "agent.interrupted",
                    data: serde_json::json!({ "root": root, "id": id }),
                });
            }
        }
        resumed
    }

    /// The runner id of cards this process starts: the desktop's own when the app serves the
    /// API, else the host (see `tcon_core::machine`).
    pub fn machine(&self) -> String {
        if self.desktop.is_some() {
            tcon_core::machine::me()
        } else {
            tcon_core::machine::HOST.into()
        }
    }

    /// A desktop app on this machine serves the `tcon` socket: its panes and agents are its own.
    fn app_running(&self) -> bool {
        #[cfg(unix)]
        {
            use tcon_core::tools::ipc::State;
            self.socket
                .get()
                .is_some_and(|s| s.check() == State::OtherOwner)
        }
        #[cfg(not(unix))]
        false
    }

    /// Mark agents that no process runs any more `interrupted` (cards the tmux reaper doesn't
    /// know: started by a desktop app or by hand). Left to the app while one runs.
    pub fn reconcile(&self, root: &str) -> Vec<String> {
        use tcon_core::agent::pump::AgentLauncher;
        if self.desktop.is_some() || self.app_running() {
            return vec![];
        }
        let live = self.runner.live(root);
        let ids =
            tcon_core::agent::reconcile::reconcile(root, &self.runner.home, &live, &self.machine());
        for id in &ids {
            let _ = self.bus.send(events::agent(root, id, "interrupted"));
        }
        ids
    }

    /// Start what the run queue allows in `root` (see `tcon_core::agent::pump`). In the desktop
    /// app the desktop's own queue does this; the report is then empty.
    pub fn pump(&self, root: &str, one_shot: bool) -> PumpReport {
        if let Some(d) = &self.desktop {
            let _ = d.agent(root, "", desktop::AgentAction::Pump { one_shot });
            return PumpReport::default();
        }
        let _g = self.pump_lock.lock();
        let sink = BusSink(self.bus.clone());
        let mut report = pump::pump_gated(
            root,
            &self.runner,
            &sink,
            Some(&self.limits.usage),
            one_shot,
        );
        // The review agent: fix tasks, waiting reviewers, landing and (auto mode) integration.
        let stamp = chrono::Local::now().format("%Y%m%d%H%M%S").to_string();
        let r = self.review.tick(
            root,
            &runner::HostReview(&self.runner),
            &sink,
            self.limits.usage.now_ms(),
            &stamp,
        );
        if r.started.is_some() || r.shipped.is_some() || !r.fixes_queued.is_empty() {
            // New cards may have joined the queue.
            let more = pump::pump_gated(root, &self.runner, &sink, Some(&self.limits.usage), false);
            report.started.extend(more.started);
            report.failed.extend(more.failed);
        }
        report
    }

    /// Send `agent.output` for the agents clients are watching.
    pub fn tail_watched(&self) {
        self.watches.tick(&self.runner, &self.bus);
    }

    /// Start following the event bus for notifications (once, after [`AppState::adopt_all`]).
    pub fn start_notifier(&self) {
        for p in projects::list(&self.work) {
            self.notifier.observe(&p.root);
        }
        let n = self.notifier.clone();
        std::thread::spawn(move || n.run());
    }

    /// Startup: watch every project and adopt agent sessions that survived a host restart.
    pub fn adopt_all(&self) {
        for p in self.projects() {
            self.watchers.ensure(&p.root);
            self.runner.adopt(&p.root);
            self.runner.reap(&p.root);
            self.reconcile(&p.root);
            self.schedule_tick(&p.root);
            self.restore(&p.root, None);
        }
    }
}

/// `GET /api/info`: this host's version, the web app it serves and the update state.
async fn info(State(st): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(st.info())
}

async fn list_projects(State(st): State<Arc<AppState>>) -> Json<Vec<projects::Project>> {
    Json(st.projects())
}

async fn appearance(State(st): State<Arc<AppState>>) -> Json<appearance::Appearance> {
    Json(appearance::read(&st.home))
}

#[derive(serde::Deserialize)]
struct EventsQuery {
    since: Option<String>,
}

fn sse(ev: &events::Stamped) -> Event {
    let e = Event::default().event(ev.name).data(ev.data.to_string());
    if ev.id == 0 {
        e
    } else {
        e.id(ev.id.to_string())
    }
}

/// `GET /api/events`: replays what the client missed since `Last-Event-ID` (or `?since=`), then
/// streams live; a `resync` event tells it to reload instead.
async fn events(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
    Extension(caller): Extension<remote::Caller>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let last = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or(q.since)
        .and_then(|s| s.trim().parse::<u64>().ok());
    let (replay, rx) = st.bus.subscribe_since(last);
    let first: Vec<Result<Event, Infallible>> = match replay {
        // Sets the client's last event id, so its first reconnect already resumes.
        events::Replay::Fresh(cursor) => vec![Ok(Event::default()
            .event("hello")
            .data("{}")
            .id(cursor.to_string()))],
        events::Replay::Events(evs) => evs.iter().map(|e| Ok(sse(e))).collect(),
        events::Replay::Resync => vec![Ok(sse(&events::Stamped {
            id: 0,
            event: events::resync(),
        }))],
    };
    // Paired devices are listed while connected and cut off when revoked.
    let (guard, kill) = match &st.remote {
        Some(r) => {
            let (g, k) = r.connect(&caller, "events");
            (Some(g), Some(k))
        }
        None => (None, None),
    };
    let live =
        futures_util::stream::unfold((rx, kill, guard), |(mut rx, mut kill, guard)| async move {
            let killed = async {
                match kill.as_mut() {
                    Some(k) => loop {
                        if *k.borrow_and_update() || k.changed().await.is_err() {
                            return;
                        }
                    },
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = killed => None,
                ev = rx.recv() => match ev {
                    Ok(ev) => Some((Ok(sse(&ev)), (rx, kill, guard))),
                    // Too slow to keep up: events were dropped, so the client must reload.
                    Err(RecvError::Lagged(_)) => Some((
                        Ok(sse(&events::Stamped {
                            id: 0,
                            event: events::resync(),
                        })),
                        (rx, kill, guard),
                    )),
                    Err(RecvError::Closed) => None,
                },
            }
        });
    let stream = futures_util::stream::iter(first).chain(live);
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("not found")
}

/// The HTTP app: `/api/*` behind the guard, and the web app from `web` (SPA fallback).
pub fn router(st: Arc<AppState>, web: Option<PathBuf>) -> Router {
    let guarded = Router::new()
        .route("/info", get(info))
        .route("/projects", get(list_projects))
        .route("/appearance", get(appearance))
        .route(
            "/rpc/{cmd}",
            // A handoff carries a git bundle (base64), far over the default 2 MB.
            post(rpc::rpc).layer(DefaultBodyLimit::max(
                tcon_core::sync::handoff::MAX_BUNDLE_BYTES / 3 * 4 + 64 * 1024,
            )),
        )
        .route("/events", get(events))
        .route("/term", get(desktop_term::term))
        .route("/term/ws", get(termws::ws))
        .fallback(api_not_found)
        .layer(axum::middleware::from_fn_with_state(
            st.clone(),
            auth::guard,
        ));
    // Pairing and opening a session come before any token: rate limit and Origin only.
    let open = Router::new()
        .route("/pair", post(auth::pair))
        .route("/session", post(auth::session))
        .layer(axum::middleware::from_fn_with_state(
            st.clone(),
            auth::open_guard,
        ));
    let app = Router::new()
        .nest("/api", open.merge(guarded))
        .with_state(st.clone());
    let app = match web {
        Some(dir) => {
            let index = dir.join("index.html");
            app.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
        }
        None => app.fallback(api_not_found),
    };
    app.layer(axum::middleware::from_fn_with_state(st, listen::host_guard))
}
