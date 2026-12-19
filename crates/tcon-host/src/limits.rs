//! Usage-limit handling on the host: watch the agents' terminals for Claude's limit message,
//! mark the agent `limited`, pause the queue, and continue when the reset time has passed.
//! The decisions live in `tcon_core::agent::limit_machine`; this does the tmux and file work.
use std::collections::HashMap;

use chrono::Local;
use parking_lot::Mutex;
use serde_json::json;
use tcon_core::agent::accounts::{config_dir, host_accounts};
use tcon_core::agent::budget::{AccountLimit, next_account};
use tcon_core::agent::limit_machine::LimitMachine;
use tcon_core::agent::usage::UsageGuard;
use tcon_core::agent::window;
use tcon_core::limits::{detect, detect_usage};
use tcon_core::tasks::{self, TaskPatch};

use crate::events::HostEvent;
use crate::runner::Runner;

/// Lines of the terminal that count as "just printed": a limit message further up is history.
const SCAN_LINES: usize = 15;
/// After a resume the old message may still be on screen: don't re-detect it for this long.
const QUIET_MS: i64 = 5 * 60 * 1000;

/// The host's active Claude account and which accounts hit their limit (see `agents.accounts`).
#[derive(Default)]
struct AccountState {
    active: String,
    limits: HashMap<String, AccountLimit>,
}

/// A scheduled card whose window is closed: it waits for the next one instead of resuming.
fn outside_window(s: &tasks::BoardSettings, t: &tasks::Task) -> bool {
    !t.schedule().is_empty() && !window::open_at(s, window::now())
}

pub struct Limits {
    accounts: Mutex<AccountState>,
    /// Usage warnings seen in the agents' terminals and the reserve gate built on them.
    pub usage: UsageGuard,
    machine: Mutex<LimitMachine>,
    quiet: Mutex<HashMap<String, i64>>,
    /// Added to the clock (tests jump over the reset wait).
    pub skew_ms: std::sync::atomic::AtomicI64,
}

impl Limits {
    pub fn new(home: std::path::PathBuf) -> Self {
        Self {
            usage: UsageGuard::new(home),
            accounts: Default::default(),
            machine: Default::default(),
            quiet: Default::default(),
            skew_ms: Default::default(),
        }
    }

    /// Does Claude's transcript say the session really stopped at a usage limit? The screen
    /// may only show such text (source code, logs, a task about limits). Without a transcript
    /// the screen has to do.
    fn confirmed(&self, session: &str) -> bool {
        let config = std::env::var("CLAUDE_CONFIG_DIR").ok();
        match tcon_core::sessions::config_or_default(config) {
            Ok(dir) => tcon_core::sessions::session_limit_state(&dir, session) != "working",
            Err(_) => true,
        }
    }
    pub(crate) fn now_ms(&self) -> i64 {
        Local::now().timestamp_millis() + self.skew_ms.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Look at the live agents of `root`. Returns the ids newly marked `limited`.
    pub fn scan(&self, runner: &Runner, root: &str) -> Vec<String> {
        let now = self.now_ms();
        let mut hit_ids = vec![];
        let mut hit_reset: Option<Option<i64>> = None;
        let state = tasks::load(root);
        for t in &state.tasks {
            if !matches!(t.agent.as_str(), "running" | "blocked")
                || !t.pane_id.starts_with(crate::runner::PANE_PREFIX)
            {
                continue;
            }
            if self
                .quiet
                .lock()
                .get(&format!("{root}#{}", t.id))
                .is_some_and(|&u| u > now)
            {
                continue;
            }
            let Ok(text) = runner.tail(root, &t.id, SCAN_LINES) else {
                continue;
            };
            if let Some(note) = detect_usage(&text, Local::now()) {
                self.usage.tracker.record(&note, now);
            }
            let Some(hit) = detect(&text, Local::now()) else {
                continue;
            };
            if !self.confirmed(&t.session) {
                continue;
            }
            let paused = tasks::load(root).board.settings.paused;
            let plan = self.machine.lock().on_hit(root, paused, hit.reset_at, now);
            let patch = TaskPatch {
                agent: Some("limited".into()),
                log: Some(plan.log.clone()),
                ..Default::default()
            };
            if tasks::update(root, &t.id, patch).is_err() {
                continue;
            }
            if plan.pause_board {
                let mut s = tasks::load(root).board.settings;
                s.paused = true;
                let _ = tasks::save_settings(root, s);
            }
            let _ = runner.bus.send(HostEvent {
                name: "agent.limited",
                data: json!({ "root": root, "id": t.id, "window": hit.window, "resumeAt": plan.resume_at }),
            });
            hit_reset = Some(hit.reset_at);
            hit_ids.push(t.id.clone());
        }
        if let Some(reset) = hit_reset
            && state.board.settings.auto_switch_account
        {
            self.switch_account(runner, root, reset, now);
        }
        hit_ids
    }

    /// The active account hit its limit: note it, move to the next account that isn't limited
    /// and continue every limited agent there (its session is copied to the new config dir and
    /// resumed with `claude --resume`). With one account, or all of them limited, nothing
    /// changes and the agents wait for the reset as usual. Returns the new account id.
    pub fn switch_account(
        &self,
        runner: &Runner,
        root: &str,
        reset_secs: Option<i64>,
        now: i64,
    ) -> Option<String> {
        let order = host_accounts(&runner.home);
        if order.len() < 2 {
            return None;
        }
        let (from, to) = {
            let mut st = self.accounts.lock();
            let from = st.active.clone();
            st.limits.insert(
                from.clone(),
                AccountLimit {
                    limited_at: now,
                    reset_at: reset_secs.map(|s| s * 1000),
                },
            );
            let Some(to) = next_account(&order, &from, &|_| true, &st.limits, now) else {
                let _ = runner.bus.send(HostEvent {
                    name: "account.exhausted",
                    data: json!({ "root": root }),
                });
                return None;
            };
            st.active = to.clone();
            (from, to)
        };
        runner.set_config_dir(config_dir(&to));
        let cfg = |id: &str| tcon_core::sessions::config_or_default(config_dir(id));
        let _ = runner.bus.send(HostEvent {
            name: "account.switched",
            data: json!({ "root": root, "from": from, "to": to }),
        });
        let (Ok(from_cfg), Ok(to_cfg)) = (cfg(&from), cfg(&to)) else {
            return Some(to);
        };
        let state = tasks::load(root);
        // Cards waiting for their next window continue on the new account too.
        for t in state.tasks.iter().filter(|t| {
            t.agent == "queued"
                && t.schedule() == window::PAUSED
                && tcon_core::sessions::valid_session_id(&t.session)
        }) {
            let cwd = if t.worktree.is_empty() {
                root
            } else {
                &t.worktree
            };
            let _ = tcon_core::sessions::copy_session(&from_cfg, &to_cfg, cwd, &t.session);
        }
        for t in state.tasks.into_iter().filter(|t| t.agent == "limited") {
            let cwd = if t.worktree.is_empty() {
                root.to_string()
            } else {
                t.worktree.clone()
            };
            if tcon_core::sessions::valid_session_id(&t.session) {
                let _ = tcon_core::sessions::copy_session(&from_cfg, &to_cfg, &cwd, &t.session);
            }
            if outside_window(&tasks::load(root).board.settings, &t) {
                let _ = runner.park(root, &t.id);
                continue;
            }
            runner.kill(&crate::runner::session_of(root, &t));
            if runner.resume(root, &t.id, None).is_ok() {
                self.quiet
                    .lock()
                    .insert(format!("{root}#{}", t.id), now + QUIET_MS);
                let _ = runner.bus.send(HostEvent {
                    name: "agent.resumed",
                    data: json!({ "root": root, "id": t.id }),
                });
            }
        }
        if self.machine.lock().on_resumed(root) {
            let mut s = tasks::load(root).board.settings;
            if s.paused {
                s.paused = false;
                let _ = tasks::save_settings(root, s);
            }
        }
        Some(to)
    }

    /// Continue `limited` agents once the board's resume time has passed (also after a host
    /// restart, which re-arms a timer when limited agents exist). Returns the ids resumed.
    pub fn resume_due(&self, runner: &Runner, root: &str) -> Vec<String> {
        let now = self.now_ms();
        let limited: Vec<_> = tasks::load(root)
            .tasks
            .into_iter()
            .filter(|t| t.agent == "limited")
            .collect();
        self.machine.lock().rearm(root, !limited.is_empty(), now);
        if limited.is_empty() || !self.machine.lock().due(root, now) {
            return vec![];
        }
        let mut done = vec![];
        let state = tasks::load(root).board;
        for t in limited {
            if outside_window(&state.settings, &t) {
                let _ = runner.park(root, &t.id);
                continue;
            }
            let name = crate::runner::session_of(root, &t);
            let ok = if runner.alive(&name) {
                runner
                    .nudge(
                        root,
                        &t.id,
                        &format!("Continue where you left off on task {}.", t.id),
                    )
                    .is_ok()
                    && tasks::update(
                        root,
                        &t.id,
                        TaskPatch {
                            agent: Some("running".into()),
                            log: Some("Usage limit reset - continuing".into()),
                            ..Default::default()
                        },
                    )
                    .is_ok()
            } else {
                runner.resume(root, &t.id, None).is_ok()
            };
            if ok {
                self.quiet
                    .lock()
                    .insert(format!("{root}#{}", t.id), now + QUIET_MS);
                let _ = runner.bus.send(HostEvent {
                    name: "agent.resumed",
                    data: json!({ "root": root, "id": t.id }),
                });
                done.push(t.id);
            }
        }
        if self.machine.lock().on_resumed(root) {
            let mut s = tasks::load(root).board.settings;
            if s.paused {
                s.paused = false;
                let _ = tasks::save_settings(root, s);
            }
        }
        done
    }
}
