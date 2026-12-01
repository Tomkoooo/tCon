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

## Remote control

**Settings → Remote** lets another device use this tCon: your phone, another computer, a web page. It is off until you switch on **Allow remote control**.

- **Reachable from:** *This computer* (for tunnels and testing) or *Tailnet* (your Tailscale network, already encrypted). LAN isn't available yet.
- **Phone web app:** open the address shown there on the phone and sign in with **Copy access token**. The token has full access.
- **Pair a device:** **Create pairing link**, enter it on the device, then approve it here and pick what it may do: *View*, *Tasks* (create, queue, start and stop tasks) or *Terminal* (follow and type into agent terminals; you type a code to confirm).
- A device starting a task uses this window's run queue and terminals. You always keep the keyboard.
- **Revoke** one device or **Disconnect all**. The status bar shows who is connected.
- **Keep this computer awake while agents work** stops idle sleep while agents run. A closed laptop lid still sleeps.

Details: [Remote access: security model](../remote-security.md) and [Host HTTP API](../host-api.md).

## Updates

tCon checks GitHub releases shortly after launch and every 6 hours. Downloads are signature-checked before they install.
Check now from the tCon menu or **Settings → Updates**. Before 1.0 every release is an alpha.
