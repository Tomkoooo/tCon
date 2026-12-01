#!/usr/bin/env bash
# tCon host on a Linux VM (no Docker): installs tcon-host + the phone app and a systemd *user* service
# that restarts after an update. Run it as the user who owns the projects (not root).
# See docs/self-hosting/updating.md.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
parse_args "$@"

[ "$(id -u)" != 0 ] || { echo "Run this as your normal user, not root." >&2; exit 1; }
need systemctl "systemd"
UNIT_DIR="$HOME/.config/systemd/user"
UNIT="$UNIT_DIR/tcon-host.service"

if [ "$UNINSTALL" = 1 ]; then
  systemctl --user disable --now tcon-host.service 2>/dev/null || true
  rm -f "$UNIT"; systemctl --user daemon-reload
  echo "Removed the service. Left in place: ~/bin/tcon-host, ~/share/tcon-web, ~/.tcon, $WORK."
  exit 0
fi

install_files

mkdir -p "$UNIT_DIR"
exec_line="$BIN_DIR/tcon-host"
while IFS= read -r a; do exec_line+=" '$a'"; done < <(serve_args)
cat > "$UNIT" <<UNITFILE
[Unit]
Description=tCon host (board API, live events, Claude agents in tmux)
After=network-online.target

[Service]
ExecStart=$exec_line
# Exits after installing an update (code 75): systemd starts the new version.
Restart=always
RestartSec=3
Environment=PATH=$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin
# Agents run in their own tmux server, so they survive a restart of this service.
KillMode=process

[Install]
WantedBy=default.target
UNITFILE

systemctl --user daemon-reload
systemctl --user enable --now tcon-host.service
# keep the service (and the agents' tmux) running without a login session
if ! loginctl enable-linger "$USER" 2>/dev/null; then
  echo "Could not enable linger; run once as root:  loginctl enable-linger $USER" >&2
fi
echo "Log: journalctl --user -u tcon-host -f   Stop: systemctl --user stop tcon-host"
finish
