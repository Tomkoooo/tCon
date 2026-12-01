# mobile-shell (spike, not shipped)

Throw-away recipe to wrap the phone PWA (`src/pwa/`, served by `tcon-host`) in a Tauri 2 mobile shell and compare it with the
installed PWA. Findings and the decision: `docs/remote-clients.md`. Nothing here is built by CI or bundled in tCon.

Status: **untested**. It was written on a machine without Xcode or the Android SDK.

## Prerequisites

- iOS: full Xcode, an Apple ID (free signing works for your own device), `rustup target add aarch64-apple-ios`
- Android: Android Studio, SDK + NDK, `ANDROID_HOME` / `NDK_HOME`, `rustup target add aarch64-linux-android`
- `npm run build:pwa` in the repo root (writes `dist-pwa/`)

## Steps

```sh
cd tools/mobile-shell
cp -r ../../dist-pwa ./www           # the PWA bundle, offline copy
npm install --ignore-scripts          # repo rule: install scripts stay off
npx tauri ios init  && npx tauri ios dev       # or: tauri android init / android dev
```

`tauri.conf.json` here points `frontendDist` at `./www`, has a strict CSP and **no capabilities**:
the shell must not give the web content any Tauri IPC. It only needs the WebView and HTTPS (calls, SSE) plus wss for the terminal to the host.
For the tests that need native APIs (biometric key unlock, barcode scanner) add the matching plugin and a capability
file scoped to that plugin only, and note it in the doc.

The PWA bundle normally runs on the host's origin: `tcon-host serve --web dist-pwa` serves it and it calls `/api/*`
relative to that origin (`base` is `""` in `src/pwa/host.ts`). In the shell it runs from `tauri://localhost` (iOS) or
`http://tauri.localhost` (Android), so for the spike:

1. Start the host with `--allow-origin <the shell's origin>` (see `docs/host-api.md`) behind HTTPS (`tailscale serve`).
2. Pass the host URL as `base` to `httpTransport` (a spike-only setting; not done in the PWA yet).
3. Check that WebCrypto Ed25519 and IndexedDB work in that origin; if not, pairing cannot create the device key.

These gaps are the main piece of real work a shell would need.
