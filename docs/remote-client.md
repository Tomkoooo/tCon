# Remote workspace: open a project that lives on another tCon

From a laptop, open a project that is open on your main computer and use the editor, source control
views, search and the board as if it were local (like VS Code Remote). Claude sessions and terminals
stay on the host; nothing is synced.

The host is another tCon with **Settings → Remote** switched on (host mode, [Host HTTP API](host-api.md)).
This computer is a paired device of it, the same as the phone app, so the host's scopes and limits apply.

```
 webview ──invoke──► src/transportTauri.ts ──(args name tcon-remote://…)──► remote_call (Rust)
                                                                              │ strip the prefix,
                                                                              │ session token of this device
                                                                              ▼
                                   POST http://<host>:7878/api/rpc/<command>   (tcon-host, host mode)
                                   GET  http://<host>:7878/api/events          (SSE: board-changed, agent)
```

The webview never opens a network connection (CSP). It keeps calling `invoke`; the Rust client
(`src-tauri/src/remote/client.rs`) does all HTTP.

## Virtual paths

A remote project's root is `tcon-remote://<hostId>/<absolute path on the host>`; `hostId` is the first 12 hex
characters of the host's key fingerprint. Everything else is ordinary string handling, so the file tree, git, search
and board code is unchanged. `src/remote/paths.ts` (frontend) and `remote/client.rs` (Rust) translate:

- Arguments: every string with the prefix is replaced by the host's path (never inside `content`). A call names one host.
- Replies: absolute paths under the keys `path`, `root`, `worktree` and `paths` get the prefix back; relative paths
  (git file lists, search hits) stay relative. Task `paneId`s are blanked: they name terminals on the host, and this
  desktop's agent runtime must not take a running host agent for one whose terminal closed.
- Events: `board-changed` and `agent` from the host become a local `fs-changed` for the board's folder, so the board reloads.

## Routing

`client::route(cmd)` classifies every registered command:

| Route | Commands | For a remote folder |
| --- | --- | --- |
| host | tcon-host's board and agent commands, the desktop's read commands (`REMOTE_COMMANDS`) and `fs_write_text` | sent to the host |
| no-op | `fs_watch`, `fs_unwatch`, `recent_touch`; `plans_load` and `task_worktree_list` answer `[]` | answered here |
| local | clipboard, dialogs, settings, accounts, updater, browser, terminals, git changes, worktrees, … | refused: "isn't available for projects on another tCon yet" |

A cargo test (`every_command_is_routed`) fails when a new command isn't classified.

Agents of a remote board run on the host: the board's buttons call the host's `agent_start` / `agent_stop` /
`agent_resume` / `queue_pump`, and this desktop's runtime (reaping, auto-pickup, queue pump, PR checks) skips remote
boards. The host pumps its own queue when its board changes.

## Pairing and access

1. On the host: **Settings → Remote**, switch on remote access, **Create pairing link**.
2. Here: **Settings → Remote hosts → Connect to a host**, enter the host's address (for example
   `http://<tailnet-ip>:7878`) and the `tcon-pair:v1:…` link. The host key is pinned from the link.
3. On the host, approve this device (compare the fingerprint) and pick the access level:
   - *View*: files, git and search read, the board read.
   - *Tasks*: plus create, edit, queue, start and stop tasks (only the fields a device may patch).
   - *Terminal*: plus save files and see agents' recent output. You type a code on the host to grant it.

This device's key per host is kept in `~/.tcon/remote/hosts.json` (mode 0600); only Rust reads it. It signs one
session request per 12 hours (`POST /api/session`); the counter is saved before each signature.

## Connection

- **Status**: waiting for approval / connecting / online / reconnecting / access refused / disconnected, with latency
  (a small request every 10 s) in the status bar, a dot and the host name on the project tab.
- **Resilience**: a lost event stream, or a ping that can't reach the host, reconnects with backoff (2 s … 30 s).
  Calls fail with a readable message while the host is away, and the open boards, git and file views reload when it
  is back. A host that revoked or expired this device is reported and not retried; **Connect** tries again.
  Agents keep running on the host either way.

## Limits

- No new terminals on the host and no typing into its terminals from here. With the Terminal access level the project
  panel shows the recent output of the host's agents (`agent_tail`, refreshed every 3 s).
- Git changes (stage, commit, push) and new files: the host only lets devices save files that exist.
- The built-in browser can't reach the host's `localhost` (port forwarding is a later task).
- Dropping files into a remote terminal needs an upload feature (later).
- Plans and agent worktrees of a remote board aren't shown.
- The host only pushes board changes; the file tree and git views of a remote project refresh every 15 s.
- Host paths are Unix-style (`/…`); a Windows host isn't supported yet.
