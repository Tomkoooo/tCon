# Security checklist

**What you'll get:** a short list to run through before you rely on the host. The reasons are in the [security model](../architecture/security.md).

## Network

- [ ] The stack publishes no ports (`docker ps` shows none).
- [ ] The Tailscale ACL lets only your own user or group reach `tag:tcon:443`.
- [ ] The URL does not answer with Tailscale off on your phone.
- [ ] `TS_AUTHKEY` is removed from the stack. Old keys are revoked or expired.
- [ ] No Docker socket is mounted. No `privileged`.

## Credentials

- [ ] `TTYD_CREDENTIAL` is a long random password, not reused.
- [ ] The host token (`tcon-host token`) is only on your devices. Rotate it if a phone is lost: delete `~/.tcon/host-token` and restart `tcon-host`.
- [ ] GitHub: use a fine-grained token or `gh` login limited to the repositories the agents need.
- [ ] Git identity uses a noreply address.
- [ ] Do not put secrets into the task files or agent prompts. Agents never get environment variables that look like secrets (`*KEY*`, `*TOKEN*`).

## Container

- [ ] Limits are set (CPU, memory, pids) and `no-new-privileges` is on.
- [ ] Image is rebuilt or the Claude CLI and tools are updated regularly: see [Update](updating.md).
- [ ] [Backups](backups.md) exist and a restore worked once.

## Lost phone

1. In the Tailscale admin console remove the phone's device.
2. Rotate the host token.
3. Change `TTYD_CREDENTIAL` and redeploy.
4. Review recent commits and agent sessions.
