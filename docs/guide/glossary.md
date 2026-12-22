# tCon glossary

One word per thing, on the desktop and on the phone. Use these words in the UI, notifications, docs and commit messages.

| Word | Means | Don't say |
|---|---|---|
| **Task** | A unit of work kept as a file in `.tcon/tasks/`. Shown as a card on the board. In the UI prefer *task* in sentences and *card* only for the thing on the board ("Add card"). | ticket, todo item |
| **Board** | The columns Inbox, Todo, Doing (In Progress), Review, Done of one project. | kanban |
| **Agent** | A Claude Code session that works on one task. | bot, worker, Claude (for the session on a task) |
| **Plan** | The agent writes a plan and moves the task to Todo; it changes no code. | triage |
| **Queue** (run queue) | Tasks waiting for a free agent slot. *Add to queue*, *Remove from queue*. | backlog |
| **Worktree** | The separate git checkout an agent works in (`tcon/T-n`). | sandbox, copy |
| **Host** | The machine that runs `tcon-host` and the agents; the phone talks to it. | server, backend |
| **Device** | A phone (or other client) that is paired to the host with a token. | client |
| **Account** | A Claude login (profile) tCon can run agents with. | profile, user |
| **Needs you** | An agent asked a question, or a task waits in Review. | blocked (in the UI) |

## Agent states

The same words everywhere (`src/tasks/agentStatus.ts`):

| State | Label | Meaning |
|---|---|---|
| queued | Queued | Waiting for a free agent slot |
| planning | Planning | Writing a plan, no code changes |
| running | Working | Working on the task |
| blocked | Needs you | Asked a question; answer it to continue |
| interrupted | Interrupted | The session ended unexpectedly; it can resume |
| limited | Usage limit | Paused by a Claude usage limit; resumes after the reset or on another account |
| waiting | Waiting for fixes | The review agent waits for the fix tasks it created |
| waiting (with `pr:`) | Waiting for merge | The review agent opened a pull request; tCon closes the cards when it merges |
| failed | Failed | Gave up; see the progress log |
| done | Agent done | Finished; the task waits in Review |

## Buttons

Short, with a verb, naming the thing: **Start agent**, **Resume agent**, **Run agent again**, **Stop agent**,
**Add to queue**, **Remove from queue**, **Stop after this one** (running agents finish their task, no new
ones start), **Start queue**, **Open terminal**.
