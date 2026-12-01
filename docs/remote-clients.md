# Remote clients: PWA or native shells? (T-49)

Question: does tCon need store apps on phones and tablets, or is the phone web app (PWA, `src/pwa/`, served by `tcon-host`) enough?
How the PWA works: [Phone app](phone.md), `remote-architecture.md`, `host-api.md`.

**Status: recommendation from the code and from documented platform behaviour. The device tests in
"Spike checklist" have not been run** (the spike machine had no Xcode, Android SDK or phone). Do them
before acting on the "later" items below.

## Recommendation

1. **Ship the PWA only, for now.** It already does everything the phone needs: boards, agent status,
   approvals, terminal (`phone.md`). It costs nothing to distribute (`tcon-host serve --web dist-pwa` serves it),
   updates itself with the host, and needs no store review, so there is nothing new to maintain.
2. **Desktop stays the Tauri app** (macOS, Linux, Windows). A browser tab against a host (`tcon-host`, or the desktop app's host mode) works on any OS,
   including tablets and Chromebooks.
3. **Do not build store apps yet.** Revisit when one of these hurts in real use:
   - you need alerts while the phone is locked and the PWA's alerts are not enough (see "Push" below);
   - iOS evicts the PWA's device key or kills its connection too often (see "Spike checklist");
   - you want a QR scanner that is more reliable than the browser's.
4. If one of them does, the cheapest next step is a **thin Tauri 2 mobile shell** around the same PWA bundle
   (`tools/mobile-shell/`), not a second UI. Android first (cheapest, easiest to sideload), iOS second.

## What a native shell would add

| Capability | Installed PWA | Tauri mobile shell | Matters for tCon? |
|---|---|---|---|
| UI, pairing, signed calls, terminal | Yes, same code (HTTP calls + SSE events + `/api/term` WebSocket) | Same code, but see "Shell gaps" | – |
| Device key storage | WebCrypto Ed25519, non-extractable, in IndexedDB. Browser can drop it if site data is cleared; on iOS, data of a non-installed site is purged after ~7 days idle (an installed Home Screen app is exempt) | Keychain / Keystore, can require biometrics | Medium: losing the key means re-pairing, not data loss |
| Biometric unlock | WebAuthn passkey gate is possible but not built (`remote-security.md`, "Device identity"); not built in `src/pwa/device.ts` | Native biometric plugin | Nice to have |
| QR scan | `BarcodeDetector` (Chromium only) or a JS decoder with `getUserMedia`; fine in Safari too, only slower | `barcode-scanner` plugin | Low: pairing happens once. Typing the link works too |
| Connection while backgrounded | Suspended soon after the screen locks; the SSE stream reconnects with backoff (`src/transport.ts`) and the board reloads on return | Same on iOS (no long-lived sockets without a push/VoIP reason); Android can run a foreground service | Low: tCon already resyncs state on reconnect |
| Push while closed | Web Push needs a push service | APNs / FCM need a push service | **The real difference**, see below |
| Distribution | URL + "Add to Home Screen" | App Store / Play Store or sideload | Cost, see below |

The shell does not make the connection more reliable on iOS: both are WKWebView and both are suspended in the
background. Reliability comes from the resync-on-reconnect design, not from the container.

## Push notifications

"Agent needs you" while the phone is locked is the one feature a PWA cannot do alone. Options:

| Option | Needs | Verdict |
|---|---|---|
| **In-app alerts only** (today) | Nothing. Notification API while the PWA is open, badge/list in the app | Fine for v0.4. Honest limitation to document |
| **Web Push** (VAPID) to the installed PWA | `tcon-host` posts to the browser vendor's push endpoint (Apple/Google/Mozilla), a plain HTTPS call it can make itself. No server of ours; VAPID keys live on the host. iOS 16.4+ and only for Home-Screen-installed PWAs | **Recommended next step.** The host already has network access; payloads are encrypted for the device, and should carry no content ("an agent needs you"), the PWA fetches details after opening |
| **Native push** (APNs/FCM) via a store app | Apple Developer account, FCM project, and a service that holds the provider keys and forwards pushes. That is a server we would have to run and protect | Only if Web Push is not reliable enough. Design it like the relay in `docs/relay-hosting.md`: a minimal service that sees only a device token and an opaque "wake" payload |

So the decision that remains is Web Push on the host (no new infrastructure) versus a push relay (new server).
Prefer Web Push; build it as a separate task: subscribe in the PWA, store the subscription per paired device in
the host's device list, send when an agent becomes blocked or finished (the events behind "Needs you"), revoke with the device.

## Other platforms

- **macOS**: the desktop app (Tauri, dmg) is the client and can be the host.
- **Linux**: deb / AppImage / rpm are built by `release.yml`. `tcon-host` (headless, tmux agents) targets Linux.
- **Windows**: the desktop app is built by `release.yml` (NSIS, unsigned; README lists the limits), so it needs no native client.
  As a host it is a desktop app only: `tcon-host`'s agent runner uses tmux. As a *client*, any Windows browser or
  the installed PWA (Edge/Chrome "Install") works against a Mac, Linux or `tcon-host` host.
- **iPad / Android tablets / Chromebooks**: the PWA; the layout is phone-first, so check it at tablet width.

## Shell gaps (what a shell would have to add)

The PWA calls the host on its own origin (`base` is empty in `httpTransport`). A shell loads the bundle from the app
origin, so it needs: a host address setting (typed or from the pairing QR) passed as `base`; the host started with
`--allow-origin` for the shell's origin; a CSP `connect-src` for the host over `https:`/`wss:`; and a check that the
device key works in that WebView. This is the real work, not the packaging.

## Cost and maintenance if store apps are added later

| Item | iOS | Android |
|---|---|---|
| Account | Apple Developer Program, 99 USD/year | Google Play, 25 USD once |
| Signing | Certificates + provisioning, renewed yearly | Upload key + Play App Signing (the key must not be lost) |
| Review | Every update; a remote terminal / "runs code on another machine" app needs a careful review note, and Apple has rejected apps that download and run code | Lighter, still policy-reviewed |
| CI | macOS runner and signing secrets (the repo already keeps the updater key as a secret and pins actions to SHAs) | Android SDK/NDK on Linux runner |
| Ongoing | Tauri mobile is younger than desktop: plugin gaps, Xcode/Gradle bumps, OS releases | same |
| Security surface | A second capability file with no remote IPC (rule: child/remote content never gets permissions); the shell must load only the bundled PWA and connect out over HTTPS (no Tauri IPC) | same |

Sideloading (Android APK from the release page, iOS TestFlight) avoids the store fees' review but not signing.

## Spike checklist (not yet run)

Shell gaps are in `tools/mobile-shell/README.md`. Build with it, install on one iPhone and one Android phone, then fill this in:

- [ ] Shell loads the bundled PWA and pairs with a host (LAN)
- [ ] Device key survives app restart, phone reboot, and (for the PWA) 7+ days idle on iOS
- [ ] Reconnect time after the screen was locked for 1 min / 10 min / 1 h (PWA vs shell)
- [ ] QR scan time and success rate (PWA vs shell plugin)
- [ ] Biometric gate on the key works in the shell; WebAuthn gate works in the PWA
- [ ] Web Push received on a locked iPhone from a test VAPID sender
- [ ] Windows: PWA installs and pairs against a host
- [ ] Shell: WebCrypto Ed25519 and IndexedDB work from `tauri://localhost` / `http://tauri.localhost` (secure context), and the host accepts that origin (`--allow-origin`)

Revisit the recommendation after these results; only the rows that fail for the PWA justify a shell.
