//! Plan-stream scheduling, ported from the scheduling tests of the old `tests/plan.test.ts`
//! (the TypeScript scheduler is gone; the desktop asks the engine via `agent_schedule_streams`).
use std::collections::{BTreeMap, HashMap};

use tcon_core::agent::schedule::{StreamInput, StreamSched, next_stream_task, schedule_streams};

fn s(key: &str, phase: u32, tasks: &[&str], files: &[&str]) -> StreamSched {
    StreamSched {
        key: key.into(),
        phase,
        tasks: tasks.iter().map(|x| x.to_string()).collect(),
        files: files.iter().map(|x| x.to_string()).collect(),
    }
}

/// The demo plan of the old fixture: phase 1 has a (T-1, T-2) and b (T-3), phase 2 has c (T-4).
fn plan() -> Vec<StreamSched> {
    vec![
        s("p1-a", 1, &["T-1", "T-2"], &["src/a"]),
        s("p1-b", 1, &["T-3"], &["src/b"]),
        s("p1-c", 2, &["T-4"], &["src/a/x.ts"]),
    ]
}

type States = HashMap<String, (String, String)>;

fn states(m: &[(&str, &str, &str)]) -> States {
    m.iter()
        .map(|(id, st, ag)| (id.to_string(), (st.to_string(), ag.to_string())))
        .collect()
}

fn todo(ids: &[&str]) -> Vec<(&'static str, &'static str, &'static str)> {
    ids.iter()
        .map(|id| match *id {
            "T-1" => ("T-1", "todo", "queued"),
            "T-2" => ("T-2", "todo", "queued"),
            "T-3" => ("T-3", "todo", "queued"),
            _ => ("T-4", "todo", "queued"),
        })
        .collect()
}

fn si(tasks: States, running: &[&str], max: usize, paused: bool, one_shot: bool) -> StreamInput {
    StreamInput {
        streams: plan(),
        tasks,
        running: running.iter().map(|x| x.to_string()).collect(),
        elsewhere: Default::default(),
        max_agents: max,
        paused,
        one_shot,
    }
}

fn all_todo() -> States {
    states(&todo(&["T-1", "T-2", "T-3", "T-4"]))
}

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| x.to_string()).collect()
}

fn waiting(m: &BTreeMap<String, String>, k: &str) -> String {
    m.get(k).cloned().unwrap_or_default()
}

#[test]
fn streams_start_in_phase_order_up_to_max_agents() {
    assert_eq!(
        schedule_streams(&si(all_todo(), &[], 2, false, false)).start,
        v(&["p1-a", "p1-b"])
    );
    assert_eq!(
        schedule_streams(&si(all_todo(), &[], 1, false, false)).start,
        v(&["p1-a"])
    );
    assert_eq!(
        schedule_streams(&si(all_todo(), &["p1-a"], 2, false, false)).start,
        v(&["p1-b"])
    );
    let r = schedule_streams(&si(all_todo(), &[], 2, false, false));
    assert!(waiting(&r.waiting, "p1-c").contains("phase 1"));
    assert!(
        schedule_streams(&si(all_todo(), &[], 2, true, false))
            .start
            .is_empty()
    );
    assert_eq!(
        schedule_streams(&si(all_todo(), &[], 2, true, true)).start,
        v(&["p1-a"])
    );
}

#[test]
fn phase_two_starts_once_phase_one_is_in_review_or_done() {
    let t = states(&[
        ("T-1", "review", "done"),
        ("T-2", "review", "done"),
        ("T-3", "done", "done"),
        ("T-4", "todo", "queued"),
    ]);
    assert_eq!(
        schedule_streams(&si(t, &[], 2, false, false)).start,
        v(&["p1-c"])
    );
    let half = states(&[
        ("T-4", "todo", "queued"),
        ("T-1", "review", "done"),
        ("T-2", "in-progress", "running"),
        ("T-3", "review", "done"),
    ]);
    assert!(
        schedule_streams(&si(half, &["p1-a"], 2, false, false))
            .start
            .is_empty()
    );
}

#[test]
fn resumable_or_failed_streams_are_not_started_fresh_and_shared_files_never_run_together() {
    let t = states(&[
        ("T-3", "todo", "queued"),
        ("T-4", "todo", "queued"),
        ("T-1", "in-progress", "interrupted"),
        ("T-2", "todo", "queued"),
    ]);
    let r = schedule_streams(&si(t, &[], 2, false, false));
    assert_eq!(r.start, v(&["p1-b"]));
    assert!(waiting(&r.waiting, "p1-a").contains("resume"));
    let failed = states(&[
        ("T-2", "todo", "queued"),
        ("T-3", "todo", "queued"),
        ("T-4", "todo", "queued"),
        ("T-1", "in-progress", "failed"),
    ]);
    assert!(
        waiting(
            &schedule_streams(&si(failed, &[], 2, false, false)).waiting,
            "p1-a"
        )
        .contains("failed")
    );
    let r2 = schedule_streams(&StreamInput {
        streams: vec![
            s("x-a", 1, &["T-1"], &["src/a"]),
            s("x-b", 1, &["T-2"], &["src/a/f.ts"]),
        ],
        tasks: states(&todo(&["T-1", "T-2"])),
        running: vec![],
        elsewhere: Default::default(),
        max_agents: 3,
        paused: false,
        one_shot: false,
    });
    assert_eq!(r2.start, v(&["x-a"]));
    assert!(waiting(&r2.waiting, "x-b").contains("same files"));
}

#[test]
fn only_queued_streams_start() {
    let t = states(&[
        ("T-3", "todo", "queued"),
        ("T-4", "todo", "queued"),
        ("T-1", "todo", "idle"),
        ("T-2", "todo", "idle"),
    ]);
    let r = schedule_streams(&si(t, &[], 2, false, false));
    assert_eq!(r.start, v(&["p1-b"]));
    assert!(waiting(&r.waiting, "p1-a").contains("Not queued"));
}

#[test]
fn a_stream_continues_with_its_next_task() {
    let a = &plan()[0];
    assert_eq!(
        next_stream_task(a, &states(&todo(&["T-1", "T-2"]))),
        Some("T-1".into())
    );
    assert_eq!(
        next_stream_task(
            a,
            &states(&[("T-1", "review", "done"), ("T-2", "todo", "idle")])
        ),
        Some("T-2".into())
    );
    assert_eq!(
        next_stream_task(
            a,
            &states(&[("T-1", "review", "done"), ("T-2", "done", "done")])
        ),
        None
    );
}
