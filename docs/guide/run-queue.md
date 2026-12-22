# Run queue and usage reserve

**What you'll get:** several agents that start by themselves, in an order and at a pace you choose, without burning through your Claude limits.

## Open the queue

Board header → **Queue**.

## What happens when a task enters Todo

Choose one:

- **Nothing**: start agents yourself.
- **Ask**: tCon asks whether to start an agent.
- **Queue**: tCon queues the task.

## Run mode and limit

- **Rolling**: start the next task as soon as one finishes.
- **Batches**: run a batch, then wait.
- **Parallel-safe**: run only tasks that do not conflict. The plan of each task names the files it changes (`Files:`), its dependencies (`Depends:`) and conflicts (`Conflicts-with:`).
- **Agent limit**: the number of agents that may run at once.

Add a task with the picker below the list. Remove one with ✕. Drag to reorder. A task that depends on others (`Depends:` in its plan) waits for them.
**Stop after current** lets running agents finish and starts no more.

## Usage reserve

Set **Usage reserve** for the 5-hour or weekly limit to keep a share of your budget free for yourself.
Once usage is within the reserve of the limit, tCon starts no new agents. Running agents finish.
tCon continues after the limit window resets.

When an account hits a limit, turn on **Switch accounts on usage limit** in the queue so agents move to the next account that is not limited.

## If an agent stops

- **Interrupted**: the app or host restarted, or the agent process died. Use **Resume** on the card (or set the board to resume automatically). A card that still says running while nothing runs its session changes to interrupted within a few minutes.
- **Limited**: waits for the limit reset.
- **Failed**: read the progress log on the card.

See [Tasks and agents](tasks-and-agents.md) and [Agent states](../architecture/agents.md).
