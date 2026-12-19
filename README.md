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

### Projects, terminals and Claude status

Each project is a tab with terminal splits, an editor and a file tree. Group tabs into project folders.
Every Claude Code session shows whether it is working, waiting for you or done: on its tab, in the
status bar and on the Dock icon. **⌘J** jumps to the session that needs you.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/workbench-light.png">
  <img src="docs/screenshots/project-folders.png" alt="A project folder menu over the git panel, with an editor and a Claude Code session in the terminal" width="900">
</picture>

### Task board and agents

Tasks are Markdown files in `.tcon/tasks/`, so they live next to your code. Each card has a plan, a progress log
and a verification section. Choose **Let Claude work on this**: an agent plans the task, implements it, runs your
checks and commits, in its own git worktree if you want.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/tasks-board-light.png">
  <img src="docs/screenshots/task-detail.png" alt="Task board with a task open: status, agent, branch, plan, progress log and verification" width="900">
</picture>

- **Run queue:** queue tasks and let them start on their own. Run them one by one, in batches, or as many
  as are safe in parallel, with dependencies, a limit on agents at a time and a usage reserve for your 5-hour and weekly limits.
- **Plans:** plan several tasks at once. tCon groups them into phases that run in order and streams that run in parallel, each stream on one branch.
- **Review agent:** reviews finished work, sends failures back to the task until they pass, and lands verified work as a pull request or a push to the base branch.
- **Ship agent:** once every card is through, checks everything together and follows GitHub.
- **Usage limits:** when Claude hits a limit, tCon pauses the queue, can switch to another Claude account, and resumes the agent after the reset.
- **Dashboard:** open tasks, running and stuck agents, and throughput across all projects.

<img src="docs/screenshots/run-queue.png" alt="Run queue panel: run mode, agents at a time, usage reserve, worktree per task and review agent settings" width="900">

### Quick panel

**⌥⇧Space** opens a task panel from any app. Type a title with `#labels` and `!priority`, pick the project and press Enter.

<img src="docs/screenshots/quick-panel.png" alt="Quick panel adding a task with a label and priority to one of five projects" width="680">

### Git

Stage and commit, switch branches, manage worktrees, and browse a commit graph colored by sync state.
**Branches & worktrees** lists every task worktree and `tcon/*` branch with its size and whether it is merged, so you can clean up.

<img src="docs/screenshots/git-graph.png" alt="Source control panel with a commit graph and a commit open with its diff" width="900">

### Browser

Built-in browser tabs open your dev servers, which tCon detects from terminal output. **tCon Chrome** is your
real Google Chrome in a separate profile, with DevTools, extensions such as Claude in Chrome, and logins that persist.

<img src="docs/screenshots/browser.png" alt="Browser panel listing a detected dev server, with the site open in a built-in tab" width="900">

### Accounts, usage and settings

Use several Claude accounts and switch between them without signing in again. The usage chip shows how much of
your 5-hour limit is used and when it resets. Themes come from VS Code, and you can also use VS Code keybindings.
**Sync** exports settings, keybindings and the project list as an encrypted text you import on another device.

<img src="docs/screenshots/usage-chip.png" alt="Account menu with the 5-hour usage chip and account actions" width="900">

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/settings-light.png">
  <img src="docs/screenshots/settings.png" alt="Settings window" width="900">
</picture>

### `tcon` command and MCP server for Claude

Claude sessions can work the board themselves. Install the command in Settings → Claude integration, which also adds
the MCP server to each of your Claude accounts.

```bash
tcon tasks list              # the board, as text or --json
tcon queue add T-12          # queue a task; the app starts it
tcon plan T-1 T-2 T-3        # plan several tasks
tcon agent status            # what each agent is doing
tcon doctor                  # check that Claude can reach tCon, with fixes
tcon mcp                     # MCP server over stdio
```

Commands that only read or edit task files work with the app closed. Commands that start agents need the app running.
See [Agent interface](docs/agent-interface.md).

### Phone app and headless host (experimental)

`tcon-host serve` runs the boards and the agent queue without a window, for example in a container. The phone
web app works your boards over Tailscale: read cards, move them, and start or stop agents.
See [Phone app](docs/phone.md) and [Self-hosting](docs/self-hosting/README.md).

### Help

Press **F1** for the built-in Help, including what's new in each release.

<img src="docs/screenshots/help.png" alt="Built-in Help page" width="900">

## Documentation

| | |
| --- | --- |
| [User guide](docs/README.md#use-tcon) | Every feature, one task per page |
| [Agent interface](docs/agent-interface.md) | `tcon` command, MCP tools, what agents can do |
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

Agents that keep running when the desktop window is closed, a plugin API, notarized macOS builds, and device pairing for the remote host.

## Contributing

Issues and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md). [CLAUDE.md](CLAUDE.md) holds the rules AI agents follow in this repo.

## License

[MIT](LICENSE)
