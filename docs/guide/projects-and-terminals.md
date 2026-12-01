# Projects and terminals

**What you'll get:** one tab per project, each with its own terminals, editor and layout.

## Projects

1. Press **⌘T** to open a folder as a project tab.
2. Switch with a click, or jump by number. Tabs and layouts are restored on relaunch.
3. Right-click a tab for **Project Settings…**, **Rename…** or **Close Project**. Closing asks first if sessions are still running.

Project settings hold the name, colour, account, Claude model, dev server URL and environment variables.
Add `KEY=value` lines under **Environment variables**. They apply to new terminals.

## Terminals

| Do this | Shortcut |
| --- | --- |
| New terminal | **⇧⌘T** |
| New Claude terminal | **⇧⌘C** |
| Split right / down | **⌘D** / **⇧⌘D** |
| Show or hide the panel | **⌃\`** |

Dock the panel at the bottom, top, left or right with the **Layout** button at the bottom of the activity bar.
Font, size, line height, cursor and scrollback are in **Settings → Terminal**.

## Editor

- Click a file in the Explorer (**⇧⌘E**) for a preview tab. Double-click or edit it to keep it open.
- Split the editor into up to four groups.
- Markdown files have edit, split and preview modes.
- When another program changes an open file, tCon reloads it, or asks first if you have unsaved edits.

## If something is wrong

- `claude: command not found`: terminals start a login shell. Add Claude Code's install folder to `PATH` in `~/.zprofile` or `~/.zshrc` and open a new terminal.
- Git view is empty: the folder must be inside a git repository. Press **⇧⌘R** to refresh.

See also: [Claude sessions and accounts](claude-and-accounts.md), [Git](git.md).
