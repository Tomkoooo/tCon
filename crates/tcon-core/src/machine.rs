//! Which machine runs a card. A synced board is worked by several tCons (the desktop and a
//! tcon-host), so every queued or running card names one in its `runner:` key, and each queue
//! only starts its own.
//!
//! The id is [`HOST`] for a headless tcon-host, else the id in `~/.tcon/machine.json`
//! (`<computer name>-<4 hex>`, so it reads well on another machine too).
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::tasks::{BoardSettings, Task};

/// The runner id of a headless tcon-host.
pub const HOST: &str = "host";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Machine {
    pub id: String,
    pub name: String,
}

static HEADLESS: AtomicBool = AtomicBool::new(false);

/// This process is a headless tcon-host: [`me`] is [`HOST`].
pub fn set_headless() {
    HEADLESS.store(true, Ordering::Relaxed);
}

/// The runner id of this process.
pub fn me() -> String {
    if HEADLESS.load(Ordering::Relaxed) {
        HOST.into()
    } else {
        local().id
    }
}

/// This computer's identity (not affected by [`set_headless`]).
pub fn local() -> Machine {
    static LOCAL: OnceLock<Machine> = OnceLock::new();
    // Unit tests must not write into the real home folder.
    if cfg!(test) {
        return Machine {
            id: "this-mac-0000".into(),
            name: "this-mac".into(),
        };
    }
    LOCAL
        .get_or_init(|| match dirs::home_dir() {
            Some(home) => load_or_create(&home),
            None => new_machine(),
        })
        .clone()
}

fn new_machine() -> Machine {
    let name = sysinfo::System::host_name().unwrap_or_default();
    let name = name.trim().trim_end_matches(".local").to_string();
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug = if slug.is_empty() || slug == HOST {
        "computer".to_string()
    } else {
        slug.chars().take(32).collect()
    };
    // Randomly seeded per process; four hex digits are enough to tell two computers apart.
    let rand = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), &name);
    Machine {
        id: format!("{slug}-{:04x}", rand & 0xffff),
        name: if name.is_empty() { slug } else { name },
    }
}

/// Read `<home>/.tcon/machine.json`, writing it first when there is none.
pub fn load_or_create(home: &Path) -> Machine {
    let path = home.join(".tcon").join("machine.json");
    let read = || {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Machine>(&t).ok())
            .filter(|m| !m.id.trim().is_empty() && m.id != HOST)
    };
    if let Some(m) = read() {
        return m;
    }
    let m = new_machine();
    let _ = std::fs::create_dir_all(home.join(".tcon"));
    let json = serde_json::to_string_pretty(&m).unwrap_or_default();
    // `create_new`: two processes starting at once must agree on one id.
    use std::io::Write;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut f) => {
            let _ = f.write_all(json.as_bytes());
            m
        }
        Err(_) => read().unwrap_or_else(|| {
            let _ = std::fs::write(&path, json);
            m
        }),
    }
}

/// Agent states in which a card belongs to the machine that runs it.
pub const ACTIVE: [&str; 6] = [
    "queued",
    "planning",
    "running",
    "blocked",
    "interrupted",
    "limited",
];

/// May `me` work a card with this `runner:`? An unstamped card is anyone's.
pub fn runs_here(runner: &str, me: &str) -> bool {
    runner.is_empty() || runner == me
}

/// The card is queued or being worked on by another machine.
pub fn active_elsewhere(t: &Task, me: &str) -> bool {
    !runs_here(t.runner(), me) && ACTIVE.contains(&t.agent.as_str())
}

/// What to call a runner: "the host", or the computer's name from its id.
pub fn describe(runner: &str) -> String {
    if runner == HOST {
        return "the host".into();
    }
    match runner.rsplit_once('-') {
        Some((name, tail)) if tail.len() == 4 => name.to_string(),
        _ => runner.to_string(),
    }
}

/// Why `me` must not start `t` without taking it over.
pub fn refuse_elsewhere(t: &Task, me: &str) -> Option<String> {
    active_elsewhere(t, me).then(|| {
        format!(
            "{} is {} on {}; take it over only if that machine can't finish it",
            t.id,
            t.agent,
            describe(t.runner())
        )
    })
}

/// The runner a tool argument names: "" / `this` = `me`, `host`, or a machine id.
pub fn resolve(arg: &str, me: &str) -> String {
    match arg.trim() {
        "" | "this" => me.to_string(),
        other => other.to_string(),
    }
}

/// Move a card another machine holds to `me`: it goes back to idle here, ready to start. For a
/// machine that can't finish it (a dead host); nothing is stopped over there.
pub fn take_over(root: &str, id: &str, me: &str) -> Result<(), String> {
    let (all, _) = crate::tasks::read_tasks(root);
    let t = all
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no task {id}"))?;
    if !active_elsewhere(t, me) {
        return Ok(());
    }
    let patch = crate::tasks::TaskPatch {
        agent: Some("idle".into()),
        runner: Some(me.to_string()),
        pane_id: Some(String::new()),
        session: Some(String::new()),
        log: Some(format!("Taken over from {}", describe(t.runner()))),
        ..Default::default()
    };
    crate::tasks::update(root, id, patch).map(|_| ())
}

/// Does `me` run the board's automation (auto-pickup, inbox planning, review, ship)? Set in the
/// board's `autoRunner`. Unset, a board that isn't synced keeps working as before; on a synced
/// desktop board it waits until someone picks a machine, so two never do the same work.
pub fn automation_here(root: &str, s: &BoardSettings, me: &str) -> bool {
    if !s.auto_runner.is_empty() {
        return s.auto_runner == me;
    }
    me == HOST
        || crate::sync::engine::load_state(Path::new(root))
            .host_root
            .is_empty()
}

/// Turning an automation on makes `me` the machine that runs it. Returns `new` with that applied.
pub fn claim_automation(old: &BoardSettings, mut new: BoardSettings, me: &str) -> BoardSettings {
    let turned_on = (new.auto_pickup != "off" && old.auto_pickup == "off")
        || (new.inbox_auto_plan && !old.inbox_auto_plan)
        || (new.review_mode != "off" && old.review_mode == "off")
        || (new.review_auto_fix && !old.review_auto_fix)
        || (new.review_run && !old.review_run)
        || (new.ship_requested && !old.ship_requested);
    if turned_on {
        new.auto_runner = me.to_string();
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_stable_and_never_the_host() {
        let home = std::env::temp_dir().join(format!("tcon-machine-{}", uuid::Uuid::new_v4()));
        let a = load_or_create(&home);
        assert_eq!(a, load_or_create(&home));
        assert_ne!(a.id, HOST);
        assert!(a.id.len() > 5);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn whose_card_it_is() {
        let mut t = Task {
            id: "T-1".into(),
            agent: "queued".into(),
            ..Default::default()
        };
        assert!(!active_elsewhere(&t, "a-0000"));
        t.extra.push(("runner".into(), "host".into()));
        assert!(active_elsewhere(&t, "a-0000"));
        assert!(!active_elsewhere(&t, HOST));
        t.agent = "done".into();
        assert!(!active_elsewhere(&t, "a-0000"));
        assert_eq!(describe("toms-mac-3f9a"), "toms-mac");
        assert_eq!(describe(HOST), "the host");
    }

    #[test]
    fn whoever_turns_automation_on_runs_it() {
        let off = BoardSettings {
            review_mode: "off".into(),
            ..Default::default()
        };
        let mut on = off.clone();
        on.review_mode = "auto".into();
        let claimed = claim_automation(&off, on.clone(), "a-0000");
        assert_eq!(claimed.auto_runner, "a-0000");
        // Saving something else later keeps the choice.
        let mut later = claimed.clone();
        later.max_agents = 3;
        assert_eq!(
            claim_automation(&claimed, later, "b-0000").auto_runner,
            "a-0000"
        );
    }
}
