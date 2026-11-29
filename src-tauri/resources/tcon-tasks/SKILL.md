---
name: tcon-tasks
description: Work the per-project task board kept in .tcon/tasks/*.md (the tCon kanban). Use when the user asks to list, pick, plan, implement or update a "task", "todo", "card" or "ticket" (ids like T-12), when a prompt references .tcon/tasks/, or when a repo has a .tcon/ folder and the user asks what to work on next.
---

# tCon task protocol

Projects opened in tCon keep a kanban board as plain files in the project root:

- `.tcon/tasks/<ID>.md`: one task per file (ids look like `T-12`).
- `.tcon/board.json`: column order and board settings. Don't edit it by hand. A task's column comes from its `status`.
- `.tcon/PROTOCOL.md`: a copy of this protocol.

The tCon app watches these files and updates its board live, so every edit you make is visible to the user right away.

## Task file format

```markdown
---
id: T-12
title: Fix login redirect loop
status: todo            # inbox | todo | in-progress | review | done
priority: high          # none | low | medium | high | urgent
labels: [bug, auth]
created: 2026-11-27T10:00:00Z
updated: 2026-11-27T10:00:00Z
agent: idle             # idle | queued | planning | running | blocked | interrupted | limited | done | failed
branch:
commits: []
pane:                   # tCon terminal pane id (managed by tCon, leave as is)
plan:                   # set by tCon when a plan is approved: plan id, phase, stream (leave as is)
phase:
stream:
---

Free-form description / meeting notes from the user.

## Plan

## Progress log
- 2026-11-27 10:00 — Created

## Verification
```

Rules for editing:

- Keep the frontmatter valid: one `key: value` per line, lists as `[a, b]`, quote values that contain `:` or `#`. Keep keys you don't know about.
- Always set `updated:` to the current UTC time (ISO 8601) when you change a task.
- Never rewrite or shorten the user's description. Append to the agent sections instead.
- Progress log lines are `- YYYY-MM-DD HH:MM — message` (local time), newest last.
- Edit the file in place with your normal file tools. Don't delete or rename task files unless the user asks.

## Finding work

1. List `.tcon/tasks/*.md` and read their frontmatter.
2. Open tasks are those with `status` other than `done`. `todo` tasks are ready to work on, `inbox` tasks are untriaged notes (ask before working on them).
3. Prefer higher `priority`, then the oldest `created`. Skip tasks whose `agent` is `running`, `planning`, `queued`, `interrupted` or `limited` (another session owns them; tCon resumes interrupted and limited agents itself).
4. When the user asks what to do next, show a short list (id, title, status, priority) and ask which one to take.

## Working a task

Do these stages in order. Update the task file at every stage so the board shows where you are.

1. **Claim.** Set `status: in-progress`, `agent: running`, add a log line `Started`. Record the current git branch in `branch:`.
   If tCon started you in a separate git worktree (the prompt says so), the task file isn't in that worktree: edit it at the absolute path you were given, commit in the worktree, and don't merge or push.
2. **Understand.** Read the task and its description carefully, then inspect the relevant code. If the request is ambiguous or you need a decision, go to "Blocked" below instead of guessing.
3. **Plan.** Write a short, concrete plan (numbered steps, files to touch, how you'll verify) under `## Plan`. Log `Plan written`. If `## Plan` already holds a triage plan (see below), follow it and only add to it; don't rewrite it.
4. **Implement.** Make the changes. Log notable milestones (one line each, not a diary).
5. **Verify.** Run the project's checks: the test suite, typecheck, linter and build as applicable (look at package.json scripts, Cargo.toml, Makefile, CI config). Write what you ran and the results under `## Verification`. Fix failures before going on. If something can't be verified automatically, say so there.
6. **Commit.** Stage only the files you changed for this task and commit with a message that starts with the task id, e.g. `T-12: Fix login redirect loop`. Don't push unless the task or the user asks. Append the short commit hash to `commits:`.
7. **Hand off.** Set `status: review`, `agent: done`, log `Done — ready for review` with a one-line summary. Leave `done` to the user unless they told you to close it.

## Triage (plan only)

When you're asked to plan or triage tasks (not to implement them), for each task:

1. Set `agent: planning` while you work on it. Don't change `status` yet.
2. Read the task and inspect the relevant code. Don't edit any code and don't commit.
3. Write `## Plan`: numbered steps, the files to touch, and how to verify. End the plan with these lines (they drive tCon's run queue):
   - `Files: src/a.ts, src-tauri/src/b.rs` (the files you expect to change)
   - `Parallel-safe: yes` or `Parallel-safe: no — <reason>` (can it run next to other agents?)
   - `Depends: T-3, T-5` (only if it needs other tasks done first; also set `depends: [T-3, T-5]` in the frontmatter)
   - `Phase: 2` (when several tasks are planned together: 1 = needs nothing from the others, 2 = builds on phase 1, …)
   - `Conflicts-with: T-4, T-7` (tasks that change the same component or file; tCon never runs them at the same time)
   When tCon's prompt asks for a plan file (several tasks planned together), write `.tcon/plans/<plan id>.json` as described in "Plans, streams and the merge order" instead of the `Phase:`, `Conflicts-with:` and `Parallel-safe:` lines; the rest of this list still applies to single tasks.
   When you plan several tasks at once without a plan file, expect several agents working side by side: split the work into phases, split tasks so they rarely touch the same file, and choose the branching per task: independent tasks branch from the base branch, a dependent task from the branch of the task it depends on (tCon does this itself: a task's `Depends:` ids must be card ids, and when those tasks' `tcon/T-n` branches aren't merged yet, the new worktree starts from them so their code is there; merge dependencies first), tasks in the same component one after the other. Also write the overview (phase, task, depends, conflicts, branch base, what runs in parallel) to `.tcon/plans/<date-time>.md`.
4. Set `priority` and `labels` if they are empty.
5. Set `status: todo`, `agent: idle`, and log `Triaged — plan written`.

If a task is too unclear to plan, leave it in `inbox`, set `agent: idle`, and log `Triage — needs info: <question>`.

### Blocked

If you need input from the user (unclear requirement, risky/destructive change, missing credentials, failing checks you can't fix):

- Set `agent: blocked` and keep `status: in-progress`.
- Log `Blocked — <your question>` and also add the question under `## Plan`.
- Ask the question in the conversation and wait. When you get an answer, set `agent: running`, log it, and continue.

### Failure

If you have to give up, set `agent: failed`, log why, and leave the working tree in a clean, explainable state (don't leave half-applied changes uncommitted without saying so in the log).

## Plans, streams and the merge order

When several tasks are planned together, tCon uses a **plan**: `.tcon/plans/<plan id>.json` (the source of truth, validated by tCon) plus a readable `.tcon/plans/<plan id>.md`.
A plan has **phases** (streams of one phase run in parallel; phase N+1 starts when phase N is done), and each phase has **streams**: one stream = one branch `tcon/<plan id>-<stream id>`,
one git worktree and one agent session that does the stream's tasks in order, in one go.

```json
{"version":1,"id":"p1","title":"…","status":"draft","created":"2026-11-29T10:00:00Z",
 "phases":[{"id":1,"title":"…","land":"stream","streams":[
   {"id":"a","title":"…","tasks":["T-1","T-2"],"base":"","files":["src/x.ts","src/dir"],"land":"pr","reason":"same component"}]}],
 "mergeOrder":["a"],"notes":""}
```

Planner rules: tasks in the same component go into one stream (in working order); streams of one phase must not share files (list `files` for every stream);
at most ~5 tasks and ~15 commits per stream, at most 4 streams per phase (split bigger work into phases); every stream lands on its own (`land`: `pr`, `merge` or `with:<stream>`),
a phase may set `land: "phase"` only for tiny streams; `base` names a stream of an earlier phase this one builds on while it hasn't landed (else `""`); `mergeOrder` lists all streams in landing order.
Ids are lowercase letters/digits (max 12). Never edit a plan whose `status` is `approved`; tCon shows drafts in the Plan view and the user approves them.
Task cards of an approved plan carry `plan:`, `phase:` and `stream:` keys; leave them as they are. Use `Depends:`/`depends:` only for ordering between tasks, not for the plan layout.

### Working a stream

If your prompt gives you a stream, you have one worktree and branch for several tasks. Do them in the given order with the normal stages (claim, plan, implement, verify, commit
with the task's id as the message prefix, hand off to `review`), then carry on with the next task in the same session without waiting. Don't touch other streams' cards. Don't merge or push.

## Review agent

When a board has the review agent on (setting `reviewMode`), tCon integrates tasks that reached Review with their own `tcon/T-n` branch. tCon creates the integration worktree `tcon/integration-<ts>` with the task branches merged, and a card labelled `review-agent` (description lines: `Tasks:`, `Integration branch:`, `Base:`, `Worktree:`). If your prompt says you are the review agent for such a card:

1. Work only in the integration worktree. Review each task's diff, run the project's checks (tests, typecheck, linter, build) and record what you ran under the card's `## Verification`.
2. If something fails, fix it yourself only when the fix is small and certain (commit it in the integration worktree). Otherwise create one task per problem (see "Creating tasks") with `status: todo`, `agent: idle`, `labels: [review-fix]`, the exact failure, the files, and a `Files:` line in its plan. To reuse a task instead, put it back: `status: todo`, `agent: idle`, append the failure to its `## Plan` and `## Progress log`. It keeps its branch and worktree.
3. Then set your card to `agent: waiting` (keep `status: in-progress`), add `depends: [the fix and put-back task ids]` to its frontmatter, log `Waiting for fixes: …` and stop. tCon starts the fixes (when `reviewAutoFix` is on) and resumes your session when all of them are back in Review (or Done). Merge their branches into the integration branch (`git merge --no-ff`), rerun the checks and continue.
4. When everything passes, write a summary to `.tcon/reviews/<card id>.md`, add the label `verified` to your card, and finish with `status: review`, `agent: done`. tCon lands it (a pull request, or a push to the base branch, per `reviewTarget`) and moves the integrated tasks to Done.

Never push or force anything, never change the main checkout or the task agents' branches except by merging them into the integration branch, and never commit secrets.

## Creating tasks

When the user asks you to note a task, create `.tcon/tasks/T-<n>.md` with the next free number (one higher than the highest existing id), `status: inbox` (or `todo` if they want it done), `agent: idle`, the timestamps, and the empty `## Plan`, `## Progress log` (with a `Created` line) and `## Verification` sections.
