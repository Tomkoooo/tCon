//! tcon-host: tCon's headless server. It serves the task boards of the projects under a work
//! folder over HTTP (`docs/host-api.md`), pushes live changes as Server-Sent Events, and runs
//! Claude agents in tmux, so agents work without the desktop app.
//!
//! - [`rpc`]: `POST /api/rpc/<command>`, the command allowlist.
//! - [`auth`]: bearer token, `Origin` check, failed-login rate limit.
//! - [`events`]: file watcher → `board-changed`, agent changes → `agent`.
//! - [`runner`]: tmux sessions for agents (start, stop, resume, tail, reaper).
//! - [`devices`], [`remote`]: paired devices (keys, scopes, sessions), `docs/remote-security.md`.
//! - [`desktop`], [`listen`], [`term`]: host mode inside the desktop app (its projects, agents
//!   and terminals; loopback / tailnet listener; terminal sharing over a WebSocket).
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use futures_util::Stream;
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::{ServeDir, ServeFile};

pub mod auth;
pub mod desktop;
pub mod devices;
pub mod error;
pub mod events;
pub mod limits;
pub mod listen;
pub mod projects;
pub mod remote;
pub mod rpc;
pub mod runner;
pub mod term;
pub mod token;

use error::ApiError;
use events::{Bus, Watchers};
use runner::{BusSink, Runner};
use tcon_core::agent::pump::{self, PumpReport};

/// How often the reaper checks host agents (and picks up new projects to watch).
pub const REAP_EVERY: Duration = Duration::from_secs(30);

pub struct AppState {
    /// Canonical work folder; every `root` must be inside it.
    pub work: PathBuf,
    pub token: String,
    pub allow_origins: Vec<String>,
    pub limiter: auth::Limiter,
    pub bus: Bus,
    pub watchers: Arc<Watchers>,
    pub runner: Runner,
    /// One pump at a time, so two triggers never start the same task twice.
    pub limits: limits::Limits,
    asked_resume: parking_lot::Mutex<std::collections::HashSet<String>>,
    /// Tasks `restore` already tried to resume automatically (once per run).
    tried_resume: parking_lot::Mutex<std::collections::HashSet<String>>,
    pump_lock: parking_lot::Mutex<()>,
    review: tcon_core::agent::review::ReviewDriver,
    /// Host mode in the desktop app: projects, agents and terminals come from there.
    pub desktop: Option<desktop::DesktopRef>,
    /// Paired devices (pairing endpoints and session tokens); `None` = host token only.
    pub remote: Option<Arc<remote::Remote>>,
    /// `Host` header rule of a desktop listener (DNS rebinding).
    pub host_rule: Option<listen::HostRule>,
    /// Who controls which shared terminal.
    pub terms: term::Controls,
}

#[derive(Default)]
pub struct Options {
    pub work: PathBuf,
    pub token: String,
    pub allow_origins: Vec<String>,
    pub tmux_socket: Option<String>,
    pub claude: String,
    pub home: PathBuf,
    pub desktop: Option<desktop::DesktopRef>,
    pub remote: Option<Arc<remote::Remote>>,
    pub host_rule: Option<listen::HostRule>,
}

impl AppState {
    pub fn new(o: Options) -> Result<Arc<Self>, String> {
        let work = o
            .work
            .canonicalize()
            .map_err(|e| format!("work folder {}: {e}", o.work.display()))?;
        let bus = events::bus();
        let watchers = Watchers::start(bus.clone());
        let runner = Runner::new(o.tmux_socket, o.claude, o.home.clone(), bus.clone());
        Ok(Arc::new(Self {
            work,
            token: o.token,
            allow_origins: o.allow_origins,
            limiter: auth::Limiter::default(),
            bus,
            watchers,
            runner,
            limits: limits::Limits::new(o.home),
            asked_resume: Default::default(),
            tried_resume: Default::default(),
            pump_lock: parking_lot::Mutex::new(()),
            review: Default::default(),
            desktop: o.desktop,
            remote: o.remote,
            host_rule: o.host_rule,
            terms: Default::default(),
        }))
    }

    /// The projects clients may use: the work folder's, or the desktop's open projects.
    pub fn projects(&self) -> Vec<projects::Project> {
        match &self.desktop {
            Some(d) => projects::from_list(&d.projects()),
            None => projects::list(&self.work),
        }
    }

    /// Check a client-supplied project root (see [`projects::resolve_root`]).
    pub fn root(&self, root: &str) -> Result<String, ApiError> {
        match &self.desktop {
            Some(d) => projects::resolve_in_list(&d.projects(), root),
            None => projects::resolve_root(&self.work, root),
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
        for p in projects::list(&self.work) {
            self.watchers.ensure(&p.root);
            self.runner.reap(&p.root);
            self.limits.scan(&self.runner, &p.root);
            self.limits.resume_due(&self.runner, &p.root);
            self.pump(&p.root, false);
        }
    }

    /// Continue interrupted agents (host restarted, tmux server gone) when the board's
    /// `resumeInterrupted` is `auto`; with `ask` they stay `interrupted` for a person (or agent)
    /// to resume, and an `agent.interrupted` event says so once. Each task is tried once per run.
    pub fn restore(&self, root: &str) -> Vec<String> {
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
        let ids = tcon_core::agent::restore::restorable(&state, &self.runner.live(root), &asked);
        let mut resumed = vec![];
        for id in ids {
            if auto {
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
        if r.started.is_some() || !r.fixes_queued.is_empty() {
            // New cards may have joined the queue.
            let more = pump::pump_gated(root, &self.runner, &sink, Some(&self.limits.usage), false);
            report.started.extend(more.started);
            report.failed.extend(more.failed);
        }
        report
    }

    /// Startup: watch every project and adopt agent sessions that survived a host restart.
    pub fn adopt_all(&self) {
        for p in projects::list(&self.work) {
            self.watchers.ensure(&p.root);
            self.runner.adopt(&p.root);
            self.runner.reap(&p.root);
            self.restore(&p.root);
        }
    }
}

async fn list_projects(State(st): State<Arc<AppState>>) -> Json<Vec<projects::Project>> {
    Json(st.projects())
}

async fn events(
    State(st): State<Arc<AppState>>,
    Extension(caller): Extension<remote::Caller>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = st.bus.subscribe();
    // Paired devices are listed while connected and cut off when revoked.
    let (guard, kill) = match &st.remote {
        Some(r) => {
            let (g, k) = r.connect(&caller, "events");
            (Some(g), Some(k))
        }
        None => (None, None),
    };
    let stream =
        futures_util::stream::unfold((rx, kill, guard), |(mut rx, mut kill, guard)| async move {
            loop {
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
                    _ = killed => return None,
                    ev = rx.recv() => match ev {
                        Ok(ev) => {
                            return Some((
                                Ok(Event::default().event(ev.name).data(ev.data.to_string())),
                                (rx, kill, guard),
                            ));
                        }
                        Err(RecvError::Lagged(_)) => continue,
                        Err(RecvError::Closed) => return None,
                    },
                }
            }
        });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("not found")
}

/// The HTTP app: `/api/*` behind the guard, and the web app from `web` (SPA fallback).
pub fn router(st: Arc<AppState>, web: Option<PathBuf>) -> Router {
    let guarded = Router::new()
        .route("/projects", get(list_projects))
        .route("/rpc/{cmd}", post(rpc::rpc))
        .route("/events", get(events))
        .route("/term", get(term::term))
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
