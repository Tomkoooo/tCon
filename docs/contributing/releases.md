# Releases

**What you'll get:** a published version that installed apps pick up through the updater.

Maintainers only.

## Version scheme

SemVer. The version is the same in `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `crates/tcon-core/Cargo.toml`, `crates/tcon-host/Cargo.toml`, `Cargo.lock` and `src-tauri/tauri.conf.json`.
Never edit them by hand.

- Below 1.0 every release is an alpha: `0.MINOR.PATCH-alpha.N`, then `-beta.N`, `-rc.N`, then the plain version.
- `alpha`: the next build of the same feature set. `patch`: fixes. `minor`: new features or breaking changes (pre-1.0). `major`: 1.0 and later breaking changes.

## Release

1. Run `npm run version:bump -- alpha` (or `patch`, `minor`, `beta`, `rc`, `release`, or an explicit `x.y.z[-alpha.N]`). It updates all files and moves the Unreleased notes into a new CHANGELOG section.
2. Edit that CHANGELOG section.
3. Run `npm run version:check`.
4. Commit as `Release v<version>` and push to `main`.
5. [`release.yml`](../../.github/workflows/release.yml) builds macOS and Linux into a draft release, writes the updater manifest `latest.json` and publishes it with the CHANGELOG section as notes. A version that already has a release is skipped.

0.x versions, alphas included, are normal GitHub releases so the auto-updater (which reads `releases/latest`) finds them. From 1.0, prerelease versions become GitHub prereleases.

## Signing

Update bundles are signed with the `TAURI_SIGNING_PRIVATE_KEY` repository secret. The public key is in `tauri.conf.json` under `plugins.updater.pubkey`.
Do not change the key: installed apps would reject updates. macOS builds are not notarized yet.

See also [CLAUDE.md](../../CLAUDE.md#releasing).
