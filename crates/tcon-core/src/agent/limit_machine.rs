//! What a usage limit does to a board, as a small state machine with no I/O (the engine feeds
//! it times and does the tmux / file work it asks for). Same behavior as the desktop's
//! `onLimit` / `resumeLimited` in `src/tasks/agent.ts`:
//!
//! hit -> the agent is `limited`, the queue is paused (unless the user had paused it), and a
//! resume is due at the reset time + margin. When it is due, limited agents continue, and the
//! queue is unpaused only if the limit paused it.
//!
//! Difference from the desktop: with no reset time in the message the host retries after
//! [`NO_RESET_COOLDOWN`] instead of waiting for a manual account switch.
use std::collections::HashMap;

use chrono::{DateTime, Local, TimeZone};

use super::budget::{MIN_WAIT, NO_RESET_COOLDOWN, RESET_MARGIN};

#[derive(Default, Debug, Clone)]
struct RootState {
    resume_at: Option<i64>,
    paused_by_limit: bool,
}

/// What the engine must do after a confirmed limit hit.
#[derive(Debug, PartialEq)]
pub struct HitPlan {
    /// Progress-log line for the limited task.
    pub log: String,
    /// Set the board's `paused` (it wasn't paused before).
    pub pause_board: bool,
    pub resume_at: i64,
}

#[derive(Default)]
pub struct LimitMachine {
    roots: HashMap<String, RootState>,
}

impl LimitMachine {
    /// A running agent hit its limit. `reset_secs` is the reset time Claude printed (unix seconds).
    pub fn on_hit(
        &mut self,
        root: &str,
        board_paused: bool,
        reset_secs: Option<i64>,
        now_ms: i64,
    ) -> HitPlan {
        let st = self.roots.entry(root.to_string()).or_default();
        let resume_at = match reset_secs {
            Some(s) => (s * 1000 + RESET_MARGIN).max(now_ms + MIN_WAIT),
            None => now_ms + NO_RESET_COOLDOWN,
        };
        // Several agents may hit it: wait for the latest reset.
        st.resume_at = Some(st.resume_at.map_or(resume_at, |r| r.max(resume_at)));
        let pause_board = !board_paused && !st.paused_by_limit;
        st.paused_by_limit |= pause_board;
        let when = reset_secs
            .and_then(|s| Local.timestamp_opt(s, 0).single())
            .map(|d: DateTime<Local>| d.format("%H:%M").to_string());
        HitPlan {
            log: format!(
                "Paused - usage limit{}",
                when.map(|w| format!(", resets {w}")).unwrap_or_default()
            ),
            pause_board,
            resume_at: st.resume_at.unwrap_or(resume_at),
        }
    }

    /// After a restart: limited agents exist but no timer does. Retry after the cooldown.
    pub fn rearm(&mut self, root: &str, has_limited: bool, now_ms: i64) {
        if has_limited && self.roots.get(root).is_none_or(|s| s.resume_at.is_none()) {
            self.roots.entry(root.to_string()).or_default().resume_at =
                Some(now_ms + NO_RESET_COOLDOWN);
        }
    }

    /// Is a resume due for this board?
    pub fn due(&self, root: &str, now_ms: i64) -> bool {
        self.roots
            .get(root)
            .and_then(|s| s.resume_at)
            .is_some_and(|t| t <= now_ms)
    }

    /// The board's limited agents were resumed. Returns true when the queue should be unpaused
    /// (the limit paused it, the user didn't).
    pub fn on_resumed(&mut self, root: &str) -> bool {
        self.roots.remove(root).is_some_and(|s| s.paused_by_limit)
    }

    pub fn resume_at(&self, root: &str) -> Option<i64> {
        self.roots.get(root).and_then(|s| s.resume_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn hit_pauses_the_board_and_schedules_the_resume() {
        let mut m = LimitMachine::default();
        let reset = NOW / 1000 + 3600;
        let p = m.on_hit("/p", false, Some(reset), NOW);
        assert!(p.pause_board);
        assert_eq!(p.resume_at, reset * 1000 + RESET_MARGIN);
        assert!(p.log.starts_with("Paused - usage limit, resets "));
        assert!(!m.due("/p", NOW + 1000));
        assert!(m.due("/p", p.resume_at));
        assert!(
            m.on_resumed("/p"),
            "the limit paused the queue, so it unpauses it"
        );
        assert!(!m.due("/p", p.resume_at + 1));
    }

    #[test]
    fn a_queue_the_user_paused_stays_paused() {
        let mut m = LimitMachine::default();
        let p = m.on_hit("/p", true, Some(NOW / 1000 + 60), NOW);
        assert!(!p.pause_board);
        assert!(!m.on_resumed("/p"));
    }

    #[test]
    fn second_hit_does_not_pause_twice_and_waits_for_the_later_reset() {
        let mut m = LimitMachine::default();
        let a = m.on_hit("/p", false, Some(NOW / 1000 + 3600), NOW);
        let b = m.on_hit("/p", true, Some(NOW / 1000 + 7200), NOW + 5);
        assert!(a.pause_board && !b.pause_board);
        assert_eq!(b.resume_at, (NOW / 1000 + 7200) * 1000 + RESET_MARGIN);
        assert!(m.on_resumed("/p"));
    }

    #[test]
    fn reset_in_the_past_still_waits_the_minimum_and_no_reset_uses_the_cooldown() {
        let mut m = LimitMachine::default();
        assert_eq!(
            m.on_hit("/a", false, Some(NOW / 1000 - 500), NOW).resume_at,
            NOW + MIN_WAIT
        );
        assert_eq!(
            m.on_hit("/b", false, None, NOW).resume_at,
            NOW + NO_RESET_COOLDOWN
        );
        assert!(m.on_hit("/b", false, None, NOW).log == "Paused - usage limit");
    }

    #[test]
    fn rearm_after_restart_only_when_something_is_limited() {
        let mut m = LimitMachine::default();
        m.rearm("/p", false, NOW);
        assert_eq!(m.resume_at("/p"), None);
        m.rearm("/p", true, NOW);
        assert_eq!(m.resume_at("/p"), Some(NOW + NO_RESET_COOLDOWN));
        m.rearm("/p", true, NOW + 10); // keeps the existing timer
        assert_eq!(m.resume_at("/p"), Some(NOW + NO_RESET_COOLDOWN));
        assert!(!m.on_resumed("/p"));
    }
}
