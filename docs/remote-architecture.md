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

## Phone app (`src/pwa/`, T-45)

`npm run build:pwa` (`vite build --mode pwa`, part of `npm run build`) builds `pwa/index.html` + `src/pwa/` into
`dist/pwa/`, which Tauri embeds; the host serves it at `/pwa/` on the same origin as `/ws`. The bundle must not
contain Tauri code: it only takes *types* from `src/transport.ts` and `src/tasks/types.ts`.

- `protocol.ts` / `device.ts`: the device side of `auth.rs` (pair proof, signed requests) on WebCrypto Ed25519. The key
  is non-extractable in IndexedDB; it needs a secure context, so plain `http://100.x` shows an explanation instead of
  pairing. `tests/pwaProtocol.test.ts` and `the_browser_request_format_matches` (Rust) pin the same signed vector.
- `client.ts`: signed calls, events, binary terminal frames, reconnect; `client.transport()` fits `setTransport`.
- `store.ts`: boards per project (`projects.list` + `tasks_load`, refreshed on `fs-changed`), live `pane-status`, "needs you".
- `Approval.tsx` reads a blocked agent's screen through a headless xterm and answers with Enter / Esc / a typed line;
  `TerminalView.tsx` is the full terminal. Both need the `terminal` scope.
- `public/sw.js` caches the app shell only. Alerts are in-app (Notification API while open); Web Push needs a push
  service (relay, T-43 follow-up). Not done yet: pausing the queue, planning, passkey unlock, and host-side commands for them.

## Adding things

- New command: register it in `generate_handler!` (desktop). Remote? Allowlist it and add a dispatch arm.
- New event: emit it with `events::emit` / `emit_to_main`; listen with `listen` from `src/transport.ts`.
