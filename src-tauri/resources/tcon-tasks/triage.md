# Triage (plan only)

When you're asked to plan or triage tasks (not to implement them), for each task:

1. Set `agent: planning` while you work on it. Don't change `status` yet.
2. Read the task and inspect the relevant code. Don't edit any code and don't commit.
3. Write `## Plan`: numbered steps, the files to touch, and how to verify. End the plan with these lines (they drive tCon's run queue):
   - `Files: src/a.ts, src-tauri/src/b.rs` (the files you expect to change)
   - `Parallel-safe: yes` or `Parallel-safe: no — <reason>` (can it run next to other agents?)
   - `Depends: T-3, T-5` (only if it needs other tasks done first; also set `depends: [T-3, T-5]` in the frontmatter)
   - `Phase: 2` (when several tasks are planned together: 1 = needs nothing from the others, 2 = builds on phase 1, …)
   - `Conflicts-with: T-4, T-7` (tasks that change the same component or file; tCon never runs them at the same time)
   When you plan several tasks at once, expect several agents working side by side: split the work into phases, split tasks so they rarely touch the same file, and choose the branching per task: independent tasks branch from the base branch, a dependent task from the branch of the task it depends on (tCon does this itself: a task's `Depends:` ids must be card ids, and when those tasks' `tcon/T-n` branches aren't merged yet, the new worktree starts from them so their code is there; merge dependencies first), tasks in the same component one after the other. Also write the overview (phase, task, depends, conflicts, branch base, what runs in parallel) to `.tcon/plans/<date-time>.md`.
4. Set `priority` and `labels` if they are empty.
5. Set `status: todo`, `agent: idle`, and log `Triaged — plan written`.

If a task is too unclear to plan, leave it in `inbox`, set `agent: idle`, and log `Triage — needs info: <question>`.

## Several tasks at once

These tasks will be worked by several agents at the same time, so plan them as one batch.
Group them into phases: Phase 1 = tasks that need nothing from the others, Phase 2 = tasks that build on phase 1, and so on.
End every plan with a `Phase: N` line (plus `Depends: T-x` for the earlier-phase tasks it needs) and a `Conflicts-with: T-x, T-y` line
naming tasks that change the same component or file, even if their Files lines differ (leave it out if there are none): tCon never runs those together.
Prefer splitting work so two agents rarely touch the same file. Write one line per task about branching under its `## Plan` too.
Also write the batch overview to `.tcon/plans/<yyyy-mm-dd-hhmm>.md`: a table of phase, task, depends, conflicts and branch base, and mark which tasks can run in parallel.

For a single task, keep the `Files:` line exact: other agents may work next to this one.
Finish with a short summary of the plans and any dependencies between the tasks.
