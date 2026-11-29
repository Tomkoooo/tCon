#!/usr/bin/env bash
# Remove Rust build output (target/) of git worktrees older than N days, then print disk usage.
# Usage: tcon-cleanup [days=7] [root=/work]
set -euo pipefail
DAYS="${1:-7}"
ROOT="${2:-/work}"

find "$ROOT" -maxdepth 4 -type d -name target -path '*/src-tauri/target' -mtime +"$DAYS" 2>/dev/null | while read -r dir; do
  # Only worktree checkouts: .git is a file there; the main clone keeps its warm cache.
  project="${dir%/src-tauri/target}"
  if [ -f "$project/.git" ]; then
    echo "removing $dir"
    rm -rf "$dir"
  fi
done

echo "--- disk usage"
df -h "$ROOT" | tail -n 1
du -sh "$ROOT"/* 2>/dev/null | sort -h | tail -n 10
