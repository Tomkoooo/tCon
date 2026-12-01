//! Keep the computer awake while agents run: a sleeping desktop can't be reached from a phone.
//!
//! macOS: `caffeinate -i -w <our pid>` (prevents idle sleep, exits by itself when tCon does).
//! Linux: `systemd-inhibit … sleep infinity` (a logind inhibitor lock, released when the child is killed).
//! A closed laptop lid still sleeps: no user-space tool can prevent that safely. Other systems: no-op.

use parking_lot::Mutex;
use std::process::{Child, Command, Stdio};

#[derive(Default)]
pub struct KeepAwake {
    child: Mutex<Option<Child>>,
}

impl KeepAwake {
    /// Start or stop holding the assertion. Returns whether it is held afterwards.
    pub fn set(&self, active: bool) -> bool {
        let mut slot = self.child.lock();
        // Reap a helper that exited on its own (e.g. the tool is missing), so `active` stays honest.
        if let Some(c) = slot.as_mut()
            && matches!(c.try_wait(), Ok(Some(_)))
        {
            *slot = None;
        }
        match (active, slot.is_some()) {
            (true, false) => *slot = spawn(),
            (false, true) => {
                if let Some(mut c) = slot.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            _ => {}
        }
        slot.is_some()
    }

    pub fn is_active(&self) -> bool {
        self.child.lock().is_some()
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(target_os = "macos")]
fn spawn() -> Option<Child> {
    Command::new("/usr/bin/caffeinate")
        .args(["-i", "-w", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(target_os = "linux")]
fn spawn() -> Option<Child> {
    Command::new("systemd-inhibit")
        .args([
            "--what=idle:sleep",
            "--who=tCon",
            "--why=Agents are running",
            "--mode=block",
            "sleep",
            "infinity",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn spawn() -> Option<Child> {
    let _ = (Command::new("true"), Stdio::null());
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_and_is_idempotent() {
        let k = KeepAwake::default();
        assert!(!k.set(false));
        let on = k.set(true);
        // The helper exists on macOS; on a CI box without systemd it may not, which must not panic.
        assert_eq!(k.is_active(), on);
        assert_eq!(k.set(true), on);
        assert!(!k.set(false));
        assert!(!k.is_active());
    }
}
