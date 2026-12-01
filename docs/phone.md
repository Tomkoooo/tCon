# Phone app

**What you'll get:** your task boards and Claude agents in your pocket: add a card, read a plan, answer a blocked agent, open the host's terminal.

The phone app is a web app (a PWA) served by `tcon-host`. You need a host first: see [Self-hosting](self-hosting/README.md).

## Install

1. Install the Tailscale app on the phone and sign in to your tailnet. Leave it on.
2. Open `https://<host>.<tailnet>.ts.net` in the phone's browser. Use the name from your own tailnet.
3. Add it to the home screen: iPhone: Share → **Add to Home Screen**. Android: menu → **Install app**.

## Sign in

Pair the phone once. It keeps its own key and signs in by itself afterwards.

1. In the desktop app open Settings → Remote and choose **Pair a device**. It shows a QR code and a link.
2. In the phone app tap **Scan QR code** (or paste the link), then approve the device on the computer and pick what it may do. The page must be served over HTTPS (`tailscale serve`), otherwise the browser blocks the camera and the device key.
3. Revoke the device in Settings → Remote at any time; the phone then asks to pair again.

Without pairing you can paste the host token instead: run `tcon-host token` on the host and paste it once. It is stored only on that device. Anyone with the token has full access to your boards and agents. Do not send it over chat. If it leaks, run `rm ~/.tcon/host-token` on the host and restart `tcon-host`. It creates a new one. See [Security model](architecture/security.md).

## Daily use

- **Projects** lists the folders on the host that have a `.tcon` board. Tap one for its board.
- **Board**: pick a column with the tabs at the top. Tap a card for details. Tap **+** to add a card.
- **Card**: read the plan, progress log and verification. Move, edit or start an agent from the menu.
- **Needs you** (menu) lists agents that are blocked or finished and waiting for you.
- **Needs you**: for a blocked agent, answer with **Yes**, **No** or a typed message under its last terminal lines. This needs a device paired with the Terminal scope and the desktop app running the agent.
- **Open terminal** on a running agent opens the agent's tmux session in the web terminal. Use it to approve a prompt or type an answer.

The board updates live. A change from the desktop or an agent shows up within a second.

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
