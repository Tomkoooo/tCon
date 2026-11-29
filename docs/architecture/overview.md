# Architecture overview

tCon is a Tauri 2 desktop app: a React + TypeScript frontend (`src/`) talking to a Rust backend (`src-tauri/`).
This page states the layer rules. The ones marked **(lint)** are enforced by `npm run lint`
(`.oxlintrc.json`); the rest are reviewed by hand.

## Layers

```
src/components/**, src/App.tsx   UI: renders state, calls actions. No backend calls of its own.
src/store/**, feature stores     State (zustand). One store per feature, owned by the feature folder.
src/api.ts, src/<feature>/api.ts Typed wrappers around Tauri commands. The only place that calls `invoke`.
src-tauri/src/**                 Backend. Commands are registered in `generate_handler!` in `lib.rs`.
```

## Rules

1. **UI never calls `invoke` directly (lint).** `src/components/**`, `src/App.tsx` and `src/store/**` must not
   import `@tauri-apps/api/core`. Add a typed wrapper to `src/api.ts` (or to the feature's own `api.ts`) instead.
   Listening to events (`@tauri-apps/api/event`) and the dialog/opener plugins are fine in components.
2. **One module per feature.** A feature (tasks, browser, search, terminal, theming, background) lives in its own
   folder with its own store and API wrapper; other code imports from it, it does not reach into other features'
   stores' internals. Put new features in a new folder instead of growing a shared file.
3. **Rust: one module per feature**, registered with a small additive edit in `lib.rs`. Backend modules do not
   depend on the UI; they talk to it through commands and events.
4. **File size.** Aim for at most ~400 lines per file. A longer file gets a one-line note at its top saying why
   (see the split backlog below). Smaller files mean fewer merge conflicts between parallel agents.
5. **No hard-coded colors, no inline scripts, no new `connect-src` hosts** (see CLAUDE.md and SECURITY.md).

## Gates

`npm run check` runs everything CI runs: `tsc --noEmit`, `oxlint`, `prettier --check`, the `node --test` suite,
`version:check`, `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` and the production build.
Format with `npm run format` and `cd src-tauri && cargo fmt`.

oxlint is used instead of ESLint because typescript-eslint does not support TypeScript 7 yet. Revisit when it does.
Some React Compiler style rules (`set-state-in-effect`, `purity`, `refs`) are switched off because existing code
trips them; turn them on per feature as code is cleaned up.

## Split backlog (files over ~400 lines)

`src-tauri/src/tasks.rs`, `security.rs`, `background.rs`, `git.rs`, `src/store/workspace.ts`,
`src/components/sidebar/GitPanel.tsx`, `src/components/tasks/BoardView.tsx`, `src/components/tasks/TasksView.tsx`.
Split them one at a time, as pure refactors, never next to a feature card that edits the same file.
