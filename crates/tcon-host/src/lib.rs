//! tcon-host: tCon's headless server. It serves the task boards of the projects under a work
//! folder over HTTP (`docs/host-api.md`), pushes live changes as Server-Sent Events, and runs
//! Claude agents in tmux, so agents work without the desktop app.
//!
//! - [`rpc`]: `POST /api/rpc/<command>`, the command allowlist.
//! - [`auth`]: bearer token, `Origin` check, failed-login rate limit.
//! - [`events`]: file watcher → `board-changed`, agent changes → `agent`.
//! - [`runner`]: tmux sessions for agents (start, stop, resume, tail, reaper).
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use futures_util::Stream;
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::{ServeDir, ServeFile};

pub mod auth;
pub mod error;
pub mod events;
pub mod limits;
pub mod projects;
pub mod rpc;
pub mod runner;
pub mod token;
#[cfg(unix)]
pub mod tools;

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
    /// The `tcon` socket, once [`AppState::serve_tools`] ran.
    #[cfg(unix)]
    socket: std::sync::OnceLock<tcon_core::tools::ipc::Endpoint>,
    review: tcon_core::agent::review::ReviewDriver,
}

pub struct Options {
    pub work: PathBuf,
    pub token: String,
    pub allow_origins: Vec<String>,
    pub tmux_socket: Option<String>,
    pub claude: String,
    pub home: PathBuf,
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
            #[cfg(unix)]
            socket: Default::default(),
            review: Default::default(),
        }))
    }

    /// Check a client-supplied project root (see [`projects::resolve_root`]).
    pub fn root(&self, root: &str) -> Result<String, ApiError> {
        projects::resolve_root(&self.work, root)
    }

    /// Watch every project and reap host agents whose tmux session ended.
    pub fn sweep(&self) {
        for p in projects::list(&self.work) {
            self.watchers.ensure(&p.root);
            let mut gone = self.runner.reap(&p.root);
            gone.extend(self.reconcile(&p.root));
            self.restore(&p.root, Some(&gone));
            self.limits.scan(&self.runner, &p.root);
            self.limits.resume_due(&self.runner, &p.root);
            self.pump(&p.root, false);
        }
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
        let ids = tcon_core::agent::restore::restorable(&state, &self.runner.live(root), &asked);
        let mut resumed = vec![];
        for id in ids {
            if only.is_some_and(|o| !o.contains(&id)) {
                continue;
            }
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

    /// A desktop app on this machine serves the `tcon` socket: its panes and agents are its own.
    fn app_running(&self) -> bool {
        #[cfg(unix)]
        return self.socket.get().is_some_and(|e| !e.ensure());
        #[cfg(not(unix))]
        false
    }

    /// Mark agents that no process runs any more `interrupted` (cards the tmux reaper doesn't
    /// know: started by a desktop app or by hand). Left to the app while one runs.
    pub fn reconcile(&self, root: &str) -> Vec<String> {
        use tcon_core::agent::pump::AgentLauncher;
        if self.app_running() {
            return vec![];
        }
        let live = self.runner.live(root);
        let ids = tcon_core::agent::reconcile::reconcile(root, &self.runner.home, &live);
        for id in &ids {
            let _ = self.bus.send(events::agent(root, id, "interrupted"));
        }
        ids
    }

    /// Start what the run queue allows in `root` (see `tcon_core::agent::pump`).
    pub fn pump(&self, root: &str, one_shot: bool) -> PumpReport {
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
            self.reconcile(&p.root);
            self.restore(&p.root, None);
        }
    }
}

async fn list_projects(State(st): State<Arc<AppState>>) -> Json<Vec<projects::Project>> {
    Json(projects::list(&st.work))
}

async fn events(
    State(st): State<Arc<AppState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = st.bus.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    return Some((
                        Ok(Event::default().event(ev.name).data(ev.data.to_string())),
                        rx,
                    ));
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return None,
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
    let api = Router::new()
        .route("/projects", get(list_projects))
        .route("/rpc/{cmd}", post(rpc::rpc))
        .route("/events", get(events))
        .fallback(api_not_found)
        .layer(axum::middleware::from_fn_with_state(
            st.clone(),
            auth::guard,
        ));
    let app = Router::new().nest("/api", api).with_state(st);
    match web {
        Some(dir) => {
            let index = dir.join("index.html");
            app.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
        }
        None => app.fallback(api_not_found),
    }
}
