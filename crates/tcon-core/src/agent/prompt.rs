//! The prompts tCon starts Claude agents with. Port of `src/tasks/prompts.ts` (work, plan and resume): the text must stay
//! identical, and both are checked against `prompt_fixture.json` (here and in
//! `tests/agentPrompt.test.ts`). Change both together and regenerate the fixture.
use super::plans::StreamRef;
use crate::tasks::{Task, role_agent};

/// Added to the work and resume prompts of a scheduled card.
pub const SCHEDULED_NOTE: &str = "This is a scheduled run: it only works inside a time window, so you may be stopped when it closes and continued later. Commit in small steps and keep the Progress log current.";

/// The git worktree a work agent runs in (`isolation: worktree`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: String,
    pub base: String,
}

/// Collapse all whitespace runs to one space and trim (JS `s.replace(/\s+/g, " ").trim()`).
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn trim_root(p: &str) -> &str {
    if p.len() > 1 {
        p.trim_end_matches('/')
    } else {
        p
    }
}

pub(crate) fn proto(root: &str, file: &str) -> String {
    format!("{}/.tcon/protocol/{file}", trim_root(root))
}

/// Prompt for an agent that works a task (`claude --session-id … '<prompt>'`).
pub fn build_prompt(task: &Task, root: &str, wt: Option<&WorktreeInfo>) -> String {
    let root = trim_root(root);
    let id = &task.id;
    let where_ = match wt {
        Some(wt) => format!(
            "You are in a separate git worktree at {} on branch {} (from {}); commit there, don't merge or push, and delete your test builds (target/, dist/, .next/) when the checks have run. The task file is NOT in this worktree: edit it at {root}/.tcon/tasks/{id}.md.",
            wt.path, wt.branch, wt.base
        ),
        None => format!("The task file is {root}/.tcon/tasks/{id}.md."),
    };
    one_line(&format!(
        r#"
    Work on tCon task {id} ("{title}") with the tcon-tasks skill: read {work} and follow it. {where_}
    Commit message prefix: "{id}:". If you need a decision from me, set agent: blocked and ask me here. {role} {note}
  "#,
        role = role_agent(task.role()).map_or_else(String::new, |agent| format!(
            "This card's role is {}: use the {agent} subagent for that part of the work (I authorize spawning it); if it isn't available, do it yourself.",
            task.role()
        )),
        note = if task.schedule().is_empty() {
            ""
        } else {
            SCHEDULED_NOTE
        },
        title = one_line(&task.title),
        work = proto(root, "work.md"),
    ))
}

/// Prompt for one agent session that works a whole plan stream: its open tasks in order, one
/// branch. Port of `buildStreamPrompt` in `src/tasks/agent.ts` (`from` = the unmerged branches
/// the worktree was started from).
pub fn build_stream_prompt(
    stream: &StreamRef,
    tasks: &[&Task],
    root: &str,
    wt: &WorktreeInfo,
    from: &[String],
) -> String {
    let root = trim_root(root);
    let list = tasks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let role = role_agent(t.role()).map_or_else(String::new, |agent| {
                format!(", role {}: subagent {agent}", t.role())
            });
            format!(
                "{}. {} (\"{}\", file {root}/.tcon/tasks/{}.md{role})",
                i + 1,
                t.id,
                one_line(&t.title),
                t.id
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    let first = tasks.first().map(|t| t.id.as_str()).unwrap_or("");
    let roles = if tasks.iter().any(|t| role_agent(t.role()).is_some()) {
        "Use the subagent named next to a task for that part of its work (I authorize spawning it); if it isn't available, do it yourself."
    } else {
        ""
    };
    let from = if from.is_empty() {
        String::new()
    } else {
        format!(" + {}", from.join(", "))
    };
    one_line(&format!(
        r#"
    Work on tCon stream {key} ("{title}") of plan {plan}, phase {phase}. Your tasks, in this order: {list}.
    You are in a separate git worktree at {path} on branch {branch} (made from {base}{from}); all tasks of the stream go on this one branch: make and commit your changes there, and don't merge or push.
    The task files are NOT in this worktree: edit them at their absolute paths, and read the protocol at {root}/.tcon/PROTOCOL.md.
    Follow the tCon task protocol (.tcon/PROTOCOL.md, the same as the tcon-tasks skill) for each task in turn: claim it, read it, inspect the code, write the plan under ## Plan, implement, verify (tests/typecheck/build)
    and record the results under ## Verification, commit with a message starting with the task id ("{first}: …"), then set status: review and agent: done and log "Done — ready for review".
    One commit series per task, so the history shows which commit belongs to which task. As soon as a task is committed, carry on with the next one in this same session (claim it: status: in-progress, agent: running, branch: {branch});
    don't wait for me between tasks, and don't touch the cards of other streams. When the last task is done, stop.
    If you need a decision from me, set agent: blocked on the current task, log the question, and ask me here. {roles}
  "#,
        key = stream.key,
        title = one_line(&stream.title),
        plan = stream.plan,
        phase = stream.phase,
        path = wt.path,
        branch = wt.branch,
        base = wt.base,
    ))
}

/// Triage prompt for one or more tasks: plan only, no code changes, no commits.
pub fn build_plan_prompt(tasks: &[Task], root: &str) -> String {
    let root = trim_root(root);
    let list = tasks
        .iter()
        .map(|t| format!("{} (\"{}\")", t.id, one_line(&t.title)))
        .collect::<Vec<_>>()
        .join(", ");
    let batch = if tasks.len() > 1 {
        " Several agents will work these at once: plan them as one batch."
    } else {
        ""
    };
    one_line(&format!(
        r#"
    Triage and plan (no code changes, no commits) these tCon tasks in {root}: {list}; task files are {root}/.tcon/tasks/<id>.md.
    Use the tcon-tasks skill: read {triage} and follow it.{batch}
  "#,
        triage = proto(root, "triage.md"),
    ))
}

/// Prompt for `claude --resume <session>`: carry on with a task after an interruption.
pub fn build_resume_prompt(id: &str, root: &str) -> String {
    one_line(&format!(
        "Continue tCon task {id}: check its ## Progress log in {}/.tcon/tasks/{id}.md and the git state, then carry on with the protocol you were following.",
        trim_root(root)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{goal, ship::build_ship_prompt};
    use crate::tasks::BoardSettings;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct FTask {
        id: String,
        title: String,
        #[serde(default)]
        schedule: String,
        #[serde(default)]
        role: String,
    }
    #[derive(Deserialize)]
    struct Wt {
        path: String,
        branch: String,
        base: String,
    }
    #[derive(Deserialize)]
    struct Case {
        name: String,
        kind: String,
        tasks: Vec<FTask>,
        root: String,
        wt: Option<Wt>,
        goal: Option<FGoal>,
        expected: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct FGoal {
        goal: String,
        may_merge: bool,
        may_deploy: bool,
        checks: Vec<String>,
        rounds: u32,
    }

    #[test]
    fn stream_prompt_lists_tasks_and_the_branch() {
        let sref = StreamRef {
            plan: "p1".into(),
            phase: 2,
            stream: "a".into(),
            title: "Core  bits".into(),
            key: "p1-a".into(),
            branch: "tcon/p1-a".into(),
            tasks: vec![],
            files: vec![],
            base: String::new(),
        };
        let t = Task {
            id: "T-1".into(),
            title: "One".into(),
            ..Default::default()
        };
        let wt = WorktreeInfo {
            path: "/w/p1-a".into(),
            branch: "tcon/p1-a".into(),
            base: "main".into(),
        };
        let p = build_stream_prompt(&sref, &[&t], "/r/", &wt, &["tcon/T-0".into()]);
        assert!(p.starts_with("Work on tCon stream p1-a (\"Core bits\") of plan p1, phase 2. Your tasks, in this order: 1. T-1 (\"One\", file /r/.tcon/tasks/T-1.md)."));
        assert!(p.contains("(made from main + tcon/T-0)"));
        assert!(p.contains("(\"T-1: …\")"));
        assert!(!p.contains("  "));
        assert!(!p.contains("subagent"));
        let t = Task {
            extra: vec![("role".into(), "docs".into())],
            ..t
        };
        let p = build_stream_prompt(&sref, &[&t], "/r/", &wt, &[]);
        assert!(p.contains("T-1.md, role docs: subagent tcon-ecc-doc-updater)"));
        assert!(p.ends_with("if it isn't available, do it yourself."));
    }

    #[test]
    fn prompts_match_the_typescript_fixture() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("prompt_fixture.json")).unwrap();
        assert!(cases.len() >= 5);
        for c in cases {
            let tasks: Vec<Task> = c
                .tasks
                .iter()
                .map(|t| Task {
                    id: t.id.clone(),
                    title: t.title.clone(),
                    extra: vec![
                        ("schedule".into(), t.schedule.clone()),
                        ("role".into(), t.role.clone()),
                    ],
                    ..Default::default()
                })
                .collect();
            let wt = c.wt.map(|w| WorktreeInfo {
                path: w.path,
                branch: w.branch,
                base: w.base,
            });
            let got = match c.kind.as_str() {
                "work" => build_prompt(&tasks[0], &c.root, wt.as_ref()),
                "plan" => build_plan_prompt(&tasks, &c.root),
                "resume" => build_resume_prompt(&tasks[0].id, &c.root),
                "ship" => {
                    let clause = c.goal.as_ref().map(|g| {
                        let s = BoardSettings {
                            run_goal: g.goal.clone(),
                            run_may_merge: g.may_merge,
                            run_may_deploy: g.may_deploy,
                            review_rounds: g.rounds,
                            ..Default::default()
                        };
                        goal::ship_clause(&s, &g.checks)
                    });
                    build_ship_prompt(
                        "T-20",
                        &c.root,
                        "/wt/ship",
                        "tcon/integration-1",
                        "main",
                        "push-main",
                        clause.as_deref().unwrap_or(""),
                        c.goal.is_some_and(|g| g.may_merge),
                    )
                }
                k => panic!("unknown kind {k}"),
            };
            assert_eq!(got, c.expected, "fixture case {}", c.name);
        }
    }
}
