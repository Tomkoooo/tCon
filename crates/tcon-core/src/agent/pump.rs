//! The run-queue pump: reads the board, asks [`schedule`] what may start, takes those tasks off
//! the queue and starts them through an [`AgentLauncher`] (the host's tmux runner, later the
//! desktop's terminals). Emits the engine events of `docs/architecture/agents.md` on an
//! [`EventSink`]. No tmux or Tauri in here, so it is testable with a fake launcher.
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::{Value, json};

use super::budget::BudgetCheck;
use super::memory::{self, MemInfo};
use super::plans::{self, StreamRef};
use super::schedule::{
    RunMode, SchedInput, SchedTask, StreamInput, plan_meta, preview_groups, schedule,
    schedule_streams,
};
use super::usage::UsageGate;
use super::window;
use crate::machine::{describe, runs_here};
use crate::tasks::{self, BoardState, Task, TaskPatch};

/// Starts agents and says which ones have a live terminal.
pub trait AgentLauncher {
    /// The runner id of the machine the agents start on: only its cards are started.
    fn machine(&self) -> String {
        crate::machine::HOST.into()
    }
    /// Ids of the project's tasks whose agent terminal is alive right now.
    fn live(&self, root: &str) -> HashSet<String>;
    /// Start a work agent for `id` (the launcher updates the task: `running`, pane, session).
    fn start(&self, root: &str, id: &str) -> Result<(), String>;
    /// Start the one agent session of an approved plan's stream: its own worktree and branch,
    /// the stream's open tasks in order. The launcher marks the first open task `running`.
    fn start_stream(&self, _root: &str, _stream: &StreamRef) -> Result<(), String> {
        Err("this launcher can't run plan streams".into())
    }
    /// Memory of the machine now, for the memory guard. `None` = no guard (the desktop).
    fn memory(&self) -> Option<MemInfo> {
        None
    }
}

/// Receives engine events (`queue.changed`, `waiting.changed`, `agent.state`, ...).
pub trait EventSink {
    fn emit(&self, name: &'static str, data: Value);
}

/// Sink that drops everything.
pub struct NullSink;
impl EventSink for NullSink {
    fn emit(&self, _: &'static str, _: Value) {}
}

#[derive(Debug, Default, PartialEq)]
pub struct PumpReport {
    /// Ids started, in order.
    pub started: Vec<String>,
    /// Ids that could not be started (marked `failed`), with the reason.
    pub failed: Vec<(String, String)>,
    /// Why queued tasks are still waiting.
    pub waiting: BTreeMap<String, String>,
    /// Stream keys started, in order.
    pub streams_started: Vec<String>,
    /// Set when the usage reserve held the queue back.
    pub held: Option<BudgetCheck>,
    /// Set when too little free memory held the queue back (`minFreeMemMb`).
    pub memory_held: Option<String>,
}

/// The queue in start order: the board's `run_queue` (queued tasks only), then queued tasks it
/// doesn't list yet (oldest `updated` first). Tasks of approved plan streams are not in it.
pub fn queue_order(state: &BoardState) -> Vec<String> {
    let queued: Vec<&Task> = state
        .tasks
        .iter()
        .filter(|t| t.agent == "queued" && t.status != "done" && !is_stream_task(t))
        .collect();
    let mut out: Vec<String> = state
        .board
        .run_queue
        .iter()
        .filter(|id| queued.iter().any(|t| &t.id == *id))
        .cloned()
        .collect();
    let mut rest: Vec<&&Task> = queued.iter().filter(|t| !out.contains(&t.id)).collect();
    rest.sort_by(|a, b| a.updated.cmp(&b.updated));
    out.extend(rest.into_iter().map(|t| t.id.clone()));
    out
}

/// How many cards are still to be worked on: `queued`, or `limited` (those resume by themselves),
/// plan-stream cards included (unlike [`queue_order`]). For "is the queue finished?".
pub fn pending_count(state: &BoardState, me: &str) -> usize {
    state
        .tasks
        .iter()
        .filter(|t| matches!(t.agent.as_str(), "queued" | "limited") && t.status != "done")
        .filter(|t| runs_here(t.runner(), me))
        // A stream's session moves on past the cards it has handed to review.
        .filter(|t| !(t.status == "review" && is_stream_task(t)))
        .count()
}

fn is_stream_task(t: &Task) -> bool {
    t.extra
        .iter()
        .any(|(k, v)| k == "stream" && !v.trim().trim_matches('"').is_empty())
}

/// Start order of the run queue, why each task waits and the start groups. Read-only: the Run
/// queue panel of the desktop and the queue screen of the phone show it.
#[derive(Debug, Serialize)]
pub struct QueuePreview {
    pub order: Vec<String>,
    pub waiting: BTreeMap<String, String>,
    pub groups: Vec<Vec<String>>,
    pub phases: BTreeMap<String, PreviewPhase>,
}

/// A queued task's plan phase and what it waits for.
#[derive(Debug, Serialize)]
pub struct PreviewPhase {
    pub phase: u32,
    pub after: Vec<String>,
}

/// See [`QueuePreview`]; `live` = ids whose agent terminal is alive on machine `me`. Cards of
/// other machines stay in the order, with "Runs on …" as their reason.
pub fn queue_preview(state: &BoardState, live: &HashSet<String>, me: &str) -> QueuePreview {
    let input = sched_input(state, live, false, me);
    let phases = input
        .queue
        .iter()
        .filter_map(|id| {
            let meta = &input.tasks.get(id)?.meta;
            let phase = PreviewPhase {
                phase: meta.phase?,
                after: meta.depends.clone(),
            };
            Some((id.clone(), phase))
        })
        .collect();
    let order = queue_order(state);
    let mut waiting = schedule(&input).waiting;
    for t in &state.tasks {
        if order.contains(&t.id) && !runs_here(t.runner(), me) {
            waiting.insert(t.id.clone(), format!("Runs on {}", describe(t.runner())));
        }
    }
    QueuePreview {
        order,
        waiting,
        groups: preview_groups(&input, 6),
        phases,
    }
}

/// Ids whose agent counts against `max_agents`: `running`/`blocked` (work and review agents) and
/// `planning` (planners) with a live terminal.
pub fn running_ids(state: &BoardState, live: &HashSet<String>) -> Vec<String> {
    state
        .tasks
        .iter()
        .filter(|t| {
            matches!(t.agent.as_str(), "running" | "blocked" | "planning") && live.contains(&t.id)
        })
        .map(|t| t.id.clone())
        .collect()
}

/// Streams machine `me` must not start (some open task runs elsewhere), with the reason.
pub fn streams_elsewhere(
    state: &BoardState,
    streams: &[crate::agent::schedule::StreamSched],
    me: &str,
) -> BTreeMap<String, String> {
    streams
        .iter()
        .filter_map(|s| {
            let open: Vec<&Task> = s
                .tasks
                .iter()
                .filter_map(|id| state.tasks.iter().find(|t| &t.id == id))
                .filter(|t| !matches!(t.status.as_str(), "review" | "done"))
                .collect();
            let other = open.iter().find(|t| !runs_here(t.runner(), me))?;
            let why = if open.iter().all(|t| t.runner() == other.runner()) {
                format!("Runs on {}", describe(other.runner()))
            } else {
                "Its tasks are set to run on different machines".into()
            };
            Some((s.key.clone(), why))
        })
        .collect()
}

/// Build the scheduler input from a board, for machine `me`.
pub fn sched_input(
    state: &BoardState,
    live: &HashSet<String>,
    one_shot: bool,
    me: &str,
) -> SchedInput {
    sched_input_at(state, live, one_shot, me, window::now())
}

/// [`sched_input`] at a given wall-clock time (scheduled cards wait outside the window).
pub fn sched_input_at(
    state: &BoardState,
    live: &HashSet<String>,
    one_shot: bool,
    me: &str,
    now: chrono::NaiveDateTime,
) -> SchedInput {
    let s = &state.board.settings;
    let tasks: HashMap<String, SchedTask> = state
        .tasks
        .iter()
        .map(|t| {
            (
                t.id.clone(),
                SchedTask {
                    id: t.id.clone(),
                    status: t.status.clone(),
                    agent: t.agent.clone(),
                    priority: t.priority.clone(),
                    meta: plan_meta(&t.id, &t.depends, &t.sections),
                    held: (!t.schedule().is_empty())
                        .then(|| window::waits(s, now))
                        .flatten(),
                },
            )
        })
        .collect();
    let mine = |id: &String| {
        state
            .tasks
            .iter()
            .any(|t| &t.id == id && runs_here(t.runner(), me))
    };
    SchedInput {
        queue: queue_order(state).into_iter().filter(mine).collect(),
        tasks,
        running: running_ids(state, live),
        elsewhere: state
            .tasks
            .iter()
            .filter(|t| !runs_here(t.runner(), me))
            .filter(|t| matches!(t.agent.as_str(), "running" | "blocked"))
            .map(|t| t.id.clone())
            .collect(),
        max_agents: (s.max_agents as usize).max(1),
        run_mode: RunMode::parse(&s.run_mode),
        batch_size: if s.batch_size == 0 {
            2
        } else {
            s.batch_size as usize
        },
        batch: state.board.batch.clone(),
        paused: s.paused,
        one_shot,
    }
}

/// Start whatever may start now, repeating until nothing more does (a start can free a batch).
/// `one_shot` = "start next only": at most one start although the queue is paused.
pub fn pump(
    root: &str,
    launcher: &dyn AgentLauncher,
    sink: &dyn EventSink,
    one_shot: bool,
) -> PumpReport {
    pump_gated(root, launcher, sink, None, one_shot)
}

/// Like [`pump`], but the usage reserve (`gate`) may hold the queue back. "Next only"
/// (`one_shot`) is an explicit request and goes through.
pub fn pump_gated(
    root: &str,
    launcher: &dyn AgentLauncher,
    sink: &dyn EventSink,
    gate: Option<&dyn UsageGate>,
    one_shot: bool,
) -> PumpReport {
    let me = launcher.machine();
    let mut report = PumpReport::default();
    let mut one_shot = one_shot;
    let mut last_waiting: Option<BTreeMap<String, String>> = None;
    for _ in 0..32 {
        let state = tasks::load(root);
        if !state.initialized {
            break;
        }
        if !one_shot
            && let Some(g) = gate
            && let Some(h) = g.hold(root, &state, sink)
        {
            report.held = Some(h);
            break;
        }
        if !one_shot
            && let Some(mem) = launcher.memory()
            && let Some(why) = memory::hold_reason(state.board.settings.min_free_mem_mb, mem)
        {
            let waiting: BTreeMap<String, String> =
                sched_input(&state, &HashSet::new(), false, &me)
                    .queue
                    .into_iter()
                    .map(|id| (id, why.clone()))
                    .collect();
            if !waiting.is_empty() {
                sink.emit(
                    "waiting.changed",
                    json!({ "root": root, "waiting": waiting }),
                );
            }
            report.waiting = waiting;
            report.memory_held = Some(why);
            break;
        }
        let mut live = launcher.live(root);
        if advance_streams(root, &state, &live, &me) {
            // Cards moved to the stream's live session: look at the board again.
            live = launcher.live(root);
        }
        let state = tasks::load(root);
        // Approved plans first: one agent session per stream, phase by phase.
        let refs = plans::approved_streams(root);
        if !refs.is_empty() {
            let running = plans::running_stream_keys(&state, &live);
            let legacy = running_ids(&state, &live)
                .len()
                .saturating_sub(running.len());
            let streams: Vec<_> = refs.iter().map(StreamRef::sched).collect();
            let elsewhere = streams_elsewhere(&state, &streams, &me);
            let sr = schedule_streams(&StreamInput {
                elsewhere,
                streams,
                tasks: state
                    .tasks
                    .iter()
                    .map(|t| (t.id.clone(), (t.status.clone(), t.agent.clone())))
                    .collect(),
                running,
                max_agents: (state.board.settings.max_agents as usize)
                    .max(1)
                    .saturating_sub(legacy),
                paused: state.board.settings.paused,
                one_shot,
            });
            if !sr.start.is_empty() {
                one_shot = false;
                let mut started = false;
                for key in &sr.start {
                    let Some(r) = refs.iter().find(|r| &r.key == key) else {
                        continue;
                    };
                    match launcher.start_stream(root, r) {
                        Ok(()) => {
                            started = true;
                            report.streams_started.push(key.clone());
                            sink.emit("stream.started", json!({ "root": root, "key": key }));
                        }
                        Err(e) => fail_stream(root, r, &e, sink),
                    }
                }
                if started {
                    continue;
                }
            }
        }
        let input = sched_input(&state, &live, one_shot, &me);
        let r = schedule(&input);
        if last_waiting.as_ref() != Some(&r.waiting) {
            if last_waiting.is_some() || !r.waiting.is_empty() {
                sink.emit(
                    "waiting.changed",
                    json!({ "root": root, "waiting": r.waiting }),
                );
            }
            last_waiting = Some(r.waiting.clone());
        }
        report.waiting = r.waiting.clone();
        if r.start.is_empty() {
            break;
        }
        one_shot = false;
        // The whole queue: other machines' cards keep their place.
        let rest: Vec<String> = queue_order(&state)
            .iter()
            .filter(|id| !r.start.contains(id))
            .cloned()
            .collect();
        if tasks::set_queue(root, rest.clone(), r.batch.clone()).is_ok() {
            sink.emit(
                "queue.changed",
                json!({ "root": root, "queue": rest, "batch": r.batch }),
            );
        }
        let mut progressed = false;
        for id in &r.start {
            match launcher.start(root, id) {
                Ok(()) => {
                    progressed = true;
                    report.started.push(id.clone());
                    sink.emit(
                        "agent.state",
                        json!({ "root": root, "id": id, "old": "queued", "state": "running", "reason": "queue" }),
                    );
                }
                Err(e) => {
                    // Not left `queued` and off the queue: that would hide it from the user.
                    let still_queued = tasks::load(root)
                        .tasks
                        .iter()
                        .any(|t| &t.id == id && t.agent == "queued");
                    if still_queued {
                        let _ = tasks::update(
                            root,
                            id,
                            TaskPatch {
                                agent: Some("failed".into()),
                                log: Some(format!("The queue couldn't start the agent: {e}")),
                                ..Default::default()
                            },
                        );
                        sink.emit(
                            "agent.state",
                            json!({ "root": root, "id": id, "old": "queued", "state": "failed", "reason": e }),
                        );
                    }
                    progressed = true; // the queue shrank: try the next ones
                    report.failed.push((id.clone(), e));
                }
            }
        }
        if !progressed {
            break;
        }
    }
    report
}

/// A stream couldn't start: its first open task is marked `failed` (it would otherwise be
/// retried on every pump).
fn fail_stream(root: &str, r: &StreamRef, why: &str, sink: &dyn EventSink) {
    let state = tasks::load(root);
    let first = r
        .tasks
        .iter()
        .filter_map(|id| state.tasks.iter().find(|t| &t.id == id))
        .find(|t| !matches!(t.status.as_str(), "review" | "done"));
    if let Some(t) = first
        && tasks::update(
            root,
            &t.id,
            TaskPatch {
                agent: Some("failed".into()),
                log: Some(format!("Stream {} couldn't start: {why}", r.key)),
                ..Default::default()
            },
        )
        .is_ok()
    {
        sink.emit(
            "agent.state",
            json!({ "root": root, "id": t.id, "old": "queued", "state": "failed", "reason": why }),
        );
    }
}

/// A task of a stream reached `done` while the stream's terminal is still open: the stream's
/// next open card takes over that terminal and session (the agent carries on in it), so slots,
/// resume and cleanup stay right. Returns whether a card moved.
pub fn advance_streams(root: &str, state: &BoardState, live: &HashSet<String>, me: &str) -> bool {
    let refs = plans::approved_streams(root);
    let mut moved = false;
    for t in &state.tasks {
        if t.agent != "done" || !live.contains(&t.id) || t.pane_id.is_empty() {
            continue;
        }
        let key = plans::task_stream_key(t);
        let Some(r) = refs.iter().find(|r| r.key == key) else {
            continue;
        };
        let at = r.tasks.iter().position(|x| x == &t.id).unwrap_or(0);
        let Some(next) = r
            .tasks
            .iter()
            .skip(at + 1)
            .filter_map(|id| state.tasks.iter().find(|x| &x.id == id))
            .find(|x| !matches!(x.status.as_str(), "review" | "done"))
        else {
            continue;
        };
        if live.contains(&next.id)
            || !matches!(next.agent.as_str(), "queued" | "idle" | "")
            || !runs_here(next.runner(), me)
        {
            continue;
        }
        let ok = tasks::update(
            root,
            &next.id,
            TaskPatch {
                agent: Some("running".into()),
                runner: Some(me.to_string()),
                pane_id: Some(t.pane_id.clone()),
                session: Some(t.session.clone()),
                worktree: Some(t.worktree.clone()),
                branch: Some(t.branch.clone()),
                status: matches!(next.status.as_str(), "inbox" | "todo")
                    .then(|| "in-progress".into()),
                log: Some(format!(
                    "Continues in the session of {} (stream {key})",
                    t.id
                )),
                ..Default::default()
            },
        )
        .is_ok();
        if ok {
            // The finished card no longer owns the terminal.
            let _ = tasks::update(
                root,
                &t.id,
                TaskPatch {
                    pane_id: Some(String::new()),
                    ..Default::default()
                },
            );
            moved = true;
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::fs;

    struct Fake {
        live: Mutex<HashSet<String>>,
        fail: HashSet<String>,
    }
    impl AgentLauncher for Fake {
        fn start_stream(&self, root: &str, s: &StreamRef) -> Result<(), String> {
            if self.fail.contains(&s.key) {
                return Err("boom".into());
            }
            let first = s.tasks[0].clone();
            self.live.lock().insert(first.clone());
            tasks::update(
                root,
                &first,
                TaskPatch {
                    agent: Some("running".into()),
                    status: Some("in-progress".into()),
                    pane_id: Some("tmux:s".into()),
                    session: Some("sess".into()),
                    ..Default::default()
                },
            )
            .map(|_| ())
        }
        fn live(&self, _: &str) -> HashSet<String> {
            self.live.lock().clone()
        }
        fn start(&self, root: &str, id: &str) -> Result<(), String> {
            if self.fail.contains(id) {
                return Err("boom".into());
            }
            self.live.lock().insert(id.to_string());
            tasks::update(
                root,
                id,
                TaskPatch {
                    agent: Some("running".into()),
                    status: Some("in-progress".into()),
                    ..Default::default()
                },
            )
            .map(|_| ())
        }
    }
    struct Rec(Mutex<Vec<String>>);
    impl EventSink for Rec {
        fn emit(&self, name: &'static str, _: Value) {
            self.0.lock().push(name.to_string());
        }
    }

    fn project() -> String {
        let d = std::env::temp_dir().join(format!("tcon-pump-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        let root = d.to_string_lossy().into_owned();
        tasks::init(&root).unwrap();
        root
    }

    fn queue_n(root: &str, n: usize, max: u32) -> Vec<String> {
        let mut s = tasks::load(root).board.settings;
        s.max_agents = max;
        tasks::save_settings(root, s).unwrap();
        let ids: Vec<String> = (0..n)
            .map(|i| {
                tasks::create(root, &format!("t{i}"), "", "todo")
                    .unwrap()
                    .id
            })
            .collect();
        for id in &ids {
            tasks::update(
                root,
                id,
                TaskPatch {
                    agent: Some("queued".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        tasks::set_queue(root, ids.clone(), None).unwrap();
        ids
    }

    fn agent_of(root: &str, id: &str) -> String {
        tasks::load(root)
            .tasks
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
            .agent
    }

    #[test]
    fn starts_up_to_max_agents_and_keeps_the_rest_queued() {
        let root = project();
        let ids = queue_n(&root, 3, 2);
        let fake = Fake {
            live: Mutex::default(),
            fail: HashSet::new(),
        };
        let rec = Rec(Mutex::default());
        let r = pump(&root, &fake, &rec, false);
        assert_eq!(r.started, ids[..2].to_vec());
        assert_eq!(agent_of(&root, &ids[2]), "queued");
        assert_eq!(tasks::load(&root).board.run_queue, vec![ids[2].clone()]);
        assert!(rec.0.lock().contains(&"queue.changed".to_string()));
        // A slot frees up: the next pump starts the last one.
        fake.live.lock().remove(&ids[0]);
        tasks::update(
            &root,
            &ids[0],
            TaskPatch {
                agent: Some("done".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            pump(&root, &fake, &rec, false).started,
            vec![ids[2].clone()]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_queued_card_that_is_done_is_not_in_the_queue() {
        let root = project();
        let ids = queue_n(&root, 2, 1);
        tasks::update(
            &root,
            &ids[0],
            TaskPatch {
                status: Some("done".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(queue_order(&tasks::load(&root)), ids[1..].to_vec());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn paused_queue_starts_nothing_except_one_shot() {
        let root = project();
        let ids = queue_n(&root, 2, 2);
        let mut s = tasks::load(&root).board.settings;
        s.paused = true;
        tasks::save_settings(&root, s).unwrap();
        let fake = Fake {
            live: Mutex::default(),
            fail: HashSet::new(),
        };
        assert!(pump(&root, &fake, &NullSink, false).started.is_empty());
        assert_eq!(
            pump(&root, &fake, &NullSink, true).started,
            vec![ids[0].clone()]
        );
        assert_eq!(agent_of(&root, &ids[1]), "queued");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dependencies_wait_and_report_why() {
        let root = project();
        let ids = queue_n(&root, 2, 2);
        tasks::update(
            &root,
            &ids[1],
            TaskPatch {
                depends: Some(vec![ids[0].clone()]),
                ..Default::default()
            },
        )
        .unwrap();
        // Make the dependency not startable: take it out of the queue but leave it in todo.
        tasks::update(
            &root,
            &ids[0],
            TaskPatch {
                agent: Some("idle".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let fake = Fake {
            live: Mutex::default(),
            fail: HashSet::new(),
        };
        let r = pump(&root, &fake, &NullSink, false);
        assert!(r.started.is_empty());
        assert!(
            r.waiting[&ids[1]].starts_with("Waits for"),
            "{:?}",
            r.waiting
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_start_marks_the_task_failed_and_the_queue_goes_on() {
        let root = project();
        let ids = queue_n(&root, 2, 1);
        let fake = Fake {
            live: Mutex::default(),
            fail: [ids[0].clone()].into(),
        };
        let r = pump(&root, &fake, &NullSink, false);
        assert_eq!(r.failed.len(), 1);
        assert_eq!(agent_of(&root, &ids[0]), "failed");
        assert_eq!(r.started, vec![ids[1].clone()]);
        let _ = fs::remove_dir_all(&root);
    }

    fn approve_plan(root: &str, ids: &[String]) {
        let dir = std::path::Path::new(root).join(".tcon/plans");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("p1.json"),
            format!(
                r#"{{"id":"p1","status":"approved","phases":[{{"id":1,"streams":[{{"id":"a","title":"A","tasks":["{}","{}"],"files":["src/a"]}}]}}]}}"#,
                ids[0], ids[1]
            ),
        )
        .unwrap();
        for id in &ids[..2] {
            let mut t = tasks::load(root)
                .tasks
                .into_iter()
                .find(|t| &t.id == id)
                .unwrap();
            t.extra.push(("plan".into(), "p1".into()));
            t.extra.push(("stream".into(), "a".into()));
            tasks::update(
                root,
                id,
                TaskPatch {
                    plan_keys: Some(t.extra.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        }
    }

    #[test]
    fn approved_streams_start_once_and_the_next_card_takes_over() {
        let root = project();
        let ids = queue_n(&root, 3, 3);
        approve_plan(&root, &ids);
        let fake = Fake {
            live: Mutex::default(),
            fail: HashSet::new(),
        };
        let r = pump(&root, &fake, &NullSink, false);
        assert_eq!(r.streams_started, vec!["p1-a".to_string()]);
        // The stream's tasks are not started one by one; the unrelated one is.
        assert_eq!(r.started, vec![ids[2].clone()]);
        assert_eq!(agent_of(&root, &ids[0]), "running");
        assert_eq!(agent_of(&root, &ids[1]), "queued");
        // A second pump doesn't start the stream again.
        assert!(
            pump(&root, &fake, &NullSink, false)
                .streams_started
                .is_empty()
        );
        // First card done, terminal still open: the second card takes it over.
        tasks::update(
            &root,
            &ids[0],
            TaskPatch {
                agent: Some("done".into()),
                status: Some("review".into()),
                ..Default::default()
            },
        )
        .unwrap();
        pump(&root, &fake, &NullSink, false);
        let t = tasks::load(&root)
            .tasks
            .into_iter()
            .find(|t| t.id == ids[1])
            .unwrap();
        assert_eq!(
            (t.agent.as_str(), t.pane_id.as_str(), t.session.as_str()),
            ("running", "tmux:s", "sess")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_stream_start_marks_its_first_task_failed() {
        let root = project();
        let ids = queue_n(&root, 2, 3);
        approve_plan(&root, &ids);
        let fake = Fake {
            live: Mutex::default(),
            fail: ["p1-a".to_string()].into(),
        };
        let r = pump(&root, &fake, &NullSink, false);
        assert!(r.streams_started.is_empty());
        assert_eq!(agent_of(&root, &ids[0]), "failed");
        let _ = fs::remove_dir_all(&root);
    }

    struct Hold;
    impl UsageGate for Hold {
        fn hold(&self, _: &str, _: &BoardState, _: &dyn EventSink) -> Option<BudgetCheck> {
            Some(BudgetCheck {
                blocked: true,
                reset_at: None,
                reason: "5h usage 90%".into(),
                window: None,
            })
        }
    }

    #[test]
    fn the_usage_gate_holds_the_queue_but_not_next_only() {
        let root = project();
        let ids = queue_n(&root, 2, 2);
        let fake = Fake {
            live: Mutex::default(),
            fail: HashSet::new(),
        };
        let r = pump_gated(&root, &fake, &NullSink, Some(&Hold), false);
        assert!(r.started.is_empty());
        assert_eq!(r.held.unwrap().reason, "5h usage 90%");
        assert_eq!(agent_of(&root, &ids[0]), "queued");
        let r = pump_gated(&root, &fake, &NullSink, Some(&Hold), true);
        assert_eq!(r.started, vec![ids[0].clone()]);
        let _ = fs::remove_dir_all(&root);
    }

    /// A launcher that reports the machine's memory.
    struct Mem(Fake, MemInfo);
    impl AgentLauncher for Mem {
        fn live(&self, r: &str) -> HashSet<String> {
            self.0.live(r)
        }
        fn start(&self, r: &str, id: &str) -> Result<(), String> {
            self.0.start(r, id)
        }
        fn memory(&self) -> Option<MemInfo> {
            Some(self.1)
        }
    }

    fn fake() -> Fake {
        Fake {
            live: Mutex::default(),
            fail: HashSet::new(),
        }
    }

    #[test]
    fn low_memory_holds_the_queue_and_says_why() {
        let root = project();
        let ids = queue_n(&root, 2, 2);
        let low = Mem(
            fake(),
            MemInfo {
                total_mb: 4096,
                available_mb: 600,
            },
        );
        let r = pump(&root, &low, &NullSink, false);
        assert!(r.started.is_empty());
        assert!(r.memory_held.as_deref().unwrap().contains("600 MB free"));
        assert!(r.waiting[&ids[0]].starts_with("Waiting for memory"));
        assert_eq!(agent_of(&root, &ids[0]), "queued");
        // Memory is back: the queue goes on.
        let ok = Mem(
            fake(),
            MemInfo {
                total_mb: 4096,
                available_mb: 3000,
            },
        );
        let r = pump(&root, &ok, &NullSink, false);
        assert_eq!(r.started.len(), 2);
        assert!(r.memory_held.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_memory_guard_can_be_switched_off_and_skips_next_only() {
        let root = project();
        let ids = queue_n(&root, 2, 2);
        let low = MemInfo {
            total_mb: 4096,
            available_mb: 100,
        };
        // "Start next only" is an explicit request.
        let r = pump(&root, &Mem(fake(), low), &NullSink, true);
        assert_eq!(r.started, vec![ids[0].clone()]);
        let mut s = tasks::load(&root).board.settings;
        s.min_free_mem_mb = -1;
        tasks::save_settings(&root, s).unwrap();
        let r = pump(&root, &Mem(fake(), low), &NullSink, false);
        assert!(r.memory_held.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn planners_count_against_max_agents() {
        let root = project();
        let ids = queue_n(&root, 1, 1);
        let planner = tasks::create(&root, "plan me", "", "inbox").unwrap().id;
        tasks::update(
            &root,
            &planner,
            TaskPatch {
                agent: Some("planning".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let f = fake();
        f.live.lock().insert(planner.clone());
        let r = pump(&root, &f, &NullSink, false);
        assert!(r.started.is_empty(), "the planner holds the only slot");
        assert_eq!(agent_of(&root, &ids[0]), "queued");
        f.live.lock().remove(&planner);
        let r = pump(&root, &f, &NullSink, false);
        assert_eq!(r.started, ids);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scheduled_cards_wait_for_their_window() {
        let root = project();
        let ids = queue_n(&root, 2, 2);
        tasks::update(
            &root,
            &ids[0],
            TaskPatch {
                schedule: Some(window::WINDOW.into()),
                ..Default::default()
            },
        )
        .unwrap();
        // No window yet: only the unscheduled card starts, even with "next only".
        let r = pump(&root, &fake(), &NullSink, false);
        assert_eq!(r.started, vec![ids[1].clone()]);
        assert!(r.waiting[&ids[0]].contains("time window"));
        assert!(pump(&root, &fake(), &NullSink, true).started.is_empty());
        // All day: it starts.
        let mut s = tasks::load(&root).board.settings;
        s.schedule_start = "00:00".into();
        s.schedule_end = "00:00".into();
        tasks::save_settings(&root, s).unwrap();
        assert_eq!(
            pump(&root, &fake(), &NullSink, false).started,
            vec![ids[0].clone()]
        );
        let _ = fs::remove_dir_all(&root);
    }
}
