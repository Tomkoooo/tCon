# Tasks and agents

**What you'll get:** a kanban board per project, and Claude agents that plan, implement, check and commit a task for you.

![Task board with Inbox, Todo, In Progress, Review and Done columns](../screenshots/tasks-board.png)

## The board

Tasks are Markdown files in `.tcon/tasks/`, kept out of git by default. Columns: Inbox, Todo, In Progress, Review, Done.

- **⇧⌘A** quick-adds a task. **⌥⇧Space** opens the quick panel from any app, even when tCon is in the menu bar.
- **⇧⌘B** opens the board. Drag cards between columns.
- **⇧⌘H** or the **Dashboard** button in the activity bar opens the dashboard: task figures for every project and what needs attention. The button's badge counts those tasks. Right-click it to move it among your pinned web apps or hide it (show it again from the **Layout** menu or **Settings → Dashboard**).
- In a title, `#label` sets a label and `!high` (or `!urgent`, `!medium`, `!low`) sets the priority.
- Select several cards with ⌘-click, ⇧-click for a range or ⌘A for a column. The bar at the bottom acts on all of them.

## Let Claude work on a task

1. Open the card.
2. Choose **Let Claude work on this**. The agent opens in its own terminal.
3. It reads the task, writes a plan, implements, runs your checks, commits, and moves the card to Review.
4. Read the plan, progress log, verification and commits on the card. Move it to Done when you are happy.

The card shows the agent state: working, needs you, blocked or failed. Answering the agent in its terminal clears "needs you" right away, and a blocked, failed or usage-limited card goes back to working once the agent continues after your answer.
When the agent is blocked it asks a question. Answer in its terminal.

To get a plan first, use **Plan with Claude**. A planning agent writes a plan with the files it will touch and its dependencies,
moves the card to Todo and changes no code.

## Isolation

With **worktree** isolation each agent gets its own git worktree and branch `tcon/T-n`, so agents do not trip over each other. Merge the
branch yourself when you accept the work. Then remove the worktree.

## Share the board

Board menu → **Share Board via Git** commits the task files.

## Use tasks from any Claude session

Board menu → **Install tCon Task Skill** adds the `tcon-tasks` skill to Claude Code. Sessions outside tCon then follow the same protocol.
The protocol is in `.tcon/PROTOCOL.md` in every project with a board.

## Next

[Run queue and usage reserve](run-queue.md) · [Agent states](../architecture/agents.md)

## Review and ship

Planning, working, reviewing and shipping are separate agents, each with its own terminal.

- **Start review** (▶ on the Review column): a review agent merges the finished task branches, checks each task against its own text, runs the checks, tries the change and adds tests. A task that fails goes back to Todo with where and why, is worked on again and reviewed again. The run lasts until every card is Done or sent back, and takes cards that arrive meanwhile. Click again to stop it.
- **One final review**: in Auto mode and during Start review, the review agent starts once no task is queued or being worked on. Blocked, failed and idle cards don't hold it back. Its card, **Final review: …**, sits at the top of In Progress; the terminal button on it opens the chat. **Integrate** still starts at once.
- **Following it**: the top of the Review column and each card there say what happens next: waiting for tasks to finish, in review, waiting for fixes, **Waiting for merge** (pull request open) or held by another review card. Agents read the same with `tcon review status`.
- **Review rounds** (Queue panel, default 3): a task that fails this often is blocked for you.
- **Ship** (✓ on the Done column, or **Ship after review** in the Queue panel): once no card is in progress or in review, a ship agent runs all checks on the base branch together and follows pull requests and CI on GitHub. It never pushes, merges or releases by itself, unless you allowed it for a [goal run](run-queue.md#run-until-a-goal); fixes it commits are landed like reviewed work.

tCon must be open (or a host running) with the project for these to start. Finished agent terminals close by themselves (the project's last terminal stays).
