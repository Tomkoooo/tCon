# tCon devbox

A container image that is a dev box (git, gh, Node, Rust, Claude CLI, tmux, Tauri build libs) and the future
tCon host. It starts a web terminal ([ttyd](https://github.com/tsl0922/ttyd)) and exposes it **only** to your
[Tailscale](https://tailscale.com) tailnet with `tailscale serve`. There are no published ports and no Docker socket.

```
phone / laptop --(tailnet, HTTPS)--> tailscale serve :443 --> ttyd 127.0.0.1:7681 --> tmux session "main"
```

## What is in the image

- Debian bookworm, non-root user `tcon` (uid 1000), `HOME=/home/tcon`, work dir `/work`.
- git, gh, tmux, ripgrep, jq, sqlite3, build-essential, tini, the Tauri Linux libs from CI (so `cargo test` in `src-tauri` works).
- Node 22 and ttyd (checksum verified), Rust (pinned, with clippy), Claude CLI (installed in `~/.local`, updates itself), Tailscale.
- `tcon-cleanup [days] [root]`: removes `src-tauri/target` of git worktrees older than 7 days and prints disk usage.

## Build

```sh
uname -m   # on the server: x86_64 -> linux/amd64, aarch64 -> linux/arm64
docker buildx build --platform linux/amd64 -t <registry>/tcon-devbox:0.1 --push deploy/devbox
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

## Working from the phone

- Open the URL, "Add to Home Screen".
- One tmux window per task: `tmux new-window -n T-60 -c /work/tCon`, `git switch -c tcon/T-60 main`, `claude`.
  Switch windows with `Ctrl-b n` or by tapping the window name in the status bar (mouse mode is on).
- Ask Claude to open a pull request with `gh pr create`, review it in the GitHub app.

## Checks

- Without `TTYD_CREDENTIAL` the container exits with a clear message.
- The URL does not answer without Tailscale (try the tailnet name and the LAN IP with Tailscale off).
- After a redeploy the logins and `/work` are still there.

## Local test (no Tailscale)

```sh
docker run --rm -e TS_SKIP=1 -e TTYD_CREDENTIAL=test:test -p 127.0.0.1:7681:7681 <image>
```

ttyd listens on loopback inside the container, so this port mapping only works with `--network host`
(Linux). Use `docker exec <container> curl -u test:test -sI http://127.0.0.1:7681` instead.
