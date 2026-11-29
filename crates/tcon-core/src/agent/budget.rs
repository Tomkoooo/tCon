//! Usage reserve and account rotation as pure functions, ported from `src/usageBudget.ts` and
//! `src/accountRotation.ts`. Times are milliseconds since the epoch. The engine feeds in the
//! accounts' limits and usage warnings; nothing here reads credentials or the clock.
use std::collections::HashMap;

pub const HOUR: i64 = 60 * 60 * 1000;
/// A limit without a reset time blocks the account for this long.
pub const NO_RESET_COOLDOWN: i64 = HOUR;
/// A usage warning without a reset time counts for this long.
pub const USAGE_TTL: i64 = 5 * HOUR;
/// A pause waits at least this long, so a reset time in the past can't spin a timer.
pub const MIN_WAIT: i64 = 30_000;
/// Margin after the reset before resuming.
pub const RESET_MARGIN: i64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UsageWindow {
    Session,
    Weekly,
}

impl UsageWindow {
    pub fn parse(s: &str) -> Self {
        if s == "weekly" || s.to_ascii_lowercase().contains("week") {
            Self::Weekly
        } else {
            Self::Session
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Session => "5h",
            Self::Weekly => "Weekly",
        }
    }
    fn max_age(self) -> i64 {
        match self {
            Self::Session => 5 * HOUR,
            Self::Weekly => 7 * 24 * HOUR,
        }
    }
}

/// An account that hit its usage limit.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountLimit {
    pub limited_at: i64,
    pub reset_at: Option<i64>,
}

/// The latest usage warning Claude printed for one window of an account.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountUsage {
    /// Percent used; `None` for "Approaching usage limit".
    pub percent: Option<u8>,
    pub reset_at: Option<i64>,
    pub at: i64,
}

pub fn limited_until(l: &AccountLimit) -> i64 {
    l.reset_at.unwrap_or(l.limited_at + NO_RESET_COOLDOWN)
}

pub fn is_limited(l: Option<&AccountLimit>, now: i64) -> bool {
    l.is_some_and(|l| limited_until(l) > now)
}

pub fn usage_current(u: &AccountUsage, now: i64) -> bool {
    match u.reset_at {
        Some(r) => r > now,
        None => now - u.at < USAGE_TTL,
    }
}

/// Percent of each limit to keep free; 0 = no reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsageReserve {
    pub session: i32,
    pub weekly: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BudgetCheck {
    /// Automation must not start new agents.
    pub blocked: bool,
    pub reset_at: Option<i64>,
    pub reason: String,
    pub window: Option<UsageWindow>,
}

fn clamp_pct(n: i32) -> i32 {
    n.clamp(0, 100)
}

/// Is the account over the point where automation should stop? With no current warning nothing
/// is known, so nothing is blocked.
pub fn check_budget(
    reserve: UsageReserve,
    usage: &HashMap<UsageWindow, AccountUsage>,
    now: i64,
) -> BudgetCheck {
    let mut hit: Option<BudgetCheck> = None;
    for w in [UsageWindow::Session, UsageWindow::Weekly] {
        let keep = clamp_pct(match w {
            UsageWindow::Session => reserve.session,
            UsageWindow::Weekly => reserve.weekly,
        });
        let Some(u) = usage.get(&w) else { continue };
        let Some(pct) = u.percent else { continue };
        if keep == 0 || !usage_current(u, now) || now - u.at > w.max_age() {
            continue;
        }
        if i32::from(pct) >= 100 - keep {
            let cand = BudgetCheck {
                blocked: true,
                reset_at: u.reset_at,
                window: Some(w),
                reason: format!("{} usage {pct}% - {keep}% kept in reserve", w.label()),
            };
            // Several windows over budget: wait for the one that resets last.
            let later = hit
                .as_ref()
                .is_none_or(|h| cand.reset_at.unwrap_or(i64::MAX) > h.reset_at.unwrap_or(i64::MAX));
            if later {
                hit = Some(cand);
            }
        }
    }
    hit.unwrap_or(BudgetCheck {
        blocked: false,
        reset_at: None,
        reason: String::new(),
        window: None,
    })
}

/// Board value (-1 = use the global one) -> effective reserve.
pub fn effective_reserve(board: UsageReserve, global: UsageReserve) -> UsageReserve {
    UsageReserve {
        session: if board.session < 0 {
            global.session
        } else {
            board.session
        },
        weekly: if board.weekly < 0 {
            global.weekly
        } else {
            board.weekly
        },
    }
}

/// Board choice ("global" | "on" | "off") -> whether to continue after the reset.
pub fn effective_resume(board: &str, global: bool) -> bool {
    match board {
        "on" => true,
        "off" => false,
        _ => global,
    }
}

pub fn resume_delay(reset_at: i64, now: i64) -> i64 {
    MIN_WAIT.max(reset_at - now + RESET_MARGIN)
}

/// The next account after `from` (list order, wrapping) that is usable and not limited; `None`
/// when we would come back around to `from`.
pub fn next_account(
    order: &[String],
    from: &str,
    usable: &dyn Fn(&str) -> bool,
    limits: &HashMap<String, AccountLimit>,
    now: i64,
) -> Option<String> {
    let start = order.iter().position(|a| a == from);
    let n = order.len();
    let ok = |id: &str| usable(id) && !is_limited(limits.get(id), now);
    for i in 1..n {
        let id = &order[(start.unwrap_or(0) + i) % n];
        if id != from && ok(id) {
            return Some(id.clone());
        }
    }
    if start.is_none() && n > 0 && ok(&order[0]) {
        return Some(order[0].clone());
    }
    None
}

/// Among usable, limited accounts: the one whose limit lifts first, with that time.
pub fn earliest_reset(
    order: &[String],
    usable: &dyn Fn(&str) -> bool,
    limits: &HashMap<String, AccountLimit>,
    now: i64,
) -> Option<(String, i64)> {
    let mut best: Option<(String, i64)> = None;
    for id in order {
        let Some(l) = limits.get(id) else { continue };
        if !usable(id) || !is_limited(Some(l), now) {
            continue;
        }
        let at = limited_until(l);
        if best.as_ref().is_none_or(|b| at < b.1) {
            best = Some((id.clone(), at));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000_000_000;
    fn usage(w: UsageWindow, pct: u8, reset: Option<i64>) -> HashMap<UsageWindow, AccountUsage> {
        [(
            w,
            AccountUsage {
                percent: Some(pct),
                reset_at: reset,
                at: NOW - 60_000,
            },
        )]
        .into()
    }
    fn lim(reset: Option<i64>) -> AccountLimit {
        AccountLimit {
            limited_at: NOW - 1000,
            reset_at: reset,
        }
    }
    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn budget_blocks_at_the_reserve_and_not_without_data() {
        let r = UsageReserve {
            session: 20,
            weekly: 0,
        };
        let b = check_budget(r, &usage(UsageWindow::Session, 85, Some(NOW + HOUR)), NOW);
        assert!(b.blocked);
        assert_eq!(b.reset_at, Some(NOW + HOUR));
        assert!(b.reason.starts_with("5h usage 85%"));
        assert!(!check_budget(r, &usage(UsageWindow::Session, 79, Some(NOW + HOUR)), NOW).blocked);
        assert!(!check_budget(r, &HashMap::new(), NOW).blocked);
        // weekly has no reserve
        assert!(!check_budget(r, &usage(UsageWindow::Weekly, 99, Some(NOW + HOUR)), NOW).blocked);
        // a window that already reset says nothing
        assert!(!check_budget(r, &usage(UsageWindow::Session, 99, Some(NOW - 1)), NOW).blocked);
    }

    #[test]
    fn budget_waits_for_the_window_that_resets_last() {
        let r = UsageReserve {
            session: 10,
            weekly: 10,
        };
        let mut u = usage(UsageWindow::Session, 95, Some(NOW + HOUR));
        u.insert(
            UsageWindow::Weekly,
            AccountUsage {
                percent: Some(95),
                reset_at: Some(NOW + 48 * HOUR),
                at: NOW,
            },
        );
        let b = check_budget(r, &u, NOW);
        assert_eq!(b.window, Some(UsageWindow::Weekly));
    }

    #[test]
    fn reserve_and_resume_fall_back_to_global() {
        let g = UsageReserve {
            session: 10,
            weekly: 5,
        };
        let e = effective_reserve(
            UsageReserve {
                session: -1,
                weekly: 0,
            },
            g,
        );
        assert_eq!((e.session, e.weekly), (10, 0));
        assert!(
            effective_resume("global", true)
                && !effective_resume("off", true)
                && effective_resume("on", false)
        );
        assert_eq!(resume_delay(NOW - 5, NOW), MIN_WAIT.max(RESET_MARGIN - 5));
        assert_eq!(resume_delay(NOW + HOUR, NOW), HOUR + RESET_MARGIN);
    }

    #[test]
    fn rotation_skips_limited_and_logged_out_accounts() {
        let order = ids(&["a", "b", "c"]);
        let limits: HashMap<String, AccountLimit> =
            [("b".to_string(), lim(Some(NOW + HOUR)))].into();
        let all = |_: &str| true;
        assert_eq!(
            next_account(&order, "a", &all, &limits, NOW),
            Some("c".into())
        );
        let no_c = |id: &str| id != "c";
        assert_eq!(next_account(&order, "a", &no_c, &limits, NOW), None);
        // unknown `from` starts at index 0 like the TS (b is limited, so c)
        assert_eq!(
            next_account(&order, "zzz", &all, &limits, NOW),
            Some("c".into())
        );
    }

    #[test]
    fn earliest_reset_picks_the_first_to_lift() {
        let order = ids(&["a", "b", "c"]);
        let limits: HashMap<String, AccountLimit> = [
            ("a".to_string(), lim(Some(NOW + 3 * HOUR))),
            ("b".to_string(), lim(None)), // cooldown: about NOW + 1h
            ("c".to_string(), lim(Some(NOW - 5))),
        ]
        .into();
        let all = |_: &str| true;
        let (id, at) = earliest_reset(&order, &all, &limits, NOW).unwrap();
        assert_eq!(id, "b");
        assert_eq!(at, NOW - 1000 + NO_RESET_COOLDOWN);
    }
}
