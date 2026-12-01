# Phone app

**What you'll get:** your task boards and Claude agents in your pocket: add a card, read a plan, answer a blocked agent, open the host's terminal.

The phone app is a web app (a PWA) served by `tcon-host`. You need a host first: see [Self-hosting](self-hosting/README.md).

## Install

1. Install the Tailscale app on the phone and sign in to your tailnet. Leave it on.
2. Open `https://<host>.<tailnet>.ts.net` in the phone's browser. Use the name from your own tailnet.
3. Add it to the home screen: iPhone: Share → **Add to Home Screen**. Android: menu → **Install app**.

## Sign in

1. In the host's terminal run `tcon-host token`. It prints a long token.
2. Paste the token into the app once. It is stored only on that device.

Anyone with the token has full access to your boards and agents. Do not send it over chat. If it leaks, run `rm ~/.tcon/host-token` on the host and restart `tcon-host`. It creates a new one. Device pairing is planned: see [Security model](architecture/security.md).

## Daily use

- **Projects** lists the folders on the host that have a `.tcon` board. Tap one for its board.
- **Board**: pick a column with the tabs at the top. Tap a card for details. Tap **+** to add a card.
- **Card**: read the plan, progress log and verification. Move, edit or start an agent from the menu.
- **Needs you** (menu) lists agents that are blocked or finished and waiting for you.
- **Open terminal** on a running agent opens the agent's tmux session in a terminal inside the app. No extra web terminal is needed.
- **Allow / Deny**: when an agent shows a permission or choice prompt, its card and Needs you show the question with **Allow** and **Deny** buttons. Below them a box sends an answer or a follow-up to the agent.
- **Terminals** (the terminal icon on a board): shells and Claude sessions on the host, running in tmux. **New shell** starts a shell in the project folder. **New Claude session** starts Claude there; pick an earlier card session to continue it, a model, and a Claude account if the host has several. Close the page whenever you like: the terminal keeps running, and you reopen it from this list on any device. Terminals nobody uses for 24 hours are closed.
- **The key bar** under a terminal has Esc, Tab, the arrows, Ctrl-C, Ctrl (tap it, then a letter), Shift+Enter (a new line in Claude's input) and Paste. **A−** and **A+** change the text size. Turn the phone sideways for a wider screen.

The board updates live. A change from the desktop, another phone or an agent shows up within a second, without reloading.

- **The dot in the header** says how the live connection is: green **Live**, yellow **Reconnecting…**, red **Offline since 14:02**. Tap it while it's not green to reconnect right away.
- **Short drops don't lose anything.** After a dead spot, airplane mode or a locked phone, the app reconnects by itself and catches up on what happened meanwhile. Coming back to the app reconnects at once.
- **Your changes show up at once.** Moving, editing or adding a card, and starting or stopping an agent, update the screen before the host answers. If the host refuses or can't be reached, the change is undone and a message says why.
- **The last boards are kept on the phone**, so the app opens instantly on what you saw last and then updates.
- **A running agent's card** shows its terminal output live, how long the agent has been running and its plan phase.

## Troubleshooting

### "Host unreachable"

1. Is Tailscale on and connected on the phone? Open the Tailscale app.
2. Is the host up? From another device on the tailnet open the same URL.
3. Is the machine name right? Check it in the Tailscale admin console.
4. Reload the page. The app keeps its shell offline but needs the host for data.
5. On the host: `docker logs <container>` shows whether `tailscale serve` and `tcon-host` started. See [Deploy](self-hosting/deploy.md#check-it-works).

### The app asks for the token again

The token was rejected. Run `tcon-host token` on the host and paste it again. After 10 wrong tries in a minute the host blocks that address for the rest of the minute.

### The board is empty

Only folders directly under the work folder (`/work` by default) that contain a `.tcon` folder are listed. Create the folder with `mkdir -p .tcon/tasks` in the project, or open the project once in the desktop app and use the board there.

### An agent says "interrupted"

The host or container restarted and the agent's tmux session is gone. Open the card and tap **Resume**.
