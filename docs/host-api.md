# tcon-host HTTP API

`tcon-host` is tCon's headless server (`crates/tcon-host`). It reads and writes the task boards
of the projects under a work folder and runs Claude agents in `tmux`, so agents keep working
without the desktop app. The phone web app (T-62) is its first client.

Status: **experimental**. The API follows the desktop app's Tauri commands, so the web app
can reuse the same types (`src/tasks/types.ts`).

```
tcon-host serve [--bind 127.0.0.1:8787] [--work /work] [--web <dir>] [--allow-origin <origin>]…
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

`EventSource` can't send headers, so `GET /api/events` also accepts `?token=<token>`.

- A request that carries an `Origin` header must come from the origin the page was served
  from (`http(s)://<Host>`), or from one passed with `--allow-origin` (e.g. the Vite dev server).
  Others get `403`. Requests without `Origin` (curl, native clients) only need the token.
- A missing or wrong token gives `401`. After 10 failures from one IP within a minute, that
  IP gets `429` for the rest of the minute, even with the right token. Behind a local proxy
  (`tailscale serve`) every client has the proxy's IP, so the limit applies to all of them.

Device pairing (T-41) will replace the token later.

## Errors

Non-2xx responses have a JSON body `{"error": "message"}`.

| Status | Meaning |
| --- | --- |
| 400 | Bad JSON, missing/invalid args, or the command failed (`error` says why) |
| 401 | Missing or wrong token |
| 403 | Foreign `Origin`, or `root` outside the work folder |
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
path of a project; it must be inside the work folder.

Only the commands below exist; anything else gives `404`.

### Dashboard

| Command | Args | Result |
| --- | --- | --- |
| `dashboard_get` | `roots?: string[]` (default: every project), `thresholds?: { staleDays, reviewDays, inboxDays }` | `Overview`: `projects` (counts per column, `needsYou`, `attention`, paused state), `needsYou` / `running` (card refs), `attention`, `totals`, `wip`, `throughput`, `cycleHours`, `paused`, `recent` |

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
| `queue_pump` | `root, oneShot?: boolean` | `{ started: string[], failed: [id, reason][], waiting: { [id]: reason } }` |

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

Every 30 s the host checks its agents: a task with `agent: running`, `blocked` or `planning`
whose `pane` is a `tmux:` session that no longer exists becomes `interrupted` (planners:
`idle`), the same meaning as on the desktop. When the host starts, it adopts tmux sessions
that are still running.

**Run queue.** Tasks with `agent: queued` start by themselves, in `run_queue` order, as the
board's settings allow (`maxAgents`, `runMode`, `batchSize`, `paused`, dependencies, `Files:` conflicts):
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
queue if the limit paused it. Not on the host yet: usage reserve and switching accounts.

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
| `notify` | `{ "kind", "root", "project", "task", "title", "body", "url", "tag", "at" }`: something the user should know (see [Notifications](#notifications)) |
| `account.exhausted` | `{ "root" }`: every Claude account is limited |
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

## Static files

With `--web <dir>`, other paths serve files from that folder, and paths without a matching
file get `index.html` (single-page app fallback). Static files need no token.

### Phone web app

`npm run build:pwa` builds the phone app (`pwa/`, `src/pwa/`) into `dist-pwa/`; `tcon-host serve --web dist-pwa` serves it. `npm run dev:pwa` runs it with Vite and proxies `/api` to `http://127.0.0.1:8787` (`TCON_HOST_URL` overrides; start the host with `--allow-origin http://localhost:5173`). The service worker caches the app shell only, never `/api/*` or `/term/*`. The build stamps its version (`package.json`) into `sw.js` (cache name `tcon-shell-<version>`), `index.html` (`<meta name="tcon-version">`) and `version.json`; the host reports that file as `webVersion`.
