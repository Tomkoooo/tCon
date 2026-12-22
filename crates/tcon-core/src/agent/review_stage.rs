//! Where the review process stands, in words: per card and for the board. Mirrors `reviewStage` and
//! `reviewSummary` in `src/tasks/reviewSelect.ts`; the `review_status` tool serves it to agents.
use super::goal::{is_goal_run, is_landed};
use super::review::{
    holding_card, is_review_card, is_verified, is_work_branch, parse_review_info, pr_of,
    review_candidates, review_history, review_waits_for,
};
use crate::tasks::{BoardState, Task};

fn pr_name(url: &str) -> String {
    let n: String = url
        .split_once("/pull/")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect())
        .unwrap_or_default();
    if n.is_empty() {
        "the pull request".into()
    } else {
        format!("PR #{n}")
    }
}

fn list(ids: &[String]) -> String {
    match ids {
        [] => String::new(),
        [one] => one.clone(),
        [a, b, c, rest @ ..] if !rest.is_empty() => {
            format!("{a}, {b}, {c} and {} more", rest.len())
        }
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

fn final_when(waits: &[String]) -> String {
    match waits.len() {
        0 => "Final review starts shortly".into(),
        n => format!(
            "Final review starts when {} {}",
            list(waits),
            if n == 1 { "finishes" } else { "finish" }
        ),
    }
}

fn card_stage(card: &Task) -> String {
    let pr = pr_of(card);
    if !pr.is_empty() {
        return format!("Waiting for {} to merge", pr_name(&pr));
    }
    match card.agent.as_str() {
        "failed" => "Failed: move it to Done so its tasks can be reviewed again".into(),
        "blocked" => "Needs your answer".into(),
        "waiting" => format!("Waiting for fixes ({})", list(&card.depends)),
        "interrupted" => "Interrupted: resume it to continue".into(),
        "limited" => "Paused by a usage limit".into(),
        "done" if is_verified(card) => "Verified, landing".into(),
        _ => {
            let ids = parse_review_info(card).tasks;
            if ids.is_empty() {
                "Reviewing".into()
            } else {
                format!("Reviewing {}", list(&ids))
            }
        }
    }
}

/// One line for a card; "" when there is nothing to say.
pub fn review_stage(state: &BoardState, t: &Task) -> String {
    if t.status == "done" {
        return String::new();
    }
    if is_review_card(t) {
        return card_stage(t);
    }
    if t.status != "review" {
        return String::new();
    }
    let mine = state.tasks.iter().find(|c| {
        is_review_card(c)
            && c.status != "done"
            && (parse_review_info(c).tasks.contains(&t.id) || c.depends.contains(&t.id))
    });
    if let Some(c) = mine {
        let pr = pr_of(c);
        if !pr.is_empty() {
            return format!("In {} ({}), waiting for merge", pr_name(&pr), c.id);
        }
        return if matches!(c.agent.as_str(), "running" | "queued") && !is_verified(c) {
            format!("In review by {}", c.id)
        } else {
            format!("{}: {}", c.id, card_stage(c))
        };
    }
    if is_landed(t) {
        return if is_goal_run(&state.board.settings) {
            "Landed: the ship agent still checks the goal".into()
        } else {
            "Landed: move it to Done once you have checked it".into()
        };
    }
    let pr = pr_of(t);
    if !pr.is_empty() {
        return format!("In {}, waiting for merge", pr_name(&pr));
    }
    if t.agent != "done" {
        return String::new();
    }
    if !is_work_branch(&t.branch) {
        return "No tcon/ branch: the review agent doesn't pick it up".into();
    }
    let key = super::plans::task_stream_key(t);
    if !key.is_empty() {
        let unfinished: Vec<String> = state
            .tasks
            .iter()
            .filter(|x| {
                super::plans::task_stream_key(x) == key
                    && x.status != "done"
                    && !(x.status == "review" && x.agent == "done")
            })
            .map(|x| x.id.clone())
            .collect();
        if !unfinished.is_empty() {
            return format!("Waits for {} of its stream to finish", list(&unfinished));
        }
    }
    let s = &state.board.settings;
    if let Some(h) = review_history(state).get(&t.id) {
        if h.verified {
            return "Already verified by a review: use Integrate to review it again".into();
        }
        if h.cards >= s.review_rounds as usize {
            return format!(
                "Review limit reached ({}×): use Integrate to try again",
                h.cards
            );
        }
    }
    if s.review_mode != "auto" && !s.review_run {
        return if s.review_mode == "off" {
            "Review agent is off".into()
        } else {
            "Not reviewed automatically: Integrate it or Start review".into()
        };
    }
    if s.paused {
        return "Review is paused with the board".into();
    }
    if let Some(other) = holding_card(state) {
        return format!("Held until {} closes ({})", other.id, card_stage(other));
    }
    final_when(&review_waits_for(state))
}

/// One line for the whole board.
pub fn review_summary(state: &BoardState) -> String {
    let s = &state.board.settings;
    let due = !review_candidates(state, true).is_empty();
    let auto = s.review_mode == "auto" || s.review_run;
    if let Some(open) = holding_card(state) {
        let held = if auto && due {
            ". The next review waits for it"
        } else {
            ""
        };
        return format!("{}: {}{held}", open.id, card_stage(open));
    }
    if !auto || !due {
        return String::new();
    }
    if s.paused {
        return "Review is paused with the board".into();
    }
    let out: Vec<String> = state
        .tasks
        .iter()
        .filter(|t| {
            !is_review_card(t)
                && t.status != "done"
                && matches!(t.agent.as_str(), "blocked" | "failed")
        })
        .map(|t| format!("{} ({})", t.id, t.agent))
        .collect();
    let left = if out.is_empty() {
        String::new()
    } else {
        format!(". Left out: {}", list(&out))
    };
    format!("{}{left}", final_when(&review_waits_for(state)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::review::REVIEW_LABEL;
    use crate::tasks::{Board, BoardSettings};

    fn task(id: &str) -> Task {
        Task {
            id: id.into(),
            status: "review".into(),
            agent: "done".into(),
            branch: format!("tcon/{id}"),
            ..Default::default()
        }
    }

    fn board(tasks: Vec<Task>) -> BoardState {
        BoardState {
            board: Board {
                settings: BoardSettings {
                    review_mode: "auto".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            tasks,
            columns: Default::default(),
            initialized: true,
            errors: vec![],
        }
    }

    #[test]
    fn the_wait_and_the_holding_card_are_named() {
        let busy = Task {
            status: "in-progress".into(),
            agent: "running".into(),
            ..task("T-2")
        };
        let b = board(vec![task("T-1"), busy]);
        let waits = "Final review starts when T-2 finishes";
        assert_eq!(review_stage(&b, &b.tasks[0]), waits);
        assert_eq!(review_summary(&b), waits);

        let card = Task {
            labels: vec![REVIEW_LABEL.into()],
            agent: "waiting".into(),
            description: "Tasks: T-1".into(),
            extra: vec![("pr".into(), "https://github.com/x/y/pull/7".into())],
            ..task("T-9")
        };
        let b = board(vec![task("T-1"), task("T-3"), card]);
        assert_eq!(
            review_stage(&b, &b.tasks[0]),
            "In PR #7 (T-9), waiting for merge"
        );
        assert_eq!(
            review_stage(&b, &b.tasks[1]),
            "Held until T-9 closes (Waiting for PR #7 to merge)"
        );
        assert_eq!(review_stage(&b, &b.tasks[2]), "Waiting for PR #7 to merge");
        assert_eq!(
            review_summary(&b),
            "T-9: Waiting for PR #7 to merge. The next review waits for it"
        );
    }

    #[test]
    fn a_goal_run_neither_reviews_landed_cards_again_nor_waits_for_its_pull_requests() {
        let landed = Task {
            extra: vec![("landed".into(), "T-8".into())],
            ..task("T-1")
        };
        let card = Task {
            labels: vec![REVIEW_LABEL.into()],
            description: "Tasks: T-2".into(),
            extra: vec![("pr".into(), "https://github.com/x/y/pull/7".into())],
            ..task("T-9")
        };
        let mut b = board(vec![landed, task("T-3"), card]);
        b.board.settings.run_goal = "ship it".into();
        b.board.settings.run_may_merge = true;
        let due: Vec<&str> = review_candidates(&b, false)
            .iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(due, ["T-3"]);
        assert_eq!(
            review_stage(&b, &b.tasks[0]),
            "Landed: the ship agent still checks the goal"
        );
        assert_eq!(review_stage(&b, &b.tasks[1]), "Final review starts shortly");
        assert_eq!(review_summary(&b), "Final review starts shortly");
    }
}
