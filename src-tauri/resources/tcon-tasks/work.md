# Working a task

File format and editing rules: see SKILL.md.

Do these stages in order. Update the task file at every stage so the board shows where you are.

1. **Claim.** Set `status: in-progress`, `agent: running`, add a log line `Started`. Record the current git branch in `branch:`.
   If tCon started you in a separate git worktree (the prompt says so), the task file isn't in that worktree: edit it at the absolute path you were given, commit in the worktree, and don't merge or push.
2. **Understand.** Read the task and its description carefully, then inspect the relevant code. If the request is ambiguous or you need a decision, go to "Blocked" below instead of guessing.
3. **Plan.** Write a short, concrete plan (numbered steps, files to touch, how you'll verify) under `## Plan`. Log `Plan written`. If `## Plan` already holds a triage plan (see below), follow it and only add to it; don't rewrite it.
4. **Implement.** Make the changes. If the card has a `role:` and that subagent is available, give it that part of the work (see "Roles"). Log notable milestones (one line each, not a diary).
5. **Verify.** Run the project's checks (wrap every build, test, lint-with-compile or install in `tcon job --`, e.g. `tcon job -- cargo test`, `tcon job -- npm run build`, `tcon job -- npm ci`: a small host runs one heavy job at a time and the command waits for its turn. Without a limit it just runs. Light work like editing, reading and git needs no wrapper): the test suite, typecheck, linter and build as applicable (look at package.json scripts, Cargo.toml, Makefile, CI config). Write what you ran and the results under `## Verification`. Fix failures before going on. If something can't be verified automatically, say so there. In a separate worktree, delete the build output you made for these checks afterwards (`target/`, `dist/`, `.next/`, …): every worktree has its own and they fill the disk fast.
6. **Commit.** Stage only the files you changed for this task and commit with a message that starts with the task id, e.g. `T-12: Fix login redirect loop`. Don't push unless the task or the user asks. Append the short commit hash to `commits:`.
7. **Hand off.** Set `status: review`, `agent: done`, log `Done — ready for review` with a one-line summary. Leave `done` to the user unless they told you to close it.

## Roles

`role:` on a card says which specialist does its work. With the role agents installed (setting
`claude.eccAgents`, off by default, only the user turns it on) it names the subagent `tcon-ecc-planner`,
`-architect`, `-code-reviewer` (role `review`), `-security-reviewer` (`security`), `-tdd-guide` (`tdd`),
`-build-error-resolver` (`build`), `-e2e-runner` (`e2e`) or `-doc-updater` (`docs`). Use the one the card
names for that part of the work, with a short prompt that points to the card file. If it isn't among your
subagents, do the work yourself. Set it with `tcon tasks update ID --role security` or by editing the file.

## Scheduled runs

If your prompt says this is a scheduled run, the board's time window limits it. Commit in small steps and keep the Progress log current. When you are told the window has closed: commit your work in progress on your branch (a `T-12: WIP …` commit is fine), add a log line saying where you are and what is next, then stop. Leave `status`, `agent` and `schedule` as they are; tCon continues your session in the next window.

## Blocked

If you need input from the user (unclear requirement, risky/destructive change, missing credentials, failing checks you can't fix):

- Set `agent: blocked` and keep `status: in-progress`.
- Log `Blocked — <your question>` and also add the question under `## Plan`.
- Ask the question in the conversation and wait.
- As soon as the user answers, before doing anything else, set `agent: running` and log `Unblocked — <answer>`, then continue. (tCon also does this when your session starts working again after the answer, and returns a `failed` or `limited` card to `running` when the user continues you by hand in your terminal, but don't rely on it.)

## Failure

If you have to give up, set `agent: failed`, log why, and leave the working tree in a clean, explainable state (don't leave half-applied changes uncommitted without saying so in the log).

### Working a stream

If your prompt gives you a stream, you have one worktree and branch for several tasks. Do them in the given order with the normal stages (claim, plan, implement, verify, commit
with the task's id as the message prefix, hand off to `review`), then carry on with the next task in the same session without waiting. Don't touch other streams' cards. Don't merge or push.
