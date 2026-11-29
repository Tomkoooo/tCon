# Contributing to tCon

Thanks for your interest in improving tCon! Issues and pull requests are welcome.

- **Set up and run from source:** [docs/contributing/setup.md](docs/contributing/setup.md)
- **Checks, commit style and pull request workflow:** [docs/contributing/checks.md](docs/contributing/checks.md)
- **Releases (maintainers):** [docs/contributing/releases.md](docs/contributing/releases.md)
- **Code map and layer rules:** [docs/architecture/overview.md](docs/architecture/overview.md)
- **Rules for code and AI agents:** [CLAUDE.md](CLAUDE.md) (`AGENTS.md` is a link to it). Read it before your first change.

The short version:

```sh
npm i
npm run tauri dev
# before a pull request
npx tsc --noEmit && npm test && npm run build && npm run check:docs
cargo test --workspace && cargo clippy --workspace --all-targets
```

Add a line under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md) for user-facing changes, and keep each pull request to one change.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
