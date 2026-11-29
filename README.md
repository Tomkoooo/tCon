<p align="center">
  <img src="assets/icons/tcon_icon.svg" width="96" alt="">
</p>

<h1 align="center">tCon</h1>

<p align="center">
  A desktop workspace for running Claude Code across many projects at once.
</p>

<p align="center">
  <a href="https://github.com/Tomkoooo/tCon/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Tomkoooo/tCon?include_prereleases&label=release"></a>
  <a href="https://github.com/Tomkoooo/tCon/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Tomkoooo/tCon/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue"></a>
</p>

<p align="center">
  <img src="docs/screenshots/hero.png" alt="tCon with a Claude Code session in the terminal panel, an editor, and the git graph in the sidebar" width="900">
</p>

tCon puts each project in a tab with its own terminals, editor, git panel and task board. Claude Code
sessions report whether they are working, waiting for you or done, so you can run several of them and
only switch when one needs you. Hand a task to an agent, and watch it from your phone.

> **Status: alpha.** tCon is developed on macOS and is new. Expect rough edges. Linux and Windows builds
> are published but less tested. Bug reports are very welcome.

## Install

Download the latest build from [Releases](https://github.com/Tomkoooo/tCon/releases/latest):

| Platform | File |
| --- | --- |
| macOS, Apple Silicon | `tCon_<version>_aarch64.dmg` |
| macOS, Intel | `tCon_<version>_x64.dmg` |
| Linux (x86_64) | `.AppImage`, `.deb` or `.rpm` |
| Windows (x86_64) | `tCon_<version>_x64-setup.exe` |

The macOS builds are not notarized yet. On first launch, right-click the app and choose **Open**, or run:

```bash
xattr -dr com.apple.quarantine /Applications/tCon.app
```

The Windows installer is not code-signed yet, so SmartScreen shows "Windows protected your PC": click **More info**, then **Run anyway**.
Terminals start PowerShell 7 (`pwsh`) if it is installed, else Windows PowerShell, else `cmd.exe` (set `"terminal.shell"` in `~/.tcon/settings.json` to choose another shell; agents need PowerShell).

**Requirements:** [Claude Code](https://docs.claude.com/en/docs/claude-code) (`claude` on your `PATH`) and `git`.
tCon updates itself from GitHub Releases after that.

## Get started

1. **Open a project** with **⌘T** and pick a folder.
2. **Start Claude** with **⇧⌘C**. **⌘J** jumps to whichever session needs you.
3. **Capture a task** with **⇧⌘A**, open the board with **⇧⌘B**, and choose **Let Claude work on this**.

Press **F1** inside tCon for the built-in Help. The full walk-through is in [Getting started](docs/guide/getting-started.md).

## What you get

- **Projects and terminals:** tabs with splits, an editor, and Claude status on every tab, in the status bar and on the Dock.
- **Task board and agents:** Markdown tasks in `.tcon/tasks/`; Claude plans, implements, checks and commits; a run queue with limits and a usage reserve.

  <img src="docs/screenshots/tasks-board.png" alt="Task board with Inbox, Todo, In Progress, Review and Done columns" width="760">

- **Quick panel:** **⌥⇧Space** adds a task from any app.
- **Git:** stage, commit, branches, worktrees and a commit graph colored by sync state.
- **Browser:** built-in tabs, plus a real Chrome profile that Claude can drive.
- **Accounts and themes:** several Claude accounts, VS Code themes and keybindings.
- **Self-hosted host and phone app:** run agents on a server, use them from your phone over Tailscale.

## Documentation

| | |
| --- | --- |
| [User guide](docs/README.md#use-tcon) | Every feature, one task per page |
| [Phone app](docs/phone.md) | Install and use the web app |
| [Self-hosting](docs/self-hosting/README.md) | Run the host in a container behind Tailscale |
| [Architecture](docs/architecture/overview.md) | Crates, agents, remote access, security model |
| [Contributing](docs/contributing/setup.md) | Set up, checks, releases |

## Security

tCon does not store Claude credentials; Claude Code keeps them in the macOS Keychain (or a file on Linux and Windows). Settings → Security audits where each
account's login lives. See [SECURITY.md](SECURITY.md) for the threat model and how to report a vulnerability.

## Known limitations

- Windows: the installer is unsigned, the built-in Chrome profile import is macOS/Linux only, and shared account files are copied instead of linked.
- macOS builds are not notarized yet.
- Built-in browser tabs use the system WebView, so Chrome extensions only work in tCon Chrome.
- On Linux, the global shortcut and tray icon need X11.

## Roadmap

A plugin API, notarized macOS builds, and device pairing for the remote host.

## Contributing

Issues and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md). [CLAUDE.md](CLAUDE.md) holds the rules AI agents follow in this repo.

## License

[MIT](LICENSE)
