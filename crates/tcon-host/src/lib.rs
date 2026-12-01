//! tcon-host: tCon's headless server. It serves the task boards of the projects under a work
//! folder over HTTP (`docs/host-api.md`), pushes live changes as Server-Sent Events, and runs
//! Claude agents in tmux, so agents work without the desktop app.
//!
//! - [`rpc`]: `POST /api/rpc/<command>`, the command allowlist.
//! - [`auth`]: bearer token, `Origin` check, failed-login rate limit.
//! - [`events`]: file watcher → `board-changed`, agent changes → `agent`.
//! - [`runner`]: tmux sessions for agents (start, stop, resume, tail, reaper).
//! - [`watch`]: live terminal output of the agents whose card a client has open.
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use futures_util::{Stream, StreamExt};
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::{ServeDir, ServeFile};

pub mod appearance;
pub mod auth;
pub mod error;
pub mod events;
pub mod limits;
pub mod notify;
pub mod projects;
pub mod push;
pub mod rpc;
pub mod runner;
pub mod selfupdate;
pub mod token;
pub mod update;
pub mod watch;

use error::ApiError;
use events::{Bus, Watchers};
use runner::{BusSink, Runner};
use tcon_core::agent::pump::{self, PumpReport};

/// How often watched agents' terminals are tailed for `agent.output`.
pub const OUTPUT_EVERY: Duration = Duration::from_secs(1);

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
    review: tcon_core::agent::review::ReviewDriver,
    /// The served phone app (`--web`); its `version.json` is reported by `/api/info`.
    pub web: Option<PathBuf>,
    /// Self-update setup; None when this host can't update itself (see `update`).
    pub update: Option<update::Config>,
    pub update_state: parking_lot::Mutex<update::UpdateState>,
}

pub struct Options {
    pub work: PathBuf,
    pub token: String,
    pub allow_origins: Vec<String>,
    pub tmux_socket: Option<String>,
    pub claude: String,
    pub home: PathBuf,
    pub web: Option<PathBuf>,
    pub update: Option<update::Config>,
}

impl AppState {
    pub fn new(o: Options) -> Result<Arc<Self>, String> {
        let work = o
            .work
            .canonicalize()
            .map_err(|e| format!("work folder {}: {e}", o.work.display()))?;
        let bus = events::bus();
        let notifier = Arc::new(notify::Notifier::new(o.home.join(".tcon"), bus.clone()));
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
            watches: Default::default(),
            notifier,
            limits: limits::Limits::new(o.home.clone()),
            home: o.home,
            asked_resume: Default::default(),
            tried_resume: Default::default(),
            pump_lock: parking_lot::Mutex::new(()),
            review: Default::default(),
            web: o.web,
            update: o.update,
            update_state: parking_lot::Mutex::new(update::UpdateState {
                state: "idle".into(),
                ..Default::default()
            }),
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
        for p in projects::list(&self.work) {
            self.watchers.ensure(&p.root);
            self.runner.adopt(&p.root);
            self.runner.reap(&p.root);
            self.restore(&p.root);
        }
    }
}

/// `GET /api/info`: this host's version, the web app it serves and the update state.
async fn info(State(st): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(st.info())
}

async fn list_projects(State(st): State<Arc<AppState>>) -> Json<Vec<projects::Project>> {
    Json(projects::list(&st.work))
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
    let live = futures_util::stream::unfold(rx, |mut rx| async move {
        match rx.recv().await {
            Ok(ev) => Some((Ok(sse(&ev)), rx)),
            // Too slow to keep up: events were dropped, so the client must reload.
            Err(RecvError::Lagged(_)) => Some((
                Ok(sse(&events::Stamped {
                    id: 0,
                    event: events::resync(),
                })),
                rx,
            )),
            Err(RecvError::Closed) => None,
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
    let api = Router::new()
        .route("/info", get(info))
        .route("/projects", get(list_projects))
        .route("/appearance", get(appearance))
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
