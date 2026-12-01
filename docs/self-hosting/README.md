# Self-hosting overview

**What you'll get:** a server (the devbox) that runs your Claude agents around the clock, with a phone app and a web terminal that only your own devices can reach.

## What runs where

```
phone / laptop --(tailnet, HTTPS)--> tailscale serve :443
    /      --> tcon-host 127.0.0.1:8787  (phone app + /api, bearer token)
    /term  --> ttyd      127.0.0.1:7681  (basic auth) --> tmux
```

One container holds everything:

- `tcon-host`: the board API, live events and the agent runner. Agents run in tmux sessions.
- The phone app, served by `tcon-host`.
- ttyd: a web terminal into tmux.
- Tailscale: the only way in. The container publishes no ports and has no Docker socket.
- Dev tools: git, `gh`, Node, Rust, the Claude CLI.

Three volumes keep state across redeploys: the home folder (logins, tmux config), `/work` (your repositories and boards) and the Tailscale login.

## Steps

1. [Set up Tailscale](tailscale.md): a tag, access rules, an auth key.
2. [Deploy the container](deploy.md) with Docker Compose or Portainer, and log in to Claude and GitHub.
3. [Install the phone app](../phone.md).
4. Walk through the [security checklist](security-checklist.md).
5. Later: [update](updating.md) and [back up](backups.md).

## What you need

- A server that runs Docker (x86_64 or arm64) with a few GB of RAM. The reference limits are 3 CPUs and 6 GB.
- A [Tailscale](https://tailscale.com) account.
- A Claude account for the agents, and a GitHub account if agents open pull requests.
- A container registry, or build the image on the server.

The image and its scripts are in [`deploy/devbox`](../../deploy/devbox/README.md). The HTTP API is in [Host HTTP API](../host-api.md).
