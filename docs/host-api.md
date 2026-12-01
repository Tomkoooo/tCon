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

## `GET /api/projects`

The folders directly under the work folder that contain a `.tcon` folder.

```json
[{ "name": "tCon", "root": "/work/tCon" }]
```

## `POST /api/rpc/<command>`

Body: a JSON object with the command's arguments (camelCase, like the desktop's `invoke`
calls). Response: the command's result as JSON. Every command takes `root`, the absolute
path of a project; it must be inside the work folder.

Only the commands below exist; anything else gives `404`.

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

**Usage limits.** Every 30 s the host looks at the last 15 lines of each running agent's
terminal for Claude's limit message. On a hit the task becomes `limited`, the queue is paused
(unless you had paused it) and `agent.limited` is sent. After the reset time plus a minute
(one hour when the message has no time) the host types "Continue where you left off" into the
live terminal, or resumes the session, sets `running`, sends `agent.resumed` and unpauses the
queue if the limit paused it. Not on the host yet: usage reserve and switching accounts.

**Restart.** On start the host adopts live agent sessions, marks vanished ones `interrupted`,
and, with the board setting `resumeInterrupted: auto`, resumes the ones that have a Claude
session (once per host run; with `ask` it sends `agent.interrupted` and leaves them).

## `GET /api/events`

Server-Sent Events. A comment line is sent every 15 s as keep-alive.

| Event | Data |
| --- | --- |
| `board-changed` | `{ "root": "/work/tCon" }`: files under `.tcon/` changed (debounced 300 ms); reload with `tasks_load` |
| `agent` | `{ "root", "id", "state" }`: the host started, stopped, resumed or reaped an agent; `state` is the new `agent` value |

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
| `view` | `tasks_load`, `agent_status`, `GET /api/projects`, `/api/events`, the desktop's read commands |
| `tasks` | board writes (`task_*`, `tasks_init`, `tasks_set_queue`), `agent_start/stop/resume`, `queue_pump`; task patches limited to title, status, priority, labels, description, log and `agent: queued \| idle` |
| `terminal` | `agent_tail`, `tasks_save_settings` (board settings hold shell commands), `GET /api/term`, the desktop's `fs_write_text` (`path`, `content`; existing files only) |

## Static files

With `--web <dir>`, other paths serve files from that folder, and paths without a matching
file get `index.html` (single-page app fallback). Static files need no token.

### Phone web app

`npm run build:pwa` builds the phone app (`pwa/`, `src/pwa/`) into `dist-pwa/`; `tcon-host serve --web dist-pwa` serves it. `npm run dev:pwa` runs it with Vite and proxies `/api` to `http://127.0.0.1:8787` (`TCON_HOST_URL` overrides; start the host with `--allow-origin http://localhost:5173`). The service worker caches the app shell only, never `/api/*` or `/term/*`.
