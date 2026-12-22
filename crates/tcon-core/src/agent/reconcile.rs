//! Cards that say `running` or `blocked` although nothing runs their Claude session any more (the
//! app or host restarted, a headless `claude -p` died). Pane and tmux reapers only know their own
//! terminals; this looks at every process on the machine for the card's session id.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use super::restore::is_session_id;
use crate::tasks::{self, Task, TaskPatch};

/// A session whose transcript changed more recently than this is left alone: a hand-started
/// `claude` may not name its session on the command line.
pub const QUIET: Duration = Duration::from_secs(5 * 60);

/// Ids of the `tasks` whose agent is gone. `quiet_for` is how long the session's transcript on
/// this machine has not changed; `None` (no transcript: the agent may run on another machine)
/// leaves the card alone.
pub fn orphaned(
    tasks: &[Task],
    has_terminal: &HashSet<String>,
    commands: &[String],
    quiet_for: impl Fn(&str) -> Option<Duration>,
) -> Vec<String> {
    // Without a process list nothing can be judged.
    if commands.is_empty() {
        return vec![];
    }
    tasks
        .iter()
        .filter(|t| {
            let sid = t.session.trim();
            matches!(t.agent.as_str(), "running" | "blocked")
                && is_session_id(sid)
                && !has_terminal.contains(&t.id)
                && !commands.iter().any(|c| c.contains(sid))
                && quiet_for(sid).is_some_and(|q| q >= QUIET)
        })
        .map(|t| t.id.clone())
        .collect()
}

/// The command line of every process on this machine.
fn command_lines() -> Vec<String> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    sys.processes()
        .values()
        .map(|p| {
            let args: Vec<_> = p.cmd().iter().map(|a| a.to_string_lossy()).collect();
            args.join(" ")
        })
        .filter(|c| !c.is_empty())
        .collect()
}

/// Every Claude config folder that may hold transcripts: `~/.claude`, `~/.claude-*`, the
/// configured accounts and `$CLAUDE_CONFIG_DIR`.
fn config_dirs(home: &Path) -> Vec<PathBuf> {
    let mut out = vec![home.join(".claude")];
    for e in std::fs::read_dir(home).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(".claude-") {
            out.push(e.path());
        }
    }
    let accounts = super::accounts::host_accounts(home);
    out.extend(
        accounts
            .into_iter()
            .filter(|a| !a.is_empty())
            .map(PathBuf::from),
    );
    out.extend(std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from));
    out
}

/// How long ago the newest copy of the session's transcript changed.
fn quiet_for(configs: &[PathBuf], sid: &str) -> Option<Duration> {
    let newest = configs
        .iter()
        .filter_map(|c| crate::sessions::find_transcript(c, sid))
        .filter_map(|p| p.metadata().and_then(|m| m.modified()).ok())
        .max()?;
    Some(SystemTime::now().duration_since(newest).unwrap_or_default())
}

/// Mark the orphaned agents of `root` `interrupted` (resumable). `has_terminal` are the task ids
/// whose terminal the caller knows to be open. Returns the ids it changed.
pub fn reconcile(root: &str, home: &Path, has_terminal: &HashSet<String>, me: &str) -> Vec<String> {
    let (mut tasks, _) = tasks::read_tasks(root);
    // Another machine's card: its process isn't here to find.
    tasks.retain(|t| crate::machine::runs_here(t.runner(), me));
    if !tasks
        .iter()
        .any(|t| matches!(t.agent.as_str(), "running" | "blocked"))
    {
        return vec![];
    }
    let configs = config_dirs(home);
    orphaned(&tasks, has_terminal, &command_lines(), |sid| {
        quiet_for(&configs, sid)
    })
    .into_iter()
    .filter(|id| {
        let patch = TaskPatch {
            agent: Some("interrupted".into()),
            pane_id: Some(String::new()),
            log: Some(
                "Interrupted — no process runs its Claude session any more; it can be resumed"
                    .into(),
            ),
            ..Default::default()
        };
        tasks::update(root, id, patch).is_ok()
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0b0b0b0b-1111-4222-8333-444444444444";
    const B: &str = "1c1c1c1c-1111-4222-8333-444444444444";

    fn task(id: &str, agent: &str, session: &str) -> Task {
        Task {
            id: id.into(),
            agent: agent.into(),
            session: session.into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_quiet_local_sessions_without_a_process_or_terminal() {
        let tasks = [
            task("T-1", "running", A),
            task("T-2", "blocked", A),
            task("T-3", "running", B),
            task("T-4", "done", A),
            task("T-5", "running", ""),
        ];
        let terminals: HashSet<String> = ["T-2".to_string()].into();
        let commands = vec![format!("claude --resume {B} go")];
        let old = |_: &str| Some(QUIET);
        assert_eq!(orphaned(&tasks, &terminals, &commands, old), ["T-1"]);
        let fresh = |_: &str| Some(Duration::from_secs(1));
        assert!(orphaned(&tasks, &terminals, &commands, fresh).is_empty());
        assert!(orphaned(&tasks, &terminals, &commands, |_| None).is_empty());
        assert!(orphaned(&tasks, &terminals, &[], old).is_empty());
    }

    #[test]
    fn this_process_is_listed() {
        assert!(!command_lines().is_empty());
    }
}
