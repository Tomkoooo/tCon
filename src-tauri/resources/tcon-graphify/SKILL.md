---
name: tcon-graphify
description: Find code through the project's code graph instead of reading through the repository. Use only when the session context has a "Code graph (tCon)" section, when locating a symbol, its callers, or where a feature lives.
---
<!-- tcon-graphify: {{version}} -->

# Code graph

The "Code graph (tCon)" section of your session context gives the `graphify` command and the
`--graph` path. Put `--graph "<path>"` on every command below.

| You need | Command |
|---|---|
| Where a symbol is defined | `def NAME` |
| Who calls it / what it calls | `callers NAME`, `callees NAME` |
| Who imports a file | `importers FILE` |
| A file's symbols with line numbers | `outline FILE` |
| Tests of a symbol | `tests NAME` |
| Where a feature lives (no name yet) | `query "question"` (noisy and cut off; treat as leads) |

`NAME` accepts `Class.method` or `FILE:NAME` when it is ambiguous.

## How to work

1. Look up first; then open only the files and line ranges you will edit or must verify.
2. Fall back to searching and reading the code yourself when an answer is missing, ambiguous,
   truncated or not enough, or you are not sure it is right.
3. Don't trust an empty `callers` result for a change that breaks callers: search for the name too.
4. The graph is built from the main checkout when a session starts. Your own edits, and a
   worktree branch's changes, may not be in it. The code always wins.
5. Don't run `graphify extract`, `install` or `hook`: tCon builds the graph.
