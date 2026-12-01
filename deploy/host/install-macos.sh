#!/usr/bin/env bash
# tCon host on a Mac (no Docker): installs tcon-host + the phone app and a LaunchAgent that starts it
# at login and restarts it after an update. Run it as the user who owns the projects, in a GUI session.
# See docs/self-hosting/updating.md.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
parse_args "$@"

LABEL="com.tcon.host"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
DOMAIN="gui/$(id -u)"

if [ "$UNINSTALL" = 1 ]; then
  launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
  rm -f "$PLIST"
  echo "Removed the LaunchAgent. Left in place: ~/bin/tcon-host, ~/share/tcon-web, ~/.tcon, $WORK."
  exit 0
fi

install_files

mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
{
  echo '<?xml version="1.0" encoding="UTF-8"?>'
  echo '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">'
  echo '<plist version="1.0"><dict>'
  echo "  <key>Label</key><string>$LABEL</string>"
  echo '  <key>ProgramArguments</key><array>'
  echo "    <string>$BIN_DIR/tcon-host</string>"
  serve_args | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/^\(.*\)$/    <string>\1<\/string>/'
  echo '  </array>'
  # a Mac's tmux, claude and git live in Homebrew or ~/.local/bin
  echo "  <key>EnvironmentVariables</key><dict><key>PATH</key><string>$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string></dict>"
  # KeepAlive: the host exits after installing an update, launchd starts the new version
  echo '  <key>KeepAlive</key><true/><key>RunAtLoad</key><true/><key>ThrottleInterval</key><integer>5</integer>'
  echo "  <key>StandardOutPath</key><string>$HOME/Library/Logs/tcon-host.log</string>"
  echo "  <key>StandardErrorPath</key><string>$HOME/Library/Logs/tcon-host.log</string>"
  echo '</dict></plist>'
} > "$PLIST"
plutil -lint "$PLIST" >/dev/null

launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
launchctl bootstrap "$DOMAIN" "$PLIST"
launchctl kickstart -k "$DOMAIN/$LABEL" >/dev/null
echo "Log: ~/Library/Logs/tcon-host.log   Stop: launchctl bootout $DOMAIN/$LABEL"
finish
