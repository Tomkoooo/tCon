# tCon devbox

Step-by-step guides: [self-hosting](../../docs/self-hosting/README.md) and the [phone app](../../docs/phone.md). This page is the reference for the image.

A container image that is a dev box (git, gh, Node, Rust, Claude CLI, tmux, Tauri build libs) and the tCon host.
It runs `tcon-host` (board API + the phone web app) and a web terminal ([ttyd](https://github.com/tsl0922/ttyd)), and
exposes them **only** to your [Tailscale](https://tailscale.com) tailnet with `tailscale serve`.
There are no published ports and no Docker socket.

```
phone / laptop --(tailnet, HTTPS)--> tailscale serve :443
    /      --> tcon-host 127.0.0.1:8787  (web app + /api, bearer token)
    /term  --> ttyd      127.0.0.1:7681  (basic auth) --> tcon-attach --> tmux
```

- `/` is the phone web app (add it to the home screen). Sign in with the token from `tcon-host token`.
- `/term/` is the terminal: without arguments the shared tmux session `main`; `/term/?arg=tcon-<project>-<task>`
  attaches to an agent's session (the app's "Open terminal" button does this). `tcon-attach` refuses any other name.
- The phone web app has its own terminals now (`tcon-host` serves them over a WebSocket, backed by tmux), so it no longer links to `/term/`. ttyd stays as an optional extra for a plain browser; without it nothing in the phone app breaks.
- Without a `tcon-host` binary the box behaves as before: ttyd on `/`.

## What is in the image

- Debian bookworm, non-root user `tcon` (uid 1000), `HOME=/home/tcon`, work dir `/work`.
- git, gh, tmux, ripgrep, jq, sqlite3, build-essential, tini, the Tauri Linux libs from CI (so `cargo test` in `src-tauri` works).
- `tcon-host` (in `/usr/local/bin`) and the web app (`/usr/local/share/tcon-web`), built from the repository at `TCON_REF`.
- Node 22 and ttyd (checksum verified), Rust (pinned, with clippy), Claude CLI (installed in `~/.local`, updates itself), Tailscale.
- `tcon-cleanup [days] [root]`: removes `src-tauri/target` of git worktrees older than 7 days and prints disk usage.

## Build

```sh
uname -m   # on the server: x86_64 -> linux/amd64, aarch64 -> linux/arm64
docker buildx build --platform linux/amd64 --build-arg TCON_REF=<tag> -t <registry>/tcon-devbox:0.2 --push deploy/devbox
docker builder prune -f   # remove the build cache afterwards
```

## Tailscale (admin console, once)

1. Access controls: add `tag:tcon` to `tagOwners` (owner: you). Allow only your user to reach `tag:tcon:443`.
2. DNS: enable MagicDNS and HTTPS certificates.
3. Settings → Keys: create a **one-off, pre-approved** auth key with tag `tag:tcon`, expiry 1 day.
4. Log your phone into the tailnet (install the Tailscale app, sign in).

## Deploy (Portainer stack, or `docker compose`)

Use `compose.yml`. Environment:

| Variable | Meaning |
| --- | --- |
| `DEVBOX_IMAGE` | the image you pushed, e.g. `<registry>/tcon-devbox:0.1` |
| `TTYD_CREDENTIAL` | `user:password` for the web terminal. Use a long random password. The container refuses to start without it. |
| `TS_AUTHKEY` | the auth key from step 3. Only needed on first start. |
| `TS_HOSTNAME` | tailnet machine name (default `tcon`) |

Volumes `tcon-home`, `tcon-work` and `tcon-ts` keep logins, repos and the Tailscale login across redeploys.
Limits: 3 CPUs, 6 GB RAM, 4096 pids, `no-new-privileges`. Cargo runs with 2 jobs; don't run two cargo builds at once.

After the first start check the logs (Tailscale logged in, ttyd listening), then **remove `TS_AUTHKEY`** from the stack:
the state volume keeps the login and the key expires anyway.

## First login

Open `https://<TS_HOSTNAME>.<tailnet>.ts.net` and log in with the ttyd credential. You land in tmux. Then:

```sh
claude auth login                    # open the URL, paste the code
gh auth login --web && gh auth setup-git
git config --global user.name  "<name>"
git config --global user.email "<noreply address>"
cd /work && gh repo clone <owner>/tCon
cd tCon && npm ci && (cd src-tauri && cargo test)   # warms the caches
```

Keep a task board (`.tcon/`) in a private repo and link it into the clone, for example:

```sh
gh repo clone <owner>/tcon-boards /work/tcon-boards
ln -s /work/tcon-boards/tCon /work/tCon/.tcon
echo .tcon >> /work/tCon/.git/info/exclude
```

Back the board up every few minutes from a tmux window, for example
`while true; do (cd /work/tcon-boards && git add -A && git commit -qm "board $(date +%F-%H%M)"; git pull --rebase -q && git push -q); sleep 300; done`.

## tcon-host: start, supervise, update

The entrypoint starts `tcon-host serve --bind 127.0.0.1:8787 --work /work --web <dir>` in a restart loop (3 s pause), so a
crash comes back by itself. Agents run in tmux sessions and survive a host restart; after a container restart the host
marks the lost ones `interrupted` and the card has a **Resume** button.
The binary and web app are picked in this order: `~/bin/tcon-host` and `~/share/tcon-web` (home volume, survive restarts),
then the copies baked into the image. Get the sign-in token with `tcon-host token`.

Update without rebuilding the image (from the terminal on the phone, in a tmux window; one cargo build at a time):

```sh
cd /work/tCon && git pull --ff-only          # or: git switch --detach <tag>
cargo build --release -p tcon-host
npm ci --ignore-scripts && npm run build:pwa
mkdir -p ~/bin ~/share
install -m 0755 target/release/tcon-host ~/bin/tcon-host.new && mv ~/bin/tcon-host.new ~/bin/tcon-host
rm -rf ~/share/tcon-web.new && cp -r dist-pwa ~/share/tcon-web.new && rm -rf ~/share/tcon-web && mv ~/share/tcon-web.new ~/share/tcon-web
pkill -x tcon-host    # the loop starts the new one in 3 s; the web app is served from disk, reload the page
```

Delete `~/bin/tcon-host` and `~/share/tcon-web` to go back to the image's copies.
Until the image has a `tcon-host`, start it by hand in a tmux window named `host`:
`tmux new-window -d -n host 'while true; do ~/bin/tcon-host serve --work /work --web ~/share/tcon-web; sleep 3; done'`,
then `tailscale --socket=/tmp/tailscaled.sock serve --bg --https=443 --set-path=/ http://127.0.0.1:8787`
(the terminal route needs the new entrypoint: ttyd must run with `-b /term -a`).

## Working from the phone

- Open the URL, "Add to Home Screen".
- One tmux window per task: `tmux new-window -n T-60 -c /work/tCon`, `git switch -c tcon/T-60 main`, `claude`.
  Switch windows with `Ctrl-b n` or by tapping the window name in the status bar (mouse mode is on).
- Ask Claude to open a pull request with `gh pr create`, review it in the GitHub app.

## Checks

- On cellular with Tailscale on: open the installed app, see the boards, start an agent, "Open terminal", approve a prompt, stop it.
- `sironic-infra stack restart tcon-devbox --container devbox`: the host comes back, the running card shows `interrupted`, Resume works.
- `/term/?arg=foo` and `/term/?arg=tcon-x;ls` end with "refusing this session name".
- Without `TTYD_CREDENTIAL` the container exits with a clear message.
- The URL does not answer without Tailscale (try the tailnet name and the LAN IP with Tailscale off).
- After a redeploy the logins and `/work` are still there.

## Local test (no Tailscale)

```sh
docker run --rm -e TS_SKIP=1 -e TTYD_CREDENTIAL=test:test -p 127.0.0.1:7681:7681 <image>
```

ttyd listens on loopback inside the container, so this port mapping only works with `--network host`
(Linux). Use `docker exec <container> curl -u test:test -sI http://127.0.0.1:7681` instead.
