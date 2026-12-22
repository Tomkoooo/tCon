---
name: tcon-tasks
description: Work the per-project task board kept in .tcon/tasks/*.md (the tCon kanban). Use when the user asks to list, pick, plan, implement or update a "task", "todo", "card" or "ticket" (ids like T-12), when a prompt references .tcon/tasks/, or when a repo has a .tcon/ folder and the user asks what to work on next.
---

# tCon task protocol

Projects opened in tCon keep a kanban board as plain files in the project root:

- `.tcon/tasks/<ID>.md`: one task per file (ids look like `T-12`).
- `.tcon/board.json`: column order and board settings. Don't edit it by hand. A task's column comes from its `status`.
- `.tcon/protocol/`: a copy of these protocol files (`.tcon/PROTOCOL.md` is a copy of this file).

The tCon app watches these files and updates its board live, so every edit you make is visible to the user right away.
Reference tasks by id and path; never paste their text into prompts, plans or other tasks.
Subagents: short prompts that point to files, long results back in a file (see the `tcon-router` skill).

## Read the file for your job (only that one)

Files sit next to this one (skill folder), or in `<project root>/.tcon/protocol/`.

- Work a task (claim → plan → implement → verify → commit → hand off, also Blocked and Failure): `work.md`
- Triage / plan only, several tasks planned as one batch: `triage.md`
- You are the review agent for a `review-agent` card: `review-agent.md`
- You are the ship agent for a `ship-agent` card: `ship-agent.md`
- The user asks you to note or create tasks: `create-tasks.md`
- Queue, plan or agent work from a plain session (`tcon` command or MCP tools): `manage-queue.md`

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
runner:                 # machine that runs the card: "host" or a machine id (set by tCon, leave as is)
role:                   # optional specialist, e.g. security (see work.md)
schedule:               # "window" or "paused": only runs in the board's time window (set by tCon, leave as is)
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
4. On a board synced with a host, a card with a `runner:` other than the machine you run on belongs to that machine while it is queued or being worked on: don't claim it.
5. When the user asks what to do next, show a short list (id, title, status, priority) and ask which one to take.
