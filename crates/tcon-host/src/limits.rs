//! Usage-limit handling on the host: watch the agents' terminals for Claude's limit message,
//! mark the agent `limited`, pause the queue, and continue when the reset time has passed.
//! The decisions live in `tcon_core::agent::limit_machine`; this does the tmux and file work.
use std::collections::HashMap;
use std::path::Path;

use chrono::Local;
use parking_lot::Mutex;
use serde_json::json;
use tcon_core::agent::accounts::{self, config_dir, host_accounts};
use tcon_core::agent::budget::{AccountLimit, is_limited, next_account};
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

/// A scheduled card whose window is closed: it waits for the next one instead of resuming.
fn outside_window(s: &tasks::BoardSettings, t: &tasks::Task) -> bool {
    !t.schedule().is_empty() && !window::open_at(s, window::now())
}

pub struct Limits {
    /// Usage warnings and limits per account, the active account and the gate built on them.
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
            machine: Default::default(),
            quiet: Default::default(),
            skew_ms: Default::default(),
        }
    }

    /// Does Claude's transcript say the session really stopped at a usage limit? The screen
    /// may only show such text (source code, logs, a task about limits). Without a transcript
    /// the screen has to do.
    fn confirmed(&self, config: &Path, session: &str) -> bool {
        tcon_core::sessions::session_limit_state(config, session) != "working"
    }
    pub(crate) fn now_ms(&self) -> i64 {
        Local::now().timestamp_millis() + self.skew_ms.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Look at the live agents of `root`. Returns the ids newly marked `limited`.
    pub fn scan(&self, runner: &Runner, root: &str) -> Vec<String> {
        let now = self.now_ms();
        let mut hit_ids = vec![];
        // Account of the (last) agent that hit its limit.
        let mut hit_account: Option<String> = None;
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
            let account = runner.account_of(root, t);
            if let Some(note) = detect_usage(&text, Local::now()) {
                self.usage.tracker.record(&account, &note, now);
            }
            let Some(hit) = detect(&text, Local::now()) else {
                continue;
            };
            if !self.confirmed(&runner.account_dir(&account), &t.session) {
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
            self.usage.mark_limited(
                &account,
                AccountLimit {
                    limited_at: now,
                    reset_at: hit.reset_at.map(|s| s * 1000),
                },
            );
            hit_account = Some(account);
            hit_ids.push(t.id.clone());
        }
        // A pinned board never switches: it waits for its account's reset.
        if let Some(account) = hit_account
            && state.board.settings.auto_switch_account
            && accounts::pin(&runner.home, root).is_none()
        {
            self.switch_account(runner, root, &account, now);
        }
        hit_ids
    }

    /// The account `hit` reached its limit: move to the active account if that's another, usable
    /// one, else to the next account that isn't limited, and continue every limited agent there
    /// (its session is brought to that config dir and resumed with `claude --resume`). With one
    /// account, or all of them limited, nothing changes and the agents wait for the reset as
    /// usual. Returns the account they moved to.
    pub fn switch_account(
        &self,
        runner: &Runner,
        root: &str,
        hit: &str,
        now: i64,
    ) -> Option<String> {
        let order = host_accounts(&runner.home);
        if order.len() < 2 {
            return None;
        }
        let from = self.usage.active();
        let limits = self.usage.limits();
        let to = if hit != from && !is_limited(limits.get(&from), now) {
            from.clone()
        } else {
            let Some(to) = next_account(&order, &from, &|_| true, &limits, now) else {
                let _ = runner.bus.send(HostEvent {
                    name: "account.exhausted",
                    data: json!({ "root": root }),
                });
                return None;
            };
            to
        };
        if to != from {
            self.usage.set_active(&to);
            runner.set_config_dir(config_dir(&to));
            let _ = runner.bus.send(HostEvent {
                name: "account.switched",
                data: json!({ "root": root, "from": from, "to": to }),
            });
        }
        for t in tasks::load(root).tasks.into_iter().filter(|t| {
            t.agent == "limited"
                && tcon_core::machine::runs_here(t.runner(), tcon_core::machine::HOST)
        }) {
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
            .filter(|t| {
                t.agent == "limited"
                    && tcon_core::machine::runs_here(t.runner(), tcon_core::machine::HOST)
            })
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
