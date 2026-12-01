# Git

**What you'll get:** staging, commits, branches, sync and a commit graph without leaving tCon.

![Source control panel with a commit graph and a commit hover card](../screenshots/git-graph.png)

## Commit

1. Open Source Control with **⇧⌘G**.
2. Hover a file to stage, unstage, discard or open it. Click it for a diff.
3. Type a message and press **⌘↵** to commit, or **⇧⌘↵** to commit and push. The arrow next to Commit has **Amend**.

## Branches and sync

- Click the branch name for the switcher: new branch, stash, pop stash. Double-click a branch under Branches to check it out.
- Fetch, pull and push are in the header and the Graph toolbar. A branch without upstream shows **Publish**.

## Graph

The current commit is a hollow circle and merges are rings. **Auto** shows the current branch and its upstream. Switch to **All branches** in the Graph header.

A thin bar on the left marks commits to push (orange), to pull (blue) and only on unpushed branches (purple).

Hover a commit for the message, stats and actions: copy the hash, open on GitHub, check out, or branch from it. Right-click gives the same actions.
Double-click opens its changes.

## Worktrees

tCon lists worktrees. Agents with worktree isolation use them: see [Tasks and agents](tasks-and-agents.md#isolation).
