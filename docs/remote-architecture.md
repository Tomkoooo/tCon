# Remote architecture

tCon runs the same UI and the same Rust code locally and against a remote host (headless server,
container, phone). Three layers, with two seams between them.

```
 clients            transport                      core
 ───────            ─────────                      ────
 desktop UI   ──►   src/transport.ts   ──Tauri──►  #[tauri::command] fns (generate_handler!)
 phone PWA    ──►   WebSocket (later)  ──WS─────►  remote::dispatch (allowlist)
                                                   │
 UI ◄── listen ◄── events ◄── EventSink ◄──────────┘  pty, fs watchers, …
```

## Layers

- **Core** (`src-tauri/src/`): pty, fs, git, search, tasks, sessions, agent worktrees. Doing the work
  is separate from how it is called. The planned `tcon-core` crate (T-60, T-64) collects it without a
  `tauri` dependency; until then the seams below keep Tauri types out of the code that will move.
- **Transport**: how a call or an event crosses a process boundary.
  - Frontend: `src/transport.ts` exports `invoke`, `listen` and `Channel`. **No other file may import
    `@tauri-apps/api/core` or `/event`.** A remote client calls `setTransport()` once at startup with
    a WebSocket implementation of the same two functions.
  - Backend, commands: desktop uses `generate_handler!`; a host uses `remote::dispatch(cmd, args)`.
  - Backend, events: code emits through `events::EventSink` (`emit`, `emit_to_main`), never through
    `AppHandle`. The desktop wires `TauriSink`; a host wires a sink that also broadcasts to clients.
- **Clients**: the desktop webview and, later, the phone app. They share all UI code.

## The allowlist rule

Remote clients reach **only** `remote::REMOTE_COMMANDS`, an explicit list, not "all commands minus a
few". Rules:

1. A new command is desktop-only until someone adds it to `REMOTE_COMMANDS` *and* a `dispatch` arm.
2. Never remote: credentials and auth (`claude_auth_*`, `account_*`), `setting_*`, the updater, app
   icon, clipboard, dialogs, security fixes, theme/config file access, `git_op`, anything that writes
   outside a project.
3. `dispatch` repeats the filesystem policy (`security::check_fs_access`) for every path a client sends.
4. Tests in `remote.rs` fail when an allowlisted name isn't in `generate_handler!`, appears in the
   `NEVER_REMOTE` list, or has no dispatch arm, and when a non-allowlisted name is accepted.

Arguments and results are the same camelCase JSON the frontend already sends to `invoke`, so a
remote `invoke` needs no mapping.

Status: the allowlist is reads (fs list/read, project files/search, git reads) plus one write,
`fs_write_text` (`REMOTE_WRITE_COMMANDS`), which needs the `terminal` scope: a device that may type into
terminals may as well save a file, and the remote workspace (T-44, `docs/remote-client.md`) needs it to edit.
Host mode in the desktop app (T-42) offers the reads to paired devices with the `view` scope next to
tcon-host's board and agent commands, with every path confined to a project open in the window
(`Desktop::extra_scope` / `call`); that check needs the path to exist, so devices can't create files.

## Terminals

`pty_spawn` streams output through a Tauri `Channel`. Over a remote transport the host sends the same
bytes as binary WebSocket frames tagged with the pane id; input (`pty_write`, `pty_resize`) goes back
as commands. Status events (`pane-status`, `pane-cwd`, `pane-exit`, …) are ordinary events through the
`EventSink`. In host mode a device follows a task's terminal over `GET /api/term` (WebSocket): replay
from tcon-core's ring buffer, then a bounded tap (`PtyManager::attach`). Rules: `docs/remote-security.md`
("Terminal access").

## Adding things

- New command: register it in `generate_handler!` (desktop). Remote? Allowlist it and add a dispatch arm.
- New event: emit it with `events::emit` / `emit_to_main`; listen with `listen` from `src/transport.ts`.
