# Remote access: security model

Status: the listener ships with T-42 (`src-tauri/src/remote/`: `server.rs` sockets, `session.rs`
protocol and rules, `auth.rs` keys/pairing/scopes). It is off by default and binds to loopback or
the Tailscale address only: **LAN binding is refused until the Noise channel below exists**, and on a
tailnet WireGuard provides the encryption while every message is still signed. Everything below is
what the listener, the relay (T-43) and the PWA must follow. User-facing summary: the "Remote access" section of `SECURITY.md`.

## What is at stake

A remote terminal is code execution as you, and a shell on your Mac can run `claude` with your
Claude login. So remote access is designed around one rule: **a device is trusted because you
approved its key once, on the host, not because it knows a URL or a token.**

## Threats and answers

| Threat | Answer |
|---|---|
| Network observer (café Wi-Fi, ISP) | End-to-end encrypted channel (below), independent of the transport. Plain `ws://` is never offered beyond loopback. |
| Relay / tunnel operator (T-43) | Sees only ciphertext and the device id. It cannot pair a device (needs the QR secret) or forge requests (needs a device key). |
| Stolen or lost phone | The device key is non-exportable and unlocked on the device (passkey / Face ID / fingerprint, re-unlock after idle: 15 min for `terminal`). Revoke the one device, or **Disconnect all**, on the host. Optional per-device expiry. |
| Website attacking a local server (CSRF, DNS rebinding) | Off by default; loopback-only until enabled. WebSocket `Origin` must match an allowlist, `Host` must match, and every request is signed by a device key a web page does not have. A page cannot make the browser sign anything. |
| Another device on the same LAN | The listener is not on the LAN unless you enable it. If it is, an unpaired device can only attempt pairing, which needs the one-time secret (128 bit) and is rate limited and locked out. |
| Shoulder-surfed / photographed QR code | The offer is single use and expires in 2 minutes; it is useless after the first pairing request. A fast attacker still lands in a pending approval, which you decline on the host. |
| Replay of a captured message | Per-device strictly increasing counter (persisted, survives restarts), timestamp window (±60 s), and the host key is part of the signed bytes (no replay against another host). |
| Compromised or over-privileged device | The scope is stored on the host, never taken from the message. `view` < `tasks` < `terminal`; a stronger need than the stored scope is denied and logged. |
| Malicious pairing request (name spoofing) | Names are stripped of control characters and capped at 40 characters before they reach the dialog or the log. |
| Malware already running as you | Out of scope (see `SECURITY.md`). Note the host key and device list are 0600 files; the key is never exposed to the webview. |

## Device identity

* **Host:** Ed25519 key in `~/.tcon/remote/host.key` (base64 seed, mode 0600; a looser file is
  refused). Read by Rust only. Moving it into the Keychain is a possible later step; the file
  keeps Linux and headless `tcon-host` identical. The fingerprint (first 16 bytes of
  SHA-256, hex) is shown on the host and on the phone so you can compare them.
* **Device:** Ed25519 key per install. The PWA uses WebCrypto (`Ed25519`, supported in current
  Safari, Chrome and Firefox; the key is generated non-extractable and stored in IndexedDB,
  gated by a passkey/WebAuthn user-verification before use). Native apps use Keychain/Keystore.
  Device id = hex of the first 16 bytes of SHA-256(public key).

## Pairing

1. Host: Settings → Remote → *Pair a device* creates an offer: a fresh 256-bit secret, valid 120 s,
   shown as a QR / link `tcon-pair:v1:<host-pubkey>.<secret>`. Starting a new offer replaces the old one.
2. Device: scans it, computes `proof = SHA-256("tcon-pair-v1" ‖ secret ‖ host-pubkey ‖ device-pubkey)`,
   signs it with its key and sends `{device pubkey, name, proof, signature}`. The secret itself is never
   transmitted, and the proof only fits that one device key (re-sending it with another key fails).
3. Host: checks the proof (constant time) and the signature, **consumes the offer** and shows
   "Pair 'iPhone'?" with the device fingerprint. Five wrong proofs burn the offer and block new offers
   for 60 s. At most four approvals wait at the same time; each expires after 120 s.
4. User picks the scope (default `view`) and optionally an expiry (with silent renewal on use).
   `terminal` additionally needs a 6-digit code shown in the dialog to be typed back. It is deliberately
   more than a click, and still only once per device.
5. The device is stored (`~/.tcon/remote/devices.json`, 0600, atomic writes). Later connections need
   nothing on the host.

If the QR is scanned over a channel the user cannot trust, compare the host fingerprint on both screens.

## Channel: decision

The authentication layer above works over any transport. Confidentiality has to come from
a channel the relay cannot read. Options evaluated:

* **Noise IK (`snow`)** with the pinned host key: small, no certificates, forward secrecy, mutual key
  authentication with the same keys as above (needs X25519 keys; derive them from the Ed25519 keys or
  keep a second static key per side, signed by the first). The PWA has no Noise, so it needs a small
  WASM build of a Noise implementation (~50 KB); the handshake is one round trip.
* **TLS with a pinned key fingerprint (`rustls`)** terminated at the host: browsers can't pin a
  self-signed certificate for a `wss://` connection, so a PWA would need a public hostname with a real
  certificate, which defeats a relay that must not see traffic. It works for native apps only.

**Decision:** Noise IK (WASM in the PWA, `snow` on the host) for T-42/T-43, with the Ed25519 signed
requests of this module on top (authorization, replay protection, scope) so a relay that terminates
TLS in front is still unable to act. Revisit if a browser-friendly TLS pinning option appears.
Until the channel exists, the listener must stay on loopback. Pairing is only allowed over the channel.

## Scopes

| Scope | Allows |
|---|---|
| `view` | Boards, agent status, task details. |
| `tasks` | `view` + create, plan, start and stop tasks, answer agent prompts. |
| `terminal` | `tasks` + raw pty access (code execution as you). |

The host decides the scope per request type through the T-40 command allowlist; commands not on the
list do not exist remotely. File access only inside project roots.

## What replaces a per-connection prompt

Approval happens once, at pairing. After that: device-side unlock (passkey / biometrics, re-unlock after
idle), a non-blocking "iPhone connected" notification and a status-bar chip on the host, optional expiry,
revoke one device / **Disconnect all**, the audit log, and an optional per-device "ask on this machine"
switch (default off).

## Audit log

`~/.tcon/remote-audit.log` (mode 0600), one line per event:
`<time> <device id> <name> <action> <outcome>`. Control characters are removed so a device cannot forge
lines. Rotation is T-42's job (keep it simple: rotate at ~5 MB, keep 3 files).

## Hardening checklist for the listener (T-42)

- [x] Disabled by default (`remote.enabled`); loopback unless the user picks the tailnet; LAN refused.
- [x] `Host` allowlist (loopback names, the bound IP, `*.ts.net`) and `Origin` must equal `Host` on every
  request, WebSocket upgrade and asset; no CORS headers at all.
- [x] No request is processed before `Authenticator::verify`; the only unsigned message is a pairing
  request, which needs the one-time secret and is rate limited. Unauthenticated sockets are dropped
  after 30 s (pairing: after the approval window), five failed messages close a socket, 16 sockets at most,
  512 KiB per message (large enough to save a source file from a remote workspace).
- [x] The device store is persisted after every accepted request (done in `verify`).
- [x] Per-request audit entries including denials (`pane.write`/`pane.resize` excluded: keystrokes).
  Log rotation is not done yet.
- [x] "Disconnect all" and revoke close open sockets as well as revoking.
- [ ] Headless `tcon-host token` fallback (T-61/T-62).
- [x] App CSP unchanged: all of this runs in Rust; the main webview got no new `connect-src`.
- [x] File access only inside project roots (the open/recent projects and `~/.tcon/worktrees`),
  symlinks resolved, `..` refused. A `tasks` device can only change title, status, priority, labels,
  description and queue/unqueue a task: never branch, worktree, pane or session.
- [ ] Notification when a device connects (the status-bar chip and the audit log exist).

## Terminal access

`pane.*` commands need the `terminal` scope, including `pane.attach` (raw output shows everything on
screen). A device attaches to a pane the desktop already runs, gets the last 128 KB so the screen isn't
blank, and is view-only until `pane.control`. One controller per pane: taking control replaces the
previous one. The desktop user always keeps the keyboard. Output goes to each device through a bounded
queue; a device that can't keep up loses old output (`pane-reset` event + a fresh replay), and the
terminal itself never waits for a device. Starting a task remotely sets `agent: queued`; the desktop's
run queue starts the agent.

## Prototype

`src-tauri/src/remote/auth.rs` implements keys, the pairing handshake, scope checks, replay protection,
the device store and the audit log, with tests for expired and reused codes, wrong secret and key,
replay, scope escalation, revoked and expired devices. `DeviceKey` is the reference for what a client does.
Crates: `ed25519-dalek` (signatures), `getrandom` (OS randomness), existing `sha2`. Wired to the listener in T-42.
