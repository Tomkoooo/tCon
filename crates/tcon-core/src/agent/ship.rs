//! What happens around the review agent: the round limit on tasks it sends back, the end of a
//! one-off review run, and the ship agent that checks everything together once every card landed.
//! Mirrors `src/tasks/ship.ts`.
use serde_json::json;

use super::prompt::{one_line, proto, trim_root};
use super::pump::EventSink;
use super::review::{
    FIX_LABEL, REVIEW_LABEL, ReviewOps, SHIP_LABEL, is_review_card, is_verified, open_review_card,
    parse_review_info,
};
use crate::tasks::{self, BoardState, Task, TaskPatch};

/// `reviewRound:` in a task file: how often the review agent sent it back.
pub fn review_round(t: &Task) -> u32 {
    t.extra
        .iter()
        .find(|(k, _)| k == "reviewRound")
        .and_then(|(_, v)| v.trim().trim_matches('"').parse().ok())
        .unwrap_or(0)
}

/// Queue the fix and put-back tasks. A task that failed review `reviewRounds` times is blocked
/// for the user instead.
pub fn queue_fixes(root: &str, state: &BoardState, me: &str) -> Vec<String> {
    let limit = state.board.settings.review_rounds;
    let mut queued = vec![];
    for t in state.tasks.iter().filter(|t| {
        t.labels.iter().any(|l| l == FIX_LABEL)
            && t.status == "todo"
            && (t.agent == "idle" || t.agent.is_empty())
    }) {
        let round = review_round(t);
        let capped = round >= limit;
        let patch = TaskPatch {
            agent: Some(if capped { "blocked" } else { "queued" }.into()),
            runner: Some(me.to_string()),
            log: Some(if capped {
                format!("Blocked — failed review {round} times; start it by hand to try again")
            } else {
                "Queued by the review agent's auto-fix".into()
            }),
            ..Default::default()
        };
        if tasks::update(root, &t.id, patch).is_ok() && !capped {
            queued.push(t.id.clone());
        }
    }
    queued
}

/// An agent is still working on something that may reach Review.
pub fn work_pending(state: &BoardState) -> bool {
    state.tasks.iter().any(|t| {
        !is_review_card(t)
            && t.status != "done"
            && matches!(
                t.agent.as_str(),
                "queued" | "running" | "interrupted" | "limited"
            )
    })
}

/// Every card reached its target: nothing in progress, in review or still being worked on.
pub fn ship_ready(state: &BoardState) -> bool {
    !open_review_card(state)
        && !work_pending(state)
        && !state
            .tasks
            .iter()
            .any(|t| !is_review_card(t) && matches!(t.status.as_str(), "in-progress" | "review"))
}

fn change_settings(root: &str, f: impl FnOnce(&mut tasks::BoardSettings) -> bool) {
    let mut s = tasks::load(root).board.settings;
    if f(&mut s) {
        let _ = tasks::save_settings(root, s);
    }
}

/// Called with no open review card and no candidates: the run is over unless work is on its way.
pub fn end_run_if_done(root: &str, state: &BoardState) {
    if state.board.settings.review_run && !work_pending(state) {
        change_settings(root, |s| {
            s.review_run = false;
            true
        });
    }
}

pub fn request_ship_after_review(root: &str) {
    change_settings(root, |s| {
        let ask = s.ship_after_review && !s.ship_requested;
        s.ship_requested |= ask;
        ask
    });
}

/// Port of `shipPrompt`.
pub fn build_ship_prompt(
    card_id: &str,
    root: &str,
    worktree: &str,
    branch: &str,
    base: &str,
    target: &str,
) -> String {
    let root = trim_root(root);
    one_line(&format!(
        r#"
    You are the tCon ship agent, card {card_id}. Use the tcon-tasks skill: read {proto} and follow it.
    Worktree {worktree} on {branch} (from {base}). Land via {via}; you never push.
    Card file (not in this worktree): {root}/.tcon/tasks/{card_id}.md.
  "#,
        proto = proto(root, "ship-agent.md"),
        via = if target == "push-main" {
            "push to base"
        } else {
            "pull request"
        },
    ))
}

/// Start the ship agent when it was requested and every card is through. Returns its card id.
pub fn start_ship_if_due(
    root: &str,
    ops: &dyn ReviewOps,
    stamp: &str,
    sink: &dyn EventSink,
) -> Option<String> {
    let state = tasks::load(root);
    let s = &state.board.settings;
    if !s.ship_requested || s.paused || !ship_ready(&state) {
        return None;
    }
    // One attempt per request: a failure shows on the card or in the request being gone.
    change_settings(root, |s| {
        s.ship_requested = false;
        true
    });
    let info = ops.prepare(root, &[], stamp).ok()?;
    let body = [
        "Ship agent card, created by tCon. Checks everything that landed, together, and follows it on GitHub."
            .to_string(),
        String::new(),
        format!("Integration branch: {}", info.branch),
        format!("Base: {}", info.base),
        format!("Worktree: {}", info.path),
    ]
    .join("\n");
    let title = format!("Ship: verify {}", info.base);
    let card = tasks::create(root, &title, &body, "in-progress").ok()?;
    tasks::update(
        root,
        &card.id,
        TaskPatch {
            labels: Some(vec![REVIEW_LABEL.into(), SHIP_LABEL.into()]),
            runner: Some(ops.machine()),
            worktree: Some(info.path.clone()),
            branch: Some(info.branch.clone()),
            priority: Some("high".into()),
            ..Default::default()
        },
    )
    .ok()?;
    let prompt = build_ship_prompt(
        &card.id,
        root,
        &info.path,
        &info.branch,
        &info.base,
        &s.review_target,
    );
    if let Err(e) = ops.start_custom(root, &card.id, &info.path, &prompt, "Ship agent started") {
        let _ = tasks::update(
            root,
            &card.id,
            TaskPatch {
                agent: Some("failed".into()),
                log: Some(format!("Couldn't start the ship agent: {e}")),
                ..Default::default()
            },
        );
        return None;
    }
    sink.emit(
        "review.started",
        json!({ "root": root, "id": card.id, "tasks": [] }),
    );
    Some(card.id)
}

/// A ship agent that had nothing to commit finishes without landing: remove its worktree.
pub fn clean_shipped(root: &str, ops: &dyn ReviewOps) {
    for card in &tasks::load(root).tasks {
        if card.labels.iter().any(|l| l == SHIP_LABEL)
            && card.status == "done"
            && !is_verified(card)
            && !card.worktree.is_empty()
        {
            let info = parse_review_info(card);
            if ops
                .remove_worktree(root, &info.worktree, &info.branch)
                .is_ok()
            {
                let _ = tasks::update(
                    root,
                    &card.id,
                    TaskPatch {
                        worktree: Some(String::new()),
                        ..Default::default()
                    },
                );
            }
        }
    }
}
