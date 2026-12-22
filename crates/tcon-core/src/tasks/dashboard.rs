//! Cross-project dashboard: the numbers behind the desktop's Dashboard tab and the web app's
//! home screen (one implementation; `dashboard_get` on the tool registry and the host returns the
//! same JSON the desktop's `tasks_dashboard` command does).
//!
//! Read-only: [`overview_of`] reads `.tcon/` of every project it is given, open or closed, and
//! never creates `.tcon/` or registers a root for the quit hook (unlike `tasks::load`).
//! [`build_overview`] is pure (no clock, no disk) so it can be tested.

use serde::{Deserialize, Serialize};

use super::{read_board, read_tasks, tcon_dir};

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// Local time as written in the log: `YYYY-MM-DD HH:MM`.
    pub at: String,
    pub msg: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverviewTask {
    pub id: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub labels: Vec<String>,
    pub created: String,
    pub updated: String,
    pub agent: String,
    pub depends: Vec<String>,
    /// Machine that runs the card (`runner:`), "" = not set.
    pub runner: String,
    pub log: Vec<LogEntry>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectOverview {
    pub root: String,
    /// `.tcon/` exists; projects without it have no tasks and are left out of the dashboard.
    pub initialized: bool,
    pub tasks: Vec<OverviewTask>,
    pub max_agents: u32,
    pub paused: bool,
    pub queued: usize,
    /// column id → title, in board order
    pub columns: Vec<(String, String)>,
}

fn is_stamp(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 16
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b' ',
            13 => *c == b':',
            _ => c.is_ascii_digit(),
        })
}

/// Lines of `## Progress log`: `- YYYY-MM-DD HH:MM — message`. Other lines are ignored.
pub fn parse_log(sections: &str) -> Vec<LogEntry> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in sections.lines() {
        let t = line.trim();
        if let Some(h) = t.strip_prefix("## ") {
            inside = h.trim().eq_ignore_ascii_case("progress log");
            continue;
        }
        if !inside {
            continue;
        }
        let Some(rest) = t.strip_prefix("- ") else {
            continue;
        };
        let Some(stamp) = rest.get(..16) else {
            continue;
        };
        if !is_stamp(stamp) {
            continue;
        }
        let msg = rest[16..]
            .trim_start()
            .trim_start_matches(['—', '–', '-'])
            .trim();
        out.push(LogEntry {
            at: stamp.to_string(),
            msg: msg.to_string(),
        });
    }
    out
}

pub fn overview_of(root: &str) -> ProjectOverview {
    let initialized = tcon_dir(root).is_dir();
    if !initialized {
        return ProjectOverview {
            root: root.to_string(),
            initialized,
            tasks: vec![],
            max_agents: 1,
            paused: false,
            queued: 0,
            columns: vec![],
        };
    }
    let board = read_board(root);
    let (tasks, _) = read_tasks(root);
    // A card moved to Done while queued is not waiting any more.
    let queued = board
        .run_queue
        .iter()
        .filter(|id| !tasks.iter().any(|t| &t.id == *id && t.status == "done"))
        .count();
    let tasks = tasks
        .into_iter()
        .map(|t| OverviewTask {
            log: parse_log(&t.sections),
            runner: t.runner().to_string(),
            id: t.id,
            title: t.title,
            status: t.status,
            priority: t.priority,
            labels: t.labels,
            created: t.created,
            updated: t.updated,
            agent: t.agent,
            depends: t.depends,
        })
        .collect();
    ProjectOverview {
        root: root.to_string(),
        initialized,
        tasks,
        max_agents: board.settings.max_agents.max(1),
        paused: board.settings.paused,
        queued,
        columns: board
            .columns
            .iter()
            .map(|c| (c.id.clone(), c.title.clone()))
            .collect(),
    }
}

// ---------------- the dashboard numbers ----------------

/// A project as the dashboard knows it (open in the app, or only in the recent list / host work folder).
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DashProject {
    pub root: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub open: bool,
}

/// Days after which a card counts as stale / waiting too long / untriaged.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Thresholds {
    pub stale_days: f64,
    pub review_days: f64,
    pub inbox_days: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            stale_days: 3.0,
            review_days: 3.0,
            inbox_days: 7.0,
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Attention {
    /// stuck | stale | review | inbox
    pub kind: &'static str,
    /// high | medium | low
    pub severity: &'static str,
    pub root: String,
    pub project: String,
    pub task_id: String,
    pub title: String,
    /// what is wrong, e.g. "agent blocked, waiting for an answer"
    pub reason: String,
    /// how long it has been like that (ms)
    pub age: i64,
    /// Machine that runs the card, "" = not set.
    pub runner: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ColumnCount {
    pub id: String,
    pub title: String,
    pub count: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectStats {
    pub root: String,
    pub name: String,
    pub color: Option<String>,
    pub open: bool,
    /// in board order
    pub columns: Vec<ColumnCount>,
    pub total: usize,
    pub open_tasks: usize,
    pub active: usize,
    pub max_agents: u32,
    pub paused: bool,
    /// "usage limit" | "stopped"
    pub pause_reason: Option<&'static str>,
    pub queued: usize,
    /// blocked / failed / interrupted agents and stale cards (not old review or inbox cards)
    pub attention: usize,
    /// agents that can't continue without you: blocked or failed
    pub needs_you: usize,
    /// cards waiting in Review
    pub to_review: usize,
}

/// A card the dashboard points at (a KPI's list, "recent activity").
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskRef {
    pub root: String,
    pub project: String,
    pub task_id: String,
    pub title: String,
    pub status: String,
    pub agent: String,
    pub runner: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    #[serde(flatten)]
    pub task: TaskRef,
    /// `YYYY-MM-DD HH:MM` (local, as in the log)
    pub at: String,
    pub msg: String,
    /// epoch ms, for sorting
    pub ts: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub open: usize,
    pub in_progress: usize,
    pub review: usize,
    pub inbox: usize,
    pub done: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Wip {
    pub active: usize,
    pub capacity: u32,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Paused {
    pub name: String,
    pub root: String,
    pub reason: &'static str,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub projects: Vec<ProjectStats>,
    pub attention: Vec<Attention>,
    /// Review and inbox cards that have waited past their threshold: a backlog, not an alarm.
    pub old: Vec<Attention>,
    pub totals: Totals,
    pub wip: Wip,
    /// tasks that reached Review/Done per week, oldest first, last entry = the current week
    pub throughput: Vec<usize>,
    /// median hours from created to "ready for review" (None = no data)
    pub cycle_hours: Option<f64>,
    pub paused: Vec<Paused>,
    /// blocked and failed agents (what "N need you" opens)
    pub needs_you: Vec<TaskRef>,
    /// cards waiting in Review
    pub review: Vec<TaskRef>,
    /// cards whose agent works now
    pub running: Vec<TaskRef>,
    /// newest progress-log lines across all projects
    pub recent: Vec<Recent>,
}

const DAY: i64 = 86_400_000;
pub const WEEKS: usize = 8;
const RECENT: usize = 12;

/// `YYYY-MM-DD HH:MM` (local time, as the progress log writes it) → epoch ms.
pub fn parse_log_time(at: &str) -> Option<i64> {
    if !is_stamp(at) {
        return None;
    }
    let n = chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").ok()?;
    n.and_local_timezone(chrono::Local)
        .earliest()
        .map(|d| d.timestamp_millis())
}

fn iso(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp_millis());
    }
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .ok()
        .and_then(|n| n.and_local_timezone(chrono::Local).earliest())
        .map(|d| d.timestamp_millis())
}

/// Last sign of life: newest progress-log line, else `updated`, else `created`.
pub fn last_activity(t: &OverviewTask) -> Option<i64> {
    t.log
        .iter()
        .filter_map(|l| parse_log_time(&l.at))
        .max()
        .or_else(|| iso(&t.updated))
        .or_else(|| iso(&t.created))
}

fn is_ready(msg: &str) -> bool {
    msg.to_lowercase().contains("ready for review")
}

/// When the task reached Review: its (last) "ready for review" line, else `updated` if it sits in Review/Done.
pub fn review_time(t: &OverviewTask) -> Option<i64> {
    t.log
        .iter()
        .filter(|l| is_ready(&l.msg))
        .filter_map(|l| parse_log_time(&l.at))
        .max()
        .or_else(|| {
            (t.status == "review" || t.status == "done")
                .then(|| iso(&t.updated))
                .flatten()
        })
}

fn days(ms: i64) -> String {
    let d = ms / DAY;
    if d >= 1 {
        return format!("{d} day{}", if d == 1 { "" } else { "s" });
    }
    let h = ms / 3_600_000;
    if h >= 1 {
        format!("{h} h")
    } else {
        "under an hour".into()
    }
}

fn stuck(agent: &str) -> Option<(&'static str, &'static str)> {
    match agent {
        "failed" => Some(("high", "agent failed")),
        "blocked" => Some(("high", "agent blocked, waiting for an answer")),
        "limited" => Some(("medium", "agent paused by a usage limit")),
        "interrupted" => Some(("medium", "agent interrupted")),
        _ => None,
    }
}

/// The agent can't go on until the user does something.
fn needs_user(agent: &str) -> bool {
    matches!(agent, "blocked" | "failed")
}

fn severity_rank(s: &str) -> u8 {
    match s {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    }
}

fn is_active_agent(agent: &str) -> bool {
    matches!(agent, "running" | "planning" | "blocked")
}

struct Flag {
    kind: &'static str,
    severity: &'static str,
    reason: String,
    age: i64,
}

/// The one thing wrong with a task (most severe first), or None.
fn attention_of(t: &OverviewTask, th: &Thresholds, now: i64) -> Option<Flag> {
    if t.status == "done" {
        return None;
    }
    let last = last_activity(t);
    let since = |at: Option<i64>| now - at.or(last).unwrap_or(now);
    if let Some((severity, label)) = stuck(&t.agent) {
        return Some(Flag {
            kind: "stuck",
            severity,
            reason: label.into(),
            age: since(last).max(0),
        });
    }
    let limit = |d: f64| (d * DAY as f64) as i64;
    match t.status.as_str() {
        "in-progress" => {
            let age = since(last);
            (age > limit(th.stale_days)).then(|| Flag {
                kind: "stale",
                severity: "medium",
                reason: format!("in progress, no activity for {}", days(age)),
                age,
            })
        }
        "review" => {
            let age = since(review_time(t));
            (age > limit(th.review_days)).then(|| Flag {
                kind: "review",
                severity: "low",
                reason: format!("waiting for review for {}", days(age)),
                age,
            })
        }
        "inbox" => {
            let age = since(iso(&t.created));
            (age > limit(th.inbox_days)).then(|| Flag {
                kind: "inbox",
                severity: "low",
                reason: format!("untriaged for {}", days(age)),
                age,
            })
        }
        _ => None,
    }
}

fn median(mut xs: Vec<i64>) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_unstable();
    let m = xs.len() / 2;
    Some(if xs.len() % 2 == 1 {
        xs[m] as f64
    } else {
        (xs[m - 1] + xs[m]) as f64 / 2.0
    })
}

/// Compare ids like `T-9` < `T-10`.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| {
        let i = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
        let n: u64 = s[i..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap_or(0);
        (s[..i].to_string(), n)
    };
    split(a).cmp(&split(b)).then_with(|| a.cmp(b))
}

const DEFAULT_COLUMNS: [(&str, &str); 5] = [
    ("inbox", "Inbox"),
    ("todo", "Todo"),
    ("in-progress", "In progress"),
    ("review", "Review"),
    ("done", "Done"),
];

/// The dashboard numbers from already-read projects. Pure: `now` is epoch ms.
pub fn build_overview(
    data: &[ProjectOverview],
    projects: &[DashProject],
    th: &Thresholds,
    now: i64,
) -> Overview {
    let mut stats: Vec<ProjectStats> = Vec::new();
    let mut attention: Vec<Attention> = Vec::new();
    let mut old: Vec<Attention> = Vec::new();
    let mut throughput = vec![0usize; WEEKS];
    let mut cycles: Vec<i64> = Vec::new();
    let mut totals = Totals::default();
    let mut paused = Vec::new();
    let (mut active, mut capacity) = (0usize, 0u32);
    let (mut blocked_refs, mut review_refs, mut running) = (Vec::new(), Vec::new(), Vec::new());
    let mut recent: Vec<Recent> = Vec::new();

    for d in data.iter().filter(|d| d.initialized) {
        let info = projects.iter().find(|p| p.root == d.root);
        let name = info.map(|p| p.name.clone()).unwrap_or_else(|| {
            d.root
                .split('/')
                .rfind(|s| !s.is_empty())
                .unwrap_or(&d.root)
                .to_string()
        });
        let count = |status: &str| d.tasks.iter().filter(|t| t.status == status).count();
        let (mut act, mut flagged, mut needs, mut to_review) = (0usize, 0usize, 0usize, 0usize);
        for t in &d.tasks {
            let tref = || TaskRef {
                root: d.root.clone(),
                project: name.clone(),
                task_id: t.id.clone(),
                title: t.title.clone(),
                status: t.status.clone(),
                agent: t.agent.clone(),
                runner: t.runner.clone(),
            };
            if is_active_agent(&t.agent) && t.status != "done" {
                act += 1;
                running.push(tref());
            }
            if t.status != "done" && needs_user(&t.agent) {
                needs += 1;
                blocked_refs.push(tref());
            } else if t.status == "review" {
                to_review += 1;
                review_refs.push(tref());
            }
            if let Some(a) = attention_of(t, th, now) {
                let list = if matches!(a.kind, "review" | "inbox") {
                    &mut old
                } else {
                    flagged += 1;
                    &mut attention
                };
                list.push(Attention {
                    kind: a.kind,
                    severity: a.severity,
                    root: d.root.clone(),
                    project: name.clone(),
                    task_id: t.id.clone(),
                    title: t.title.clone(),
                    reason: a.reason,
                    age: a.age,
                    runner: t.runner.clone(),
                });
            }
            for l in &t.log {
                if let Some(ts) = parse_log_time(&l.at) {
                    recent.push(Recent {
                        task: tref(),
                        at: l.at.clone(),
                        msg: l.msg.clone(),
                        ts,
                    });
                }
            }
            if let Some(rt) = review_time(t) {
                let week = WEEKS as i64 - 1 - (now - rt).div_euclid(7 * DAY);
                if (0..WEEKS as i64).contains(&week) {
                    throughput[week as usize] += 1;
                }
                // Only an explicit "ready for review" line gives a trustworthy cycle time.
                if let Some(c) = iso(&t.created)
                    && t.log.iter().any(|l| is_ready(&l.msg))
                    && rt >= c
                    && now - rt <= WEEKS as i64 * 7 * DAY
                {
                    cycles.push(rt - c);
                }
            }
        }
        let open_tasks = d.tasks.iter().filter(|t| t.status != "done").count();
        totals.open += open_tasks;
        totals.in_progress += count("in-progress");
        totals.review += count("review");
        totals.inbox += count("inbox");
        totals.done += count("done");
        let limited = d.tasks.iter().any(|t| t.agent == "limited");
        let pause_reason = d
            .paused
            .then_some(if limited { "usage limit" } else { "stopped" });
        if let Some(reason) = pause_reason {
            paused.push(Paused {
                name: name.clone(),
                root: d.root.clone(),
                reason,
            });
        }
        active += act;
        capacity += d.max_agents;
        let cols: Vec<(String, String)> = if d.columns.is_empty() {
            DEFAULT_COLUMNS
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        } else {
            d.columns.clone()
        };
        stats.push(ProjectStats {
            root: d.root.clone(),
            name,
            color: info.and_then(|p| p.color.clone()),
            open: info.is_some_and(|p| p.open),
            columns: cols
                .into_iter()
                .map(|(id, title)| ColumnCount {
                    count: count(&id),
                    id,
                    title,
                })
                .collect(),
            total: d.tasks.len(),
            open_tasks,
            active: act,
            max_agents: d.max_agents,
            paused: d.paused,
            pause_reason,
            queued: d.queued,
            attention: flagged,
            needs_you: needs,
            to_review,
        });
    }

    let by_severity = |a: &Attention, b: &Attention| {
        severity_rank(a.severity)
            .cmp(&severity_rank(b.severity))
            .then(b.age.cmp(&a.age))
            .then_with(|| natural_cmp(&a.task_id, &b.task_id))
    };
    attention.sort_by(by_severity);
    old.sort_by(by_severity);
    // Projects with the most to look at first, then by open work.
    stats.sort_by(|a, b| {
        b.needs_you
            .cmp(&a.needs_you)
            .then(b.attention.cmp(&a.attention))
            .then(b.open_tasks.cmp(&a.open_tasks))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    recent.sort_by_key(|a| std::cmp::Reverse(a.ts));
    recent.truncate(RECENT);
    // stable order (the files come in directory order): project, then task number
    let by_id = |a: &TaskRef, b: &TaskRef| {
        a.project
            .cmp(&b.project)
            .then_with(|| natural_cmp(&a.task_id, &b.task_id))
    };
    blocked_refs.sort_by(by_id);
    review_refs.sort_by(by_id);
    running.sort_by(by_id);
    Overview {
        projects: stats,
        attention,
        old,
        totals,
        wip: Wip { active, capacity },
        throughput,
        cycle_hours: median(cycles).map(|ms| ms / 3_600_000.0),
        paused,
        needs_you: blocked_refs,
        review: review_refs,
        running,
        recent,
    }
}

/// Read every project's `.tcon/` and compute the dashboard. Read-only (see [`overview_of`]).
pub fn dashboard(projects: &[DashProject], th: &Thresholds) -> Overview {
    let data: Vec<ProjectOverview> = projects.iter().map(|p| overview_of(&p.root)).collect();
    build_overview(&data, projects, th, chrono::Utc::now().timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::fs;

    fn tmp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tcon-overview-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn file_task(id: &str, status: &str, agent: &str, log: &str) -> String {
        format!(
            "---\nid: {id}\ntitle: \"Task {id}\"\nstatus: {status}\npriority: high\nlabels: [a]\ncreated: 2026-11-01T10:00:00Z\nupdated: 2026-11-02T10:00:00Z\nagent: {agent}\nbranch:\ncommits: []\n---\n\nBody\n\n## Plan\n\n## Progress log\n{log}\n## Verification\n"
        )
    }

    #[test]
    fn log_lines_are_parsed() {
        let s = "## Plan\n- 2026-01-01 00:00 — not in the log\n\n## Progress log\n- 2026-11-27 10:00 — Created\n- 2026-11-28 09:30 - Blocked — which db?\nfree text\n- bad line\n\n## Verification\n";
        let l = parse_log(s);
        assert_eq!(l.len(), 2);
        assert_eq!(
            l[0],
            LogEntry {
                at: "2026-11-27 10:00".into(),
                msg: "Created".into()
            }
        );
        assert_eq!(l[1].at, "2026-11-28 09:30");
        assert_eq!(l[1].msg, "Blocked — which db?");
    }

    #[test]
    fn reads_projects_without_creating_anything() {
        let root = tmp();
        let r = root.to_string_lossy().into_owned();
        let none = overview_of(&r);
        assert!(!none.initialized && none.tasks.is_empty());
        assert!(!root.join(".tcon").exists(), "must stay read-only");

        let dir = root.join(".tcon/tasks");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("T-1.md"),
            file_task(
                "T-1",
                "in-progress",
                "blocked",
                "- 2026-11-02 10:00 — Started\n- 2026-11-03 11:00 — Blocked — question\n",
            ),
        )
        .unwrap();
        fs::write(
            dir.join("T-2.md"),
            file_task("T-2", "inbox", "idle", "- 2026-11-01 10:00 — Created\n"),
        )
        .unwrap();
        fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let o = overview_of(&r);
        assert!(o.initialized);
        assert_eq!(o.tasks.len(), 2);
        let t1 = o.tasks.iter().find(|t| t.id == "T-1").unwrap();
        assert_eq!(
            (t1.status.as_str(), t1.agent.as_str()),
            ("in-progress", "blocked")
        );
        assert_eq!(t1.log.len(), 2);
        assert_eq!(t1.log[1].msg, "Blocked — question");
        assert!(o.columns.iter().any(|(id, _)| id == "review"));
        assert!(
            !root.join(".tcon/board.json").exists(),
            "must not write the board"
        );

        // the whole dashboard reads the same files, still without writing
        let d = dashboard(
            &[DashProject {
                root: r.clone(),
                name: "P".into(),
                color: None,
                open: false,
            }],
            &Thresholds::default(),
        );
        assert_eq!(d.projects.len(), 1);
        assert_eq!(d.needs_you.len(), 1, "the blocked agent");
        assert_eq!(d.needs_you[0].task_id, "T-1");
        assert!(d.recent.len() == 3 && d.recent[0].msg == "Blocked — question");
        assert!(!root.join(".tcon/board.json").exists());
        let _ = fs::remove_dir_all(root);
    }

    fn local(y: i32, mo: u32, d: u32, h: u32) -> i64 {
        chrono::Local
            .with_ymd_and_hms(y, mo, d, h, 0, 0)
            .earliest()
            .unwrap()
            .timestamp_millis()
    }
    fn now() -> i64 {
        local(2026, 11, 29, 12)
    }
    fn days_ago(n: i64) -> i64 {
        now() - n * DAY
    }
    fn stamp(ms: i64) -> String {
        chrono::Local
            .timestamp_millis_opt(ms)
            .unwrap()
            .format("%Y-%m-%d %H:%M")
            .to_string()
    }
    fn iso_at(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }
    fn task(id: &str, status: &str, agent: &str) -> OverviewTask {
        OverviewTask {
            id: id.into(),
            title: "t".into(),
            status: status.into(),
            priority: "none".into(),
            labels: vec![],
            created: iso_at(days_ago(20)),
            updated: iso_at(days_ago(20)),
            agent: agent.into(),
            depends: vec![],
            runner: String::new(),
            log: vec![],
        }
    }
    fn logged(mut t: OverviewTask, msg: &str, ago: i64) -> OverviewTask {
        t.log.push(LogEntry {
            at: stamp(days_ago(ago)),
            msg: msg.into(),
        });
        t
    }
    fn proj(tasks: Vec<OverviewTask>) -> ProjectOverview {
        ProjectOverview {
            root: "/p/a".into(),
            initialized: true,
            tasks,
            max_agents: 2,
            paused: false,
            queued: 0,
            columns: vec![],
        }
    }
    fn th() -> Thresholds {
        Thresholds::default()
    }

    #[test]
    fn log_timestamps_are_local_time() {
        assert_eq!(parse_log_time("2026-11-29 12:00"), Some(now()));
        assert_eq!(parse_log_time("yesterday"), None);
    }

    #[test]
    fn stuck_agents_beat_everything_else_and_are_ranked() {
        let sev = |agent: &str, ago: i64| {
            attention_of(
                &logged(task("T-1", "in-progress", agent), "Started", ago),
                &th(),
                now(),
            )
            .map(|a| (a.kind, a.severity))
        };
        assert_eq!(sev("blocked", 0), Some(("stuck", "high")));
        assert_eq!(sev("failed", 0), Some(("stuck", "high")));
        assert_eq!(sev("limited", 0), Some(("stuck", "medium")));
        assert_eq!(sev("interrupted", 9), Some(("stuck", "medium")));
    }

    #[test]
    fn stale_means_in_progress_without_a_log_line_for_n_days() {
        let t = |ago| logged(task("T-1", "in-progress", "idle"), "Started", ago);
        assert!(attention_of(&t(2), &th(), now()).is_none());
        let a = attention_of(&t(5), &th(), now()).unwrap();
        assert_eq!(a.kind, "stale");
        assert!(a.reason.contains("5 days"), "{}", a.reason);
        let strict = Thresholds {
            stale_days: 1.0,
            ..th()
        };
        assert_eq!(attention_of(&t(2), &strict, now()).unwrap().kind, "stale");
        let todo = logged(task("T-2", "todo", "idle"), "Started", 30);
        assert!(attention_of(&todo, &th(), now()).is_none());
    }

    #[test]
    fn review_and_inbox_wait_times() {
        let rev = |ago| {
            logged(
                task("T-1", "review", "done"),
                "Done — ready for review",
                ago,
            )
        };
        assert_eq!(attention_of(&rev(4), &th(), now()).unwrap().kind, "review");
        assert!(attention_of(&rev(1), &th(), now()).is_none());
        let inbox = |ago| {
            let mut t = task("T-2", "inbox", "idle");
            t.created = iso_at(days_ago(ago));
            t
        };
        assert_eq!(attention_of(&inbox(8), &th(), now()).unwrap().kind, "inbox");
        assert!(attention_of(&inbox(2), &th(), now()).is_none());
        assert!(attention_of(&task("T-3", "done", "failed"), &th(), now()).is_none());
    }

    #[test]
    fn review_time_falls_back_to_updated() {
        let mut t = task("T-1", "review", "idle");
        t.updated = iso_at(days_ago(2));
        assert!((review_time(&t).unwrap() - days_ago(2)).abs() < 1000);
        assert!(review_time(&task("T-2", "todo", "idle")).is_none());
    }

    #[test]
    fn totals_attention_order_wip_throughput_cycle_time_paused() {
        let mut t3 = logged(task("T-3", "review", "done"), "Done — ready for review", 1);
        t3.created = iso_at(days_ago(3));
        let mut t4 = logged(task("T-4", "done", "idle"), "Done — ready for review", 9);
        t4.created = iso_at(days_ago(10));
        let mut t5 = task("T-5", "inbox", "idle");
        t5.created = iso_at(days_ago(30));
        let tasks = vec![
            logged(task("T-1", "in-progress", "blocked"), "Started", 1),
            logged(task("T-2", "in-progress", "running"), "Started", 6),
            t3,
            t4,
            t5,
            task("T-6", "limited-test", "limited"),
        ];
        let mut p = proj(tasks);
        p.paused = true;
        let none = ProjectOverview {
            root: "/p/none".into(),
            initialized: false,
            ..proj(vec![])
        };
        let known = [DashProject {
            root: "/p/a".into(),
            name: "Alpha".into(),
            color: None,
            open: true,
        }];
        let o = build_overview(&[p, none], &known, &th(), now());
        assert_eq!(o.projects.len(), 1);
        assert_eq!(o.projects[0].name, "Alpha");
        let ids: Vec<_> = o.attention.iter().map(|a| a.task_id.as_str()).collect();
        assert_eq!(ids, ["T-1", "T-6", "T-2"]);
        let old: Vec<_> = o.old.iter().map(|a| a.task_id.as_str()).collect();
        assert_eq!(old, ["T-5"], "old inbox cards are not attention");
        assert_eq!((o.totals.open, o.totals.review, o.totals.done), (5, 1, 1));
        assert_eq!(
            o.wip,
            Wip {
                active: 2,
                capacity: 2
            }
        );
        assert_eq!(o.throughput[7], 1, "T-3, this week");
        assert_eq!(o.throughput[6], 1, "T-4, last week");
        assert_eq!(o.throughput.iter().sum::<usize>(), 2);
        // T-3: 3 days - 1 day = 48 h; T-4: 10 - 9 = 24 h; median = 36 h
        assert!((o.cycle_hours.unwrap() - 36.0).abs() < 0.1);
        assert_eq!(
            o.paused,
            [Paused {
                name: "Alpha".into(),
                root: "/p/a".into(),
                reason: "usage limit"
            }]
        );
        assert_eq!(o.projects[0].pause_reason, Some("usage limit"));
        assert_eq!(o.projects[0].attention, 3);
        // "needs you" is the blocked agent only; the card in Review is listed apart
        let need: Vec<_> = o.needs_you.iter().map(|t| t.task_id.as_str()).collect();
        assert_eq!(need, ["T-1"]);
        assert_eq!(o.projects[0].needs_you, 1);
        let review: Vec<_> = o.review.iter().map(|t| t.task_id.as_str()).collect();
        assert_eq!(review, ["T-3"]);
        assert_eq!(o.projects[0].to_review, 1);
        let run: Vec<_> = o.running.iter().map(|t| t.task_id.as_str()).collect();
        assert_eq!(run, ["T-1", "T-2"]);
        assert!(!o.recent.is_empty());
    }

    #[test]
    fn plain_stop_and_folder_name_fallback_and_json_shape() {
        let mut p = proj(vec![task("T-1", "todo", "idle")]);
        p.paused = true;
        let o = build_overview(&[p], &[], &th(), now());
        assert_eq!(o.paused[0].reason, "stopped");
        assert_eq!(o.paused[0].name, "a");
        assert_eq!(o.cycle_hours, None);
        // the web app reads exactly these keys
        let v = serde_json::to_value(&o).unwrap();
        for k in [
            "projects",
            "attention",
            "totals",
            "wip",
            "throughput",
            "cycleHours",
            "paused",
            "needsYou",
            "running",
            "recent",
        ] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert!(v["projects"][0].get("pauseReason").is_some());
        assert_eq!(v["totals"]["inProgress"], 0);
    }

    #[test]
    fn ids_sort_naturally() {
        use std::cmp::Ordering::*;
        assert_eq!(natural_cmp("T-9", "T-10"), Less);
        assert_eq!(natural_cmp("T-10", "T-9"), Greater);
    }
}
