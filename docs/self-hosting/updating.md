# Update

**What you'll get:** the newest `tcon-host` and phone app without losing logins, repositories or running agents.

Agents run in tmux, so they survive a host restart. After a container restart the host marks the lost ones `interrupted` and the card has a **Resume** button.

## Automatic updates

Every tCon release publishes `tcon-host` binaries (Linux x86_64 and aarch64, macOS) and the phone app with checksums in `host-latest.json`. The host checks it every 6 hours (`--update-check-hours`):

| `--auto-update` | What the host does |
| --- | --- |
| `notify` (default) | tells clients with a `host.update_available` event; `GET /api/info` shows `updateAvailable` |
| `apply` | installs by itself inside `--update-window HH:MM-HH:MM` (for example `03:00-05:00`; the host's local time), and only while no agent is `running` or `planning`. After 24 hours without a chance it only notifies. |
| `off` | no checks |

An install downloads to `~/.tcon/host/update/<version>/`, checks every download against its sha256 and that the new binary reports the right version, then swaps the binary and the web app with renames. The old versions stay in `~/.tcon/host/previous/`. The host then exits and the supervisor (launchd `KeepAlive`, systemd `Restart=always`) starts the new one. Running agents keep working: they are tmux sessions.

By hand, on the host:

```sh
tcon-host update --check        # is there something newer?
tcon-host update --apply        # install it (then restart the host: pkill -x tcon-host)
tcon-host update --rollback     # back to the previous version (run it again to go forward)
tcon-host update --apply --ref v0.5.0   # a specific release instead of the latest
```

Pass `--web <dir>` (and `--bin <path>` if the binary is not the one you run) when they differ from the service's. From a script or an agent use the host API: `host_update` with `{"action": "apply"}` (see [Host HTTP API](../host-api.md)).

For a platform without a release binary, `tcon-host update --apply --from-source <repo>` builds a checkout (`cargo build --release -p tcon-host`, `npm run build:pwa`) and installs the result the same way.

### The phone app follows

The build stamps its version into the app. The installed app asks the host which web version it serves (when opened, every 5 minutes, and after the host restarts). When it differs, the app refreshes its service worker and reloads itself. If a dialog is open or you are typing, it shows **New version — tap to reload** instead. Nothing to clear or reinstall.

### Install without Docker

[`deploy/host`](../../deploy/host) has installers that set up the host and its supervisor with automatic updates on:

```sh
# macOS (LaunchAgent, run in your GUI session)
curl -fsSLO https://raw.githubusercontent.com/Tomkoooo/tCon/main/deploy/host/{lib.sh,install-macos.sh}
bash install-macos.sh --work ~/work --auto-update apply --update-window 03:00-05:00
# Linux VM (systemd user service, run as your own user)
curl -fsSLO https://raw.githubusercontent.com/Tomkoooo/tCon/main/deploy/host/{lib.sh,install-linux.sh}
bash install-linux.sh --work ~/work
```

Both put `tcon-host` in `~/bin` and the phone app in `~/share/tcon-web`, and print how to show the token. `--uninstall` removes the service and keeps your data. The installers need `curl`, `tar` and `tmux`.

## Option 1: update from inside the box

No image rebuild. Use a tmux window and run one cargo build at a time.

```sh
cd /work/tCon && git pull --ff-only          # or: git switch --detach <tag>
cargo build --release -p tcon-host
npm ci --ignore-scripts && npm run build:pwa
mkdir -p ~/bin ~/share
install -m 0755 target/release/tcon-host ~/bin/tcon-host.new && mv ~/bin/tcon-host.new ~/bin/tcon-host
rm -rf ~/share/tcon-web.new && cp -r dist-pwa ~/share/tcon-web.new && rm -rf ~/share/tcon-web && mv ~/share/tcon-web.new ~/share/tcon-web
pkill -x tcon-host    # the supervisor starts the new one in 3 s
```

Reload the phone app. Delete `~/bin/tcon-host` and `~/share/tcon-web` to go back to the copies in the image.

## Option 2: new image

1. [Build and push](deploy.md#build-the-image) an image with the new `TCON_REF`.
2. Change `DEVBOX_IMAGE` and redeploy the stack.
3. Check the phone app and resume interrupted cards.

Copies in `~/bin` and `~/share/tcon-web` win over the image. Delete them if you want the new image's version.

## Claude CLI

The Claude CLI updates itself in `~/.local`. Nothing to do.

## Roll back

Automatic updates: `tcon-host update --rollback`. Option 1: `git switch --detach <old tag>` and repeat the commands. Option 2: set the old `DEVBOX_IMAGE`.
