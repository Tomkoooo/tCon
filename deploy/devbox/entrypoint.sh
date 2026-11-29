#!/usr/bin/env bash
# tCon devbox entrypoint (runs as user tcon under tini).
# tailscaled (userspace networking) -> tailscale up -> tailscale serve -> tcon-host (/) and ttyd (/term),
# both on 127.0.0.1 only. tcon-host is optional: without the binary, ttyd answers on / as before.
set -euo pipefail

if [ -z "${TTYD_CREDENTIAL:-}" ]; then
  echo "tcon-devbox: TTYD_CREDENTIAL is empty. Set it to user:password (a long random password)." >&2
  exit 1
fi
case "$TTYD_CREDENTIAL" in
  *:?*) ;;
  *) echo "tcon-devbox: TTYD_CREDENTIAL must look like user:password." >&2; exit 1 ;;
esac

# First start: default tmux config (kept if you edit it later).
[ -e "$HOME/.tmux.conf" ] || cp /usr/local/share/tcon-devbox/tmux.conf "$HOME/.tmux.conf"

# tcon-host and the phone web app: a copy in the home volume (~/bin, ~/share/tcon-web) wins over the
# one baked into the image, so you can update them from the box without rebuilding the image.
HOST_BIN=""; WEB_DIR=""
for c in "$HOME/bin/tcon-host" /usr/local/bin/tcon-host; do [ -x "$c" ] && { HOST_BIN="$c"; break; }; done
for c in "$HOME/share/tcon-web" /usr/local/share/tcon-web; do [ -f "$c/index.html" ] && { WEB_DIR="$c"; break; }; done
TERM_BASE=""
[ -n "$HOST_BIN" ] && TERM_BASE="/term"

TS_STATE=/var/lib/tailscale/tailscaled.state
if [ "${TS_SKIP:-0}" = "1" ]; then
  echo "tcon-devbox: TS_SKIP=1, not starting Tailscale (local test only)." >&2
else
  tailscaled --tun=userspace-networking --state="$TS_STATE" --socket=/tmp/tailscaled.sock &
  TS="tailscale --socket=/tmp/tailscaled.sock"
  for _ in $(seq 1 30); do $TS version >/dev/null 2>&1 && break; sleep 1; done

  UP_ARGS=(--hostname="${TS_HOSTNAME:-tcon}" --advertise-tags=tag:tcon)
  # The auth key is only needed on the first start; the state volume keeps the login.
  if [ -n "${TS_AUTHKEY:-}" ]; then UP_ARGS+=(--authkey="$TS_AUTHKEY"); fi
  $TS up "${UP_ARGS[@]}"
  if [ -n "$HOST_BIN" ]; then
    $TS serve --bg --https=443 --set-path=/ http://127.0.0.1:8787
    # tailscale serve strips the mount path and appends the target path, so ttyd (-b /term) sees /term/...
    $TS serve --bg --https=443 --set-path=/term http://127.0.0.1:7681/term
  else
    $TS serve --bg --https=443 http://127.0.0.1:7681
  fi
fi

# Supervisor: restart tcon-host when it dies (a small bash loop; tini reaps the children).
# Running agents live in tmux sessions, so a host restart does not stop them.
if [ -n "$HOST_BIN" ]; then
  (
    while true; do
      WEB_ARGS=(); [ -n "$WEB_DIR" ] && WEB_ARGS=(--web "$WEB_DIR")
      "$HOST_BIN" serve --bind 127.0.0.1:8787 --work /work "${WEB_ARGS[@]}" || true
      echo "tcon-devbox: tcon-host exited, restarting in 3s." >&2
      sleep 3
    done
  ) &
fi

# ttyd listens on loopback only: the one way in is tailscale serve.
# -W: writable terminal. -c: basic auth. -b: base path /term when tcon-host owns /.
# -a: allow ?arg=<session> (the app's "Open terminal"); tcon-attach only accepts tcon-<project>-<task> names
# and opens the shared "main" session without an argument.
BASE_ARGS=(); [ -n "$TERM_BASE" ] && BASE_ARGS=(-b "$TERM_BASE")
exec ttyd -W -a -c "$TTYD_CREDENTIAL" -i 127.0.0.1 -p 7681 "${BASE_ARGS[@]}" /usr/local/share/tcon-devbox/tcon-attach
