# Tailscale setup

**What you'll get:** a tailnet where only your devices can reach the devbox, with HTTPS and a stable name.

Do this once in the [Tailscale admin console](https://login.tailscale.com/admin).

## 1. Tag and access rules

The container joins the tailnet with the tag `tag:tcon`. In **Access controls** add the tag and a rule that lets only you reach it:

```json
{
  "tagOwners": { "tag:tcon": ["autogroup:admin"] },
  "acls": [
    { "action": "accept", "src": ["autogroup:member"], "dst": ["tag:tcon:443"] }
  ]
}
```

Use a narrower `src` (your own user or a group) if the tailnet has other members. Merge this into your existing policy.
Do not open other ports: the box needs only 443.

## 2. DNS and certificates

In **DNS** turn on MagicDNS and HTTPS certificates. `tailscale serve` needs both to give you `https://<host>.<tailnet>.ts.net`.

## 3. Auth key

**Settings → Keys → Generate auth key**:

- Reusable: off (one-off)
- Pre-approved: on
- Tags: `tag:tcon`
- Expiry: 1 day

Put the key into `TS_AUTHKEY` for the first start only. See [Deploy](deploy.md).

## 4. Your phone

Install the Tailscale app on the phone, sign in, and keep the VPN on when you use the app.

## Check

- `tailscale status` on another device lists the host under its `TS_HOSTNAME`.
- With Tailscale off on your phone, the URL must not answer.
