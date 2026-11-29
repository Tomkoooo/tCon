# Remote workspace: open a project that lives on another tCon (T-44)

From a laptop, open a project hosted on your main computer and use the editor, source control,
search and the board as if it were local (like VS Code Remote). Claude sessions and terminals stay
on the host; nothing is synced.

```
 webview ──invoke──► src/transport.ts ──(args name tcon-remote://…)──► remote_call (Rust)
                                                                          │ strip prefix, sign with this device's key
                                                                          ▼
                                                      ws://host:7878/ws  (T-42 host protocol, docs/remote-security.md)
```

The webview never opens a network connection (CSP). It keeps calling `invoke`.

## Virtual paths

A remote project's root is `tcon-remote://<hostId>/<absolute path on the host>`; `hostId` is the first 12 hex
characters of the host's key fingerprint. Everything else is ordinary string handling, so file tree, git, search
and tasks code is unchanged. `src/remote/paths.ts` (frontend) and `remote/client.rs` (Rust) do the translation:

- Arguments: every string with the prefix is replaced by the host's path. A call can name one host only.
- Replies and events: absolute paths under the keys `path`, `root`, `worktree`, `paths` get the prefix back.
  Relative paths (git file lists, search hits) stay relative.

## Routing

`client::route(cmd)` classifies every registered command: **host** (`REMOTE_COMMANDS` in `remote/commands.rs`),
**no-op** (`fs_watch`/`fs_unwatch` for remote folders; the host already watches and pushes events), or
**local** (clipboard, dialogs, settings, accounts, updater, the built-in browser, local terminals, …).
A cargo test fails when a command is in neither list, so new commands must be classified.
A local-only command called with a remote path returns "not available on a remote host yet".

The host exposes reads to every device; `fs_write_text` and `git_op` need the `terminal` scope (they can run code
on the host, the same power as a terminal). Task creation and updates need `tasks`.

## Connection

- **Pairing** (Settings → Remote hosts → Connect to host…): address + the one-time link from the host's
  Settings → Remote → "Create pairing link". The host user approves; the code shown here is typed there for
  `terminal` access. The host key is pinned from the link.
- **Keys**: this device's key per host is kept in `~/.tcon/remote/hosts.json` (mode 0600), only Rust reads it.
  The request counter is persisted and restarts above the last saved value.
- **Status**: online / connecting / reconnecting / access removed / disconnected, with latency (WebSocket ping every
  5 s) in the status bar, a dot and the host name on the project tab.
- **Resilience**: a lost connection retries with backoff (1 s … 30 s). Calls fail fast with a readable message while
  away, and the views reload when the host is back. Terminals attached with `remote_pane_attach` are re-attached and
  replayed (the `remote-pane-reset` event tells the view to clear first). A host that revoked this device is
  reported ("access removed by the host") and not retried. Agents keep running on the host either way (T-13).

## Limits (stated in the UI)

- No new terminals on the host: the host protocol attaches to existing terminals only. `remote_pane_*` commands are
  in place for it; spawning is planned with the headless host (T-61). Claude sessions are started on the host.
- The built-in browser cannot reach the host's `localhost` (port forwarding is a later task).
- Dropping files into a remote terminal needs an upload feature (later).
- Plain `ws://` only (Tailscale/WireGuard or loopback tunnels); TLS/Noise comes with the LAN/relay work (T-43/T-45).
- File watching is the host's: file tree and git refresh on events from folders the host has open, plus a 15 s git poll.
- A message to the host may be up to 512 KiB, so saving a file larger than that fails with a clear message.
- Host paths are Unix-style (`/…`); a Windows host is not supported yet.
