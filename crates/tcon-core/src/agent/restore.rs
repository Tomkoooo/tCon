//! Restore after a restart: which interrupted agents can continue their Claude session.
//! Adopting still-running terminals and marking vanished ones `interrupted` is the runner's
//! job (`adopt` / `reap`); this decides what to resume afterwards.
use std::collections::HashSet;

use crate::tasks::BoardState;

/// Ids of `interrupted` tasks with a valid Claude session id and no live terminal that were not
/// offered yet (`asked`, so each is tried once per run: a session that dies again isn't looped).
pub fn restorable(
    state: &BoardState,
    alive: &HashSet<String>,
    asked: &HashSet<String>,
    me: &str,
) -> Vec<String> {
    state
        .tasks
        .iter()
        .filter(|t| {
            t.agent == "interrupted"
                && crate::machine::runs_here(t.runner(), me)
                && is_session_id(&t.session)
                && !alive.contains(&t.id)
                && !asked.contains(&t.id)
        })
        .map(|t| t.id.clone())
        .collect()
}

pub fn is_session_id(s: &str) -> bool {
    let s = s.trim();
    s.len() == 36
        && s.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{Board, Task};
    use std::collections::BTreeMap;

    fn task(id: &str, agent: &str, session: &str) -> Task {
        Task {
            id: id.into(),
            agent: agent.into(),
            session: session.into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_interrupted_tasks_with_a_session_and_no_terminal() {
        let sid = "0b0b0b0b-1111-4222-8333-444444444444";
        let state = BoardState {
            board: Board::default(),
            tasks: vec![
                task("T-1", "interrupted", sid),
                task("T-2", "interrupted", ""),
                task("T-3", "running", sid),
                task("T-4", "interrupted", sid),
                task("T-5", "interrupted", sid),
            ],
            columns: BTreeMap::new(),
            initialized: true,
            errors: vec![],
        };
        let alive: HashSet<String> = ["T-4".to_string()].into();
        let asked: HashSet<String> = ["T-5".to_string()].into();
        assert_eq!(
            restorable(&state, &alive, &asked, "host"),
            vec!["T-1".to_string()]
        );
    }
}
