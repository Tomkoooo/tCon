//! The run-queue pump: reads the board, asks [`schedule`] what may start, takes those tasks off
//! the queue and starts them through an [`AgentLauncher`] (the host's tmux runner, later the
//! desktop's terminals). Emits the engine events of `docs/architecture/agents.md` on an
//! [`EventSink`]. No tmux or Tauri in here, so it is testable with a fake launcher.
use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use super::schedule::{RunMode, SchedInput, SchedTask, plan_meta, schedule};
use crate::tasks::{self, BoardState, Task, TaskPatch};

/// Starts agents and says which ones have a live terminal.
pub trait AgentLauncher {
    /// Ids of the project's tasks whose agent terminal is alive right now.
    fn live(&self, root: &str) -> HashSet<String>;
    /// Start a work agent for `id` (the launcher updates the task: `running`, pane, session).
    fn start(&self, root: &str, id: &str) -> Result<(), String>;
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
}

/// The queue in start order: the board's `run_queue` (queued tasks only), then queued tasks it
/// doesn't list yet (oldest `updated` first). Tasks of approved plan streams are not in it.
pub fn queue_order(state: &BoardState) -> Vec<String> {
    let queued: Vec<&Task> = state
        .tasks
        .iter()
        .filter(|t| t.agent == "queued" && !is_stream_task(t))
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

fn is_stream_task(t: &Task) -> bool {
    t.extra
        .iter()
        .any(|(k, v)| k == "stream" && !v.trim().trim_matches('"').is_empty())
}

/// Ids whose agent counts against `max_agents`: `running`/`blocked` with a live terminal.
pub fn running_ids(state: &BoardState, live: &HashSet<String>) -> Vec<String> {
    state
        .tasks
        .iter()
        .filter(|t| matches!(t.agent.as_str(), "running" | "blocked") && live.contains(&t.id))
        .map(|t| t.id.clone())
        .collect()
}

/// Build the scheduler input from a board.
pub fn sched_input(state: &BoardState, live: &HashSet<String>, one_shot: bool) -> SchedInput {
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
                },
            )
        })
        .collect();
    SchedInput {
        queue: queue_order(state),
        tasks,
        running: running_ids(state, live),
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
    let mut report = PumpReport::default();
    let mut one_shot = one_shot;
    let mut last_waiting: Option<BTreeMap<String, String>> = None;
    for _ in 0..32 {
        let state = tasks::load(root);
        if !state.initialized {
            break;
        }
        let live = launcher.live(root);
        let input = sched_input(&state, &live, one_shot);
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
        let rest: Vec<String> = input
            .queue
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
}
