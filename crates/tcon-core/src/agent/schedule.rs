//! Run-queue scheduling as pure functions (no I/O), ported from `src/tasks/scheduler.ts`.
//! The engine feeds in the queue, the tasks and the settings and starts what [`schedule`] returns.
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RunMode {
    #[default]
    Rolling,
    Batch,
    ParallelSafe,
}

impl RunMode {
    pub fn parse(s: &str) -> Self {
        match s {
            "batch" => Self::Batch,
            "parallel-safe" => Self::ParallelSafe,
            _ => Self::Rolling,
        }
    }
}

/// The triage lines of a task's `## Plan`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanMeta {
    /// `None` = the plan doesn't say (treated as "conflicts with everything").
    pub files: Option<Vec<String>>,
    pub parallel_safe: Option<bool>,
    pub depends: Vec<String>,
    pub phase: Option<u32>,
    pub conflicts_with: Vec<String>,
}

/// Task ids (`T-12`) in a text, in order.
fn ids(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < b.len() {
        let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if boundary && b[i] == b'T' && b[i + 1] == b'-' && b[i + 2].is_ascii_digit() {
            let mut j = i + 2;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j == b.len() || !(b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                out.push(s[i..j].to_string());
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn plan_section(sections: &str) -> &str {
    let mut start = None;
    let mut pos = 0;
    for line in sections.split_inclusive('\n') {
        let t = line.trim_end();
        match start {
            None if t.trim().eq_ignore_ascii_case("## plan") => start = Some(pos + line.len()),
            Some(s) if t.starts_with("## ") => return &sections[s..pos],
            _ => {}
        }
        pos += line.len();
    }
    start.map_or("", |s| &sections[s..])
}

/// Read `Files:`, `Parallel-safe:`, `Depends:`, `Phase:` and `Conflicts-with:` from `## Plan`.
pub fn plan_meta(id: &str, depends: &[String], sections: &str) -> PlanMeta {
    let mut m = PlanMeta::default();
    let mut deps: Vec<String> = depends.to_vec();
    for raw in plan_section(sections).lines() {
        let line = raw.trim_start();
        let line = line.strip_prefix(['-', '*']).map_or(line, str::trim_start);
        let line = line.replace("**", "");
        let line = line.trim();
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_lowercase().replace(' ', "-");
        let val = v.trim();
        match key.as_str() {
            "files" => {
                m.files = Some(
                    val.split(|c: char| c == ',' || c.is_whitespace())
                        .map(|f| f.replace(['`', '\'', '"'], ""))
                        .map(|f| f.strip_prefix("./").unwrap_or(&f).trim().to_string())
                        .filter(|f| !f.is_empty() && f != "-" && !f.eq_ignore_ascii_case("none"))
                        .collect(),
                )
            }
            "parallel-safe" => {
                let w = val
                    .split(|c: char| !c.is_alphanumeric())
                    .next()
                    .unwrap_or("")
                    .to_lowercase();
                m.parallel_safe = match w.as_str() {
                    "yes" | "true" | "igen" => Some(true),
                    "no" | "false" | "nem" => Some(false),
                    _ => None,
                };
            }
            "phase" => {
                m.phase = val
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .ok()
            }
            "conflicts-with" | "conflict-with" => {
                for t in ids(val) {
                    if t != id && !m.conflicts_with.contains(&t) {
                        m.conflicts_with.push(t);
                    }
                }
            }
            "depends" | "depends-on" => {
                for t in ids(val) {
                    if t != id && !deps.contains(&t) {
                        deps.push(t);
                    }
                }
            }
            _ => {}
        }
    }
    m.depends = deps;
    m
}

#[derive(Clone, Debug)]
pub struct SchedTask {
    pub id: String,
    pub status: String,
    pub agent: String,
    pub priority: String,
    pub meta: PlanMeta,
    /// Why it can't start now whatever else is free (outside the schedule window).
    pub held: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SchedInput {
    pub queue: Vec<String>,
    pub tasks: HashMap<String, SchedTask>,
    /// Ids with a live agent occupying a slot.
    pub running: Vec<String>,
    /// Ids another machine is working: no slot here, but their files and conflicts count.
    pub elsewhere: Vec<String>,
    pub max_agents: usize,
    pub run_mode: RunMode,
    pub batch_size: usize,
    pub batch: Vec<String>,
    pub paused: bool,
    /// "Start next only": start at most one even while paused.
    pub one_shot: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchedResult {
    pub start: Vec<String>,
    /// New value of the board's `batch` (batch mode), when it changes.
    pub batch: Option<Vec<String>>,
    /// Why queued tasks aren't starting.
    pub waiting: BTreeMap<String, String>,
}

fn doneish(s: &str) -> bool {
    s == "review" || s == "done"
}

/// Dependencies of `t` that aren't in Review/Done yet (unknown ids don't block).
pub fn deps_pending(t: &SchedTask, tasks: &HashMap<String, SchedTask>) -> Vec<String> {
    t.meta
        .depends
        .iter()
        .filter(|d| tasks.get(*d).is_some_and(|x| !doneish(&x.status)))
        .cloned()
        .collect()
}

fn exclusive(t: &SchedTask) -> bool {
    t.meta.files.is_none() || t.meta.parallel_safe == Some(false)
}

pub fn conflicts(a: &SchedTask, b: &SchedTask) -> bool {
    a.meta.conflicts_with.contains(&b.id) || b.meta.conflicts_with.contains(&a.id)
}

fn norm(f: &str) -> &str {
    f.strip_prefix("./").unwrap_or(f).trim_end_matches('/')
}

/// Do two path lists touch the same file, or one inside the other's folder?
pub fn files_overlap(a: &[String], b: &[String]) -> Option<String> {
    for x in a.iter().map(|s| norm(s)) {
        for y in b.iter().map(|s| norm(s)) {
            if x == y || x.starts_with(&format!("{y}/")) || y.starts_with(&format!("{x}/")) {
                return Some(if x.len() <= y.len() { x } else { y }.to_string());
            }
        }
    }
    None
}

fn overlaps(a: &[String], busy: &HashSet<String>) -> bool {
    a.iter().any(|f| busy.contains(f))
}

pub fn schedule(input: &SchedInput) -> SchedResult {
    let mut waiting = BTreeMap::new();
    let mut eligible: Vec<&SchedTask> = Vec::new();
    for id in &input.queue {
        let Some(t) = input.tasks.get(id) else {
            continue;
        };
        if t.agent != "queued" || t.status == "done" {
            continue;
        }
        if let Some(why) = &t.held {
            waiting.insert(id.clone(), why.clone());
            continue;
        }
        let blocked = deps_pending(t, &input.tasks);
        if !blocked.is_empty() {
            waiting.insert(id.clone(), format!("Waits for {}", blocked.join(", ")));
            continue;
        }
        eligible.push(t);
    }
    eligible.sort_by_key(|t| t.meta.phase.unwrap_or(1)); // stable
    let reason = |waiting: &mut BTreeMap<String, String>, msg: &str, from: usize| {
        for t in eligible.iter().skip(from) {
            waiting
                .entry(t.id.clone())
                .or_insert_with(|| msg.to_string());
        }
    };
    let ids_of = |v: &[&SchedTask]| v.iter().map(|t| t.id.clone()).collect::<Vec<_>>();

    if input.paused && !input.one_shot {
        reason(&mut waiting, "Queue stopped", 0);
        return SchedResult {
            waiting,
            ..Default::default()
        };
    }
    let cap = if input.one_shot { 1 } else { usize::MAX };
    let max = input.max_agents.max(1);

    if input.run_mode == RunMode::Batch {
        let active: Vec<&String> = input
            .batch
            .iter()
            .filter(|id| input.running.contains(id))
            .collect();
        if !active.is_empty() {
            let list = active
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            reason(
                &mut waiting,
                &format!("Waits for the current batch ({list})"),
                0,
            );
            return SchedResult {
                waiting,
                ..Default::default()
            };
        }
        if !input.running.is_empty() && !input.one_shot {
            reason(&mut waiting, "Waits for running agents to finish", 0);
            return SchedResult {
                waiting,
                ..Default::default()
            };
        }
        let size = input.batch_size.max(1).min(cap);
        let start = ids_of(&eligible[..size.min(eligible.len())]);
        reason(&mut waiting, "Next batch", size);
        return SchedResult {
            batch: Some(start.clone()),
            start,
            waiting,
        };
    }

    let free = max.saturating_sub(input.running.len()).min(cap);
    if free == 0 {
        reason(&mut waiting, "Waits for a free agent slot", 0);
        return SchedResult {
            waiting,
            ..Default::default()
        };
    }

    if input.run_mode == RunMode::Rolling {
        let n = free.min(eligible.len());
        let start = ids_of(&eligible[..n]);
        reason(&mut waiting, "Waits for a free agent slot", n);
        return SchedResult {
            start,
            waiting,
            batch: None,
        };
    }

    // parallel-safe: greedy, in queue order, skipping tasks whose files overlap.
    let mut busy_files: HashSet<String> = HashSet::new();
    let mut busy: Vec<&SchedTask> = Vec::new();
    let mut exclusive_running = false;
    for id in &input.running {
        match input.tasks.get(id) {
            Some(t) if !exclusive(t) => {
                busy_files.extend(t.meta.files.iter().flatten().cloned());
                busy.push(t);
            }
            _ => exclusive_running = true,
        }
    }
    if exclusive_running {
        reason(&mut waiting, "Waits for an agent that must run alone", 0);
        return SchedResult {
            waiting,
            ..Default::default()
        };
    }
    for t in input.elsewhere.iter().filter_map(|id| input.tasks.get(id)) {
        // Listed files only: a card without them must not stop this machine's whole queue.
        busy_files.extend(t.meta.files.iter().flatten().cloned());
        busy.push(t);
    }
    let mut start: Vec<String> = Vec::new();
    for (i, t) in eligible.iter().enumerate() {
        if start.len() >= free {
            break;
        }
        if exclusive(t) {
            if start.is_empty() && input.running.is_empty() {
                start.push(t.id.clone());
                reason(&mut waiting, "Waits: the task before it runs alone", i + 1);
                return SchedResult {
                    start,
                    waiting,
                    batch: None,
                };
            }
            let msg = if t.meta.files.is_none() {
                "Runs alone (no Files line in its plan)"
            } else {
                "Runs alone (not parallel-safe)"
            };
            waiting.insert(t.id.clone(), msg.to_string());
            // Don't let later tasks overtake a task that needs the whole tree.
            reason(&mut waiting, "Waits for a task that runs alone", i + 1);
            return SchedResult {
                start,
                waiting,
                batch: None,
            };
        }
        let files = t.meta.files.as_deref().unwrap_or(&[]);
        if overlaps(files, &busy_files) {
            waiting.insert(
                t.id.clone(),
                "Touches the same files as a running task".into(),
            );
            continue;
        }
        if let Some(c) = busy.iter().find(|b| conflicts(t, b)) {
            waiting.insert(t.id.clone(), format!("Same component as {}", c.id));
            continue;
        }
        start.push(t.id.clone());
        busy.push(t);
        busy_files.extend(files.iter().cloned());
    }
    reason(&mut waiting, "Waits for a free agent slot", 0);
    SchedResult {
        start,
        waiting,
        batch: None,
    }
}

/// Preview of the start order as groups (assumes each group finishes before the next starts).
pub fn preview_groups(input: &SchedInput, limit: usize) -> Vec<Vec<String>> {
    let mut groups = Vec::new();
    let mut inp = input.clone();
    inp.paused = false;
    inp.one_shot = false;
    for _ in 0..limit {
        if inp.queue.is_empty() {
            break;
        }
        let r = schedule(&inp);
        if r.start.is_empty() {
            if inp.running.is_empty() {
                break;
            }
            inp.running.clear();
            inp.batch.clear();
            continue;
        }
        for id in &r.start {
            if let Some(t) = inp.tasks.get_mut(id) {
                t.agent = "running".into();
                t.status = "review".into();
            }
        }
        inp.queue.retain(|id| !r.start.contains(id));
        inp.running.clear();
        inp.batch.clear();
        groups.push(r.start);
    }
    groups
}

pub fn prio_rank(p: &str) -> u8 {
    match p {
        "urgent" => 0,
        "high" => 1,
        "medium" => 2,
        "low" => 3,
        _ => 4,
    }
}

/// Insert ids into a queue: `end` (default), `front`, or `priority` (after equal priority).
pub fn insert_into_queue(
    queue: &[String],
    new: &[String],
    position: &str,
    priority_of: impl Fn(&str) -> String,
) -> Vec<String> {
    let rest: Vec<String> = queue
        .iter()
        .filter(|id| !new.contains(id))
        .cloned()
        .collect();
    match position {
        "front" => new.iter().cloned().chain(rest).collect(),
        "priority" => {
            let mut out = rest;
            for id in new {
                let r = prio_rank(&priority_of(id));
                let at = out
                    .iter()
                    .position(|x| prio_rank(&priority_of(x)) > r)
                    .unwrap_or(out.len());
                out.insert(at, id.clone());
            }
            out
        }
        _ => rest.into_iter().chain(new.iter().cloned()).collect(),
    }
}

// ---------------- streams (plans) ----------------

#[derive(Clone, Debug)]
pub struct StreamSched {
    /// `<plan>-<stream>`: also the branch suffix and the worktree folder.
    pub key: String,
    pub phase: u32,
    pub tasks: Vec<String>,
    pub files: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct StreamInput {
    pub streams: Vec<StreamSched>,
    /// task id -> (status, agent)
    pub tasks: HashMap<String, (String, String)>,
    pub running: Vec<String>,
    /// Streams this machine must not start (key -> why): another machine runs them.
    pub elsewhere: BTreeMap<String, String>,
    pub max_agents: usize,
    pub paused: bool,
    pub one_shot: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamResult {
    pub start: Vec<String>,
    pub waiting: BTreeMap<String, String>,
}

const OWNED_AGENTS: [&str; 6] = [
    "running",
    "blocked",
    "interrupted",
    "limited",
    "waiting",
    "planning",
];

pub fn stream_done(s: &StreamSched, tasks: &HashMap<String, (String, String)>) -> bool {
    s.tasks
        .iter()
        .all(|id| tasks.get(id).is_none_or(|t| doneish(&t.0)))
}

/// A stream whose session exists but isn't running: resumed elsewhere, never started fresh.
pub fn stream_owned(s: &StreamSched, tasks: &HashMap<String, (String, String)>) -> bool {
    s.tasks.iter().any(|id| {
        tasks
            .get(id)
            .is_some_and(|t| OWNED_AGENTS.contains(&t.1.as_str()))
    })
}

/// The first task of a stream that isn't in Review/Done.
pub fn next_stream_task(
    s: &StreamSched,
    tasks: &HashMap<String, (String, String)>,
) -> Option<String> {
    s.tasks
        .iter()
        .find(|id| tasks.get(*id).is_some_and(|t| !doneish(&t.0)))
        .cloned()
}

pub fn schedule_streams(input: &StreamInput) -> StreamResult {
    let mut waiting = BTreeMap::new();
    let open: Vec<&StreamSched> = input
        .streams
        .iter()
        .filter(|s| !stream_done(s, &input.tasks))
        .collect();
    let Some(phase) = open.iter().map(|s| s.phase).min() else {
        return StreamResult::default();
    };
    for s in open.iter().filter(|s| s.phase > phase) {
        waiting.insert(s.key.clone(), format!("Waits for phase {phase}"));
    }
    if input.paused && !input.one_shot {
        for s in &open {
            if !waiting.contains_key(&s.key) && !input.running.contains(&s.key) {
                waiting.insert(s.key.clone(), "Queue stopped".into());
            }
        }
        return StreamResult {
            start: vec![],
            waiting,
        };
    }
    let cap = if input.one_shot { 1 } else { usize::MAX };
    let free = input
        .max_agents
        .max(1)
        .saturating_sub(input.running.len())
        .min(cap);
    let mut busy: Vec<&StreamSched> = input
        .streams
        .iter()
        .filter(|s| {
            input.running.contains(&s.key)
                || (input.elsewhere.contains_key(&s.key) && stream_owned(s, &input.tasks))
        })
        .collect();
    let mut start: Vec<String> = Vec::new();
    for s in open.iter().filter(|x| x.phase == phase) {
        if input.running.contains(&s.key) {
            continue;
        }
        let mut wait = |m: String| {
            waiting.insert(s.key.clone(), m);
        };
        if let Some(why) = input.elsewhere.get(&s.key) {
            wait(why.clone());
            continue;
        }
        if stream_owned(s, &input.tasks) {
            wait("Has an agent session to resume".into());
            continue;
        }
        if s.tasks
            .iter()
            .any(|id| input.tasks.get(id).is_some_and(|t| t.1 == "failed"))
        {
            wait("A task of this stream failed".into());
            continue;
        }
        let queued = next_stream_task(s, &input.tasks)
            .and_then(|n| input.tasks.get(&n).map(|t| t.1 == "queued"));
        if queued != Some(true) {
            wait("Not queued".into());
            continue;
        }
        if start.len() >= free {
            wait("Waits for a free agent slot".into());
            continue;
        }
        if let Some(c) = busy
            .iter()
            .find(|b| files_overlap(&s.files, &b.files).is_some())
        {
            wait(format!("Touches the same files as stream {}", c.key));
            continue;
        }
        start.push(s.key.clone());
        busy.push(s);
    }
    StreamResult { start, waiting }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(files: Option<&[&str]>) -> PlanMeta {
        PlanMeta {
            files: files.map(|f| f.iter().map(|s| s.to_string()).collect()),
            parallel_safe: files.map(|_| true),
            ..Default::default()
        }
    }
    fn mk(id: &str, files: Option<&[&str]>) -> SchedTask {
        SchedTask {
            id: id.into(),
            status: "todo".into(),
            agent: "queued".into(),
            priority: "none".into(),
            meta: meta(files),
            held: None,
        }
    }
    fn input(tasks: Vec<SchedTask>) -> SchedInput {
        SchedInput {
            queue: tasks.iter().map(|t| t.id.clone()).collect(),
            tasks: tasks.into_iter().map(|t| (t.id.clone(), t)).collect(),
            running: vec![],
            elsewhere: Default::default(),
            max_agents: 2,
            run_mode: RunMode::Rolling,
            batch_size: 2,
            batch: vec![],
            paused: false,
            one_shot: false,
        }
    }
    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plan_meta_reads_the_triage_lines() {
        let m = plan_meta(
            "T-5",
            &v(&["T-1"]),
            "## Plan\n1. x\n- **Files:** `src/a.ts`, src-tauri/src/b.rs\nParallel-safe: no — touches lib.rs\nDepends: T-2, T-5\n\n## Progress log\nFiles: nope",
        );
        assert_eq!(m.files, Some(v(&["src/a.ts", "src-tauri/src/b.rs"])));
        assert_eq!(m.parallel_safe, Some(false));
        let mut d = m.depends.clone();
        d.sort();
        assert_eq!(d, v(&["T-1", "T-2"]));
        assert_eq!(plan_meta("T-1", &[], "## Plan\n"), PlanMeta::default());
        let m = plan_meta(
            "T-5",
            &[],
            "## Plan\nPhase: 2 — after T-3\nConflicts-with: T-6 (same panel), T-7, T-5\n",
        );
        assert_eq!(m.phase, Some(2));
        assert_eq!(m.conflicts_with, v(&["T-6", "T-7"]));
    }

    #[test]
    fn rolling_fills_free_slots_in_queue_order() {
        let ts = vec![mk("T-1", None), mk("T-2", None), mk("T-3", None)];
        assert_eq!(schedule(&input(ts.clone())).start, v(&["T-1", "T-2"]));
        let mut i = input(ts.clone());
        i.running = v(&["T-9"]);
        assert_eq!(schedule(&i).start, v(&["T-1"]));
        let mut i = input(ts);
        i.paused = true;
        assert!(schedule(&i).start.is_empty());
        i.one_shot = true;
        assert_eq!(schedule(&i).start, v(&["T-1"]));
    }

    #[test]
    fn dependencies_hold_tasks_back_until_review_or_done() {
        let mut dep = mk("T-1", None);
        dep.agent = "idle".into();
        dep.status = "in-progress".into();
        let mut t2 = mk("T-2", None);
        t2.meta.depends = v(&["T-1"]);
        let mut i = input(vec![dep.clone(), t2.clone()]);
        i.queue = v(&["T-2"]);
        let r = schedule(&i);
        assert!(r.start.is_empty());
        assert!(r.waiting["T-2"].contains("T-1"));
        dep.status = "review".into();
        let mut i = input(vec![dep, t2]);
        i.queue = v(&["T-2"]);
        assert_eq!(schedule(&i).start, v(&["T-2"]));
    }

    #[test]
    fn batch_waits_for_the_whole_batch() {
        let ts = vec![mk("T-1", None), mk("T-2", None), mk("T-3", None)];
        let mut i = input(ts);
        i.run_mode = RunMode::Batch;
        let r = schedule(&i);
        assert_eq!(r.start, v(&["T-1", "T-2"]));
        assert_eq!(r.batch, Some(v(&["T-1", "T-2"])));
        i.batch = v(&["T-0", "T-4"]);
        i.running = v(&["T-4"]);
        assert!(schedule(&i).start.is_empty());
    }

    #[test]
    fn parallel_safe_groups_by_files_and_isolates_exclusive_tasks() {
        let a = mk("T-1", Some(&["a.ts"]));
        let b = mk("T-2", Some(&["a.ts", "b.ts"]));
        let c = mk("T-3", Some(&["c.ts"]));
        let mut i = input(vec![a.clone(), b, c.clone()]);
        i.run_mode = RunMode::ParallelSafe;
        i.max_agents = 3;
        let r = schedule(&i);
        assert_eq!(r.start, v(&["T-1", "T-3"]));
        assert!(r.waiting["T-2"].contains("same files"));
        assert_eq!(preview_groups(&i, 6), vec![v(&["T-1", "T-3"]), v(&["T-2"])]);
        // An exclusive task at the head runs alone once nothing runs.
        let x = mk("T-4", None);
        let mut j = input(vec![x.clone(), c.clone()]);
        j.run_mode = RunMode::ParallelSafe;
        j.max_agents = 3;
        assert_eq!(schedule(&j).start, v(&["T-4"]));
        let mut run_a = a;
        run_a.agent = "running".into();
        j.tasks.insert("T-1".into(), run_a);
        j.running = v(&["T-1"]);
        assert!(schedule(&j).start.is_empty());
    }

    #[test]
    fn queue_insertion_by_position() {
        let p = |id: &str| {
            match id {
                "A" => "high",
                "B" => "low",
                _ => "medium",
            }
            .to_string()
        };
        assert_eq!(
            insert_into_queue(&v(&["A", "B"]), &v(&["N"]), "end", p),
            v(&["A", "B", "N"])
        );
        assert_eq!(
            insert_into_queue(&v(&["A", "B"]), &v(&["N"]), "front", p),
            v(&["N", "A", "B"])
        );
        assert_eq!(
            insert_into_queue(&v(&["A", "C", "B"]), &v(&["N"]), "priority", p),
            v(&["A", "C", "N", "B"])
        );
    }

    #[test]
    fn phase_one_starts_before_phase_two() {
        let mut late = mk("T-1", Some(&["a"]));
        late.meta.phase = Some(2);
        let early = mk("T-2", Some(&["b"]));
        let mut i = input(vec![late, early]);
        i.max_agents = 1;
        assert_eq!(schedule(&i).start, v(&["T-2"]));
    }

    #[test]
    fn conflicts_with_keeps_same_component_tasks_apart() {
        let a = mk("T-1", Some(&["a"]));
        let mut b = mk("T-2", Some(&["b"]));
        b.meta.conflicts_with = v(&["T-1"]);
        let c = mk("T-3", Some(&["c"]));
        let mut i = input(vec![a.clone(), b.clone(), c.clone()]);
        i.run_mode = RunMode::ParallelSafe;
        i.max_agents = 3;
        let r = schedule(&i);
        assert_eq!(r.start, v(&["T-1", "T-3"]));
        assert!(r.waiting["T-2"].contains("T-1"));
        let mut j = input(vec![b, c]);
        j.run_mode = RunMode::ParallelSafe;
        j.max_agents = 3;
        j.tasks.insert("T-1".into(), a);
        j.running = v(&["T-1"]);
        assert_eq!(schedule(&j).start, v(&["T-3"]));
    }

    fn st(key: &str, phase: u32, tasks: &[&str], files: &[&str]) -> StreamSched {
        StreamSched {
            key: key.into(),
            phase,
            tasks: v(tasks),
            files: v(files),
        }
    }
    fn stasks(list: &[(&str, &str, &str)]) -> HashMap<String, (String, String)> {
        list.iter()
            .map(|(id, s, a)| (id.to_string(), (s.to_string(), a.to_string())))
            .collect()
    }

    #[test]
    fn streams_respect_phases_files_and_ownership() {
        let streams = vec![
            st("p-a", 1, &["T-1"], &["src"]),
            st("p-b", 1, &["T-2"], &["src/x.ts"]),
            st("p-c", 1, &["T-3"], &["docs"]),
            st("p-d", 2, &["T-4"], &[]),
        ];
        let tasks = stasks(&[
            ("T-1", "todo", "queued"),
            ("T-2", "todo", "queued"),
            ("T-3", "todo", "queued"),
            ("T-4", "todo", "queued"),
        ]);
        let r = schedule_streams(&StreamInput {
            streams: streams.clone(),
            tasks: tasks.clone(),
            running: vec![],
            elsewhere: Default::default(),
            max_agents: 3,
            paused: false,
            one_shot: false,
        });
        assert_eq!(r.start, v(&["p-a", "p-c"]));
        assert!(r.waiting["p-b"].contains("p-a"));
        assert_eq!(r.waiting["p-d"], "Waits for phase 1");
        let owned = stasks(&[
            ("T-1", "in-progress", "interrupted"),
            ("T-2", "todo", "idle"),
            ("T-3", "review", "done"),
            ("T-4", "todo", "queued"),
        ]);
        let r = schedule_streams(&StreamInput {
            streams,
            tasks: owned,
            running: vec![],
            elsewhere: Default::default(),
            max_agents: 3,
            paused: false,
            one_shot: false,
        });
        assert!(r.start.is_empty());
        assert_eq!(r.waiting["p-a"], "Has an agent session to resume");
        assert_eq!(r.waiting["p-b"], "Not queued");
    }

    #[test]
    fn files_overlap_matches_folders() {
        assert_eq!(
            files_overlap(&v(&["src/"]), &v(&["./src/a.ts"])),
            Some("src".into())
        );
        assert_eq!(files_overlap(&v(&["a"]), &v(&["b"])), None);
    }
}
