# Shared by install-macos.sh and install-linux.sh (sourced, not run).
# Installs tcon-host + the phone app from a GitHub release (or from files you built), without Docker.
set -euo pipefail

REPO="${TCON_REPO:-Tomkoooo/tCon}"
BASE="https://github.com/$REPO/releases/latest/download"
BIN_DIR="$HOME/bin"
WEB_DIR="$HOME/share/tcon-web"
WORK="${TCON_WORK:-$HOME/work}"
BIND="127.0.0.1:8787"
AUTO="apply"
WINDOW="03:00-05:00"
ORIGINS=()
FROM_BIN=""
FROM_WEB=""
UNINSTALL=0

usage() {
  cat <<USAGE
Usage: $0 [options]
  --work DIR              folder with your projects (default: \$TCON_WORK or ~/work)
  --bind ADDR             listen address (default: 127.0.0.1:8787; put Tailscale Serve in front)
  --allow-origin URL      extra allowed browser origin, repeatable
  --auto-update MODE      off | notify | apply (default: apply)
  --update-window HH:MM-HH:MM   when "apply" may install (default: 03:00-05:00)
  --bin FILE --web DIR    use a tcon-host you built (and its dist-pwa) instead of downloading
  --uninstall             stop and remove the service (keeps ~/.tcon and your projects)
USAGE
}

parse_args() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --work) WORK="$2"; shift 2 ;;
      --bind) BIND="$2"; shift 2 ;;
      --allow-origin) ORIGINS+=("$2"); shift 2 ;;
      --auto-update) AUTO="$2"; shift 2 ;;
      --update-window) WINDOW="$2"; shift 2 ;;
      --bin) FROM_BIN="$2"; shift 2 ;;
      --web) FROM_WEB="$2"; shift 2 ;;
      --uninstall) UNINSTALL=1; shift ;;
      -h|--help) usage; exit 0 ;;
      *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
  done
  case "$AUTO" in off|notify|apply) ;; *) echo "--auto-update: off, notify or apply" >&2; exit 2 ;; esac
}

need() { command -v "$1" >/dev/null 2>&1 || { echo "missing: $1 ($2)" >&2; exit 1; }; }

# The asset name of the tcon-host binary for this machine.
asset_key() {
  case "$(uname -s)-$(uname -m)" in
    Darwin-*) echo darwin-universal ;;
    Linux-x86_64) echo linux-x86_64 ;;
    Linux-aarch64|Linux-arm64) echo linux-aarch64 ;;
    *) echo "no tcon-host release for $(uname -s)/$(uname -m); build it: cargo build --release -p tcon-host" >&2; exit 1 ;;
  esac
}

sha_of() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# download <asset-file> <dest>: fetch it and check it against host-latest.json
download() {
  local file="$1" dest="$2" want got
  curl -fsSL --proto '=https' "$BASE/$file" -o "$dest"
  want=$(grep -A1 "\"url\": \".*/$file\"" "$MANIFEST" | grep sha256 | sed -E 's/.*"sha256": "([0-9a-f]{64})".*/\1/' | head -n1)
  got=$(sha_of "$dest")
  [ -n "$want" ] && [ "$want" = "$got" ] || { echo "checksum mismatch for $file" >&2; rm -f "$dest"; exit 1; }
}

install_files() {
  need curl "https://curl.se"; need tar "tar"; need tmux "agents run in tmux"
  mkdir -p "$BIN_DIR" "$HOME/share" "$HOME/.tcon/host" "$WORK"
  if [ -n "$FROM_BIN" ]; then
    install -m 0755 "$FROM_BIN" "$BIN_DIR/tcon-host.new" && mv "$BIN_DIR/tcon-host.new" "$BIN_DIR/tcon-host"
    [ -n "$FROM_WEB" ] || { echo "--bin needs --web <dist-pwa>" >&2; exit 2; }
    rm -rf "$WEB_DIR.new" && cp -R "$FROM_WEB" "$WEB_DIR.new" && rm -rf "$WEB_DIR" && mv "$WEB_DIR.new" "$WEB_DIR"
  else
    local tmp key; tmp=$(mktemp -d); key=$(asset_key)
    MANIFEST="$tmp/host-latest.json"
    curl -fsSL --proto '=https' "$BASE/host-latest.json" -o "$MANIFEST"
    download "tcon-host-$key" "$tmp/tcon-host"
    download "tcon-web.tar.gz" "$tmp/tcon-web.tar.gz"
    chmod +x "$tmp/tcon-host"
    install -m 0755 "$tmp/tcon-host" "$BIN_DIR/tcon-host.new" && mv "$BIN_DIR/tcon-host.new" "$BIN_DIR/tcon-host"
    rm -rf "$WEB_DIR.new" && mkdir -p "$WEB_DIR.new" && tar -xzf "$tmp/tcon-web.tar.gz" -C "$WEB_DIR.new"
    rm -rf "$WEB_DIR" && mv "$WEB_DIR.new" "$WEB_DIR"
    rm -rf "$tmp"
  fi
  "$BIN_DIR/tcon-host" --version
}

# The command line the service runs.
serve_args() {
  local a=(serve --bind "$BIND" --work "$WORK" --web "$WEB_DIR" --auto-update "$AUTO" --update-window "$WINDOW")
  for o in "${ORIGINS[@]+"${ORIGINS[@]}"}"; do a+=(--allow-origin "$o"); done
  printf '%s\n' "${a[@]}"
}

finish() {
  echo
  echo "tcon-host is running on http://$BIND (work folder $WORK)."
  echo "Auto-update: $AUTO${WINDOW:+ (window $WINDOW)}. Change it by editing the service and restarting it."
  echo "Token for the phone app:  $BIN_DIR/tcon-host token"
  echo "Next: put Tailscale Serve in front (docs/self-hosting/tailscale.md) and open the URL on your phone."
}
