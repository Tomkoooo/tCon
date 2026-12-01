# Deploy with Docker Compose or Portainer

**What you'll get:** the devbox running on your server, reachable only through Tailscale.

You need the [Tailscale setup](tailscale.md) done and an image. The reference is `deploy/devbox/compose.yml`.

## Build the image

On your workstation:

```sh
uname -m   # run on the server: x86_64 -> linux/amd64, aarch64 -> linux/arm64
docker buildx build --platform linux/amd64 \
  --build-arg TCON_REF=<tag> \
  -t <registry>/tcon-devbox:<version> --push deploy/devbox
docker builder prune -f   # remove the build cache afterwards
```

`TCON_REF` is the git tag or branch of tCon to build `tcon-host` and the phone app from.

## Configure

Set these variables in a `.env` next to `compose.yml`, or in the Portainer stack:

| Variable | Meaning |
| --- | --- |
| `DEVBOX_IMAGE` | The image you pushed, e.g. `<registry>/tcon-devbox:<version>` |
| `TTYD_CREDENTIAL` | `user:password` for the web terminal. Use a long random password. The container refuses to start without it. |
| `TS_AUTHKEY` | The auth key from the Tailscale setup. First start only. |
| `TS_HOSTNAME` | Tailnet machine name. Default `tcon`. |

Generate the password with `openssl rand -base64 24`. Keep `.env` out of git.

## Start

```sh
docker compose up -d
docker compose logs -f devbox
```

In Portainer: **Stacks → Add stack**, paste `compose.yml`, add the variables, deploy.

Wait for "Tailscale logged in" and ttyd listening. Then **remove `TS_AUTHKEY`** from the stack and redeploy. The state volume keeps the login, and the key expires anyway.

## Volumes and limits

| Volume | Holds |
| --- | --- |
| `tcon-home` | `/home/tcon`: Claude and GitHub logins, tmux config, your own `tcon-host` build |
| `tcon-work` | `/work`: repositories and task boards |
| `tcon-ts` | The Tailscale login |

Limits: 3 CPUs, 6 GB RAM, 4096 pids, `no-new-privileges`. Cargo runs with 2 jobs. Do not run two cargo builds at once.

## Small VM (2 CPUs, a few GB of RAM, no Docker)

Parallel agents that all run `cargo build` or `next build` at once make a small machine swap. Run the host with:

```sh
tcon-host serve --max-heavy-jobs 1
tcon settings set maxAgents=2        # in each project, or "Agents at a time" in the Run queue panel
```

What `--max-heavy-jobs 1` does:

- Builds, tests and installs run one at a time across all agents and projects: agents run them as
  `tcon job -- cargo test`, and the command waits for the slot ("waiting for build slot (held by T-12: cargo test)").
- Agents start under `nice -n 10` and with fewer build jobs and a smaller Node heap, so the host API stays responsive.
- The queue starts no new agent while under 1.5 GB of memory is free (board setting `minFreeMemMb`).

Check it with `tcon job status`. See [host API](../host-api.md).

## First login

Open `https://<TS_HOSTNAME>.<tailnet>.ts.net` and log in with the ttyd credential. You land in tmux. Then run:

```sh
claude auth login                    # open the URL, paste the code
gh auth login --web && gh auth setup-git
git config --global user.name  "<name>"
git config --global user.email "<noreply address>"
cd /work && gh repo clone <owner>/<repo>
```

Instead of cloning into `/work`, you can serve a repository without keeping a copy: `tcon projects add https://github.com/<owner>/<repo>`.
The host clones it when an agent starts and deletes the clone `--checkout-ttl` (default 30 minutes) after the last agent ended, unless
work is unpushed. It uses the `gh auth setup-git` login above; tCon never takes a token or a URL with credentials.

Create a `.tcon` folder in a repository (or open it once in tCon) so the project shows up in the phone app.

## Check it works

- The phone app opens, shows the board, starts an agent and **Open terminal** works.
- Restart the container: the host comes back by itself, a running card shows `interrupted`, **Resume** works.
- `/term/?arg=foo` ends with "refusing this session name".
- Without `TTYD_CREDENTIAL` the container exits with a clear message.
- The URL does not answer when Tailscale is off.
- After a redeploy, logins and `/work` are still there.

## Test without Tailscale

```sh
docker run --rm -e TS_SKIP=1 -e TTYD_CREDENTIAL=test:test <image>
```

Then check from inside: `docker exec <container> curl -u test:test -sI http://127.0.0.1:7681`. ttyd listens on loopback inside the container only.
Remove the test container and image when done.

Details of the image: [`deploy/devbox/README.md`](../../deploy/devbox/README.md).

## Without Docker: a Mac or a small VM

Docker is optional. On a Mac, or a Linux VM (for example a small Proxmox VM) with `tmux`, `git` and the Claude CLI, run the installer from [`deploy/host`](../../deploy/host): `install-macos.sh` sets up a LaunchAgent, `install-linux.sh` a systemd user service with lingering. Both download the release binary and the phone app (no build on the VM), enable [automatic updates](updating.md#automatic-updates) and leave the host listening on `127.0.0.1:8787` for Tailscale Serve. Log in to Claude and GitHub as in [First login](#first-login), then check it as in [Check it works](#check-it-works). The terminal at `/term` comes with the container only.
