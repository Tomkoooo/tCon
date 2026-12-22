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

## Projects by git remote

A project is its repository, not a folder on one machine. The sync file (Settings → Sync) carries each project's
`origin` URL (never with credentials) next to its path; importing it on a device that doesn't have the folder lists the
project under "Projects to clone", and Clone… runs `git clone` into the folder you choose with your own git login.

On a `tcon-host` server you don't clone anything yourself: `tcon projects add https://github.com/org/repo` (or the
`project_register` command) serves the repository. The host clones it when an agent starts, the agent works in a worktree
and pushes, and the clone is deleted `--checkout-ttl` (default 30 min) after the last agent ended, so the server doesn't
collect old checkouts, `node_modules` or `target/`. Work that isn't pushed is never deleted: the clone stays and
`tcon checkouts` says why. The task board stays on the server next to the (absent) clone. See
[host API](host-api.md#projects-by-git-remote-docssyncmd).

### Keeping the host's code current

Cards travel by board sync, code travels by git. A `tcon-host` server fetches every project's `origin` every 15 minutes
(`--fetch-every`, `off` to disable) and again before an agent starts, then **fast-forwards** the checked-out branch.
It never merges, rebases, resets or stashes. A project is left exactly as it is, and you get one notification
("code not updated") with the reason, when:

- it has uncommitted changes to tracked files (the board in `.tcon/` doesn't count);
- it has local commits the remote doesn't, or its branch isn't on the remote, or no branch is checked out;
- a file git doesn't track is in the way of the update;
- the fetch fails (login, network), or the folder isn't a git repository.

An agent still starts, on the code that is there, and its card's log says the code is not current. While an agent works
directly in a project folder (board setting `isolation` other than `worktree`), the folder is fetched but not changed.
For a registered project that has no clone at the moment, the periodic check asks the remote whether the host can reach
it, so a login problem shows before an agent needs the code.

See the state with `tcon code` on the host (`code_status`), `tcon code update` (`code_update`) to try again now, or the
phone app's Projects screen.

## Board sync with a host

A local tCon and a `tcon-host` keep the same task boards without manual copying, in both directions.

```bash
export TCON_SYNC_TOKEN=…            # the host's token (~/.tcon/host-token on the host)
tcon sync connect https://<host>.<tailnet>.ts.net  # once; saved in ~/.tcon/sync-host.json (mode 0600)
cd my-project && tcon sync now      # pull, merge, renumber, push
tcon sync                           # in-sync | pending | conflicts | offline
```

Use the host's `https://` address, the same one the phone app opens (for example Tailscale Serve's
`https://<machine>.<tailnet>.ts.net`). Plain `http://` (a tailnet IP and port) works too. The certificate must be one a
browser trusts; credentials in the URL are refused. The token is saved in
`~/.tcon/sync-host.json` (mode 0600).

**What travels:** `.tcon/tasks/T-*.md`, `.tcon/plans/*.md`, `.tcon/reviews/*.md` and `.tcon/board.json`. Nothing else: the
same allowlist runs on the sender, on the host (it refuses other paths) and on the receiver. A card's `pane`,
`worktree` and `session` stay on the machine they belong to.

**Projects** are matched by normalized git remote (`github.com/org/repo`), so the same repository in different folders on each machine is the same
project. When neither side has a remote (a plain folder, or a repository without `origin`) the folder name is matched
automatically, if exactly one host project has it, and the match is remembered; `--by-name` also matches when only one side
has a remote. The host project must already exist: clone it there, or for a folder that isn't a git repository use
[workspace sync](#workspace-sync-folders-without-git). Board sync itself never copies a source tree.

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

### Which machine runs a card

Both sides see the same queue, so every queued or running card names its machine in `runner:` (`host`, or a computer's
id from `~/.tcon/machine.json`). Each queue only starts its own cards.

- In the Queue panel of a synced board, **Run on** (This Mac / Host) decides where tasks you add or approve in a plan
  run. `tcon queue add T-12 --runner host` does the same. A plan stream moves as a whole.
- A card queued or started without a machine gets one at the next sync: yours if it was queued here, the host's if it
  arrived from there.
- Cards, queue rows, the task drawer, the dashboard and the phone app say where each task runs ("Queued for Host",
  "Host", "This Mac"); a finished card keeps the label.
- **Send to host** (card menu, drawer, selection, or "Send queue to host" in the Run queue; agents:
  `tcon agent send T-12`) moves cards that are already here. A plan stream moves as a whole. A running
  agent is asked to commit, log where it is and stop. The `tcon/…` branches travel to the host as a git
  bundle over its authenticated API, without a push, and only ever fast-forward there; then the cards are
  queued for the host. Uncommitted changes, a diverged branch or a base commit the host can't get keep the
  card here (a stopped agent can be resumed). The Claude transcript stays on this computer: the host's
  agent continues from the card's progress log. Bringing work back from the host is not automatic.
- A card another machine is working can't be started, resumed or stopped here. If that machine can't finish it (the host
  is gone), starting it asks **Take over**; nothing is stopped over there.
- Auto-pickup, inbox planning, review and ship run on one machine, the one that turned them on. On a synced board where
  none is chosen, the desktop waits and the Queue panel asks.

Both sides need a tCon release that knows `runner:`: an older `tcon-host` starts every queued card it receives.

### Live sync in the desktop app

Settings → Sync → **Board sync with a host**: enter the host's address and token and press Connect (tCon checks both
against the host first). From then on the desktop keeps the boards of the projects open in the window in step with the
host by itself, so the host and the phone app see your local work live, and you see the host's agents live:

- A change under `.tcon/` here (only the synced paths above) syncs that project about 1.5 s later.
- The host's `board-changed` events (`/api/events`, kept open) sync the project right away.
- After a reconnect, and every 5 minutes as a safety net (every minute while the event stream is down), every project
  syncs. Offline projects are retried every 30 s.

The status bar shows **Synced**, **Syncing…**, **Sync pending**, **Host offline** or **Sync conflicts**; the Sync
settings list every project's state and have **Sync now**. Projects you closed lately keep syncing too if they synced before, so the host
doesn't show their old state.

A project the host doesn't have is registered there by its git remote (**Add new projects to the host**,
`sync.registerProjects`, on by default), once it is open and has a board. The host makes no clone until an agent runs,
and uses its own git credentials. A project without an https or ssh `origin` shows `not-on-host`: add a remote, run
`tcon sync now --by-name` once (live sync then follows the stored match), or, if it isn't a git repository at all, push it
with workspace sync (the buttons are next to it in the list).

**Start on host** on a card (or `tcon sync start T-12 [--plan]`) syncs the board and starts the agent on the host. It
warns about unpushed commits and uncommitted changes, which the host can't see. The desktop also notifies you about
the host's agents (for an open project through its synced board, so each event is reported once), and when the host has
not answered for 5 minutes (only while live sync is on). Turn it off with **Live sync** (`sync.live: false`); `tcon sync now` still works. The desktop and the `tcon` CLI
share `~/.tcon/sync-host.json`, so connecting in one connects the other.

## Workspace sync (folders without git)

A project whose root is not a git repository (notes, `reports/`, `sources/`, a few repositories inside) has nothing that
carries its files to the host. Workspace sync copies them, one direction per command:

```bash
tcon sync workspace status        # what would go each way, and how big it is; copies nothing
tcon sync workspace push          # the first time only shows the size; add --yes to copy
tcon sync workspace pull          # what the host created, same rule
```

Settings → Sync shows the same three actions next to such a project. The first `push` creates the folder on the host
(`<work>/<folder name>`, or the existing host folder of that name without a remote) and board sync then follows it.
Nothing runs by itself: push before you hand work to the host, pull afterwards.

**Never overwriting, never deleting.** New files are copied. A file that differs and changed on the sending side arrives
beside the other one as `name.sync-conflict-local-<hash>.ext` (on the host) or `name.sync-conflict-host-<hash>.ext`
(here); merge it by hand and delete the copy (copies never travel again). So a report the host edited comes back as a
copy, not over yours. A file deleted on one side is not copied there again, and the deletion is not propagated.

**Left out:** what `.gitignore` files and `.tcon/sync-ignore` (same syntax; it travels, so both sides use it) exclude,
`node_modules`, `.next`, `target`, `.git`, `.claude`, `.ssh`, `.aws`, `.gnupg`, `.env*` (except `*.example`), `*.pem`,
`*.key`, `.netrc`, `.npmrc`, SSH key files, symlinks and files over 512 MB. File permissions are not copied. Other
secrets in ordinary files **are** copied: list them in `.tcon/sync-ignore`.

**Nested repositories** are not copied. Their remote and branch are read, and `push` clones the missing ones on the host
with the host's own git login (the default branch if yours isn't pushed; a repository without a usable remote, or a
folder that already has files there, is reported and left alone). `status`, `push` and `pull` report unpushed commits and
uncommitted changes on either side, and repositories that are new on the host with the `git clone` to get them. `.git`
state never travels.

**Not built yet:** conflict buttons on the card (use `tcon sync resolve`) and keychain storage for the token.
