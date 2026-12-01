# Sync

tCon syncs between your own devices without a server or an account. Three layers, in this order:

1. **Remote-first (no sync).** If one desktop is the host (remote access, T-42..T-45), other devices see its live data and there is nothing to merge.
2. **Board sync with a host.** *Built (CLI and tools):* see [Board sync](#board-sync-with-a-host) below. Any file-based sync must pass `sync::is_syncable_path`.
3. **Encrypted device sync.** *Built (offline part):* Settings → Sync exports settings, keybindings, the project list and profile names as one encrypted text (Argon2id key from your passphrase, ChaCha20-Poly1305), and imports it on another device. Live sync over the paired-device channel is not built yet.

## What is synced

`~/.tcon/settings.json`, `~/.tcon/keybindings.json`, recent/pinned project paths, profile id, name and color.
Import replaces the two config files (the old ones are kept as `*.before-sync`) and only adds projects and profiles.

## What is never synced

Anything under `~/.claude`, any `CLAUDE_CONFIG_DIR`, Keychain items, Claude session ids, terminal/pty state, profile `env` values, `.env` files, keys and tokens.
This is enforced in code: the bundle type has fixed sections and rejects unknown ones, `env` is never exported or overwritten, and `sync::is_syncable_path` is an allowlist (task files, board config, the two config files) with tests for credential and session paths.

## Board sync with a host

A local tCon and a `tcon-host` keep the same task boards without manual copying, in both directions.

```bash
export TCON_SYNC_TOKEN=…            # the host's token (~/.tcon/host-token on the host)
tcon sync connect http://host:8787  # once; saved in ~/.tcon/sync-host.json (mode 0600)
cd my-project && tcon sync now      # pull, merge, renumber, push
tcon sync                           # in-sync | pending | conflicts | offline
```

The URL is plain `http://` (a tailnet address or a local proxy): the core has no TLS stack. The token is saved in
`~/.tcon/sync-host.json`; the desktop app will keep it in the OS keychain once the settings UI exists.

**What travels:** `.tcon/tasks/T-*.md`, `.tcon/plans/*.md`, `.tcon/reviews/*.md` and `.tcon/board.json`. Nothing else: the
same allowlist runs on the sender, on the host (it refuses other paths) and on the receiver. A card's `pane`,
`worktree` and `session` stay on the machine they belong to.

**Projects** are matched by normalized git remote (`github.com/org/repo`), so the same repository in different folders on each machine is the same
project. A project without a remote only matches by folder name when you pass `--by-name`. The host project must already
exist (clone it there first); tCon never copies a source tree.

**Merging.** Each file is merged three ways against what both sides had at the last sync (`.tcon/sync-state.json`, never
synced). Different frontmatter keys merge, `labels`/`depends`/`commits` are unions, the progress logs are combined by date.
If both sides changed a scalar key, the newer `updated` wins and a log line records the other value. If both changed the
description or another section, both texts stay between `<<<<<<< mine (this device)` / `=======` /
`>>>>>>> theirs (host)` and the card gets `sync: conflict`. `tcon sync resolve T-12 mine|theirs|both` (or the sync_resolve
tool) settles it. If the column order of `board.json` changed on both sides, the host's wins and yours is saved in
`.tcon/sync-conflicts/`.

**Task ids.** The host is the id authority. If both sides created the same `T-n` while apart, the host's keeps it and the
local one gets the next free number; `depends` of local cards, plan/review files and `board.json` are updated. A card with
a branch or commits is not renumbered (its branch name would no longer match): it is flagged `sync: id-collision` and
skipped until you renumber it by hand.

**Offline.** Nothing is queued separately: files that differ from the last sync go out the next time `tcon sync now`
reaches the host. `tcon sync` shows `offline` with the time it started failing. Deleted tasks are not propagated (a file
missing on one side is copied back), so delete on both sides.

**Not built yet:** the desktop's per-project sync chip, background sync on change/reconnect, the conflict buttons on the
card and keychain storage for the token.
