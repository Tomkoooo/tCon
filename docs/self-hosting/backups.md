# Back up

**What you'll get:** a way back after a disk failure or a bad update.

## What matters

| Volume | Back it up? | Why |
| --- | --- | --- |
| `tcon-work` | Yes | Repositories (unpushed commits) and task boards (`.tcon/` is not in git by default) |
| `tcon-home` | Yes | Claude and GitHub logins, tmux config, your session history |
| `tcon-ts` | Optional | Without it you need a new auth key |

## Boards: keep them in a private repository

```sh
gh repo clone <owner>/tcon-boards /work/tcon-boards
ln -s /work/tcon-boards/<project> /work/<project>/.tcon
echo .tcon >> /work/<project>/.git/info/exclude
```

Commit and push regularly. In a tmux window:

```sh
while true; do (cd /work/tcon-boards && git add -A && git commit -qm "board $(date +%F-%H%M)"; git pull --rebase -q && git push -q); sleep 300; done
```

Push your branches too. Agents commit in worktrees, and unpushed commits are the work you lose first.

## Volume backup

Stop writes first (`docker compose stop`), then:

```sh
docker run --rm -v <stack>_tcon-work:/data:ro -v "$PWD":/backup alpine \
  tar czf /backup/tcon-work-$(date +%F).tgz -C /data .
docker run --rm -v <stack>_tcon-home:/data:ro -v "$PWD":/backup alpine \
  tar czf /backup/tcon-home-$(date +%F).tgz -C /data .
```

Volume names carry the stack's prefix: check with `docker volume ls`. Store the archives off the server and encrypt them. `tcon-home` holds logins.
Restore by extracting into an empty volume of the same name before the first start.

## Test a restore

Once, on a spare machine. A backup you never restored is a guess.
