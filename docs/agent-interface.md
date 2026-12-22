# Agent interface: the `tcon` command and MCP server

tCon is driven by Claude agents as much as by people. Everything you can do to a board, the run
queue, plans and agents with a button is also a **tool** in one registry
(`crates/tcon-core/src/tools/`). The `tcon` command, the MCP server (`tcon mcp`) and the app's
socket all use that registry, so a Claude session in any terminal or app can manage the queue.

Repo rule (see `CLAUDE.md`): a new board, queue, plan, agent, worktree or account feature ships
with a registry tool, or is listed under "UI only" below with its reason, and the skill
(`src-tauri/resources/tcon-tasks/`) describes it.

## Using it

```
tcon tasks list --status todo          tcon queue add T-12 T-13 --position front
tcon plan T-20 T-21 T-22               tcon agent status        tcon tools
```

- `tcon job [--label TEXT] -- <command…>` runs a build, test suite or install when a heavy-job slot is free (board setting `heavyJobs`, host flag `--max-heavy-jobs`); `tcon job status` is the `jobs_status` tool. It is a command, not a registry tool, because it starts a process and waits.
- `tcon doctor` checks the project, the skill version, model routing, `tcon` on PATH, the MCP registration and the app socket, prints the fix for each problem and exits 1 if something is broken (`--json` for agents). The skill tells agents to run it when a call fails.
- Install in Settings → Claude integration: **Install** links `~/.local/bin/tcon` to the app
  (no sudo, never overwrites a real file). **Add MCP server to Claude** runs
  `claude mcp add --scope user tcon -- ~/.local/bin/tcon mcp` for the default account and for
  every account in tCon (with `CLAUDE_CONFIG_DIR` set) and shows the result per account.
- The command is the app's own binary: with arguments it runs as the CLI and exits without
  opening a window (an unknown command exits 2). Run it again after moving the app. Without
  arguments it starts the app; if tCon is already running, its window is shown instead.
- Human output by default, `--json` for agents. `--root PATH` picks the project; otherwise it
  is the folder above the current directory with `.tcon/` (or the git top level).
- Exit codes: 0 ok, 1 the tool failed, 2 bad usage, 3 the tool needs the tCon app (or `tcon-host`).

## Where a call runs

| Mode | Tools | App closed |
| --- | --- | --- |
| `file` | `tasks_*`, `queue_get`, `plan_get`, `agent_status`, `board_settings_*`, `worktrees_*` | works on the `.tcon/` files; the app's watcher updates the board live |
| `app` | `queue_add\|remove\|reorder\|pause\|resume\|stop_after_current`, `plan_create`, `plan_approve`, `agent_start\|stop\|resume\|handoff`, `skill_*` | fails with exit code 3, unless `tcon-host` runs (below) |

While the app is open, **every** call goes through its socket (`~/.tcon/run/tcon.sock`), so the
app stays the single owner of the queue and the agent terminals. Live tools are forwarded to the
window and run the same functions as the buttons (`src/tasks/toolBridge.ts`); they need the
project to be open in tCon.

`tcon-host` serves the same socket while no app does (the app takes it over when it starts), so
`agent_start|stop|resume` and `queue_*` work on a headless machine, for projects in its work
folder. `plan_create`, `plan_approve` and `skill_*` need the app. Its HTTP API
(`docs/host-api.md`) has the same task and agent operations.

One process owns the socket. A second tCon (another window, a dev build) leaves a live socket
alone and takes over when the owner quits. The app checks its socket every few seconds and opens
a new one if the file or token is gone or nobody answers. Settings → Claude integration shows the
state and has **Restart socket**; that button is UI-only, because a dead socket can't be reached
by the CLI or MCP. An argument `tcon` doesn't know is an error (exit 2), never an app launch.

## Security

- The socket is mode 0600 in a 0700 folder; the token (`~/.tcon/run/token`, 0600, new each time
  the socket is opened) is read from that file by the CLI. It is never put in an environment or on a
  command line, and never in a terminal tCon starts.
- The socket is Unix only for now (Windows follows with T-65): without it the file tools still work.
- Only registry tools exist; arguments are checked against each tool's schema (unknown
  arguments are rejected). There is no shell, credential, settings-file or arbitrary-path access.
- Destructive tools need `confirm`: `tasks_delete` the task id, `worktrees_clean` the word
  `clean`. Worktree cleanup only removes merged, clean worktrees and spares branches of live agents.
- Every call is logged to `~/.tcon/agent-actions.log` (time, source `cli`/`mcp`/`socket`, tool,
  project, task ids, result). Descriptions, comments and prompts are not logged.

### Goal runs (UI only to start)

"Start queue" with end criteria is set only in the app (desktop or phone): the goal can allow the
ship agent to push, merge and deploy, and an agent must not grant itself those rights.
`board_settings_set` rejects `runGoal`, `runMayMerge`, `runMayDeploy` and `runGoalCard`;
`board_settings_get` shows them. This guards the tools, not the file system.

## Tools

| Tool | Scope | Mode | Does |
| --- | --- | --- | --- |
| `tasks_list` | read | file | list tasks, filter by status, agent, label, open |
| `dashboard_get` | read | file | the cross-project dashboard: counts per column, needs-you list, running agents, attention, paused/limited state, throughput, recent activity (`roots` = projects) |
| `tasks_get` | read | file | one task with plan, log, verification |
| `tasks_create` | write | file | new task (default inbox) |
| `tasks_update` | write | file | title, status, priority, labels, depends, agent, branch, description, log line |
| `tasks_move` | write | file | move to a column and position |
| `tasks_comment` | write | file | append a progress log line |
| `tasks_delete` | write | file | delete (needs `confirm`) |
| `queue_get` | read | file | queue order, paused, running agents |
| `queue_add` / `queue_remove` / `queue_reorder` | agents | app | edit the run queue; `queue_add` with `scheduled: true` runs cards only in the board's time window |
| `queue_pause` / `queue_stop_after_current` / `queue_resume` | agents | app | stop or resume starting new agents |
| `queue_account_get` / `queue_account_set` | read / agents | file | the Claude account the project's agents are pinned to on this machine |
| `agent_handoff` | agents | app | send cards from this computer to the host: branches as a git bundle, then queued there; a running agent saves and stops first |
| `plan_create` | agents | app | planner agent on tasks |
| `plan_get` | read | file | list or read plans |
| `plan_approve` | agents | app | approve a draft plan |
| `agent_start` / `agent_stop` / `agent_resume` | agents | app | control one task's agent |
| `agent_status` | read | file | tasks with an active agent |
| `board_settings_get` / `board_settings_set` | read / write | file | run mode, max agents, isolation, review mode, the time window of scheduled cards (`scheduleStart`, `scheduleEnd`, `scheduleDays`, `scheduleGraceMin`)… |
| `review_status` | read | file | where the review stands: a line for the board and per card (waiting for merge or fixes, held by another review card, what the final review waits for); `tcon review status` |
| `review_start` / `ship_start` | agents | file | start or stop a review run; request or withdraw the ship agent (`tcon review start`, `tcon ship`) |
| `worktrees_list` / `worktrees_clean` | read / agents | file | tCon worktrees and branches; clean merged ones |
| `jobs_status` | read | file | heavy-job slots: who runs a build or test, who waits (`tcon job -- <cmd>` takes a slot) |
| `skill_status` / `skill_update` | read / write | app | tcon-tasks skill, model routing and role agents per Claude account |
| `notify_settings_get` / `notify_settings_set` | read / write | file | host-wide notification kinds and quiet hours (`~/.tcon/notify-settings.json`) |
| `notify_test` | agents | app | a test notification in the app (on a host: `tcon-host`'s `notify_test` reaches phones too) |
| `sync_status` | read | file | board sync state: in-sync, pending, conflicts, offline (no network) |
| `sync_now` | write | file | sync the board with the host now (pull, merge, renumber, push) |
| `sync_start` | agents | file | sync, then start a card on the host; warns about unpushed work |
| `sync_resolve` | write | file | resolve a card's sync conflict: mine, theirs or both |
| `projects_match` | read | file | find this project on the host by git remote |
| `sync_workspace_status` / `sync_workspace_push` / `sync_workspace_pull` | read / write / write | file | copy a non-git workspace to and from the host, never overwriting; first transfer needs `yes` (`tcon sync workspace …`) |
| `code_status` / `code_update` | read / write | file | on a host: is each project's code current and why not; fetch and fast-forward one now (never over uncommitted or unpushed work) |
| `projects_list` / `project_register` / `project_unregister` | read / write / write | file | projects the host serves by git remote (no `root` needed; they use `~/.tcon/host/projects.json`) |
| `checkouts_list` / `checkouts_dispose` | read / agents | file | the on-demand clones of those projects: state, leases, why one can't be deleted; delete one now (never unpushed work) |

## Host-only operations

`tcon-host` (the headless server, [host API](host-api.md)) is not the desktop app, so these are not registry tools. Agents on the host reach them through the `tcon-host` command, and remote clients through the host's RPC (`POST /api/rpc/<command>`):

| Operation | Command line | Host RPC | Does |
| --- | --- | --- | --- |
| Version and update state | `tcon-host --version`, `tcon-host update --check` | `host_info`, `GET /api/info` | running version, web app version, latest release, update state |
| Update or roll back the host | `tcon-host update --apply` / `--rollback` | `host_update` `{action: check\|apply\|rollback}` | download, verify and swap the binary and phone app; the host restarts, agents keep running in tmux |

Why not registry tools: the registry runs in the desktop app (`tcon` CLI, MCP, socket), which updates through its own updater. The host updater only exists on a host. `host.update_available` and `host.updated` events announce it. See [Update](self-hosting/updating.md).

## Feature inventory (UI → registry)

Every board, queue and agent action in the interface, and where it stands.

| UI action (where) | Registry tool / status |
| --- | --- |
| Create / edit / move / comment / delete a task (board, drawer, quick add) | `tasks_create`, `tasks_update`, `tasks_move`, `tasks_comment`, `tasks_delete` |
| Bulk actions: move, label, priority, delete (BulkBar) | the same tools, once per task |
| Let Claude Work on This / Add to Agent Queue (card menu, BulkBar) | `agent_start`, `queue_add` |
| Resume Agent / Discard Agent Session (card menu) | `agent_resume`; discard is `agent_stop` |
| Plan with Claude, Plan Inbox with Claude (menu, command) | `plan_create` (inbox: `tasks_list --status inbox` + `plan_create`) |
| Approve / discard a plan (Plan view) | `plan_approve`; discard is UI only: delete the draft file under `.tcon/plans/` |
| Run queue: reorder, remove, pause, resume, stop after current (RunQueue, commands) | `queue_reorder`, `queue_remove`, `queue_pause`, `queue_resume`, `queue_stop_after_current` |
| Run queue: Claude account of the board | `queue_account_get`, `queue_account_set` |
| Run on (This Mac / Host) in the Run queue panel; **Take over** a card | `queue_add`, `agent_start` (their runner and take-over arguments) |
| Automation runs on | `board_settings_set` (the autoRunner setting) |
| Start next only, Stop all now | UI only for now: use `queue_pause` + `agent_stop` per task |
| Board settings: agents at a time, run mode, isolation, pickup, review mode… | `board_settings_get`, `board_settings_set` |
| Scheduled cards: Schedule / Queue for the Time Window, window editor in the Run queue panel | `queue_add` `scheduled`, `board_settings_set`; `queue_get` shows `scheduled`, `scheduleOpen`, `scheduleWaits` |
| Keep this computer awake for scheduled cards (`agents.scheduleKeepAwake`) | UI-only: a power setting of the user's computer |
| Card role (task drawer) | `tasks_create` / `tasks_update` `role`; `tasks_list` / `tasks_get` show it |
| Role agents on/off (`claude.eccAgents`, Settings → Claude) | UI only: it changes the user's Claude setup and token use; `skill_status` shows the state |
| Heavy jobs and memory guard: Run queue panel, board settings `heavyJobs` / `minFreeMemMb` | `jobs_status`, `board_settings_get`, `board_settings_set`; running a job is the CLI `tcon job -- <cmd>` (it starts a process, so it is not a registry tool) |
| Branches & Worktrees, Clean up merged | `worktrees_list`, `worktrees_clean` |
| Code graph switch, Rebuild and token comparison (Project Settings) | `graphify_set`, `graphify_build`, `graphify_status` |
| Install graphify (Project Settings) | UI only: it downloads and installs software, which a person decides |
| Install tCon Task Skill / Update Claude Integration | `skill_status`, `skill_update` |
| Notifications: kinds, quiet hours, test (phone menu, Settings → Notifications) | `notify_settings_get`, `notify_settings_set`, `notify_test` |
| Turn notifications on for one phone/browser (permission prompt, Web Push subscription) | UI only: the browser asks the person for permission; agents set host defaults with `notify_settings_set` and a device's own switches with the host API `notify_settings_set {device}` |
| Open Agent Terminal / Agent Chat, tail an agent's output | UI only: they focus a terminal in the window |
| Terminals, new Claude session, Allow / Deny and follow-ups from the phone app (host) | `tcon-host` commands `term_open`, `term_list`, `term_close`, `term_send`, `agent_prompt`, `agent_answer` (`docs/host-api.md` "Terminals"). Not in the desktop registry: the desktop has real terminals, the host has none of its own, so agents on a host call the host API |
| Live agent output on a phone card (host `agent_watch`) | UI only: a screen refresh feed; agents read the same text with `tcon-host`'s `agent_tail` |
| Review stage lines (Review column header, cards, drawer) | `review_status` |
| Start review / Ship (Review and Done column headers) | `review_start`, `ship_start`; review rounds and Ship after review are `board_settings_set` |
| Land / merge / pull request of a finished task, Integrate with selected cards | UI only for now: they run git and pull-request operations that need a confirmation in the window |
| Import Notes as Tasks | UI only: the agent writes tasks directly with `tasks_create` |
| Share Board via Git | UI only: it changes what git tracks; `board_settings_set shared=true` does the same on the files |
| Dashboard across projects (desktop tab, web home screen) | `dashboard_get` |
| Its activity-bar button and badge | UI only: the numbers are `dashboard_get`; the button only opens the dashboard tab |
| Claude accounts: add, log in, switch, usage | UI only: they need a browser login and the system keychain, which the registry never touches |
| Reload Tasks | not needed: file tools always read the files |
| Settings → Remote: allow remote control, pair and approve devices, revoke, Disconnect all, keep awake | UI only: approving a device has to be a person at the host (docs/remote-security.md). A paired device itself reaches boards and agents through the host API (docs/host-api.md) |
| Settings → Remote hosts: pair with another tCon, open its projects | UI only: pairing is completed by a person approving on the host. Agents reach that host's boards and agents through its own CLI/MCP or the host API (docs/remote-client.md) |

Nothing in the list is marked "to be removed".

## Command coverage

`crates/tcon-core/tests/agent_interface.rs` reads every `#[tauri::command]` in `src-tauri/src`
whose name starts with `tasks_`, `task_`, `agent_`, `plan_`, `plans_`, `queue_`, `worktree_` or
`skill_`, and fails unless it has a row here: the registry tool that does the same, or `UI only:`
with the reason. It also fails on a row whose command no longer exists, and on a registry tool
that is missing from this file or from the skill (`src-tauri/resources/tcon-tasks/`).

| Command | Registry tool, or why not |
| --- | --- |
| `tasks_load` | `tasks_list` |
| `tasks_reconcile` | UI only: runs by itself every minute; agents see `agent: interrupted` in the task file |
| `tasks_init` | UI only: files appear when the first task is created (`tasks_create` creates the board) |
| `task_create` | `tasks_create` |
| `task_update` | `tasks_update` |
| `task_move` | `tasks_move` |
| `task_delete` | `tasks_delete` |
| `task_bulk` | `tasks_update` |
| `tasks_save_settings` | `board_settings_set` |
| `tasks_set_queue` | `queue_add` |
| `tasks_dashboard` | `dashboard_get` |
| `plans_load` | `plan_get` |
| `plan_save` | `plan_approve` |
| `plan_delete` | UI only: discarding a draft means deleting its file under `.tcon/plans/` |
| `queue_account_get` | `queue_account_get` |
| `queue_account_set` | `queue_account_set` |
| `queue_account_bring` | UI only: copies a session to the board's account before the desktop resumes it; `agent_resume` does it |
| `queue_account_publish` | UI only: tells the CLI which accounts the desktop app has; nothing for an agent to decide |
| `skill_status` | `skill_status` |
| Sync chip, Sync now, conflict buttons | `sync_status`, `sync_now`, `sync_resolve` |
| **Start on host** on a card | `sync_start` |
| Workspace sync: Check size, Push files, Pull new files (Settings → Sync) | `sync_workspace_status`, `sync_workspace_push`, `sync_workspace_pull` |
| Auto-adding new projects (`sync.registerProjects`) | UI only: agents add one with `project_register` |
| Phone: Done / Move all to Done in Review | `task_move` |
| `sync connect` (host URL + token) | UI/CLI only: a token must not pass through an agent tool (`tcon sync connect`) |
| Live sync: Connect / Disconnect a host (Settings → Sync) | UI/CLI only: takes the host token, which must not pass through an agent tool (`tcon sync connect`) |
| Live sync: open projects and the `sync.live` setting | UI only: the window reports them itself; agents sync with `sync_now` and read the state with `sync_status` |
| `skill_sync` | `skill_update` |
| `skill_install_repo` | UI only: copies the skill into a project's `.claude/skills` for cloud sessions |
| `task_worktree_list` | `worktrees_list` |
| `task_worktree_clean` | `worktrees_clean` |
| `agent_schedule` | UI only: the desktop asks the engine what may start; agents and the host get this from `queue_pump` |
| `agent_queue_preview` | UI only: preview of the Run queue panel and the phone queue screen (agents read `queue_get`) |
| `agent_schedule_streams` | UI only: the desktop asks the engine which plan streams may start (the host's `queue_pump` does it itself) |
| `agent_window` | UI only: the desktop asks whether the schedule window is open (agents read `queue_get`) |
| `agent_window_steps` | UI only: the engine's own decision to tell scheduled agents to save and stop them (the host does it in its sweep) |
| `agent_window_park` | UI only: the second half of that step; agents unqueue with `queue_remove` |
| `agent_plan_meta` | UI only: parses the `Files:`/`Depends:` lines of a plan for the desktop; agents read the task file |
| `agent_machine` | UI only: this desktop's runner id; agents read `runner:` on a card and `autoRunner` in `board_settings_get` |
| `agent_take_over` | `agent_start` |
| `agent_insert_queue` | UI only: queue ordering for the desktop; agents use `queue_add` |
| `task_worktree_add` | UI only: `agent_start` creates the worktree when the agent starts |
| `task_worktree_remove` | UI only: used when discarding an agent session; `agent_stop` does it |
| `task_worktree_remove_leftover` | UI only: removing an old-version leftover folder asks for a confirmation in the window |
| `task_sync_base` | UI only: part of the window's land flow, which needs a confirmation |
| `task_pr_state` | UI only: it feeds the PR badge on a card; the PR URL is in the task's `pr` key |
| `task_ci_warning` | UI only: a hint shown in the Branches & Worktrees view |
| `task_worktree_merge` | UI only: git merge that needs a confirmation in the window |
| `task_worktree_pr` | UI only: opens a pull request after a confirmation in the window |
| `task_integrate_prepare` | UI only: land flow, needs a confirmation in the window |
| `task_integrate_land` | UI only: land flow, needs a confirmation in the window |
| `task_integrate_pr_state` | UI only: land flow status shown in the window |
