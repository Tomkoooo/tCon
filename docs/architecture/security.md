# Security model

**What you'll get:** what protects a self-hosted tCon, and what does not.

For the desktop app's handling of Claude credentials, see [SECURITY.md](../../SECURITY.md).

## What an attacker with access can do

Anyone who reaches the host with the token can read and change every board under the work folder, start and stop agents, and read agent output.
Agents run Claude Code with your logins on the server. Through the web terminal an attacker can run any command as the `tcon` user. Treat access to the host as access to the box.

## Layers

| Layer | Protects against |
| --- | --- |
| Tailscale ACL on `tag:tcon:443` | Other people and devices on the internet or your tailnet |
| `tailscale serve`, loopback-only listeners | Anything reaching `tcon-host` or ttyd without going through HTTPS on the tailnet |
| Bearer token (`~/.tcon/host-token`, 32 random bytes, mode 0600) | A device on the tailnet that is allowed in but should not use the API |
| `Origin` check | A web page in your browser calling the host with a stolen or guessed token |
| Failed-login rate limit (10 per minute per address, then 429) | Guessing the token. Behind `tailscale serve` all clients share the proxy's address, so the limit applies to all of them |
| Command allowlist and `root` check | Calls outside boards and agents, and paths outside the work folder |
| ttyd basic auth and `tcon-attach` | A second password for the terminal. `tcon-attach` accepts only `main` and names like `tcon-<project>-<task>` |
| Agent environment filter | Agents never get variables that look like secrets (`*KEY*`, `*TOKEN*`) |
| Container limits, no Docker socket, `no-new-privileges` | A runaway or compromised agent taking over the server |

## Not covered

- The token is a single shared secret. There are no per-device keys, scopes or revocation yet other than replacing the token.
- The agents run with your Claude and GitHub logins. A prompt injection in a repository can make an agent misuse them. Give the logins the least rights you can.
- The tailnet is the encryption layer. There is no extra end-to-end encryption.

## Planned

Device pairing with scopes (view, tasks, terminal), per-device revocation and an audit log. The token stays as a fallback for headless setups.

## Report a problem

Use [GitHub private vulnerability reporting](https://github.com/Tomkoooo/tCon/security/advisories/new). See [SECURITY.md](../../SECURITY.md).
