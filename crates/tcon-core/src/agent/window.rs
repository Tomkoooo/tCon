//! Scheduled cards: queued tasks that only run inside the board's time window.
//!
//! A card is scheduled by its `schedule:` frontmatter key: `window` (runs when the window is
//! open) or `paused` (the window closed while it worked; its session continues next time). The
//! window is wall-clock time on the machine that runs the queue, so DST needs no special case.
//! Everything that decides is pure; [`park`] is the one function that writes.
use std::collections::{HashMap, HashSet};

use chrono::{Datelike, Days, Local, NaiveDateTime, NaiveTime, Timelike};

use crate::tasks::{self, BoardSettings, Task, TaskPatch};

/// `schedule:` of a card waiting for the window (or working in it).
pub const WINDOW: &str = "window";
/// `schedule:` of a card the window cut off: resume its session, don't start over.
pub const PAUSED: &str = "paused";

/// `HH:MM` (24-hour) → minutes after midnight.
pub fn parse_time(s: &str) -> Option<u32> {
    let t = NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()?;
    Some(t.hour() * 60 + t.minute())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    start: u32,
    end: u32,
    /// Days the window *starts* on, 0 = Monday; empty = every day.
    days: Vec<u8>,
}

impl Window {
    /// The board's window, or `None` while start and end aren't both set.
    pub fn of(s: &BoardSettings) -> Option<Self> {
        Some(Self {
            start: parse_time(&s.schedule_start)?,
            end: parse_time(&s.schedule_end)?,
            days: s.schedule_days.clone(),
        })
    }

    fn starts_on(&self, weekday: u32) -> bool {
        self.days.is_empty() || self.days.iter().any(|d| u32::from(*d) == weekday)
    }

    /// Open at `now`? `end` before `start` crosses midnight; equal times mean the whole day.
    pub fn is_open(&self, now: NaiveDateTime) -> bool {
        let m = now.hour() * 60 + now.minute();
        let today = now.weekday().num_days_from_monday();
        let yesterday = (today + 6) % 7;
        if self.start < self.end {
            self.starts_on(today) && m >= self.start && m < self.end
        } else {
            (self.starts_on(today) && m >= self.start)
                || (self.starts_on(yesterday) && m < self.end)
        }
    }

    /// When a closed window opens next (within a week).
    pub fn next_open(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let at = NaiveTime::from_hms_opt(self.start / 60, self.start % 60, 0)?;
        (0..=7)
            .filter_map(|d| now.date().checked_add_days(Days::new(d)))
            .filter(|date| self.starts_on(date.weekday().num_days_from_monday()))
            .map(|date| date.and_time(at))
            .find(|t| *t > now)
    }
}

/// This machine's wall clock.
pub fn now() -> NaiveDateTime {
    Local::now().naive_local()
}

/// May scheduled cards of this board run at `now`?
pub fn open_at(s: &BoardSettings, now: NaiveDateTime) -> bool {
    Window::of(s).is_some_and(|w| w.is_open(now))
}

/// Why a scheduled card waits at `now`; `None` while the window is open.
pub fn waits(s: &BoardSettings, now: NaiveDateTime) -> Option<String> {
    let Some(w) = Window::of(s) else {
        return Some("Scheduled: set a time window in the Run queue".into());
    };
    if w.is_open(now) {
        return None;
    }
    Some(match w.next_open(now) {
        Some(t) if t.date() == now.date() => format!("Scheduled: starts {}", t.format("%H:%M")),
        Some(t) => format!("Scheduled: starts {}", t.format("%a %H:%M")),
        None => "Scheduled: waits for the time window".into(),
    })
}

/// What an agent is told when its window has closed.
pub fn save_message(grace_min: u32) -> String {
    format!(
        "The scheduled time window has closed. Save now: commit your work in progress on your branch, \
         add a line to the task's Progress log saying where you are and what is next, then stop. Don't \
         change status or agent. tCon stops this session in {grace_min} minutes and continues it in the next window."
    )
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "action", content = "id", rename_all = "lowercase")]
pub enum Step {
    /// Type [`save_message`] into the agent's terminal.
    Warn(String),
    /// The grace time is over: close the terminal, then [`park`].
    Stop(String),
    /// No terminal to close: [`park`].
    Park(String),
}

/// Remembers when each agent was told to save.
#[derive(Debug, Default)]
pub struct Closer {
    warned: HashMap<(String, String), i64>,
}

impl Closer {
    /// What to do now about the scheduled agents of `root`. `live` = ids with a terminal.
    /// Call it regularly; while the window is open it only forgets old warnings. A `limited`
    /// agent is left to the usage-limit handling, which parks it instead of resuming it.
    pub fn steps(
        &mut self,
        root: &str,
        tasks: &[Task],
        open: bool,
        live: &HashSet<String>,
        grace_ms: i64,
        now_ms: i64,
    ) -> Vec<Step> {
        if open {
            self.warned.retain(|(r, _), _| r != root);
            return vec![];
        }
        let mut out = vec![];
        // Stream cards are not scheduled: their stream would restart them right away.
        let scheduled =
            |t: &&Task| !t.schedule().is_empty() && !t.extra.iter().any(|(k, _)| k == "stream");
        for t in tasks.iter().filter(scheduled) {
            let key = (root.to_string(), t.id.clone());
            let working = matches!(t.agent.as_str(), "running" | "blocked");
            if working && live.contains(&t.id) {
                match self.warned.get(&key) {
                    None => {
                        self.warned.insert(key, now_ms);
                        // Typing into a blocked agent could answer its question.
                        if t.agent == "running" {
                            out.push(Step::Warn(t.id.clone()));
                        }
                    }
                    Some(at) if now_ms - at >= grace_ms => {
                        self.warned.remove(&key);
                        out.push(Step::Stop(t.id.clone()));
                    }
                    Some(_) => {}
                }
                continue;
            }
            self.warned.remove(&key);
            if t.agent == "interrupted" || (working && !t.pane_id.is_empty()) {
                out.push(Step::Park(t.id.clone()));
            }
        }
        out
    }
}

/// Put a cut-off card back at the front of the queue, to continue its session next window.
pub fn park(root: &str, id: &str) -> Result<(), String> {
    let state = tasks::load(root);
    let t = state
        .tasks
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no task {id}"))?;
    let resumable = crate::sessions::valid_session_id(&t.session);
    tasks::update(
        root,
        id,
        TaskPatch {
            agent: Some("queued".into()),
            pane_id: Some(String::new()),
            schedule: Some(if resumable { PAUSED } else { WINDOW }.into()),
            log: Some("Paused by the schedule: continues in the next time window".into()),
            ..Default::default()
        },
    )?;
    let mut queue = vec![id.to_string()];
    queue.extend(state.board.run_queue.into_iter().filter(|x| x != id));
    tasks::set_queue(root, queue, None).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    /// 2026-12-21 is a Monday.
    fn at(day: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    fn settings(start: &str, end: &str, days: &[u8]) -> BoardSettings {
        BoardSettings {
            schedule_start: start.into(),
            schedule_end: end.into(),
            schedule_days: days.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn a_day_window_opens_and_closes() {
        let s = settings("09:00", "17:00", &[]);
        assert!(!open_at(&s, at(21, 8, 59)));
        assert!(open_at(&s, at(21, 9, 0)));
        assert!(!open_at(&s, at(21, 17, 0)));
        assert_eq!(waits(&s, at(21, 8, 0)).unwrap(), "Scheduled: starts 09:00");
        assert_eq!(
            waits(&s, at(21, 18, 0)).unwrap(),
            "Scheduled: starts Tue 09:00"
        );
        assert_eq!(waits(&s, at(21, 10, 0)), None);
    }

    #[test]
    fn a_night_window_belongs_to_the_day_it_starts_on() {
        // Fridays only: Friday 22:00 to Saturday 06:00.
        let s = settings("22:00", "06:00", &[4]);
        assert!(open_at(&s, at(25, 23, 0)));
        assert!(open_at(&s, at(26, 5, 59)));
        assert!(!open_at(&s, at(26, 6, 0)));
        assert!(!open_at(&s, at(26, 23, 0)));
        assert!(!open_at(&s, at(25, 5, 0)), "Thursday night isn't listed");
        assert_eq!(
            Window::of(&s).unwrap().next_open(at(26, 7, 0)),
            Some(
                NaiveDate::from_ymd_opt(2027, 1, 1)
                    .unwrap()
                    .and_hms_opt(22, 0, 0)
                    .unwrap()
            )
        );
    }

    #[test]
    fn a_window_slept_through_is_simply_over() {
        let s = settings("01:00", "02:00", &[]);
        assert!(!open_at(&s, at(21, 9, 0)));
        assert_eq!(
            waits(&s, at(21, 9, 0)).unwrap(),
            "Scheduled: starts Tue 01:00"
        );
    }

    #[test]
    fn no_window_means_scheduled_cards_wait() {
        for s in [settings("", "", &[]), settings("22:00", "", &[])] {
            assert!(!open_at(&s, at(21, 23, 0)));
            assert!(
                waits(&s, at(21, 23, 0))
                    .unwrap()
                    .contains("set a time window")
            );
        }
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("7:05"), Some(425));
    }

    fn task(id: &str, agent: &str, schedule: &str) -> Task {
        let mut t = Task {
            id: id.into(),
            agent: agent.into(),
            pane_id: "p".into(),
            ..Default::default()
        };
        if !schedule.is_empty() {
            t.extra.push(("schedule".into(), schedule.into()));
        }
        t
    }

    #[test]
    fn agents_are_warned_then_stopped_after_the_grace_time() {
        let tasks = [
            task("T-1", "running", WINDOW),
            task("T-2", "blocked", WINDOW),
            task("T-3", "running", ""),
            task("T-4", "interrupted", WINDOW),
            task("T-5", "limited", WINDOW),
        ];
        let mut stream = task("T-6", "running", WINDOW);
        stream.extra.push(("stream".into(), "a".into()));
        let mut tasks = tasks.to_vec();
        tasks.push(stream);
        let live: HashSet<String> = ["T-6", "T-1", "T-2", "T-3"].map(String::from).into();
        let mut c = Closer::default();
        assert!(c.steps("/r", &tasks, true, &live, 100, 0).is_empty());
        assert_eq!(
            c.steps("/r", &tasks, false, &live, 100, 1000),
            vec![Step::Warn("T-1".into()), Step::Park("T-4".into())]
        );
        assert_eq!(c.steps("/r", &tasks[..3], false, &live, 100, 1050), vec![]);
        assert_eq!(
            c.steps("/r", &tasks[..3], false, &live, 100, 1100),
            vec![Step::Stop("T-1".into()), Step::Stop("T-2".into())]
        );
    }

    #[test]
    fn parking_queues_the_card_first_and_keeps_its_session() {
        let d = std::env::temp_dir().join(format!("tcon-window-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        let root = d.to_string_lossy().into_owned();
        tasks::init(&root).unwrap();
        let a = tasks::create(&root, "a", "", "todo").unwrap().id;
        let b = tasks::create(&root, "b", "", "todo").unwrap().id;
        tasks::set_queue(&root, vec![a.clone()], None).unwrap();
        tasks::update(
            &root,
            &b,
            TaskPatch {
                agent: Some("running".into()),
                schedule: Some(WINDOW.into()),
                session: Some("0f8fad5b-d9cb-469f-a165-70867728950e".into()),
                ..Default::default()
            },
        )
        .unwrap();
        park(&root, &b).unwrap();
        let st = tasks::load(&root);
        let t = st.tasks.iter().find(|t| t.id == b).unwrap();
        assert_eq!((t.agent.as_str(), t.schedule()), ("queued", PAUSED));
        assert_eq!(st.board.run_queue[0], b);
        // Queueing without the schedule runs it as soon as possible again.
        tasks::update(
            &root,
            &b,
            TaskPatch {
                agent: Some("idle".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let t = tasks::update(
            &root,
            &b,
            TaskPatch {
                agent: Some("queued".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(t.schedule(), "");
        let _ = std::fs::remove_dir_all(&d);
    }
}
