# Settings and themes

**What you'll get:** the look you like, and config files you can edit in any editor.

Press **⌘,** for Settings.

## Themes

tCon finds color and icon themes installed in VS Code, Cursor, VSCodium and Windsurf, plus any in `~/.tcon/themes`. Pick one in **Settings → Appearance**.
After you install a theme in VS Code, run **Rescan themes**.

**Follow system appearance** switches between your light and dark theme.

![Settings with accounts, appearance, terminal and more](../screenshots/settings.png)

## Config files

Everything lives in `~/.tcon/` and reloads when you save it.

| File | Use |
| --- | --- |
| `settings.json` | Settings, VS Code style keys such as `workbench.colorTheme` |
| `keybindings.json` | Shortcuts, VS Code syntax |
| `custom.css` | Your CSS. Set `"tcon.customCss": true` first |

Colors: `workbench.colorCustomizations` takes VS Code color ids, globally or per theme in a `"[Theme Name]"` block.
`tcon.<token>` keys set tCon-only tokens.

If a file has an error, Settings shows it and tCon keeps the last good version.

## App icon

**Settings → Appearance → App icon**: Default, Classic, Light, Graphite or your own image.

## Updates

tCon checks GitHub releases shortly after launch and every 6 hours. Downloads are signature-checked before they install.
Check now from the tCon menu or **Settings → Updates**. Before 1.0 every release is an alpha.
