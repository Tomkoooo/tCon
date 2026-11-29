# Checks

**What you'll get:** the commands that CI runs, so your pull request passes the first time.

## Before you open a pull request

```sh
npx tsc --noEmit
npm test
npm run build
npm run check:docs
cargo test --workspace
cargo clippy --workspace --all-targets
```

CI also runs `npm run version:check` and a dependency audit. The `core` job builds `tcon-core` and `tcon-host` alone, to prove they stay free of Tauri.

## Rules

- Add a line under `## [Unreleased]` in [CHANGELOG.md](../../CHANGELOG.md) for every user-facing change (Added, Changed, Fixed, Removed, Security). Write it for users. Skip pure refactors and docs.
- Commit subjects are short and imperative, under about 72 characters, no trailing period, with an optional `Area:` prefix: `Git graph: color commits by sync state`. Add a body when the *why* is not obvious.
- Stage only your files with an explicit pathspec (`git add path/…`).
- Never commit secrets: keys, tokens, `.env` files or the updater private key.
- Keep the strict CSP, and keep IPC limited to the `main` webview. The rules are in [CLAUDE.md](../../CLAUDE.md#security-rules).

## Pull requests

1. Fork the repository and branch from `main` (`feat/terminal-search`, `fix/git-graph-colors`).
2. Keep each pull request to one change. Open an issue first for larger features.
3. Run the checks and fill in the template.
4. A maintainer reviews and merges into `main`.

## Docs

`npm run check:docs` verifies that relative links and anchors in `README.md`, `CONTRIBUTING.md` and `docs/` resolve, that docs hold no
local paths, IP addresses or real tailnet names, and that the in-app Help links to existing guide pages. When you change a feature, update its guide page and the Help text in
`src/components/help/helpContent.ts`.

Docs style: imperative, short sentences, one task per page, and every page starts with "What you'll get".
