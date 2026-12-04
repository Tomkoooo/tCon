# Keyboard shortcuts

**What you'll get:** the shortcuts you use most, and how to change any of them.

| Action | Shortcut |
| --- | --- |
| Open project | ⌘T |
| New Claude session / terminal | ⇧⌘C / ⇧⌘T |
| Jump to the session that needs you | ⌘J |
| Split terminal right / down | ⌘D / ⇧⌘D |
| Toggle panel / sidebar | ⌃\` / ⌘B |
| Explorer / Source Control | ⇧⌘E / ⇧⌘G |
| Quick-add task / task board / dashboard | ⇧⌘A / ⇧⌘B / ⇧⌘H |
| Quick panel (global) | ⌥⇧Space |
| Open URL in the browser | ⇧⌘O |
| Go to file / find in files | ⌘P / ⇧⌘F |
| Find in a terminal / in an open file | ⌘F |
| Refresh files and git status | ⇧⌘R |
| Help / Settings | F1 / ⌘, |

The Help page (**F1**, Keyboard shortcuts) always lists the bindings you have now.

## Change a shortcut

1. Open `~/.tcon/keybindings.json` (**Settings → Keyboard Shortcuts**).
2. Add an entry in VS Code syntax:

   ```json
   [{ "key": "cmd+e", "command": "terminal.new" }]
   ```

3. Prefix a command with `-` to remove a default: `{ "key": "cmd+d", "command": "-terminal.splitRight" }`.
4. Use `when` with `editorFocus`, `terminalFocus`, `!`, `&&` and `||` to limit where it applies.

The file reloads when you save it.
