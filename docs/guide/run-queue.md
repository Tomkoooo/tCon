# Run queue and usage reserve

**What you'll get:** several agents that start by themselves, in an order and at a pace you choose, without burning through your Claude limits.

## Open the queue

Board header → **Queue**. Close it with Esc, ✕, or a click anywhere outside the panel.

Plans sit at the top of the panel. A plan whose tasks are all in Review or Done is folded under **Finished plans**; a finished draft can only be discarded.

## Boards synced with a host

**Run on** picks where the tasks you add run, this computer or the [host](../sync.md#which-machine-runs-a-card), and **Automation runs on** which of the two picks up, plans, reviews and ships. The other machine shows those cards with "Runs on …" and leaves them alone.

**Send to host** (card menu, drawer, selection bar, or **Send queue to host** here) moves tasks that are already on this computer to the host, with their branches and without pushing to your git remote. A running agent is first asked to commit and stop; its Claude chat stays here and the host continues from the task's progress log. See [which machine runs a card](../sync.md#which-machine-runs-a-card).

## What happens when a task enters Todo

Choose one:

- **Nothing**: start agents yourself.
- **Ask**: tCon asks whether to start an agent.
- **Queue**: tCon queues the task.

## Run until a goal

**Start queue** (or **Run to a goal…** while the queue runs; the phone app has it too) takes an optional "Done when…" text. With one, tCon also starts a [review run](tasks-and-agents.md#review-and-ship) and asks for the ship agent:

- Landed cards stay in Review. When nothing is left to work on or review, the ship agent checks the result against your text and follows GitHub. Once it confirms, the cards move to Done.
- Two ticks, both off by default, say what the ship agent may do: **merge pull requests and push** (never forced), and **deploy** the way your text says.
- If something is unmet, it asks for fix tasks and tries again, up to **Review rounds**. Then it blocks and notifies you.
- **Stop after this one** (or cancelling the review run or ship request) ends the run and takes the permissions back. A usage-limit pause doesn't.
- Only you can set the goal and the ticks; agents can read them.

The ticks are instructions to the agent, backed by tCon's tools; they are not a sandbox around it. On a headless host, tCon doesn't watch pull requests you merge yourself: tick merge, or set **Land verified work** to **Push to base**.

## Run mode and limit

- **Rolling**: start the next task as soon as one finishes.
- **Batches**: run a batch, then wait.
- **Parallel-safe**: run only tasks that do not conflict. The plan of each task names the files it changes (`Files:`), its dependencies (`Depends:`) and conflicts (`Conflicts-with:`).
- **Agent limit**: the number of agents that may run at once.

Add a task with the picker below the list. Remove one with ✕. Drag to reorder. A task that depends on others (`Depends:` in its plan) waits for them.
**Stop after current** lets running agents finish and starts no more.

The [phone app](../phone.md#daily-use) has the same queue: reorder, add, remove, stop and resume.

## Scheduled tasks

Work that matters less can wait for hours when you don't need your Claude limits yourself.

1. In the queue panel set **Scheduled tasks run** to a start and end time (24-hour). An end before the start runs overnight. **On** picks the days the window starts.
2. Queue a task for it: **Schedule** in the task drawer, **Queue for the Time Window** in the card menu, or the clock button on a queue row. Agents use `tcon queue add T-12 --scheduled`.

Inside the window scheduled tasks start like any queued task: agent limit, dependencies and usage reserve all apply.
When the window closes, tCon tells their agents to commit and note their progress, stops them after **Time to save at the end**, and puts them at the front of the queue. In the next window the same Claude session continues. **Continue now** (▶ on the row) takes a card off the schedule.

The window uses the clock of the machine that runs the queue: your computer for a local project, the host for a project on a host.
A sleeping or switched-off machine runs nothing, and a window it slept through is skipped. While scheduled tasks wait, **Keep this computer awake** stops idle sleep, but not a closed lid. For unattended nights, use a host.
Tasks of plan streams can't be scheduled.

## Usage reserve

Set **Usage reserve** for the 5-hour or weekly limit to keep a share of your budget free for yourself.
Once usage is within the reserve of the limit, tCon starts no new agents. Running agents finish.
tCon continues after the limit window resets.

When an account hits a limit, turn on **Switch accounts on usage limit** in the queue so agents move to the next account that is not limited.

## Tie a queue to one account

Queue panel → **Claude account**: pick an account instead of **Active account (follows switching)**. Every agent of that board
(queued tasks, streams, planner, review agent, resume and task chat) then runs on it, while your other projects keep using the
active account. For example, give a large queue the account whose limit just reset and keep working on another.

- A pinned board never switches accounts. At a limit its queue waits for that account's reset.
- If the account is logged out or removed, nothing starts and the panel says why. tCon never uses another account instead.
- Agents that are already running finish where they are; new starts and resumes use the new choice.
- The pin belongs to the computer: on a `tcon-host` server set it there with `tcon queue account <name>` in the project folder
  (`default`, a config dir or its folder name; `tcon queue account active` removes it). Claude can do the same with the
  `queue_account_set` tool. See [several accounts](claude-and-accounts.md#several-accounts-on-a-host).

## If an agent stops

- **Interrupted**: the app or host restarted, or the agent process died. Use **Resume** on the card (or set the board to resume automatically). A card that still says running while nothing runs its session changes to interrupted within a few minutes.
- **Limited**: waits for the limit reset.
- **Failed**: read the progress log on the card.

See [Tasks and agents](tasks-and-agents.md) and [Agent states](../architecture/agents.md).
