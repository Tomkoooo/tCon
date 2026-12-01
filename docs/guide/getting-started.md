# Getting started

**What you'll get:** tCon installed, a project open, and a Claude Code session running in it.

## Before you start

- [Claude Code](https://docs.claude.com/en/docs/claude-code): the `claude` command must work in your terminal.
- `git`.

## Install

1. Download the latest build from [Releases](https://github.com/Tomkoooo/tCon/releases/latest).
2. macOS: open the `.dmg` and drag tCon to Applications. Linux: use the `.AppImage`, `.deb` or `.rpm`.
3. macOS builds are not notarized yet. On first launch, right-click the app and choose **Open**. Or run:

   ```bash
   xattr -dr com.apple.quarantine /Applications/tCon.app
   ```

tCon updates itself from GitHub Releases after that. Windows is not supported yet.

## Open a project

1. Press **⌘T** and pick a folder. It opens as a tab and comes back after a restart.
2. Press **⇧⌘C** to start Claude in the project.
3. Sign in when Claude asks. Add more accounts later: see [Claude sessions and accounts](claude-and-accounts.md).

The tab shows what the session is doing: working, needs you, done or error. Press **⌘J** to jump to the session that needs you.

## Capture a task

1. Press **⇧⌘A**, type a line and press Enter. Use `#label` and `!high` in the title to set a label and priority.
2. Press **⇧⌘B** to open the board.
3. Select the card and choose **Let Claude work on this**.

Details: [Tasks and agents](tasks-and-agents.md).

## Next

- [Projects and terminals](projects-and-terminals.md)
- [Keyboard shortcuts](shortcuts.md)
- Press **F1** in tCon for the built-in Help.

![tCon with a Claude Code session in the terminal panel, an editor, and the git graph](../screenshots/hero.png)
