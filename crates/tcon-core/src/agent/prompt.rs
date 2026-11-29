//! The prompts tCon starts Claude agents with. Port of `src/tasks/prompts.ts` (work, plan and resume): the text must stay
//! identical, and both are checked against `prompt_fixture.json` (here and in
//! `tests/agentPrompt.test.ts`). Change both together and regenerate the fixture.
use crate::tasks::Task;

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

fn trim_root(p: &str) -> &str {
    if p.len() > 1 {
        p.trim_end_matches('/')
    } else {
        p
    }
}

fn proto(root: &str, file: &str) -> String {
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
    Commit message prefix: "{id}:". If you need a decision from me, set agent: blocked and ask me here.
  "#,
        title = one_line(&task.title),
        work = proto(root, "work.md"),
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
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct FTask {
        id: String,
        title: String,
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
        expected: String,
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
                k => panic!("unknown kind {k}"),
            };
            assert_eq!(got, c.expected, "fixture case {}", c.name);
        }
    }
}
