# Architecture overview

**What you'll get:** a map of the code, so you know where a change belongs.

tCon is a [Tauri 2](https://tauri.app) desktop app (React + TypeScript frontend, Rust backend) and a headless server that shares its core.

```
                     +--------------------+
  desktop window --> | src-tauri (Tauri)  | --\
                     +--------------------+    \     +-----------------+
                                                 >--> | crates/tcon-core |
  phone (PWA) --HTTP--> crates/tcon-host ------/      +-----------------+
```

## Folders

| Path | What it is |
| --- | --- |
| `src/` | Desktop frontend: React, zustand stores, xterm.js, CodeMirror |
| `src/pwa/` | The phone web app. It talks HTTP to `tcon-host` and does not import Tauri |
| `src/api.ts`, `src/transport.ts` | Every call to the backend goes through these typed wrappers; the transport is Tauri IPC on the desktop and HTTP on the phone |
| `src-tauri/` | The desktop app: thin `#[tauri::command]` wrappers and desktop-only code (PTY, browser webviews, tray, themes) |
| `crates/tcon-core/` | Logic a headless host can use: task board, agent prompts, sessions, worktrees, terminal-output parsing. Never depends on `tauri` |
| `crates/tcon-host/` | The headless server: HTTP board API, SSE events, tmux agent runner |
| `deploy/devbox/` | The container image for a self-hosted host |
| `pwa/` | Web app shell: `index.html`, manifest, service worker |

## Layer rules

1. `tcon-core` and `tcon-host` must not depend on `tauri`, `wry`, `webkit2gtk` or `gtk`. CI builds them without those libraries to prove it.
2. Put logic a headless host could use in `tcon-core`. Keep `src-tauri` to wrappers and desktop-only code.
3. The frontend calls the backend only through `src/api.ts`. Components do not call `invoke` directly.
4. `src/pwa` imports no `@tauri-apps/*` package.
5. State lives in zustand stores, owned by the feature folder (`src/store/`, `src/tasks/`, `src/browser/`, `src/theming/`).

## Data on disk

| Where | What |
| --- | --- |
| `<project>/.tcon/tasks/T-n.md` | One task per Markdown file, with frontmatter. The protocol is `.tcon/PROTOCOL.md` |
| `<project>/.tcon/board.json` | Column order and board settings |
| `~/.tcon/settings.json`, `keybindings.json`, `custom.css` | User configuration. All reload live |
| `~/.tcon/host-token` | The host's bearer token (mode 0600) |
| `~/.claude-accounts/<id>` | One Claude config directory per extra account |

Files are the source of truth. The apps watch them, so an agent that edits a task file updates every open board.

## Desktop backend modules

| Module | Responsibility |
| --- | --- |
| `pty.rs` | Terminal sessions |
| `git.rs` | Status, log graph and git operations (libgit2 plus the git CLI) |
| `fs.rs` | File I/O and a debounced recursive watcher |
| `tasks.rs` | Commands over the `tcon-core` task store |
| `cli.rs`, `security.rs` | Claude account login/logout and credential audits |
| `browser/` | Built-in webviews and Chrome control over the DevTools protocol |
| `background.rs` | Tray, global shortcut and the quick panel window |
| `themes.rs`, `db.rs` | VS Code theme discovery; SQLite for workspace state |

## Read next

[Agents](agents.md) · [Remote access](remote.md) · [Security model](security.md) · [Development setup](../contributing/setup.md)
