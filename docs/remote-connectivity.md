# Reaching the host without open ports (T-43 spike)

Most users have no open ports: the desktop sits behind a home router (NAT) or a carrier-grade NAT (CGNAT),
and the phone is on cellular. This note compares the ways to connect anyway, records what the spike measured
and what it could **not** measure yet, and ends with a recommendation.

"No open port" never means "no servers". Google Remote Desktop and similar tools work because Google runs the
signalling and relay servers. The question is only which servers *you* have to run or trust.

## Options

| Route | Needs | Works when | Cost / risk |
|---|---|---|---|
| **LAN direct** | same network, address from QR/mDNS | always on the same Wi-Fi | none |
| **Tailscale** | Tailscale on both devices | almost always (it hole-punches and falls back to its own relays, DERP) | free tier for personal use; depends on a third party; see `remote-tailscale.md` |
| **WebRTC data channel** | public STUN (free), a small rendezvous for reconnects, optional TURN | at least one side has an endpoint-independent ("cone") NAT | no server of ours for the first pairing; TURN needed for the hard cases |
| **Relay (ours)** | a VPS that stays up | always (outbound WebSockets only) | we run and monitor it; see `relay-hosting.md` |
| UPnP / NAT-PMP port mapping | router support | home routers with UPnP on | optional extra, never required; not built in this spike |

## What was built

- `tools/webrtc-prototype/` (not shipped): `nat-probe` (classifies the NAT with STUN), `host` / `join`
  (WebRTC data channel, serverless copy-paste signalling, RTT + throughput + the candidate types actually used,
  optional TURN, `--relay-only` to test TURN), `loopback` (self-test).
- `tools/relay-prototype/` (not shipped): axum WebSocket relay + `loadtest`.

Run the matrix yourself on each network pair:

```sh
cd tools/webrtc-prototype
cargo run --release -- nat-probe [--bind <LAN IP>]     # on each device/network
cargo run --release -- host                            # desktop: prints an OFFER, then waits for the ANSWER
cargo run --release -- join                            # other device: paste OFFER, send ANSWER back
```

`--bind` matters: if the default route goes through a VPN or Tailscale exit node the probe measures
*that* NAT. The tool warns when it detects this. (It happened during the spike, see below.)

## Results so far

Measured on one macOS laptop on 2026-11-29. Only one network was available, so the cross-network cells are open.

| Test | Result |
|---|---|
| `nat-probe` on the home Wi-Fi (`--bind` the LAN IP) | **cone NAT** (same public port from 3 STUN servers), not CGNAT: hole punching can work. STUN RTT 18-40 ms |
| `nat-probe` through the laptop's default route (Tailscale/VPN exit) | **symmetric** (port differs per destination). A reminder to always bind to the real interface |
| WebRTC data channel, both peers in one process (`loopback`) | connects, `host<->host` path, RTT p50 1.1 ms, p95 1.3 ms, 0 lost, ~7 Mbit/s echo (debug build, so a floor). Connect took ~5 s here, almost all of it ICE gathering waiting on STUN timeouts for the second server; plan to gather with one STUN server or trickle ICE |
| Phone on cellular -> home desktop | **not measured** |
| Phone on Wi-Fi (other network) -> home desktop | **not measured** |
| Laptop on another network -> home desktop | **not measured** |
| Both sides behind symmetric/CGNAT -> TURN relay | **not measured** (needs a TURN server) |

For the open rows, record: `nat-probe` output on both sides, the JSON line from `join` (`path` shows
`srflx<->srflx` = hole punched, `relay` = TURN was needed), and the time to connect.

## Findings that affect the design

1. **Crate churn.** `webrtc` 0.17.1 does not compile against the newest `webrtc-sctp` 0.17.3 (missing `mtu` field); the prototype pins `webrtc-sctp = 0.17.1` in `Cargo.lock`. The crate has also moved to a 0.21 line that this spike did not evaluate, and `str0m` (sans-IO) was not compared. Budget a short evaluation of both before building the real transport.
2. **Gathering time.** Waiting for all STUN servers before sending the offer costs seconds when one is slow. Use two STUN servers at most and a short gather timeout, or trickle candidates over the rendezvous.
3. **No trickle needed for first pairing.** The full offer (with candidates) is a single base64 line, small enough for a QR code or short link.
4. **TURN only forwards ciphertext** (DTLS, plus T-41 end to end on top), so a third-party TURN does not see terminal content.
5. Free TURN: Cloudflare's Realtime TURN lists 1,000 GB/month free, then $0.05/GB, but its docs disagree on whether the free tier applies to standalone TURN. Verify before relying on it. Self-hosting `coturn` on any VPS is the fallback.

## Recommendation (provisional)

1. **Ship Tailscale support and its guide first**: it already works for people who use it (T-59) and needs no new infrastructure.
2. **Build WebRTC as the "no extra account" path** for first pairing and reconnects, with configurable STUN and an optional TURN URL + credentials. LAN direct is tried first.
3. **Do not build or run a tCon relay yet.** Keep `relay-hosting.md` and the prototype ready for when stable hosting exists. The relay is the only route that always works, so it is the answer if the WebRTC success rate turns out too low.

**Go / no-go for WebRTC: conditional go.** The home NAT here is a cone NAT and the data channel works end to end, which is all this machine can prove. The deciding number is the success rate of phone-on-cellular -> home desktop *without* TURN. Proposed bar: go if direct succeeds in at least ~80% of 10 attempts across two carriers; otherwise make TURN (or the relay) a required part of the feature rather than optional. Fill in the table above to settle it.
