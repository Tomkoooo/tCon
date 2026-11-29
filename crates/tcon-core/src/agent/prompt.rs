//! The prompts tCon starts Claude agents with. Port of `src/tasks/prompts.ts`: the text must stay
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

/// Prompt for an agent that works a task (`claude --session-id … '<prompt>'`).
pub fn build_prompt(task: &Task, root: &str, wt: Option<&WorktreeInfo>) -> String {
    let id = &task.id;
    let where_ = match wt {
        Some(wt) => format!(
            "You are in a separate git worktree at {} on branch {} (made from {}); make and commit your changes there, and don't merge or push.
       The task file is NOT in this worktree: edit it at its absolute path {root}/.tcon/tasks/{id}.md, and read the protocol at {root}/.tcon/PROTOCOL.md.",
            wt.path, wt.branch, wt.base
        ),
        None => format!("The task file is .tcon/tasks/{id}.md in {root}."),
    };
    one_line(&format!(
        r#"
    Work on tCon task {id} ("{title}"). {where_}
    Follow the tCon task protocol in .tcon/PROTOCOL.md (the same protocol as the tcon-tasks skill):
    claim the task, read it and inspect the relevant code, write a plan under ## Plan, implement it,
    verify with the project's tests/typecheck/build and record the results under ## Verification,
    then commit with a message starting with "{id}:".
    Keep the task file's frontmatter (status, agent, updated, branch, commits) and its ## Progress log
    updated at every stage, and finish with status: review and agent: done.
    If you need a decision from me, set agent: blocked, log the question, and ask me here.
  "#,
        title = one_line(&task.title)
    ))
}

/// Extra triage instructions when several tasks are planned together.
const MULTI_AGENT_PLAN: &str = r#"These tasks will be worked by several agents at the same time, so plan them as one batch.
    Group them into phases: Phase 1 = tasks that need nothing from the others, Phase 2 = tasks that build on phase 1, and so on.
    End every plan with a "Phase: N" line (plus "Depends: T-x" for the earlier-phase tasks it needs) and a
    "Conflicts-with: T-x, T-y" line naming tasks that change the same component or file, even if their Files lines differ
    (leave it out if there are none): tCon never runs those together. Prefer splitting work so two agents rarely touch the same file.
    Branching strategy to follow: independent tasks branch from the base branch, a dependent task branches from the branch of
    the task it depends on, and tasks in the same component run one after the other. Write one line per task about this under its ## Plan too.
    Also write the batch overview to .tcon/plans/<yyyy-mm-dd-hhmm>.md: a table of phase, task, depends, conflicts and branch base,
    and mark which tasks can run in parallel."#;

/// Triage prompt for one or more tasks: plan only, no code changes, no commits.
pub fn build_plan_prompt(tasks: &[Task], root: &str) -> String {
    let list = tasks.iter().map(|t| format!("{} (\"{}\")", t.id, one_line(&t.title))).collect::<Vec<_>>().join(", ");
    let files = tasks.iter().map(|t| format!(".tcon/tasks/{}.md", t.id)).collect::<Vec<_>>().join(", ");
    let extra = if tasks.len() > 1 {
        MULTI_AGENT_PLAN
    } else {
        "Other agents may work next to this one: keep the Files line exact so tCon can keep it apart from them."
    };
    one_line(&format!(
        r#"
    Triage and plan these tCon tasks in {root}: {list}. Task files: {files}.
    Follow the "Triage (plan only)" section of the tCon task protocol in .tcon/PROTOCOL.md.
    Do not change any code and do not commit. For each task: read it and inspect the relevant code,
    write a concrete ## Plan (numbered steps, files to touch, how to verify) ending with a
    "Files: …" line, a "Parallel-safe: yes|no — reason" line and, if it needs other tasks first,
    a "Depends: T-x" line (and depends: [T-x] in the frontmatter). Set priority and labels if empty,
    then set status: todo and agent: idle and log "Triaged — plan written".
    If a task is too unclear to plan, leave it in inbox with agent: idle and log the question.
    {extra}
    Finish with a short summary of the plans and any dependencies between the tasks.
  "#
    ))
}

/// Prompt for `claude --resume <session>`: carry on with a task after an interruption.
pub fn build_resume_prompt(id: &str, root: &str) -> String {
    one_line(&format!(
        "Continue tCon task {id} where you left off: check the ## Progress log in
    {root}/.tcon/tasks/{id}.md and the git state, then carry on with the protocol."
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
            let tasks: Vec<Task> = c.tasks.iter().map(|t| Task { id: t.id.clone(), title: t.title.clone(), ..Default::default() }).collect();
            let wt = c.wt.map(|w| WorktreeInfo { path: w.path, branch: w.branch, base: w.base });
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
