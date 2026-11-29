#!/usr/bin/env bash
# tCon devbox entrypoint (runs as user tcon under tini).
# tailscaled (userspace networking) -> tailscale up -> tailscale serve -> ttyd on 127.0.0.1 only.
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
  $TS serve --bg --https=443 http://127.0.0.1:7681
fi

# ttyd listens on loopback only: the one way in is tailscale serve.
# -W: writable terminal. -c: basic auth. `tmux new -A -s main` re-attaches to the same session.
exec ttyd -W -c "$TTYD_CREDENTIAL" -i 127.0.0.1 -p 7681 tmux new -A -s main
