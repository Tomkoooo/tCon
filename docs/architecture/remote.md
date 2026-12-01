# Remote access

**What you'll get:** how the phone app reaches your boards and agents.

## Pieces

- **`tcon-host`** (`crates/tcon-host`): an HTTP server for the boards under a work folder, with live events and an agent runner. See [Host HTTP API](../host-api.md).
- **Host mode in the desktop app** (`src-tauri/src/remote/host.rs`): the same server embedded in tCon, off by default. Projects are the ones open in the window, agents start through the desktop's own run queue (never tmux), and terminals come from the desktop's PTY manager. Paired devices get a scope; see [Remote access: security model](../remote-security.md).
- **The phone app** (`src/pwa`): a PWA that `tcon-host` serves from `--web <dir>`. It uses the same task types as the desktop.
- **The devbox** (`deploy/devbox`): a container that runs `tcon-host`, a web terminal and Tailscale. See [Self-hosting](../self-hosting/README.md).

## One command surface, two transports

The frontend calls the backend through `src/api.ts`. A transport (`src/transport.ts`) chooses how the call travels:

| Transport | Used by | Path |
| --- | --- | --- |
| Tauri IPC | Desktop | `invoke("<command>", args)` |
| HTTP | Phone app | `POST /api/rpc/<command>` with a bearer token |

The host exposes only an allowlist of commands (boards and agents). File access, terminals and credentials are not reachable over HTTP.
Live updates arrive as Server-Sent Events on `/api/events`: `board-changed` and `agent`.

## Request path in the devbox

```
phone --(WireGuard tailnet, HTTPS by tailscale serve)--> 127.0.0.1:8787 tcon-host
                                                     \-> 127.0.0.1:7681/term ttyd -> tmux
```

`tailscale serve` terminates TLS and forwards to loopback. Nothing else listens on a public interface.

## Not in this version

End-to-end encryption (the Noise channel) is planned and not shipped, so host mode listens on loopback or the tailnet only. The phone web app still signs in with the host token; pairing it with its own key is planned. See [Security model](security.md).
