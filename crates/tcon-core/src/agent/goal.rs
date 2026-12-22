//! A goal run: "Start queue" with end criteria. The queue and the review run work as usual, but
//! landed cards stay in Review until the ship agent confirms the criteria (label `goal-met`), and
//! the ship agent gets the goal plus what the user allowed it to do. Mirrors `src/tasks/goalLogic.ts`.
use super::prompt::one_line;
use super::review::{ReviewOps, SHIP_LABEL, is_review_card, is_work_branch, pr_of};
use crate::tasks::{self, BoardSettings, BoardState, Task, TaskPatch};

/// The ship agent adds this to its card when every part of the goal is verified.
pub const GOAL_MET_LABEL: &str = "goal-met";

/// Settings only the user may change: an agent must not grant itself push or deploy rights.
pub const USER_ONLY_SETTINGS: [&str; 4] = ["runGoal", "runMayMerge", "runMayDeploy", "runGoalCard"];

pub fn is_goal_run(s: &BoardSettings) -> bool {
    !s.run_goal.is_empty()
}

/// The user stopped the run, or it ended: forget the goal and what it allowed.
pub fn end_goal(s: &mut BoardSettings) {
    if is_goal_run(s) {
        s.run_goal.clear();
        s.run_may_merge = false;
        s.run_may_deploy = false;
        s.run_goal_card.clear();
        s.review_run = false;
        s.ship_requested = false;
    }
}

pub fn is_landed(t: &Task) -> bool {
    t.extra.iter().any(|(k, v)| k == "landed" && !v.is_empty())
}

/// A card waiting for a pull request that this run's ship agent is allowed to merge.
pub fn mergeable_by_ship(t: &Task, s: &BoardSettings) -> bool {
    is_goal_run(s)
        && s.run_may_merge
        && t.status == "review"
        && t.agent != "blocked"
        && !pr_of(t).is_empty()
}

/// Whether a task still keeps the ship agent from starting.
pub fn holds_ship(t: &Task, s: &BoardSettings) -> bool {
    if is_review_card(t) {
        return false;
    }
    match t.status.as_str() {
        "in-progress" => true,
        // Without a branch of its own there is nothing to land.
        "review" if is_goal_run(s) => {
            !(is_landed(t)
                || mergeable_by_ship(t, s)
                || (t.agent == "done" && !is_work_branch(&t.branch)))
        }
        "review" => true,
        // Failed review too often: the run can't reach its goal without the user.
        "todo" => is_goal_run(s) && matches!(t.agent.as_str(), "blocked" | "failed"),
        _ => false,
    }
}

/// The ship agent's card of this run once it asked for fixes more often than allowed.
pub fn out_of_rounds(state: &BoardState) -> Option<&Task> {
    let s = &state.board.settings;
    state
        .tasks
        .iter()
        .find(|t| is_goal_run(s) && t.id == s.run_goal_card)
        .filter(|t| t.sections.matches("— Waiting for fixes").count() > s.review_rounds as usize)
}

/// The part of the review prompt about the goal ("" without one).
pub fn review_clause(s: &BoardSettings) -> String {
    if !is_goal_run(s) {
        return String::new();
    }
    format!(
        "Run goal (set by the user, check the work against it too): \"{}\".",
        one_line(&s.run_goal)
    )
}

/// The part of the ship prompt about the goal and what it may do.
pub fn ship_clause(s: &BoardSettings, checks: &[String]) -> String {
    let merge = if s.run_may_merge {
        "You MAY merge pull requests and push (never force)."
    } else {
        "You may NOT merge pull requests or push."
    };
    let deploy = if s.run_may_deploy {
        "You MAY deploy, the way the goal says."
    } else {
        "You may NOT deploy."
    };
    let checks = if checks.is_empty() {
        "none".to_string()
    } else {
        checks.join(", ")
    };
    format!(
        "Run goal (set by the user): \"{}\". Cards of this run: {checks}. {merge} {deploy} Before each of these, check that board_settings_get still shows the goal and the permission. Add the label {GOAL_MET_LABEL} only when every part of the goal is verified. Ask for fixes at most {} times.",
        one_line(&s.run_goal),
        s.review_rounds
    )
}

/// `Checks: T-1, T-2` in the ship card's description: what was in Review when it started.
pub fn checks_of(card: &Task) -> Vec<&str> {
    card.description
        .lines()
        .find_map(|l| l.strip_prefix("Checks:"))
        .map(|l| {
            l.split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Once the ship agent confirmed the goal and finished: close the run's cards and end the run.
/// Returns the ids moved to Done.
pub fn finish_goal(root: &str, ops: &dyn ReviewOps) -> Vec<String> {
    let state = tasks::load(root);
    let s = &state.board.settings;
    let Some(card) = state.tasks.iter().find(|t| {
        is_goal_run(s)
            && t.id == s.run_goal_card
            && t.status == "done"
            && t.labels.iter().any(|l| l == SHIP_LABEL)
            && t.labels.iter().any(|l| l == GOAL_MET_LABEL)
    }) else {
        return vec![];
    };
    let mut ids: Vec<&str> = checks_of(card);
    ids.extend(card.depends.iter().map(String::as_str));
    let mut closed = vec![];
    for t in state.tasks.iter().filter(|t| {
        t.status == "review"
            && t.id != card.id
            // Or a review card of this run whose pull request the ship agent merged.
            && (ids.contains(&t.id.as_str()) || (is_review_card(t) && !pr_of(t).is_empty()))
    }) {
        let patch = TaskPatch {
            status: Some("done".into()),
            agent: Some("done".into()),
            log: Some(format!("Goal met, confirmed by ship agent {}", card.id)),
            ..Default::default()
        };
        if tasks::update(root, &t.id, patch).is_err() {
            continue;
        }
        closed.push(t.id.clone());
        if t.branch.starts_with("tcon/") && !t.worktree.is_empty() {
            // Refuses unmerged or dirty work, which then stays.
            let _ = ops.remove_worktree(root, &t.worktree, &t.branch);
        }
    }
    let mut next = tasks::load(root).board.settings;
    end_goal(&mut next);
    let _ = tasks::save_settings(root, next);
    closed
}
