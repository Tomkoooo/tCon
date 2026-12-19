# Projects and terminals

**What you'll get:** one tab per project, each with its own terminals, editor and layout.

## Projects

1. Press **⌘T** to open a folder as a project tab.
2. Switch with a click, or jump by number. Tabs and layouts are restored on relaunch.
3. Right-click a tab for **Project Settings…**, **Rename…** or **Close Project**. Closing asks first if sessions are still running.

A tab moves under **Inactive** when nothing has been done in its project for 30 minutes. Typing in a terminal, editing
a file, a Claude session starting or finishing, a commit or other git change and a new terminal count. Looking at
the project and terminal output don't. A project whose session is working or needs you stays listed, and so does the
one you're on.

Project settings hold the name, colour, account, Claude model, dev server URL and environment variables.
Add `KEY=value` lines under **Environment variables**. They apply to new terminals.

## Terminals

| Do this | Shortcut |
| --- | --- |
| New terminal | **⇧⌘T** |
| New Claude terminal | **⇧⌘C** |
| Split right / down | **⌘D** / **⇧⌘D** |
| Show or hide the panel | **⌃\`** |
| Find in the terminal | **⌘F** (↵ next, ⇧↵ previous, Esc closes) |

Dock the panel at the bottom, top, left or right with the **Layout** button at the bottom of the activity bar.
Font, size, line height, cursor and scrollback are in **Settings → Terminal**.

**Links and file paths.** Links Claude prints open in your browser with one click. File paths and file names (`README.md`)
in a terminal are underlined: **⌘-click** opens the file in the editor (at `:line:col` when it has one), a folder in Finder. This also works
for files in a task agent's worktree and files outside the project, such as the ones Claude writes to its temp folder, and for long paths Claude broke over
several lines: click any part. Credential folders (`~/.ssh`, Claude's account folders) never open. In a project on a
remote host, only web links open.

**Search.** **⌘P** goes to a file by name, **⇧⌘F** finds text in all files, **⌘F** finds in the open file or terminal.

## Editor

- Click a file in the Explorer (**⇧⌘E**) for a preview tab. Double-click or edit it to keep it open.
- Select several Explorer rows with **⌘-click** (one more) or **⇧-click** (a range). Right-click for **New File**,
  **New Folder**, **Rename** (**F2**), **Duplicate**, **Move to Trash** (**⌘⌫**, recoverable from the Trash),
  **Copy Path**, **Copy Relative Path** and **Reveal in Finder**; they act on the whole selection.
- Drag rows onto a folder to move them (hold ⌥ to copy), onto a terminal to paste their paths (Claude then reads
  the files), or out of the window into Finder, Mail or another app. Files dropped from Finder onto a terminal paste
  their paths too.
- Split the editor into up to four groups.
- Syntax colors follow your color theme, for JavaScript/TypeScript, Python, Rust, Go, Java, C/C++, C#, PHP, Ruby,
  Swift, Kotlin, SQL, YAML, TOML, shell, Dockerfile, Vue and many more. Code blocks in Markdown are colored too.
- **Tab** / **⇧Tab** indent and outdent, **⌘/** toggles comments, **⌘F** finds and replaces, **⌘D** selects the next
  occurrence, **⌥↑** / **⌥↓** move a line. To move focus out with Tab, press **Esc** first.
- Indentation (tabs or spaces, and how wide) is detected per file and shown with indent guides. The bar under the
  editor shows line and column, indentation and language.
- There is no language server: no error checking, go to definition or project-wide completion.
- Markdown files have edit, split and preview modes.
- Images (PNG, JPEG, GIF, WebP, BMP, ICO, AVIF) open in a viewer with Fit, 100% and zoom (also ⌘-scroll), on a
  checkerboard so transparency shows. PDFs open page by page; text can be selected and copied. SVG files have edit,
  split and preview modes. Other binary files show their size and type, with **Reveal in Finder** and **Copy path**.
  Files over 50 MB are not shown. Viewers reload when the file changes on disk.
- When another program changes an open file, tCon reloads it, or asks first if you have unsaved edits.
- Unsaved edits stay while you switch tabs or projects and move tabs between groups. They aren't kept
  across restarts, so quitting tCon or installing an update with unsaved files asks first.

## If something is wrong

- `claude: command not found`: terminals start a login shell. Add Claude Code's install folder to `PATH` in `~/.zprofile` or `~/.zshrc` and open a new terminal.
- Git view is empty: the folder must be inside a git repository. Press **⇧⌘R** to refresh.

See also: [Claude sessions and accounts](claude-and-accounts.md), [Git](git.md).
