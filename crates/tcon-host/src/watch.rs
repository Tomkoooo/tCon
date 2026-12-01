//! Live agent output for open cards. A client leases a watch on a task (`agent_watch`, renewed
//! while the card is open); once a second the host tails each watched agent's terminal and
//! sends `agent.output` when the text changed. Nothing is tailed while nobody watches.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::events::{self, Bus};
use crate::runner::Runner;

/// How long a watch lasts without renewal (clients renew every 10 s).
pub const LEASE: Duration = Duration::from_secs(20);
/// Lines of terminal sent per update.
pub const OUTPUT_LINES: usize = 60;

struct Lease {
    until: Instant,
    last: Option<String>,
}

#[derive(Default)]
pub struct Watches {
    leases: Mutex<HashMap<(String, String), Lease>>,
}

impl Watches {
    /// Start or renew a watch on `root`/`id` for [`LEASE`].
    pub fn renew(&self, root: &str, id: &str) {
        let mut l = self.leases.lock();
        let e = l
            .entry((root.to_string(), id.to_string()))
            .or_insert(Lease {
                until: Instant::now(),
                last: None,
            });
        e.until = Instant::now() + LEASE;
    }

    /// The watched tasks, dropping expired leases.
    pub fn live(&self) -> Vec<(String, String)> {
        let now = Instant::now();
        let mut l = self.leases.lock();
        l.retain(|_, v| v.until > now);
        l.keys().cloned().collect()
    }

    /// Remember `text` for `key`; true when it differs from what was sent last.
    pub(crate) fn changed(&self, key: &(String, String), text: &str) -> bool {
        match self.leases.lock().get_mut(key) {
            Some(v) if v.last.as_deref() != Some(text) => {
                v.last = Some(text.to_string());
                true
            }
            _ => false,
        }
    }

    /// One round: tail every watched agent, publish what changed.
    pub fn tick(&self, runner: &Runner, bus: &Bus) {
        for key in self.live() {
            let Ok(text) = runner.tail(&key.0, &key.1, OUTPUT_LINES) else {
                continue; // no live session (finished, or not a host agent)
            };
            if self.changed(&key, &text) {
                bus.send_ephemeral(events::agent_output(&key.0, &key.1, &text));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leases_expire_and_dedupe_output() {
        let w = Watches::default();
        w.renew("/w/p", "T-1");
        let key = ("/w/p".to_string(), "T-1".to_string());
        assert_eq!(w.live(), vec![key.clone()]);
        assert!(w.changed(&key, "a"));
        assert!(!w.changed(&key, "a"));
        assert!(w.changed(&key, "b"));
        w.leases.lock().get_mut(&key).unwrap().until = Instant::now() - Duration::from_secs(1);
        assert!(w.live().is_empty());
        assert!(!w.changed(&key, "c"));
    }
}
