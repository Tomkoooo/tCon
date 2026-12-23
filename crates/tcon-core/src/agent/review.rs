//! The review agent in the engine, ported from `src/tasks/review.ts` and `reviewSelect.ts`:
//! which Review tasks get integrated, the integration card and its prompt, landing a verified
//! result, waking an agent that waits for fixes, and the auto mode that ties them together.
//! Git, tmux and Claude sit behind [`ReviewOps`], so everything here is testable with a fake.
//! Not ported: watching an opened pull request until it merges (`landing.ts`).
use super::goal;
use std::collections::{HashMap, HashSet};

use parking_lot::Mutex;
use serde_json::json;

use super::prompt::{one_line, proto, trim_root};
use super::pump::EventSink;
use super::ship::{
    clean_shipped, end_run_if_done, queue_fixes, request_ship_after_review, start_ship_if_due,
};
use crate::agent_worktree::Integration;
use crate::tasks::{self, BoardState, Task, TaskPatch};

pub const REVIEW_LABEL: &str = "review-agent";
pub const VERIFIED_LABEL: &str = "verified";
pub const FIX_LABEL: &str = "review-fix";
/// A verified review card whose pull request is open stays in Review until it merges.
pub const PR_OPEN_LABEL: &str = "pr-open";
/// The ship agent's card carries this next to [`REVIEW_LABEL`].
pub const SHIP_LABEL: &str = "ship-agent";
/// Tasks that arrive in Review within this time share one integration.
pub const AUTO_DELAY_MS: i64 = 20_000;

pub fn is_review_card(t: &Task) -> bool {
    t.labels.iter().any(|l| l == REVIEW_LABEL)
}
pub fn is_verified(t: &Task) -> bool {
    is_review_card(t) && t.labels.iter().any(|l| l == VERIFIED_LABEL)
}
pub fn is_pr_open(t: &Task) -> bool {
    is_review_card(t) && t.labels.iter().any(|l| l == PR_OPEN_LABEL) && t.status != "done"
}
/// The pull request URL tCon watches (`pr:` frontmatter key), "" when none.
pub fn pr_of(t: &Task) -> String {
    t.extra
        .iter()
        .find(|(k, _)| k == "pr")
        .map(|(_, v)| v.trim().trim_matches('"').to_string())
        .unwrap_or_default()
}

/// Facts tCon writes into a review card's description (one `Key: value` per line).
#[derive(Debug, Default, PartialEq)]
pub struct ReviewInfo {
    pub tasks: Vec<String>,
    pub branch: String,
    pub base: String,
    pub worktree: String,
}

pub fn parse_review_info(t: &Task) -> ReviewInfo {
    let get = |k: &str| {
        t.description
            .lines()
            .find_map(|l| {
                let (key, v) = l.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case(k)
                    .then(|| v.trim().to_string())
            })
            .unwrap_or_default()
    };
    let ids = |s: &str| {
        s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter(|w| {
                w.strip_prefix("T-")
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            })
            .map(str::to_string)
            .collect()
    };
    let or = |a: String, b: &str| if a.is_empty() { b.to_string() } else { a };
    ReviewInfo {
        tasks: ids(&get("Tasks")),
        branch: or(get("Integration branch"), &t.branch),
        base: get("Base"),
        worktree: or(get("Worktree"), &t.worktree),
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Hist {
    pub cards: usize,
    pub verified: bool,
    open: bool,
}

pub(crate) fn review_history(state: &BoardState) -> HashMap<String, Hist> {
    let mut out: HashMap<String, Hist> = HashMap::new();
    for card in state.tasks.iter().filter(|t| is_review_card(t)) {
        for id in parse_review_info(card).tasks {
            let h = out.entry(id).or_default();
            h.cards += 1;
            h.verified |= is_verified(card);
            h.open |= card.status != "done";
        }
    }
    out
}

/// `tcon/T-12` or `tcon/<plan>-<stream>`.
pub fn is_work_branch(b: &str) -> bool {
    let Some(rest) = b.strip_prefix("tcon/") else {
        return false;
    };
    let task = rest
        .strip_prefix("T-")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let low = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    task || rest.split_once('-').is_some_and(|(a, b)| low(a) && low(b))
}

fn integrable(t: &Task, state: &BoardState) -> bool {
    if t.status != "review" || t.agent != "done" || !is_work_branch(&t.branch) || is_review_card(t)
    {
        return false;
    }
    // Already on the base branch: a goal run's ship agent checks it there.
    if goal::is_landed(t) {
        return false;
    }
    let key = super::plans::task_stream_key(t);
    let finished = |x: &Task| x.status == "done" || (x.status == "review" && x.agent == "done");
    key.is_empty()
        || state
            .tasks
            .iter()
            .filter(|x| super::plans::task_stream_key(x) == key)
            .all(finished)
}

/// Review tasks the review agent can pick up: own branch, agent finished, not part of an open
/// review card. With `auto`, also skip tasks a card already verified and tasks that were in
/// `reviewRounds` cards (re-reviewing is the user's call).
pub fn review_candidates(state: &BoardState, auto: bool) -> Vec<&Task> {
    let hist = review_history(state);
    let rounds = state.board.settings.review_rounds as usize;
    state
        .tasks
        .iter()
        .filter(|t| {
            if !integrable(t, state) {
                return false;
            }
            match hist.get(&t.id) {
                None => true,
                Some(h) if h.open => false,
                Some(h) => !auto || (!h.verified && h.cards < rounds),
            }
        })
        .collect()
}

/// A review card that's running, waiting for fixes, verified but not landed, or waiting for a
/// pull request: auto mode starts no second integration meanwhile.
pub fn open_review_card(state: &BoardState) -> bool {
    holding_card(state).is_some()
}

/// The card [`open_review_card`] is about.
pub(crate) fn holding_card(state: &BoardState) -> Option<&Task> {
    state.tasks.iter().find(|t| {
        is_review_card(t)
                && t.status != "done"
                && t.agent != "failed"
                // A goal run that may merge keeps integrating; its ship agent merges them all.
                && !goal::mergeable_by_ship(t, &state.board.settings)
    })
}

const PENDING: [&str; 4] = ["queued", "running", "interrupted", "limited"];

/// Tasks the one final review waits for: queued or being worked on. Blocked, failed and idle
/// cards don't hold it back, nor do queued cards that only run in the board's time window.
pub fn review_waits_for(state: &BoardState) -> Vec<String> {
    state
        .tasks
        .iter()
        .filter(|t| {
            !is_review_card(t)
                && t.status != "done"
                && PENDING.contains(&t.agent.as_str())
                && !(t.agent == "queued" && !t.schedule().is_empty())
        })
        .map(|t| t.id.clone())
        .collect()
}

// ---------------- prompts ----------------

/// Port of `reviewPrompt` in `src/tasks/prompts.ts`.
#[allow(clippy::too_many_arguments)]
pub fn build_review_prompt(
    card_id: &str,
    root: &str,
    info: &ReviewInfo,
    tasks: &[&Task],
    conflicts: &[(String, String)],
    auto_fix: bool,
    target: &str,
    rounds: u32,
    goal_clause: &str,
) -> String {
    let root = trim_root(root);
    let list = tasks
        .iter()
        .map(|t| format!("{} ({})", t.id, t.branch))
        .collect::<Vec<_>>()
        .join(", ");
    let conflict_text = if conflicts.is_empty() {
        "All branches merged cleanly.".to_string()
    } else {
        format!(
            "NOT merged (conflict): {}.",
            conflicts
                .iter()
                .map(|(b, e)| format!(
                    "{b} ({})",
                    one_line(e).chars().take(160).collect::<String>()
                ))
                .collect::<Vec<_>>()
                .join("; ")
        )
    };
    one_line(&format!(
        r#"
    You are the tCon review agent, card {card_id}. Use the tcon-tasks skill: read {proto} and follow it.
    Tasks: {list}. Integration worktree {wt} on {branch} (from {base}). {conflict_text}
    Card file (not in this worktree): {root}/.tcon/tasks/{card_id}.md. Fix tasks get the label {FIX_LABEL}; verified result gets the label {VERIFIED_LABEL}.
    {fix} A task may fail review {rounds} times at most. Land via {via}; you never push. {goal_clause}
  "#,
        proto = proto(root, "review-agent.md"),
        wt = info.worktree,
        branch = info.branch,
        base = info.base,
        fix = if auto_fix {
            "tCon starts fix tasks automatically."
        } else {
            "The user starts fix tasks (they stay in Todo)."
        },
        via = if target == "push-main" {
            "push to base"
        } else {
            "pull request"
        },
    ))
}

/// Port of `fixesBackPrompt`.
pub fn build_fixes_back_prompt(
    card_id: &str,
    root: &str,
    fix_ids: &[String],
    branches: &[String],
    ship: bool,
) -> String {
    let root = trim_root(root);
    let branches = if branches.is_empty() {
        "their branches".to_string()
    } else {
        branches.join(", ")
    };
    one_line(&format!(
        r#"
    The fixes you asked for ({}) are back in Review. Continue as {role} agent {card_id}: merge {branches} into the integration branch
    (git merge --no-ff), rerun the checks and continue with {}; finish as it says. Card: {root}/.tcon/tasks/{card_id}.md.
  "#,
        fix_ids.join(", "),
        proto(
            root,
            if ship {
                "ship-agent.md"
            } else {
                "review-agent.md"
            }
        ),
        role = if ship { "ship" } else { "review" },
    ))
}

// ---------------- runtime ----------------

/// What the review agent needs from the outside world.
pub trait ReviewOps {
    fn prepare(&self, root: &str, branches: &[String], stamp: &str) -> Result<Integration, String>;
    /// Start a fresh Claude agent for card `id` in `cwd` with `prompt` (marks the card `running`).
    fn start_custom(
        &self,
        root: &str,
        id: &str,
        cwd: &str,
        prompt: &str,
        log: &str,
    ) -> Result<(), String>;
    /// Continue the card's own Claude session with `prompt`.
    fn resume(&self, root: &str, id: &str, prompt: &str) -> Result<(), String>;
    /// Push / open the pull request for the integration branch.
    fn land(&self, root: &str, branch: &str, target: &str, title: &str) -> Result<String, String>;
    /// Remove a worktree and its branch (refuses unmerged work).
    fn remove_worktree(&self, root: &str, path: &str, branch: &str) -> Result<(), String>;
    /// Ids of tasks with a live agent terminal.
    fn live(&self, root: &str) -> HashSet<String>;
    /// The runner id of the machine this works on (see `crate::machine`).
    fn machine(&self) -> String {
        crate::machine::HOST.into()
    }
}

fn task_of(root: &str, id: &str) -> Option<Task> {
    tasks::load(root).tasks.into_iter().find(|t| t.id == id)
}

/// Integrate the given Review tasks and start a review agent on the result. Returns the card id.
pub fn start_review(
    root: &str,
    ids: &[String],
    ops: &dyn ReviewOps,
    stamp: &str,
    sink: &dyn EventSink,
    // The automatic one, started when the last task finished.
    final_review: bool,
) -> Result<String, String> {
    let state = tasks::load(root);
    let picked: Vec<&Task> = ids
        .iter()
        .filter_map(|id| state.tasks.iter().find(|t| &t.id == id))
        .filter(|t| t.status == "review" && is_work_branch(&t.branch) && !is_review_card(t))
        .collect();
    if picked.is_empty() {
        return Err("Nothing to integrate: the review agent works on Review cards that have their own tcon/ branch (a stream or a task worktree).".into());
    }
    let s = &state.board.settings;
    let mut branches: Vec<String> = vec![];
    for t in &picked {
        if !branches.contains(&t.branch) {
            branches.push(t.branch.clone());
        }
    }
    let info = ops
        .prepare(root, &branches, stamp)
        .map_err(|e| format!("Couldn't prepare the integration: {e}"))?;
    let merged: Vec<&str> = picked
        .iter()
        .filter(|t| info.merged.contains(&t.branch))
        .map(|t| t.branch.as_str())
        .collect();
    let id_list = picked
        .iter()
        .map(|t| t.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut lines = vec![
        format!(
            "Review agent card, created by tCon. Integrates tasks that reached Review, verifies them and lands the result ({}).",
            if s.review_target == "push-main" {
                format!("push to {}", info.base)
            } else {
                "pull request".to_string()
            }
        ),
        String::new(),
        format!("Tasks: {id_list}"),
        format!("Integration branch: {}", info.branch),
        format!("Base: {}", info.base),
        format!("Worktree: {}", info.path),
        format!(
            "Merged: {}",
            if merged.is_empty() {
                "none".into()
            } else {
                merged.join(", ")
            }
        ),
    ];
    if !info.conflicts.is_empty() {
        lines.push(format!(
            "Conflicts: {}",
            info.conflicts
                .iter()
                .map(|(b, _)| b.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let card = tasks::create(
        root,
        &if final_review {
            format!("Final review: {id_list}")
        } else {
            format!("Review: integrate {id_list}")
        },
        &lines.join("\n"),
        "in-progress",
    )?;
    tasks::update(
        root,
        &card.id,
        TaskPatch {
            labels: Some(vec![REVIEW_LABEL.into()]),
            runner: Some(ops.machine()),
            worktree: Some(info.path.clone()),
            branch: Some(info.branch.clone()),
            priority: Some("high".into()),
            ..Default::default()
        },
    )?;
    // Top of In Progress, where the running review is looked for.
    tasks::move_task(root, &card.id, "in-progress", 0)?;
    for t in &picked {
        let _ = tasks::update(
            root,
            &t.id,
            TaskPatch {
                log: Some(format!(
                    "Picked up by review agent {} (integration {})",
                    card.id, info.branch
                )),
                ..Default::default()
            },
        );
    }
    let fresh = task_of(root, &card.id).unwrap_or(card);
    let prompt = build_review_prompt(
        &fresh.id,
        root,
        &parse_review_info(&fresh),
        &picked,
        &info.conflicts,
        s.review_auto_fix || s.review_run,
        &s.review_target,
        s.review_rounds,
        &goal::review_clause(s),
    );
    let log = format!("Review agent started for {id_list}");
    if let Err(e) = ops.start_custom(root, &fresh.id, &info.path, &prompt, &log) {
        let _ = tasks::update(
            root,
            &fresh.id,
            TaskPatch {
                agent: Some("failed".into()),
                log: Some(format!("Couldn't start the review agent: {e}")),
                ..Default::default()
            },
        );
        return Err(format!("Couldn't start the review agent: {e}"));
    }
    sink.emit("review.started", json!({ "root": root, "id": fresh.id, "tasks": picked.iter().map(|t| &t.id).collect::<Vec<_>>() }));
    Ok(fresh.id)
}

/// Land a verified review card: pull request or push to the base branch (the board's
/// `reviewTarget`), then close the integrated tasks. Never forces anything. `Ok(false)` = nothing to do.
pub fn land_review(
    root: &str,
    id: &str,
    ops: &dyn ReviewOps,
    sink: &dyn EventSink,
) -> Result<bool, String> {
    let state = tasks::load(root);
    let Some(card) = state.tasks.iter().find(|t| t.id == id) else {
        return Ok(false);
    };
    // Already landed as a pull request that hasn't merged yet: nothing to do.
    if !is_verified(card) || is_pr_open(card) || !pr_of(card).is_empty() {
        return Ok(false);
    }
    let info = parse_review_info(card);
    let target = state.board.settings.review_target.clone();
    // A goal run keeps landed tasks in Review until its ship agent confirms the criteria.
    let goal_run = goal::is_goal_run(&state.board.settings);
    let msg = match ops.land(root, &info.branch, &target, &card.title) {
        Ok(m) => m,
        Err(e) => {
            let _ = tasks::update(
                root,
                id,
                TaskPatch {
                    agent: Some("blocked".into()),
                    log: Some(format!("Landing failed: {e}")),
                    ..Default::default()
                },
            );
            sink.emit(
                "review.landing_failed",
                json!({ "root": root, "id": id, "error": e }),
            );
            return Err(format!("{id}: landing failed - {e}"));
        }
    };
    // The integrated tasks plus the fix tasks the review agent merged in.
    let mut ids = info.tasks.clone();
    for d in &card.depends {
        if !ids.contains(d) {
            ids.push(d.clone());
        }
    }
    let sources: Vec<Task> = ids
        .iter()
        .filter(|t| *t != id)
        .filter_map(|t| task_of(root, t))
        .collect();
    if target == "push-main" {
        let mut removed: HashSet<String> = HashSet::new();
        for t in &sources {
            let _ = tasks::update(
                root,
                &t.id,
                TaskPatch {
                    status: (!goal_run).then(|| "done".into()),
                    landed: goal_run.then(|| id.to_string()),
                    log: Some(format!("Integrated and pushed by review agent {id}")),
                    ..Default::default()
                },
            );
            if t.branch.starts_with("tcon/")
                && !t.worktree.is_empty()
                && removed.insert(t.branch.clone())
            {
                let _ = ops.remove_worktree(root, &t.worktree, &t.branch);
            }
        }
        if !info.worktree.is_empty() {
            let _ = ops.remove_worktree(root, &info.worktree, &info.branch);
        }
        tasks::update(
            root,
            id,
            TaskPatch {
                status: Some("done".into()),
                agent: Some("done".into()),
                worktree: Some(String::new()),
                log: Some(format!("Landed - {msg}")),
                ..Default::default()
            },
        )?;
    } else {
        // The card stays in Review while the pull request is open, so its tasks stay claimed
        // and auto mode doesn't integrate them again.
        let pr = if msg.starts_with("https://") {
            msg.clone()
        } else {
            String::new()
        };
        for t in &sources {
            let _ = tasks::update(
                root,
                &t.id,
                TaskPatch {
                    pr: Some(pr.clone()),
                    log: Some(format!(
                        "Pull request from review agent {id}: {}",
                        if msg.is_empty() { "opened" } else { &msg }
                    )),
                    ..Default::default()
                },
            );
        }
        let open = !pr.is_empty();
        tasks::update(
            root,
            id,
            TaskPatch {
                pr: Some(pr),
                status: Some(if open { "review" } else { "done" }.into()),
                agent: Some(if open { "waiting" } else { "done" }.into()),
                log: Some(if open {
                    format!("Pull request opened - {msg}. Waiting for it to merge.")
                } else {
                    format!(
                        "Pull request opened - {}",
                        if msg.is_empty() { "see GitHub" } else { &msg }
                    )
                }),
                ..Default::default()
            },
        )?;
    }
    if !card.labels.iter().any(|l| l == SHIP_LABEL) {
        request_ship_after_review(root);
    }
    sink.emit(
        "review.landed",
        json!({ "root": root, "id": id, "message": msg }),
    );
    Ok(true)
}

/// A review card waiting for fixes continues once every task it depends on is back in Review.
/// Returns the cards woken.
pub fn wake_waiting(root: &str, ops: &dyn ReviewOps) -> Vec<String> {
    let state = tasks::load(root);
    let live = ops.live(root);
    let mut woken = vec![];
    for card in &state.tasks {
        if !is_review_card(card)
            || !crate::machine::runs_here(card.runner(), &ops.machine())
            || card.agent != "waiting"
            || live.contains(&card.id)
            || !pr_of(card).is_empty()
        {
            continue;
        }
        let deps: Vec<Option<&Task>> = card
            .depends
            .iter()
            .map(|d| state.tasks.iter().find(|t| &t.id == d))
            .collect();
        if deps.is_empty()
            || deps.iter().any(|d| {
                d.is_none_or(|d| {
                    !matches!(d.status.as_str(), "review" | "done") || d.agent == "running"
                })
            })
        {
            continue;
        }
        let deps: Vec<&Task> = deps.into_iter().flatten().collect();
        let prompt = build_fixes_back_prompt(
            &card.id,
            root,
            &deps.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
            &deps
                .iter()
                .filter(|d| !d.branch.is_empty())
                .map(|d| d.branch.clone())
                .collect::<Vec<_>>(),
            card.labels.iter().any(|l| l == SHIP_LABEL),
        );
        if ops.resume(root, &card.id, &prompt).is_ok() {
            woken.push(card.id.clone());
        }
    }
    woken
}

/// A verified review card is landed by the machine that reviewed it (it has the worktree).
fn lands_here(t: &Task, auto: bool, me: &str) -> bool {
    if t.runner().is_empty() {
        auto
    } else {
        t.runner() == me
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct ReviewReport {
    pub fixes_queued: Vec<String>,
    pub woken: Vec<String>,
    pub landed: Vec<String>,
    pub started: Option<String>,
    pub shipped: Option<String>,
}

/// Drives the review agent from the board: queues fix tasks, wakes waiting agents and, in mode
/// `auto` or during a review run, lands verified work and starts a review agent when tasks arrive in Review.
#[derive(Default)]
pub struct ReviewDriver {
    /// Per project: the candidates seen last tick and since when (so tasks finishing together
    /// share one integration).
    seen: Mutex<HashMap<String, (Vec<String>, i64)>>,
}

impl ReviewDriver {
    pub fn tick(
        &self,
        root: &str,
        ops: &dyn ReviewOps,
        sink: &dyn EventSink,
        now_ms: i64,
        stamp: &str,
    ) -> ReviewReport {
        let mut rep = ReviewReport::default();
        let state = tasks::load(root);
        if !state.initialized {
            return rep;
        }
        let s = &state.board.settings;
        let me = ops.machine();
        let auto = crate::machine::automation_here(root, s, &me);
        if auto && (s.review_auto_fix || s.review_run) {
            rep.fixes_queued = queue_fixes(root, &state, &me);
        }
        rep.woken = wake_waiting(root, ops);
        clean_shipped(root, ops);
        // A ship agent was asked for explicitly: its verified fixes land in any mode.
        for t in &state.tasks {
            if t.labels.iter().any(|l| l == SHIP_LABEL)
                && lands_here(t, auto, &me)
                && is_verified(t)
                && !is_pr_open(t)
                && t.agent == "done"
                && t.status != "done"
                && matches!(land_review(root, &t.id, ops, sink), Ok(true))
            {
                rep.landed.push(t.id.clone());
            }
        }
        if auto {
            goal::finish_goal(root, ops);
        }
        if !auto || (s.review_mode != "auto" && !s.review_run) {
            self.seen.lock().remove(root);
            if auto {
                rep.shipped = start_ship_if_due(root, ops, stamp, sink);
            }
            return rep;
        }
        for t in &state.tasks {
            if is_verified(t)
                && lands_here(t, auto, &me)
                && !is_pr_open(t)
                && t.agent == "done"
                && t.status != "done"
                && matches!(land_review(root, &t.id, ops, sink), Ok(true))
            {
                rep.landed.push(t.id.clone());
            }
        }
        let state = tasks::load(root);
        if open_review_card(&state) || state.board.settings.paused {
            self.seen.lock().remove(root);
            return rep;
        }
        rep.shipped = start_ship_if_due(root, ops, stamp, sink);
        if rep.shipped.is_some() {
            return rep;
        }
        let ids: Vec<String> = review_candidates(&state, true)
            .iter()
            .map(|t| t.id.clone())
            .collect();
        if ids.is_empty() {
            self.seen.lock().remove(root);
            end_run_if_done(root, &state);
            return rep;
        }
        // One final review: nothing starts while tasks are still queued or being worked on.
        if !review_waits_for(&state).is_empty() {
            self.seen.lock().remove(root);
            return rep;
        }
        let since = {
            let mut seen = self.seen.lock();
            let e = seen
                .entry(root.to_string())
                .or_insert_with(|| (ids.clone(), now_ms));
            if e.0 != ids {
                *e = (ids.clone(), now_ms);
            }
            e.1
        };
        if now_ms - since >= AUTO_DELAY_MS {
            self.seen.lock().remove(root);
            if let Ok(card) = start_review(root, &ids, ops, stamp, sink, true) {
                rep.started = Some(card);
            }
        }
        rep
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::goal;
    use crate::agent::pump::NullSink;
    use std::fs;

    struct Fake {
        calls: Mutex<Vec<String>>,
        live: HashSet<String>,
        conflict: bool,
    }
    impl Fake {
        fn new() -> Self {
            Self {
                calls: Mutex::default(),
                live: HashSet::new(),
                conflict: false,
            }
        }
        fn log(&self, s: String) {
            self.calls.lock().push(s);
        }
    }
    impl ReviewOps for Fake {
        fn prepare(
            &self,
            _: &str,
            branches: &[String],
            stamp: &str,
        ) -> Result<Integration, String> {
            self.log(format!("prepare {}", branches.join("+")));
            Ok(Integration {
                path: format!("/wt/integration-{stamp}"),
                branch: format!("tcon/integration-{stamp}"),
                base: "main".into(),
                merged: if self.conflict {
                    vec![]
                } else {
                    branches.to_vec()
                },
                conflicts: if self.conflict {
                    vec![(branches[0].clone(), "CONFLICT".into())]
                } else {
                    vec![]
                },
            })
        }
        fn start_custom(
            &self,
            root: &str,
            id: &str,
            cwd: &str,
            prompt: &str,
            _: &str,
        ) -> Result<(), String> {
            self.log(format!("start {id} {cwd}"));
            assert!(
                prompt.contains("You are the tCon review agent")
                    || prompt.contains("You are the tCon ship agent")
            );
            tasks::update(
                root,
                id,
                TaskPatch {
                    agent: Some("running".into()),
                    ..Default::default()
                },
            )
            .map(|_| ())
        }
        fn resume(&self, _: &str, id: &str, prompt: &str) -> Result<(), String> {
            self.log(format!("resume {id}"));
            assert!(prompt.contains("are back in Review"));
            Ok(())
        }
        fn land(&self, _: &str, branch: &str, target: &str, _: &str) -> Result<String, String> {
            self.log(format!("land {branch} {target}"));
            Ok(if target == "branch" {
                "https://github.com/x/y/pull/1".into()
            } else {
                "pushed".into()
            })
        }
        fn remove_worktree(&self, _: &str, path: &str, _: &str) -> Result<(), String> {
            self.log(format!("rm {path}"));
            Ok(())
        }
        fn live(&self, _: &str) -> HashSet<String> {
            self.live.clone()
        }
    }

    fn project() -> String {
        let d = std::env::temp_dir().join(format!("tcon-review-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        let root = d.to_string_lossy().into_owned();
        tasks::init(&root).unwrap();
        root
    }

    fn finished_task(root: &str, title: &str) -> String {
        let t = tasks::create(root, title, "", "todo").unwrap();
        tasks::update(
            root,
            &t.id,
            TaskPatch {
                status: Some("review".into()),
                agent: Some("done".into()),
                branch: Some(format!("tcon/{}", t.id)),
                worktree: Some(format!("/wt/{}", t.id)),
                ..Default::default()
            },
        )
        .unwrap();
        t.id
    }

    fn set_settings(root: &str, f: impl FnOnce(&mut crate::tasks::BoardSettings)) {
        let mut s = tasks::load(root).board.settings;
        f(&mut s);
        tasks::save_settings(root, s).unwrap();
    }

    #[test]
    fn branches_and_card_facts() {
        assert!(is_work_branch("tcon/T-12") && is_work_branch("tcon/p1-a"));
        assert!(!is_work_branch("main") && !is_work_branch("tcon/T-") && !is_work_branch("tcon/x"));
        let t = Task {
            description: "x\n\nTasks: T-1, T-22\nIntegration branch: tcon/integration-1\nBase: main\nWorktree: /w".into(),
            ..Default::default()
        };
        let i = parse_review_info(&t);
        assert_eq!(i.tasks, vec!["T-1", "T-22"]);
        assert_eq!(
            (i.branch.as_str(), i.base.as_str(), i.worktree.as_str()),
            ("tcon/integration-1", "main", "/w")
        );
    }

    #[test]
    fn start_review_makes_a_card_and_launches_the_agent() {
        let root = project();
        let a = finished_task(&root, "a");
        let b = finished_task(&root, "b");
        let ops = Fake::new();
        let card = start_review(
            &root,
            &[a.clone(), b.clone()],
            &ops,
            "20260101",
            &NullSink,
            false,
        )
        .unwrap();
        assert_eq!(ops.calls.lock()[0], format!("prepare tcon/{a}+tcon/{b}"));
        let c = task_of(&root, &card).unwrap();
        assert!(is_review_card(&c));
        assert_eq!(c.agent, "running");
        assert_eq!(parse_review_info(&c).tasks, vec![a.clone(), b]);
        // Tasks of an open card are not offered again.
        assert!(review_candidates(&tasks::load(&root), false).is_empty());
        assert!(start_review(&root, &[], &ops, "x", &NullSink, false).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn verified_cards_land_and_close_their_tasks() {
        let root = project();
        let a = finished_task(&root, "a");
        let ops = Fake::new();
        set_settings(&root, |s| s.review_target = "branch".into());
        let card =
            start_review(&root, std::slice::from_ref(&a), &ops, "1", &NullSink, false).unwrap();
        // Not verified yet.
        assert_eq!(land_review(&root, &card, &ops, &NullSink), Ok(false));
        let mut c = task_of(&root, &card).unwrap();
        c.labels.push(VERIFIED_LABEL.into());
        tasks::update(
            &root,
            &card,
            TaskPatch {
                labels: Some(c.labels),
                agent: Some("done".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(land_review(&root, &card, &ops, &NullSink), Ok(true));
        let t = task_of(&root, &a).unwrap();
        assert_eq!(t.status, "review");
        assert_eq!(pr_of(&t), "https://github.com/x/y/pull/1");
        let c = task_of(&root, &card).unwrap();
        assert_eq!((c.status.as_str(), c.agent.as_str()), ("review", "waiting"));
        // The pull request is open: it isn't landed twice.
        assert_eq!(land_review(&root, &card, &ops, &NullSink), Ok(false));

        // push-main closes the tasks and removes their worktrees.
        let root2 = project();
        set_settings(&root2, |s| s.review_target = "push-main".into());
        let a2 = finished_task(&root2, "a");
        let card2 = start_review(
            &root2,
            std::slice::from_ref(&a2),
            &ops,
            "2",
            &NullSink,
            false,
        )
        .unwrap();
        let mut l = task_of(&root2, &card2).unwrap().labels;
        l.push(VERIFIED_LABEL.into());
        tasks::update(
            &root2,
            &card2,
            TaskPatch {
                labels: Some(l),
                agent: Some("done".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(land_review(&root2, &card2, &ops, &NullSink), Ok(true));
        assert_eq!(task_of(&root2, &a2).unwrap().status, "done");
        assert_eq!(task_of(&root2, &card2).unwrap().status, "done");
        assert!(
            ops.calls
                .lock()
                .iter()
                .any(|c| c == &format!("rm /wt/{a2}"))
        );
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn auto_mode_waits_for_the_delay_then_starts_once() {
        let root = project();
        set_settings(&root, |s| s.review_mode = "auto".into());
        let a = finished_task(&root, "a");
        let ops = Fake::new();
        let d = ReviewDriver::default();
        assert_eq!(d.tick(&root, &ops, &NullSink, 1_000, "1").started, None);
        assert_eq!(
            d.tick(&root, &ops, &NullSink, 1_000 + AUTO_DELAY_MS - 1, "1")
                .started,
            None
        );
        // A second task arrives: the wait starts over so both share one integration.
        let b = finished_task(&root, "b");
        assert_eq!(d.tick(&root, &ops, &NullSink, 30_000, "1").started, None);
        let r = d.tick(&root, &ops, &NullSink, 30_000 + AUTO_DELAY_MS, "1");
        let card = r.started.expect("started");
        let mut got = parse_review_info(&task_of(&root, &card).unwrap()).tasks;
        got.sort();
        assert_eq!(got, vec![a, b]);
        // The open card blocks a second integration.
        assert_eq!(
            d.tick(&root, &ops, &NullSink, 99_000_000, "2").started,
            None
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_final_review_waits_for_work_in_progress() {
        let root = project();
        set_settings(&root, |s| s.review_mode = "auto".into());
        finished_task(&root, "a");
        let b = tasks::create(&root, "b", "", "in-progress").unwrap().id;
        let agent = |v: &str| {
            let patch = TaskPatch {
                agent: Some(v.into()),
                ..Default::default()
            };
            tasks::update(&root, &b, patch).unwrap();
        };
        let (ops, d) = (Fake::new(), ReviewDriver::default());
        for busy in ["queued", "running", "limited"] {
            agent(busy);
            assert_eq!(d.tick(&root, &ops, &NullSink, 0, "1").started, None);
            let late = d.tick(&root, &ops, &NullSink, 99_000, "1");
            assert_eq!(late.started, None, "{busy}");
        }
        // A blocked card doesn't hold it back.
        agent("blocked");
        d.tick(&root, &ops, &NullSink, 100_000, "1");
        let r = d.tick(&root, &ops, &NullSink, 100_000 + AUTO_DELAY_MS, "1");
        let card = r.started.expect("started");
        let state = tasks::load(&root);
        assert_eq!(state.columns["in-progress"][0], card);
        assert!(
            task_of(&root, &card)
                .unwrap()
                .title
                .starts_with("Final review: ")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_mode_skips_tasks_reviewed_to_the_limit_and_manual_mode_never_starts() {
        let root = project();
        let a = finished_task(&root, "a");
        for n in 0..3 {
            let c = tasks::create(&root, "old", &format!("Tasks: {a}"), "done").unwrap();
            tasks::update(
                &root,
                &c.id,
                TaskPatch {
                    labels: Some(vec![REVIEW_LABEL.into()]),
                    ..Default::default()
                },
            )
            .unwrap();
            let _ = n;
        }
        assert!(review_candidates(&tasks::load(&root), true).is_empty());
        assert_eq!(review_candidates(&tasks::load(&root), false).len(), 1);
        let ops = Fake::new();
        let d = ReviewDriver::default();
        assert_eq!(
            d.tick(&root, &ops, &NullSink, 0, "1"),
            ReviewReport::default()
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn waiting_cards_wake_when_their_fixes_are_back() {
        let root = project();
        let fix = finished_task(&root, "fix");
        let card = tasks::create(&root, "Review: x", "Tasks: T-9", "in-progress").unwrap();
        tasks::update(
            &root,
            &card.id,
            TaskPatch {
                labels: Some(vec![REVIEW_LABEL.into()]),
                agent: Some("waiting".into()),
                depends: Some(vec![fix.clone()]),
                ..Default::default()
            },
        )
        .unwrap();
        let ops = Fake::new();
        assert_eq!(wake_waiting(&root, &ops), vec![card.id.clone()]);
        tasks::update(
            &root,
            &fix,
            TaskPatch {
                status: Some("in-progress".into()),
                agent: Some("running".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(wake_waiting(&root, &ops).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_fix_queues_fix_tasks() {
        let root = project();
        set_settings(&root, |s| s.review_auto_fix = true);
        let f = tasks::create(&root, "fix", "", "todo").unwrap();
        tasks::update(
            &root,
            &f.id,
            TaskPatch {
                labels: Some(vec![FIX_LABEL.into()]),
                ..Default::default()
            },
        )
        .unwrap();
        let r = ReviewDriver::default().tick(&root, &Fake::new(), &NullSink, 0, "1");
        assert_eq!(r.fixes_queued, vec![f.id.clone()]);
        assert_eq!(task_of(&root, &f.id).unwrap().agent, "queued");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn conflicts_are_reported_in_the_prompt() {
        let t = Task {
            id: "T-1".into(),
            branch: "tcon/T-1".into(),
            ..Default::default()
        };
        let p = build_review_prompt(
            "T-9",
            "/r/",
            &ReviewInfo::default(),
            &[&t],
            &[("tcon/T-1".into(), "a\n b".into())],
            true,
            "push-main",
            3,
            "",
        );
        assert!(p.contains("NOT merged (conflict): tcon/T-1 (a b)."));
        assert!(p.contains("tCon starts fix tasks automatically. A task may fail review 3 times at most. Land via push to base"));
    }

    #[test]
    fn put_back_tasks_are_queued_until_the_round_limit() {
        let root = project();
        set_settings(&root, |s| {
            s.review_auto_fix = true;
            s.review_rounds = 2;
        });
        let send_back = |round: &str| {
            let t = tasks::create(&root, "again", "", "todo").unwrap();
            let p = std::path::Path::new(&root).join(format!(".tcon/tasks/{}.md", t.id));
            let text = fs::read_to_string(&p).unwrap().replacen(
                "\n---\n",
                &format!("\nreviewRound: {round}\nlabels: [review-fix]\n---\n"),
                1,
            );
            fs::write(&p, text).unwrap();
            t.id
        };
        let again = send_back("1");
        let capped = send_back("2");
        let rep = ReviewDriver::default().tick(&root, &Fake::new(), &NullSink, 0, "s");
        assert_eq!(rep.fixes_queued, vec![again]);
        assert_eq!(task_of(&root, &capped).unwrap().agent, "blocked");
    }

    #[test]
    fn a_review_run_works_without_auto_mode_and_ends_then_ships() {
        let root = project();
        set_settings(&root, |s| {
            s.review_run = true;
            s.review_target = "push-main".into();
            s.ship_after_review = true;
        });
        let task = finished_task(&root, "one");
        let ops = Fake::new();
        let driver = ReviewDriver::default();
        driver.tick(&root, &ops, &NullSink, 0, "a");
        let card = driver
            .tick(&root, &ops, &NullSink, AUTO_DELAY_MS, "a")
            .started
            .unwrap();
        tasks::update(
            &root,
            &card,
            TaskPatch {
                status: Some("review".into()),
                agent: Some("done".into()),
                labels: Some(vec![REVIEW_LABEL.into(), VERIFIED_LABEL.into()]),
                ..Default::default()
            },
        )
        .unwrap();
        let rep = driver.tick(&root, &ops, &NullSink, AUTO_DELAY_MS + 1, "b");
        assert_eq!(rep.landed, vec![card]);
        assert_eq!(task_of(&root, &task).unwrap().status, "done");
        let ship = rep.shipped.unwrap();
        assert!(
            task_of(&root, &ship)
                .unwrap()
                .labels
                .contains(&SHIP_LABEL.into())
        );
        let s = tasks::load(&root).board.settings;
        assert!(!s.ship_requested);
        // With the ship agent working there is nothing left to review: the run ends once it's done.
        tasks::update(
            &root,
            &ship,
            TaskPatch {
                status: Some("done".into()),
                agent: Some("done".into()),
                ..Default::default()
            },
        )
        .unwrap();
        driver.tick(&root, &ops, &NullSink, AUTO_DELAY_MS + 2, "c");
        assert!(!tasks::load(&root).board.settings.review_run);
        // Nothing was committed: its worktree is removed, and landing it asks for no new ship.
        assert_eq!(task_of(&root, &ship).unwrap().worktree, "");
    }

    #[test]
    fn ship_waits_for_every_card() {
        let root = project();
        set_settings(&root, |s| s.ship_requested = true);
        let task = finished_task(&root, "one");
        let ops = Fake::new();
        let driver = ReviewDriver::default();
        assert_eq!(driver.tick(&root, &ops, &NullSink, 0, "a").shipped, None);
        tasks::update(
            &root,
            &task,
            TaskPatch {
                status: Some("done".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            driver
                .tick(&root, &ops, &NullSink, 1, "b")
                .shipped
                .is_some()
        );
    }

    fn goal_run(root: &str, may_merge: bool) {
        set_settings(root, |s| {
            s.run_goal = "everything works".into();
            s.run_may_merge = may_merge;
            s.review_run = true;
            s.ship_requested = true;
            s.review_target = "push-main".into();
        });
    }

    fn patch(root: &str, id: &str, p: TaskPatch) {
        tasks::update(root, id, p).unwrap();
    }

    /// Review the one task and land it; returns the ship card.
    fn run_to_ship(root: &str, ops: &Fake, driver: &ReviewDriver) -> String {
        driver.tick(root, ops, &NullSink, 0, "a");
        let card = driver
            .tick(root, ops, &NullSink, AUTO_DELAY_MS, "a")
            .started
            .unwrap();
        patch(
            root,
            &card,
            TaskPatch {
                status: Some("review".into()),
                agent: Some("done".into()),
                labels: Some(vec![REVIEW_LABEL.into(), VERIFIED_LABEL.into()]),
                ..Default::default()
            },
        );
        let rep = driver.tick(root, ops, &NullSink, AUTO_DELAY_MS + 1, "b");
        rep.shipped.unwrap()
    }

    #[test]
    fn a_goal_run_keeps_landed_cards_until_the_goal_is_met() {
        let root = project();
        goal_run(&root, false);
        let task = finished_task(&root, "one");
        let ops = Fake::new();
        let driver = ReviewDriver::default();
        let ship = run_to_ship(&root, &ops, &driver);
        let t = task_of(&root, &task).unwrap();
        assert_eq!(t.status, "review");
        assert!(goal::is_landed(&t));
        let card = task_of(&root, &ship).unwrap();
        assert_eq!(goal::checks_of(&card), vec![task.as_str()]);
        assert!(card.description.contains("Goal: everything works"));
        assert_eq!(tasks::load(&root).board.settings.run_goal_card, ship);

        // Finished without confirming: nothing moves.
        patch(
            &root,
            &ship,
            TaskPatch {
                status: Some("done".into()),
                agent: Some("done".into()),
                ..Default::default()
            },
        );
        driver.tick(&root, &ops, &NullSink, AUTO_DELAY_MS + 2, "c");
        assert_eq!(task_of(&root, &task).unwrap().status, "review");
        assert!(tasks::load(&root).board.settings.review_run);

        patch(
            &root,
            &ship,
            TaskPatch {
                labels: Some(vec![
                    REVIEW_LABEL.into(),
                    SHIP_LABEL.into(),
                    goal::GOAL_MET_LABEL.into(),
                ]),
                ..Default::default()
            },
        );
        driver.tick(&root, &ops, &NullSink, AUTO_DELAY_MS + 3, "d");
        assert_eq!(task_of(&root, &task).unwrap().status, "done");
        let s = tasks::load(&root).board.settings;
        assert!(s.run_goal.is_empty() && s.run_goal_card.is_empty());
        assert!(!s.review_run && !s.ship_requested && !s.run_may_merge);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_goal_run_stops_after_its_rounds_of_fixes() {
        let root = project();
        goal_run(&root, false);
        set_settings(&root, |s| s.review_rounds = 1);
        finished_task(&root, "one");
        let ops = Fake::new();
        let driver = ReviewDriver::default();
        let ship = run_to_ship(&root, &ops, &driver);
        let fix = tasks::create(&root, "fix", "", "todo").unwrap().id;
        patch(
            &root,
            &fix,
            TaskPatch {
                labels: Some(vec![FIX_LABEL.into()]),
                ..Default::default()
            },
        );
        for n in 0..2 {
            patch(
                &root,
                &ship,
                TaskPatch {
                    agent: Some("waiting".into()),
                    depends: Some(vec![fix.clone()]),
                    log: Some(format!("Waiting for fixes: {n}")),
                    ..Default::default()
                },
            );
        }
        let rep = driver.tick(&root, &ops, &NullSink, AUTO_DELAY_MS + 2, "c");
        assert!(rep.fixes_queued.is_empty());
        assert_eq!(task_of(&root, &ship).unwrap().agent, "blocked");
        assert_eq!(task_of(&root, &fix).unwrap().agent, "blocked");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_open_pull_request_holds_the_ship_agent_unless_it_may_merge() {
        for may_merge in [false, true] {
            let root = project();
            goal_run(&root, may_merge);
            set_settings(&root, |s| s.review_target = "branch".into());
            let task = finished_task(&root, "one");
            let ops = Fake::new();
            let driver = ReviewDriver::default();
            driver.tick(&root, &ops, &NullSink, 0, "a");
            let card = driver
                .tick(&root, &ops, &NullSink, AUTO_DELAY_MS, "a")
                .started
                .unwrap();
            patch(
                &root,
                &card,
                TaskPatch {
                    status: Some("review".into()),
                    agent: Some("done".into()),
                    labels: Some(vec![REVIEW_LABEL.into(), VERIFIED_LABEL.into()]),
                    ..Default::default()
                },
            );
            let rep = driver.tick(&root, &ops, &NullSink, AUTO_DELAY_MS + 1, "b");
            assert_eq!(rep.shipped.is_some(), may_merge);
            assert_eq!(task_of(&root, &task).unwrap().status, "review");
            let _ = fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn agents_cannot_grant_a_goal_run_its_permissions() {
        let root = project();
        for k in goal::USER_ONLY_SETTINGS {
            let args = json!({ "root": root, "settings": { k: true } });
            let err = crate::tools::execute_file("board_settings_set", &args, "test");
            assert!(err.is_err(), "{k}");
        }
        let _ = fs::remove_dir_all(&root);
    }
}
