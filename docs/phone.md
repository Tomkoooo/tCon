# Phone app

**What you'll get:** your task boards and Claude agents in your pocket: add a card, read a plan, answer a blocked agent, open the host's terminal.

The phone app is a web app (a PWA) served by `tcon-host`. You need a host first: see [Self-hosting](self-hosting/README.md).

## Install

1. Install the Tailscale app on the phone and sign in to your tailnet. Leave it on.
2. Open `https://<host>.<tailnet>.ts.net` in the phone's browser. Use the name from your own tailnet.
3. Add it to the home screen: iPhone: Share → **Add to Home Screen**. Android: menu → **Install app**.
   It appears as **tCon Remote**, the tCon icon with an orange "remote" badge, so you can tell it from the desktop app.
   On a Mac, Chrome's **Install app** and Safari's **Add to Dock** work the same way. (The icons are generated from
   `assets/icons/pwa/tcon_remote.svg` with `npm run icons:pwa`.)

## Sign in

Pair the phone once. It keeps its own key and signs in by itself afterwards.

1. In the desktop app open Settings → Remote and choose **Pair a device**. It shows a QR code and a link.
2. In the phone app tap **Scan QR code** (or paste the link), then approve the device on the computer and pick what it may do. The page must be served over HTTPS (`tailscale serve`), otherwise the browser blocks the camera and the device key.
3. Revoke the device in Settings → Remote at any time; the phone then asks to pair again.

Without pairing you can paste the host token instead: run `tcon-host token` on the host and paste it once. It is stored only on that device. Anyone with the token has full access to your boards and agents. Do not send it over chat. If it leaks, run `rm ~/.tcon/host-token` on the host and restart `tcon-host`. It creates a new one. See [Security model](architecture/security.md).

## Daily use

- **Home** shows first what waits for you (agents that are **blocked** or **failed**), then three figures you can tap: **working** (agents running), **to review** and **stuck or stale**. Below are the projects with something going on; the rest are folded under **Nothing going on**. **Recent activity** is folded at the bottom.
- **The bar at the bottom** switches between **Home**, **Needs you** (with the number of waiting agents) and **Projects**.
- **Projects** shows each project's cards per column. A project the host serves by git remote also shows the remote and whether it is cloned yet; the host clones it, with its own git credentials, when an agent first runs.
- **Board**: pick a column with the tabs at the top. Tap a card for details. Tap **+** to add a card.
- **Run queue** (the queue icon on a board): what starts next and why it waits.
  - On each waiting task: move it up or down, start it now (for a task the time window paused, this continues it), run it only in the time window (the clock), or remove it. The window itself is set on the computer.
  - **Add a task** from any column, at the end, the front or by priority; the board's **New tasks join the queue** setting is preselected. **Queue all Todo** adds every Todo card without an agent.
  - **Start next only** starts one task while the queue is stopped. **Stop all now** stops every running agent after asking.
  - **Stop after current**, **Resume**, **Run to a goal** and **Agents at a time** are board settings: they need the Terminal scope and are hidden without it. Everything else works with the Tasks scope. Without the Terminal scope, **Stop all now** also takes the waiting tasks out of the queue, because the device can't stop the queue itself; the question says so before you confirm.
- **Card**: read the plan, progress log and verification. Move, edit or start an agent from the menu.
- **Needs you** lists blocked and failed agents, then the cards **In review**. A card in Review doesn't count as waiting for you. **Done** closes one whose work has landed, **Move all to Done** closes them all after asking.
- **Needs you**: for a blocked agent, answer with **Yes**, **No** or a typed message under its last terminal lines. This needs a device paired with the Terminal scope and the desktop app running the agent.
- **Settings** (menu) picks the theme for this device: the same themes as the desktop, or **System** to follow the phone's light/dark mode. Until you pick one, the app uses the host's desktop theme. The choice stays on this device only.
- **Open terminal** on a running agent opens the agent's tmux session in a terminal inside the app. No extra web terminal is needed.
- **Allow / Deny**: when an agent shows a permission or choice prompt, its card and Needs you show the question with **Allow** and **Deny** buttons. Below them a box sends an answer or a follow-up to the agent.
- **Terminals** (the terminal icon on a board): shells and Claude sessions on the host, running in tmux. **New shell** starts a shell in the project folder. **New Claude session** starts Claude there; pick an earlier card session to continue it, a model, and a Claude account if the host has several. Close the page whenever you like: the terminal keeps running, and you reopen it from this list on any device. Terminals nobody uses for 24 hours are closed.
- **Swipe** up or down in a terminal to read back through the output. Typing jumps to the live screen again.
- **The key bar** under a terminal has Esc, Tab, the arrows, Ctrl-C, Ctrl (tap it, then a letter), Shift+Enter (a new line in Claude's input) and Paste. **A−** and **A+** change the text size. Turn the phone sideways for a wider screen.

The board updates live. A change from the desktop, another phone or an agent shows up within a second, without reloading.

- **The dot in the header** says how the live connection is: green **Live**, yellow **Reconnecting…**, red **Offline since 14:02**. Tap it while it's not green to reconnect right away.
- **Short drops don't lose anything.** After a dead spot, airplane mode or a locked phone, the app reconnects by itself and catches up on what happened meanwhile. Coming back to the app reconnects at once.
- **Your changes show up at once.** Moving, editing or adding a card, and starting or stopping an agent, update the screen before the host answers. If the host refuses or can't be reached, the change is undone and a message says why.
- **The last boards are kept on the phone**, so the app opens instantly on what you saw last and then updates.
- **A running agent's card** shows its terminal output live, how long the agent has been running and its plan phase.

## Notifications

Get told when an agent needs you, finishes, fails, hits a usage limit, or the queue stops or empties: the same list the desktop app notifies about, with the same wording. Tapping a notification opens that card.

1. Open the menu → **Notifications** → turn on **Notify me on this device**. The browser asks for permission then (never before).
2. Pick the kinds you want and, if you like, **Quiet hours**. Each phone or browser has its own switches. Use **Send a test notification** to check.

- **App open:** a banner appears (and a system notification while the app is in a background tab).
- **App closed, phone locked:** a Web Push arrives from the host, usually within a few seconds.
- **iPhone / iPad:** pushes only work for the app added to the Home Screen (Share → Add to Home Screen), over HTTPS (`tailscale serve`), on iOS 16.4 or later. In Safari's tab you only get in-page banners.
- **Needs HTTPS:** browsers allow push only on secure origins. Plain `http://` over a LAN address gets in-page notifications only.
- **Nothing arrives?** Check the site isn't blocked in the browser's notification settings, turn the switch off and on to subscribe again, and make sure the host can reach the internet (it sends pushes to Apple's, Google's or Mozilla's push service).

## Troubleshooting

### "Host unreachable"

1. Is Tailscale on and connected on the phone? Open the Tailscale app.
2. Is the host up? From another device on the tailnet open the same URL.
3. Is the machine name right? Check it in the Tailscale admin console.
4. Reload the page. The app keeps its shell offline but needs the host for data.
5. On the host: `docker logs <container>` shows whether `tailscale serve` and `tcon-host` started. See [Deploy](self-hosting/deploy.md#check-it-works).

### The app asks for the token or to pair again

The session was rejected, for example because the device was revoked. Run `tcon-host token` on the host and paste it again. After 10 wrong tries in a minute the host blocks that address for the rest of the minute.

### The board is empty

Only folders directly under the work folder (`/work` by default) that contain a `.tcon` folder are listed. Create the folder with `mkdir -p .tcon/tasks` in the project, or open the project once in the desktop app and use the board there.

### An agent says "interrupted"

The host or container restarted and the agent's tmux session is gone. Open the card and tap **Resume**.
