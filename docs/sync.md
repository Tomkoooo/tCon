# Sync

tCon syncs between your own devices without a server or an account. Three layers, in this order:

1. **Remote-first (no sync).** If one desktop is the host (remote access, T-42..T-45), other devices see its live data and there is nothing to merge.
2. **Git-backed task sync.** *Not built yet.* Tasks are one Markdown file each, so a dedicated `tcon-sync` branch with per-file merges is the plan. Any file-based sync must pass `sync::is_syncable_path`.
3. **Encrypted device sync.** *Built (offline part):* Settings → Sync exports settings, keybindings, the project list and profile names as one encrypted text (Argon2id key from your passphrase, ChaCha20-Poly1305), and imports it on another device. Live sync over the paired-device channel is not built yet.

## What is synced

`~/.tcon/settings.json`, `~/.tcon/keybindings.json`, recent/pinned project paths, profile id, name and color.
Import replaces the two config files (the old ones are kept as `*.before-sync`) and only adds projects and profiles.

## What is never synced

Anything under `~/.claude`, any `CLAUDE_CONFIG_DIR`, Keychain items, Claude session ids, terminal/pty state, profile `env` values, `.env` files, keys and tokens.
This is enforced in code: the bundle type has fixed sections and rejects unknown ones, `env` is never exported or overwritten, and `sync::is_syncable_path` is an allowlist (task files, board config, the two config files) with tests for credential and session paths.
