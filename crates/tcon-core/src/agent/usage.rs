//! The usage reserve as the engine applies it: remember the latest usage warning per window,
//! and hold the run queue while the account is over the reserve the board (or the global
//! `agents.usageReserve*` settings) wants kept free. Ported from `usageHold` in `src/tasks/agent.ts`;
//! the arithmetic is in [`budget`](super::budget). Warnings and limits are kept per account
//! (`""` = default), and a board is checked against its own: the pinned one, else the active one.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde_json::json;

use super::accounts;
use super::budget::{
    AccountLimit, AccountUsage, BudgetCheck, UsageReserve, UsageWindow, check_budget,
    effective_reserve, effective_resume, is_limited, limited_until,
};
use super::pump::{EventSink, queue_order};
use crate::limits::UsageNote;
use crate::tasks::{self, BoardState};

/// Latest usage warning per account and window.
#[derive(Default)]
pub struct UsageTracker {
    usage: Mutex<HashMap<String, HashMap<UsageWindow, AccountUsage>>>,
}

impl UsageTracker {
    /// Record a warning `account` printed at `now_ms` (`reset_at` of the note is unix seconds).
    pub fn record(&self, account: &str, note: &UsageNote, now_ms: i64) {
        self.usage
            .lock()
            .entry(account.to_string())
            .or_default()
            .insert(
                UsageWindow::parse(note.window),
                AccountUsage {
                    percent: note.percent,
                    reset_at: note.reset_at.map(|s| s * 1000),
                    at: now_ms,
                },
            );
    }

    pub fn check(&self, account: &str, reserve: UsageReserve, now_ms: i64) -> BudgetCheck {
        let usage = self.usage.lock();
        match usage.get(account) {
            Some(u) => check_budget(reserve, u, now_ms),
            None => check_budget(reserve, &HashMap::new(), now_ms),
        }
    }
}

/// Global reserve and "continue after reset" from `~/.tcon/settings.json`
/// (`agents.usageReserve5h`, `agents.usageReserveWeekly`, `agents.usageResumeAfterReset`).
pub fn global_policy(home: &Path) -> (UsageReserve, bool) {
    let v: serde_json::Value = std::fs::read_to_string(home.join(".tcon").join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let n = |k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0).clamp(0, 100) as i32;
    (
        UsageReserve {
            session: n("agents.usageReserve5h"),
            weekly: n("agents.usageReserveWeekly"),
        },
        v.get("agents.usageResumeAfterReset")
            .and_then(|x| x.as_bool())
            .unwrap_or(true),
    )
}

/// Reserve and resume policy of a board on top of the global one.
pub fn board_policy(state: &BoardState, global: (UsageReserve, bool)) -> (UsageReserve, bool) {
    let s = &state.board.settings;
    (
        effective_reserve(
            UsageReserve {
                session: s.usage_reserve_5h,
                weekly: s.usage_reserve_weekly,
            },
            global.0,
        ),
        effective_resume(&s.usage_resume, global.1),
    )
}

/// Decides whether the queue of a project is held back by the usage reserve.
pub trait UsageGate {
    /// `Some` = start nothing now. Called before every scheduling round.
    fn hold(&self, root: &str, state: &BoardState, sink: &dyn EventSink) -> Option<BudgetCheck>;
}

/// The gate the host uses: tracker + settings files.
pub struct UsageGuard {
    pub tracker: UsageTracker,
    pub home: PathBuf,
    /// Added to the clock (tests).
    pub skew_ms: std::sync::atomic::AtomicI64,
    held: Mutex<HashSet<String>>,
    /// The account unpinned boards use now.
    active: Mutex<String>,
    /// Accounts that hit their usage limit.
    limits: Mutex<HashMap<String, AccountLimit>>,
}

impl UsageGuard {
    pub fn new(home: PathBuf) -> Self {
        Self {
            tracker: UsageTracker::default(),
            home,
            skew_ms: Default::default(),
            held: Default::default(),
            active: Default::default(),
            limits: Default::default(),
        }
    }
    pub fn active(&self) -> String {
        self.active.lock().clone()
    }
    pub fn set_active(&self, id: &str) {
        *self.active.lock() = id.to_string();
    }
    pub fn mark_limited(&self, id: &str, limit: AccountLimit) {
        self.limits.lock().insert(id.to_string(), limit);
    }
    pub fn clear_limit(&self, id: &str) {
        self.limits.lock().remove(id);
    }
    pub fn limits(&self) -> HashMap<String, AccountLimit> {
        self.limits.lock().clone()
    }
    pub fn now_ms(&self) -> i64 {
        chrono::Local::now().timestamp_millis()
            + self.skew_ms.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl UsageGate for UsageGuard {
    fn hold(&self, root: &str, state: &BoardState, sink: &dyn EventSink) -> Option<BudgetCheck> {
        let (reserve, resume) = board_policy(state, global_policy(&self.home));
        let now = self.now_ms();
        let pinned = accounts::pin(&self.home, root);
        let account = pinned.clone().unwrap_or_else(|| self.active());
        // A pinned board waits for its own account: it never runs on another one.
        let pin_hold = pinned.as_deref().and_then(|id| {
            let held = |reason: &str, reset_at| BudgetCheck {
                blocked: true,
                reason: reason.to_string(),
                reset_at,
                window: None,
            };
            if accounts::is_missing(&self.home, id) {
                return Some(held(
                    &format!("The pinned Claude account {id} isn't set up on this machine"),
                    None,
                ));
            }
            let limits = self.limits.lock();
            let limit = limits.get(id).filter(|l| is_limited(Some(l), now))?;
            Some(held(
                "The pinned Claude account hit its usage limit",
                Some(limited_until(limit)),
            ))
        });
        let by_pin = pin_hold.is_some();
        let check = pin_hold.or_else(|| {
            (reserve.session > 0 || reserve.weekly > 0)
                .then(|| self.tracker.check(&account, reserve, now))
                .filter(|c| c.blocked)
        });
        let has_work = !queue_order(state).is_empty()
            || state
                .tasks
                .iter()
                .any(|t| t.agent == "queued" && !t.extra.is_empty());
        let Some(check) = check.filter(|_| has_work) else {
            if self.held.lock().remove(root) {
                sink.emit("queue.released", json!({ "root": root }));
            }
            return None;
        };
        if self.held.lock().insert(root.to_string()) {
            sink.emit(
                "queue.held",
                json!({ "root": root, "reason": check.reason, "resetAt": check.reset_at, "resume": resume || by_pin }),
            );
        }
        if !resume && !by_pin && !state.board.settings.paused {
            // No automatic continuation: stop the queue like "Stop after current".
            let mut s = state.board.settings.clone();
            s.paused = true;
            let _ = tasks::save_settings(root, s);
        }
        Some(check)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::pump::NullSink;

    fn note(pct: u8, reset: i64) -> UsageNote {
        UsageNote {
            message: String::new(),
            percent: Some(pct),
            reset_at: Some(reset),
            window: "session",
        }
    }

    #[test]
    fn policy_reads_global_settings_and_board_overrides() {
        let h = std::env::temp_dir().join(format!("tcon-usage-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(h.join(".tcon")).unwrap();
        std::fs::write(
            h.join(".tcon/settings.json"),
            r#"{"agents.usageReserve5h":10,"agents.usageReserveWeekly":5,"agents.usageResumeAfterReset":false}"#,
        )
        .unwrap();
        let g = global_policy(&h);
        assert_eq!((g.0.session, g.0.weekly, g.1), (10, 5, false));
        let root = h.to_string_lossy().into_owned();
        tasks::init(&root).unwrap();
        let mut st = tasks::load(&root);
        assert_eq!(board_policy(&st, g).0.session, 10);
        st.board.settings.usage_reserve_5h = 25;
        st.board.settings.usage_resume = "on".into();
        let b = board_policy(&st, g);
        assert_eq!((b.0.session, b.1), (25, true));
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn tracker_blocks_over_the_reserve() {
        let t = UsageTracker::default();
        let now = 1_000_000_000_000;
        let r = UsageReserve {
            session: 20,
            weekly: 0,
        };
        assert!(!t.check("", r, now).blocked);
        t.record("", &note(85, now / 1000 + 3600), now);
        assert!(!t.check("/other", r, now + 1000).blocked);
        let c = t.check("", r, now + 1000);
        assert!(c.blocked);
        assert_eq!(c.reset_at, Some(now + 3_600_000));
        let _ = NullSink;
    }
}
