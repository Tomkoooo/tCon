# mobile-shell (spike, not shipped)

Throw-away recipe to wrap the phone PWA (`src/pwa/`, T-45) in a Tauri 2 mobile shell and compare it with the
installed PWA. Findings and the decision: `docs/remote-clients.md`. Nothing here is built by CI or bundled in tCon.

Status: **untested**. It was written on a machine without Xcode or the Android SDK.

## Prerequisites

- iOS: full Xcode, an Apple ID (free signing works for your own device), `rustup target add aarch64-apple-ios`
- Android: Android Studio, SDK + NDK, `ANDROID_HOME` / `NDK_HOME`, `rustup target add aarch64-linux-android`
- `npm run build:pwa` in the repo root (writes `dist/pwa/`)

## Steps

```sh
cd tools/mobile-shell
cp -r ../../dist/pwa ./www            # the PWA bundle, offline copy
npm install --ignore-scripts          # repo rule: install scripts stay off
npx tauri ios init  && npx tauri ios dev       # or: tauri android init / android dev
```

`tauri.conf.json` here points `frontendDist` at `./www`, has a strict CSP and **no capabilities**:
the shell must not give the web content any Tauri IPC. It only needs the WebView and a WebSocket to the host.
For the tests that need native APIs (biometric key unlock, barcode scanner) add the matching plugin and a capability
file scoped to that plugin only, and note it in the doc.

The PWA bundle normally runs on the host's origin (`/pwa/` next to `/ws`). In the shell it runs from `tauri://localhost`,
so it needs the host address typed or scanned; `src/pwa/client.ts` derives it from `location`, so expect to pass it
as a setting for this spike. That gap is the main piece of real work a shell would need.
