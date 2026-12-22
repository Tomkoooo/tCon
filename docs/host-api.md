# tcon-host HTTP API

`tcon-host` is tCon's headless server (`crates/tcon-host`). It reads and writes the task boards
of the projects under a work folder and runs Claude agents in `tmux`, so agents keep working
without the desktop app. The phone web app (T-62) is its first client.

Status: **experimental**. The API follows the desktop app's Tauri commands, so the web app
can reuse the same types (`src/tasks/types.ts`).

```
tcon-host serve [--bind 127.0.0.1:8787] [--work /work] [--web <dir>] [--allow-origin <origin>]… [--no-terminals] [--fetch-every 15m|off]
tcon-host token        # print the bearer token (creates it on first use)
```

`--work` defaults to `$TCON_WORK`, then `/work`. Keep the bind address on loopback (or a
Tailscale interface); the token is the only credential.

## Authentication

Every `/api/*` request needs the token from `~/.tcon/host-token` (32 random bytes, hex,
file mode 0600, created on the first `serve` or `token`):

```
Authorization: Bearer <token>
```

`EventSource` and `WebSocket` can't send headers, so `GET /api/events` and `GET /api/term/ws` also accept `?token=<token>`.

- A request that carries an `Origin` header must come from the origin the page was served
  from (`http(s)://<Host>`), or from one passed with `--allow-origin` (e.g. the Vite dev server).
  Others get `403`. Requests without `Origin` (curl, native clients) only need the token.
- A missing or wrong token gives `401`. After 10 failures from one IP within a minute, that
  IP gets `429` for the rest of the minute, even with the right token. Behind a local proxy
  (`tailscale serve`) every client has the proxy's IP, so the limit applies to all of them.

Paired devices (host mode in the desktop app) use a session token instead: see
[Paired devices](#paired-devices).

## Errors

Non-2xx responses have a JSON body `{"error": "message"}`.

| Status | Meaning |
| --- | --- |
| 400 | Bad JSON, missing/invalid args, or the command failed (`error` says why) |
| 401 | Missing or wrong token |
| 403 | Foreign `Origin` or `Host`, `root` outside the work folder, or a device's scope doesn't allow the command |
| 404 | Unknown command or path |
| 429 | Too many failed logins |

## `GET /api/info`

Versions and update state (also the RPC command `host_info`).

```json
{
  "version": "0.5.0",          // this host
  "webVersion": "0.5.0",       // the phone app it serves now (null without --web)
  "latest": "0.5.1",           // newest release seen by the last check
  "updateAvailable": true,
  "updateState": "available",  // idle | up-to-date | available | applying | updated | error | unavailable
  "notes": "…", "checkedAt": "2026-12-01T…", "error": null,
  "autoUpdate": "notify", "updateWindow": null, "previous": "0.4.0", "canUpdate": true
}
```

`updated` means the new files are installed and the host is about to restart. The phone app compares `webVersion` with the version stamped into the page and reloads itself when they differ.

## `GET /api/projects`

The folders directly under the work folder that contain a `.tcon` folder.

```json
[{ "name": "tCon", "root": "/work/tCon" }]
```

Projects registered by git remote (`project_register`) are listed too, with their normalized `remote` and
`checkout`: `none` (no clone now), `present` or `busy` (an agent uses it). Their `root` is a folder under the
checkouts folder (`~/.tcon/checkouts/<id>`) that always holds the board, so board calls work with no clone.
Once the headless host has checked a project's code, its entry has `code` (see [Project code](#project-code)).

## `GET /api/appearance`

The host's color-theme settings from `~/.tcon/settings.json` (read-only). The phone web app
uses them as its default theme until the device picks its own. Missing keys are `null`;
`autoDetectColorScheme` is `true` unless the setting is `false`, like on the desktop.

```json
{
  "colorTheme": "tCon Brand",
  "preferredDarkColorTheme": null,
  "preferredLightColorTheme": null,
  "autoDetectColorScheme": false
}
```

## `POST /api/rpc/<command>`

Body: a JSON object with the command's arguments (camelCase, like the desktop's `invoke`
calls). Response: the command's result as JSON. Every command takes `root`, the absolute
path of a project; it must be inside the work folder or be the folder of a registered project.

Only the commands below exist; anything else gives `404`.

### Dashboard

| Command | Args | Result |
| --- | --- | --- |
| `dashboard_get` | `roots?: string[]` (default: every project), `thresholds?: { staleDays, reviewDays, inboxDays }` | `Overview`: `projects` (counts per column, `needsYou` = blocked or failed agents, `toReview`, `attention`, paused state), `needsYou` / `review` / `running` (card refs), `attention` (stuck or stale), `old` (long-waiting review and inbox cards), `totals`, `wip`, `throughput`, `cycleHours`, `paused`, `recent` |

The numbers come from `tcon_core::tasks::dashboard`, the same code as the desktop's Dashboard tab and the `dashboard_get` tool.
It takes no single `root`. There is no dashboard event: clients refetch it (debounced) on the board events below.

### Board (same as `src/tasks/api.ts`)

| Command | Args | Result |
| --- | --- | --- |
| `tasks_load` | `root` | `BoardState` |
| `tasks_init` | `root` | `BoardState` |
| `task_create` | `root, title, description, status` | `Task` |
| `task_update` | `root, id, patch: TaskPatch` | `Task` |
| `task_move` | `root, id, column, index` | `BoardState` |
| `task_delete` | `root, id` | `null` |
| `task_bulk` | `root, ops: BulkOp[]` | `{ state: BoardState, failed: [id, error][] }` |
| `tasks_set_queue` | `root, queue: string[], batch?: string[] \| null` | `Board` |
| `tasks_save_settings` | `root, settings: BoardSettings` | `Board` |

### Host updates

| Command | Args | Result |
| --- | --- | --- |
| `host_info` | none | the `GET /api/info` object |
| `host_update` | `action?: "check" \| "apply" \| "rollback"` (default `check`) | the `GET /api/info` object |

`apply` downloads the release assets, checks their sha256 against `host-latest.json` and that the binary reports the expected version, swaps the binary and the web app, then restarts the host about 1.5 s later (exit code 75; the supervisor starts the new version). It sends `host.updated` first. `rollback` restores the previous version the same way. Both refuse while another update is in progress. See [Update](self-hosting/updating.md).
### Board sync (docs/sync.md)

The host is a file store for `.tcon/tasks`, `plans`, `reviews` and `board.json`; the client merges. Paths must pass
`sync::is_syncable_path` (anything else is refused), files are capped at 1 MB.

| Command | Args | Result |
| --- | --- | --- |
| `sync_manifest` | `root` | `{ [path]: hash }` of the syncable files |
| `sync_pull` | `root, paths: string[]` | `{ [path]: text }` |
| `sync_push` | `root, files: { path, text, baseHash? }[]` | `{ path, status: "ok" \| "stale" \| "refused: …" }[]`; `stale` when the file changed since `baseHash` |
| `handoff_probe` | `root` | `{ have: sha[] }`: commits the checkout has, so a handoff sends only the rest |
| `handoff_receive` | `root, branches: { name, sha }[], bundle?` | brings `tcon/…` branches in from a base64 git bundle (≤ 16 MB), fast-forward only; an error leaves every branch as it was. Device scope: tasks |
| `sync_status` | `root` | `{ root, remote, files }` |

Workspace sync, for folders that aren't git repositories ([sync.md](sync.md#workspace-sync-folders-without-git)); paired
devices need the Terminal access level:

| command | args | result |
| --- | --- | --- |
| `workspace_create` | `name` | `{ root }`: `<work>/<name>` with `.tcon/` (refused if it is a git repository) |
| `workspace_scan` | `root` | `{ files: { [path]: { hash, size } }, repos: [{ path, remote, branch, unpushed, dirty }], skipped }` |
| `workspace_read` | `root, path, offset` | `{ data }`: up to 1 MiB, base64 |
| `workspace_write` | `root, path, offset, data, hash?` | `null`; `hash` (SHA-256) marks the last chunk; never overwrites a different file |
| `workspace_clone` | `root, path, remote, branch?` | `null`; clones into an empty or missing folder |
| `projects_match` | `name, remote?, byName?` (no `root`) | the host's projects with the same normalized git remote (or folder name when `byName`) |

### Agents

Each agent runs in its own tmux session named `tcon-<project>-<task id>` (project = the
folder name, non-alphanumerics replaced by `_`). The task's `pane` field is set to
`tmux:<session>`, so the host only ever reaps agents it started.

| Command | Args | Result |
| --- | --- | --- |
| `agent_start` | `root, id, mode?: "work" \| "plan"` | `AgentInfo` |
| `agent_stop` | `root, id` | `Task` |
| `agent_resume` | `root, id, prompt?: string` | `AgentInfo` |
| `agent_status` | `root` | `AgentInfo[]` (every task with a host agent or a live session) |
| `agent_tail` | `root, id, lines?: number` (default 200, max 2000) | `{ text: string }` |
| `agent_watch` | `root, id` | `{ text: string }` (the last 60 lines now; `""` when no agent runs) |
| `agent_queue_preview` | `root` | `{ order: string[], waiting: { [id]: reason }, groups: string[][], phases }`; starts nothing |
| `queue_pump` | `root, oneShot?: boolean` | `{ started: string[], failed: [id, reason][], waiting: { [id]: reason } }` |
| `queue_account_get` | `root` | `QueueAccount` |
| `queue_account_set` | `root, account: string` (`""` unpins) | `QueueAccount` |

```ts
interface QueueAccount {
  account: string | null; // pinned: "default" or a config dir; null = follows the active account
  missing: boolean;       // the pinned account isn't set up on this host: nothing starts
  accounts: string[];     // what this host knows ("default" first)
}
```

```ts
interface AgentInfo {
  id: string;          // task id
  tmux: string;        // tmux session name
  alive: boolean;      // the tmux session exists
  agent: string;       // the task's `agent` field
  session: string;     // Claude session id ("" for planners)
}
```

- **start**: `work` (default) starts `claude --session-id <new uuid> '<prompt>'` with the same
  prompt as the desktop app, sets `agent: running`, `status: in-progress` (from inbox/todo),
  `session`, `pane` and a log line. With the board setting `isolation: worktree` the agent gets
  its own git worktree and branch `tcon/<id>`, like on the desktop. `plan` starts a triage
  agent (`agent: planning`). Fails if the task's session is already running. The host uses the
  default Claude model (the desktop's per-project model setting isn't read). Agent processes
  never get environment variables that look like secrets (`*KEY*`, `*TOKEN*`, …).
- **stop**: sends Ctrl-C twice, kills the session if it's still there after 10 s, and sets
  `agent: idle`. The task is returned right away; the kill happens in the background.
- **resume**: `claude --resume <session> '<prompt>'` in a new tmux session (in the task's
  worktree if it has one). Needs a Claude session id on the task.
- **tail**: the last lines of the agent's terminal (`tmux capture-pane`), plain text.
- **watch**: for the next 20 s the host tails the agent once a second and sends `agent.output`
  events whenever the text changed. Call it again every ~10 s while the output is on screen;
  nothing is tailed once nobody renews. Use it for an open card instead of polling `agent_tail`.

### Projects by git remote (docs/sync.md)

A project can be served by its repository instead of a folder in the work folder. The host clones it when an agent
starts (`agent_start`, the queue, streams, resume), leases the clone while the agent's tmux session lives and deletes it
`--checkout-ttl` after the last one ended (`30m` default, `0` right away, `keep` never). It never deletes a clone with
uncommitted changes, stashes, or branches that aren't on the remote (or whose pull request wasn't merged); the clone
then stays and `checkout_status` says why. The board (`.tcon/`) is kept in the project folder, outside git, and is never
deleted with the clone. Cloning and pushing use the server's own git credential helper (`gh auth setup-git`); URLs with
credentials, `file://` and local paths are refused.

| Command | Arguments | Result |
| --- | --- | --- |
| `project_register` | `remote`, `name?` | `{ id, name, remote, root }`; no clone is made yet |
| `project_unregister` | `id`, `deleteBoard?` | refuses (409) while the clone is in use or holds unpushed work |
| `checkout_status` | `id?` | `[{ id, path, state, leases, blockers, idleSecs }]` |
| `checkout_dispose` | `id` | `{ disposed }`, or 409 with the reasons; never deletes unpushed work |

Options: `--checkouts <dir>` (default `~/.tcon/checkouts`), `--checkout-ttl 30m|0|keep`.

### Project code

The host keeps each project's checked-out branch current with `origin`, fast-forward only (docs/sync.md
"Keeping the host's code current"): every `--fetch-every` and before an agent starts.

| Command | Args | Result |
| --- | --- | --- |
| `code_status` | none | `Code[]` for every project checked so far |
| `code_update` | `root` | check that project now; its `Code` (not in desktop host mode) |

```ts
interface Code {
  root: string;
  state: "current" | "updated" | "skipped" | "fetch-failed" | "no-remote" | "not-git" | "on-demand";
  reason: "" | "dirty" | "diverged" | "detached" | "no-upstream" | "busy" | "merge"; // for "skipped"
  message: string;
  branch: string;
  behind: number;
  ahead: number;
  checked: string;
}
```

A new problem (a skip other than `busy`, `fetch-failed`, `not-git`) sends the `code.stale` event
(`{ root, reason, message }`) and the `codeStale` notification, once until the project is fine again.

### Terminals

Terminals are tmux sessions too, so they survive closing the page and any device can attach again.
A terminal is named `tcon-<project>-term-<n>` (the next free number); a card's agent session
(`tcon-<project>-<task id>`) can be attached and typed into the same way. Turn all of this off
with `tcon-host serve --no-terminals` (`403` from every command and the socket below). Terminal
access uses the same token and `Origin` check as the rest of the API; a separate scope for it comes
with device pairing (T-41). A terminal nobody is attached to and nothing happened in for 24 hours is closed.

| Command | Args | Result |
| --- | --- | --- |
| `term_open` | `root, kind?: "shell" \| "claude", resume?: string, model?: string, account?: string` | `TermInfo` |
| `term_list` | `root` | `{ terminals: TermInfo[], accounts: string[] }` |
| `term_close` | `root, id` | `null` |
| `term_send` | `root, id, text?: string, keys?: string[]` | `null` |
| `agent_prompt` | `root, id` (task id) | `{ question, options[] }` or `null` |
| `agent_answer` | `root, id` (task id), `answer: string` | `null` |

```ts
interface TermInfo {
  id: string;        // tmux session name
  kind: "shell" | "claude" | "agent";
  task: string;      // the card id for "agent", else ""
  attached: number;  // clients attached now
  created: number;   // unix seconds
  activity: number;
}
```

- **open**: `shell` starts the login shell in the project folder. `claude` starts Claude there
  (`resume` is a Claude session id for `--resume`, `model` goes to `--model`, `account` is one of
  the config dirs from `term_list`'s `accounts`, `""` = default); when Claude exits the terminal
  stays as a shell. Secret-looking environment variables are never passed on.
- **list**: the project's terminals and the running agent sessions of its cards (`kind: "agent"`).
- **close**: kills a terminal. Agent sessions are stopped with `agent_stop`.
- **send**: types `text` literally, then the named `keys` in order: `Enter`, `Escape`, `Tab`, `BTab`,
  `Space`, `BSpace`, `Up`, `Down`, `Left`, `Right`, `C-c`, `C-d`, `C-l`, `C-z`. Works on terminals
  and agent sessions.
- **prompt / answer**: `agent_prompt` returns the numbered choice prompt (permission, question) on an
  agent's screen right now, if any. `agent_answer` with `allow` presses Enter on the default option,
  with `deny` presses Escape, and only while such a prompt is showing; any other text is typed into the
  agent followed by Enter (a follow-up prompt).

**`GET /api/term/ws?id=<session>&cols=<n>&rows=<n>`** attaches to a session over a WebSocket (xterm.js
in the phone web app). `id` must be one of the host's own `tcon-…` sessions. Binary frames carry the
raw input and output bytes; the client may send a text frame `{"type":"resize","cols":80,"rows":24}`
or `{"type":"scroll","lines":10}` (positive = back to older output, at most 200). The attach draws on
the alternate screen, so the browser has no scrollback: the host scrolls instead, through tmux's copy
mode (left again before typed input and on disconnect), or, when a full-screen app runs in the pane,
with mouse-wheel reports or arrow keys.
The host closes the socket with code 1000 when the session ended. Closing the socket only detaches;
the session keeps running. Errors before the upgrade are `400` (bad id), `403` (wrong `Origin`,
terminals off), `404` (no such session) and `401`.

Every 30 s the host checks its agents: a task with `agent: running`, `blocked` or `planning`
whose `pane` is a `tmux:` session that no longer exists becomes `interrupted` (planners:
`idle`), the same meaning as on the desktop. When the host starts, it adopts tmux sessions
that are still running.

**Run queue.** Tasks with `agent: queued` start by themselves, in `run_queue` order, as the
board's settings allow (`maxAgents`, `runMode`, `batchSize`, `paused`, dependencies, `Files:` conflicts):
A task with `schedule: "window"` (`task_update` patch) only starts inside the board's time window
(`scheduleStart`, `scheduleEnd` as `HH:MM` host time, `scheduleDays`, 0 = Monday). When it closes the
host tells the agent to save, kills its tmux session after `scheduleGraceMin` minutes and queues the
card as `schedule: "paused"`; the next window resumes the session. `agent_start` and `agent_resume`
take a card off the schedule. A paired device may set `schedule` to `window` or `""`.

the host pumps the queue after `tasks_set_queue`, `tasks_save_settings`, `agent_stop`, a
`task_update` that sets `agent: queued`, and every 30 s. `queue_pump` does the same on request;
`oneShot` starts one task even while the queue is paused. A task that can't start becomes
`failed` with a log line. Plan streams (approved plans) are not pumped by the host yet.

**Small hosts.** Builds and test suites of parallel agents can swap or OOM a small VM, so the host
can run one heavy job at a time and keep memory free:

- `tcon-host serve --max-heavy-jobs N` (or the board setting `heavyJobs`; the flag wins on every
  board, `0` = no limit). Agents wrap builds, tests and installs in `tcon job -- <cmd>`; the command
  waits for one of N machine-wide slots (lock files in `~/.tcon/locks/heavy/`, shared by every
  project and board on the machine, freed when the job's process ends). Editing, reading and git are never held.
- With a limit, agents start under `nice -n 10` (Linux: also `ionice -c3`) and with `TCON_HEAVY_JOBS`,
  `TCON_TASK`, `CARGO_BUILD_JOBS`, `MAKEFLAGS=-j<n>` and `NODE_OPTIONS=--max-old-space-size=<MB>` set.
- Planners (`planning`) count against `maxAgents` like work agents on the host.
- Memory guard: the pump starts no agent while less than `minFreeMemMb` is free (`0` = automatic: 1500 MB on
  machines under 16 GB RAM, `-1` = off); `queue_pump` then returns the reason for every queued task in `waiting`.
  "Start next only" ignores it.
- `tcon job status` / the `jobs_status` tool show who holds a slot and who waits.

**Usage limits.** Every 30 s the host looks at the last 15 lines of each running agent's
terminal for Claude's limit message. On a hit the task becomes `limited`, the queue is paused
(unless you had paused it) and `agent.limited` is sent. After the reset time plus a minute
(one hour when the message has no time) the host types "Continue where you left off" into the
live terminal, or resumes the session, sets `running`, sends `agent.resumed` and unpauses the
queue if the limit paused it.

**Accounts.** `agents.accounts` in `~/.tcon/settings.json` lists extra Claude config dirs. A board
can switch between them at a limit (`autoSwitchAccount`), or be pinned to one with
`queue_account_set` / `tcon queue account <name>`: all its agents run there, it never switches, and
its queue waits while that account is limited or missing. A paired device needs the Terminal scope
to read or set the pin.

**Dead agents.** Every sweep (30 s) and on start, a `running` or `blocked` card, whoever started
it, becomes `interrupted` when no process on the machine has its session id on the command line
and its transcript (which must exist on this machine) has been quiet for 5 minutes. With
`resumeInterrupted: auto` the host resumes what it just found dead. While a desktop app runs,
the app does this for itself.

**`tcon` socket.** The host serves `~/.tcon/run/tcon.sock` while no desktop app does, so the
`tcon` command and MCP server can start, stop, resume and queue agents
(`docs/agent-interface.md`).

**Restart.** On start the host adopts live agent sessions, marks vanished ones `interrupted`,
and, with the board setting `resumeInterrupted: auto`, resumes the ones that have a Claude
session (once per host run; with `ask` it sends `agent.interrupted` and leaves them).

### Notifications

The host raises one `notify` event per state change of an agent or the run queue (a task going `blocked`, `failed`, `interrupted`, `limited` or to Review; usage reserve; queue stopped or drained; account switched; landing). The same list and wording as the desktop app (`src/notifyKinds.ts`; a test keeps them equal). Open apps show these from the event stream; for closed ones the host sends a Web Push (RFC 8030/8291/8292) straight to the browser's push service, outbound HTTPS only.

| Command | Arguments | Returns |
| --- | --- | --- |
| `push_public_key` | | `{ key }`: the VAPID public key to subscribe with (the pair is created on first use in `~/.tcon/push-vapid.json`, mode 0600) |
| `push_subscribe` | `{ endpoint, keys: {p256dh, auth}, label?, settings? }` | `{ device }`: stored in `~/.tcon/push-subscriptions.json` (0600). Endpoints must be public `https` addresses |
| `push_unsubscribe` | `{ endpoint }` | `{ removed }` |
| `notify_settings_get` | `{ device? }` | `{ kinds, defaults, devices: [{id,label,settings}], device }`: never endpoints or keys |
| `notify_settings_set` | `{ device?, kinds?: {kind: bool}, quiet?: {start,end,tz} \| null }` | `{ settings }`: a device's own, or the host defaults without `device` |
| `notify_test` | | `{ pushed }`: a test to every device and open app, whatever their settings |

Per kind and device: the device's setting, else the host default, else the kind's default (all on, so blocked is on). Quiet hours (minutes since midnight in the device's time, `tz` minutes east of UTC) silence everything. A subscription the push service reports gone (404/410) is dropped. The private key and the subscriptions never appear in logs or responses.

## `GET /api/events`

Server-Sent Events. A comment line is sent every 15 s as keep-alive.

| Event | Data |
| --- | --- |
| `hello` | `{}`: first event of a connection without a resume point; its `id` is where to resume from |
| `board-changed` | `{ "root": "/work/tCon" }`: files under `.tcon/` changed (debounced 300 ms); reload with `tasks_load` |
| `agent` | `{ "root", "id", "state" }`: the host started, stopped, resumed or reaped an agent; `state` is the new `agent` value |
| `agent.started`, `agent.exited`, `agent.limited`, `agent.resumed`, `agent.interrupted` | `{ "root", "id", … }`: agent terminal and usage-limit changes |
| `queue.released`, `stream.started`, `review.started`, `account.switched` | `{ "root", … }`: run queue, plan stream, review agent and account changes |
| `notify` | `{ "kind", "root", "project", "task", "title", "body", "url", "tag", "at", "host" }` (`host`: about work running on this host, not a desktop agent whose board synced here): something the user should know (see [Notifications](#notifications)) |
| `account.exhausted` | `{ "root" }`: every Claude account is limited |
| `code.stale` | `{ "root", "reason", "message" }`: a project's code couldn't be updated ([Project code](#project-code)) |
| `agent.output` | `{ "root", "id", "text" }`: the last 60 lines of a watched agent's terminal (`agent_watch`) |
| `host.update_available` | `{ "version", "current" }`: a newer release exists (once per version; with `--auto-update apply` only after it could not be installed for 24 h) |
| `host.updated` | `{ "from", "to" }`: an update or rollback was installed; the host restarts in a moment |
| `resync` | `{}`: the host can't replay what this client missed; reload everything (`/api/projects` + `tasks_load`) |

**Resuming.** Every event except `agent.output` and `resync` has an `id:` (increasing; a new
host run starts above the old one's). The host keeps the last 1024 events. Reconnect with
`Last-Event-ID: <id>` (browsers send it on their own retries) or `?since=<id>` (for a new
`EventSource`): the host first sends the events after that id, in order, then live ones, so
nothing is missed and nothing needs reloading. When the id is older than the journal, comes
from an earlier host run, or the client fell too far behind on a live stream, it gets `resync`
instead. `agent.output` is never replayed (the next one carries the current text anyway).

## `GET /api/term`

Desktop host mode only (`404` on the headless host). A WebSocket that follows a task's terminal:
`?root=<root>&id=<task id>&token=<token>`; needs the `terminal` scope. The host sends
`{"type":"reset"}`, then the last output as one binary frame, then live output as binary frames.
After `reset` the client clears its screen (a reset follows whenever the client fell behind).

| Client message | Effect |
| --- | --- |
| `{"type":"control"}` | Take control of this terminal (moves it from another device) |
| `{"type":"release"}` | Give it back |
| `{"type":"input","data":"…"}` | Type (controller only; else an `error` message) |
| `{"type":"resize","cols":…,"rows":…}` | Resize (controller only) |

Server text messages: `reset`, `control` (`{"holder": bool}`), `exit`, `error` (`{"message"}`).

## Desktop host mode

Settings → Remote in the desktop app runs this same server on loopback or the Tailscale address
(port 7878 by default). Differences from the headless host:

- `GET /api/projects` lists the projects open in the window that have a board; `root` (and any
  `path` argument) must be inside one of them.
- `agent_start`, `agent_stop`, `agent_resume` and `queue_pump` are handed to the desktop's own run
  queue and terminals; no tmux. `agent_start` / `agent_resume` return the task's current state
  (`alive: false`, `tmux: ""`); the change follows as `board-changed`.
- `agent_status` and `agent_tail` read the desktop's terminals.
- Extra read commands: `fs_list_dir`, `fs_read_text`, `project_files`, `project_search`, `git_status`,
  `git_log`, `git_branches`, `git_worktrees`, `git_diff`, `git_commit_details`, `git_commit_diff`
  (same arguments as the desktop's `invoke`).
- A `Host` header other than loopback, the bound address or a tailnet name gets `403`.
- The phone web app is served when the app finds its files (bundled `pwa/`, or `dist-pwa/` in a
  dev build); otherwise only the API.

## Paired devices

With host mode the token isn't the only way in. A device pairs once (the host user approves it and
picks a scope) and then opens sessions with its own key. Details: `docs/remote-security.md`.

| Request | Body | Result |
| --- | --- | --- |
| `POST /api/pair` | `{devicePublic, name, proof, signature}` (`PairRequest`) | `{id, name, fingerprint, expiresAt}`; approve it on the host |
| `POST /api/session` | `{deviceId, counter, timestamp, signature}` over `"tcon-session-v1"` | `{token, scope, expiresAt}` (12 h); `403` until approved |

Use the session token like the host token. Scopes per command:

| Scope | Commands |
| --- | --- |
| `view` | `tasks_load`, `agent_status`, `agent_queue_preview`, `GET /api/projects`, `/api/events`, the desktop's read commands |
| `tasks` | board writes (`task_*`, `tasks_init`, `tasks_set_queue`), `agent_start/stop/resume`, `queue_pump`; task patches limited to title, status, priority, labels, description, log and `agent: queued \| idle` |
| `terminal` | `agent_tail`, `tasks_save_settings` (board settings hold shell commands), `GET /api/term`, the desktop's `fs_write_text` (`path`, `content`; existing files only) |

## Static files

With `--web <dir>`, other paths serve files from that folder, and paths without a matching
file get `index.html` (single-page app fallback). Static files need no token.

### Phone web app

`npm run build:pwa` builds the phone app (`pwa/`, `src/pwa/`) into `dist-pwa/`; `tcon-host serve --web dist-pwa` serves it. `npm run dev:pwa` runs it with Vite and proxies `/api` to `http://127.0.0.1:8787` (`TCON_HOST_URL` overrides; start the host with `--allow-origin http://localhost:5173`). The service worker caches the app shell only, never `/api/*` or `/term/*`. The build stamps its version (`package.json`) into `sw.js` (cache name `tcon-shell-<version>`), `index.html` (`<meta name="tcon-version">`) and `version.json`; the host reports that file as `webVersion`.
