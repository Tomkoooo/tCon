# Hosting a tCon relay (future, not deployed)

**Status:** design and a prototype only. We do not run a relay today because stable hosting is not available yet.
Code: `tools/relay-prototype/` (not shipped).

## Design

```
phone / laptop ──outbound WSS──►  relay  ◄──outbound WSS── desktop host
                                  (forwards opaque frames)
```

- Both sides connect **outbound**, so it works behind any NAT and through HTTPS-only networks.
- The host registers under its public key (`/host/<key>`), clients connect to `/client/<key>`. One host per key; many clients.
- The relay prepends a 4-byte session id to client frames and routes host frames by it. It never parses payloads.
- Payloads are end-to-end encrypted by the pairing layer (T-41), so the relay sees only ciphertext, sizes and timing. A malicious relay can drop or delay traffic but not read or forge it.
- The relay cannot verify key ownership. An impostor can occupy a free key (availability only) because the E2E handshake fails for them.
- Slow clients: frames to a client use `try_send` and are dropped when its queue is full, so one stalled phone cannot block the host.
- Endpoints: `/health`, `/stats` (counts only).

## Sizing (measured on a laptop, relay and load generator on the same machine)

Load: each session = 1 host + 1 client, 5 KB/s each way as 100-byte frames echoed through the relay (terminal text is ~1-10 KB/s).

| Sessions | Relay RSS | CPU while running | Echo latency p50 / p95 | Failures |
|---|---|---|---|---|
| 100 | ~31 MB | ~25% of one core (shared with the generator, so pessimistic) | 0.22 / 0.40 ms | 0 |
| 1000 | ~277 MB | ~2.4 cores (shared with the generator) | 88 / 106 ms (the generator and relay were fighting for the same CPU) | 0 |

Reading: 100 sessions is trivial. The original estimate (hundreds of sessions on 1 vCPU / 512 MB) is plausible by memory (~0.25 MB per session at 1000), but the 1000 figure is contaminated by the generator and must be re-run from a second machine before it is trusted. Bandwidth, not CPU, should be the limit: 1000 sessions at 10 KB/s each way is ~20 MB/s, about 50 TB/month if saturated, so check the VPS traffic quota. Real use is bursty and far lower.

Reproduce: `cargo run --release --bin relay`, then `cargo run --release --bin loadtest -- 100 20 5000`, and watch `ps -o rss,%cpu -p <relay pid>`.

## Checklist before running it for real

- [ ] TLS in front (Caddy / nginx / Cloudflare), WebSocket upgrade allowed, idle timeout above the client ping interval.
- [ ] systemd unit or container with `Restart=always`; health check on `/health` from an external monitor with alerts.
- [ ] No content logging, no access logs with full URLs (they contain host keys); keep only counters.
- [ ] Limits: `RELAY_MAX_HOSTS`, `RELAY_MAX_CLIENTS`, max message size (1 MiB in the prototype), per-IP connect rate limit (not in the prototype).
- [ ] Raise the file descriptor limit (`ulimit -n`, `LimitNOFILE`) above 2x the target sessions.
- [ ] Clients and hosts auto-reconnect with backoff, so a relay restart is a short blip.
- [ ] Bandwidth quota and egress alerts on the VPS.
- [ ] A second instance and DNS failover only once real users depend on it.

## Alternative: TURN instead of a custom relay

If WebRTC is the main path, a TURN server (`coturn`, or a provider) is the standard relay for it and also forwards only encrypted bytes. A custom relay is only worth it if we want one transport that works the same on web, PWA and native without ICE.
