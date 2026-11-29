# Reaching tCon through Tailscale

Tailscale gives every device a private address (`100.x.y.z`) and name, reachable from anywhere without opening a port.
It tries a direct connection first and falls back to its own relays, so it works on cellular and behind CGNAT.
tCon only needs to be reachable on the tailnet; Tailscale handles the encryption and the device identity.

## Set up

1. Install Tailscale on the desktop (or the server/container running the tCon host) and on the phone, and sign in with the **same account**.
2. In the admin console enable **MagicDNS** and, for HTTPS, **HTTPS Certificates**.
3. Check the desktop: `tailscale status` should list the phone, and `tailscale ip -4` shows its address.
4. Expose the tCon host port inside the tailnet only. Recommended: let Tailscale terminate HTTPS so the phone web app is installable (service workers require HTTPS):
   ```sh
   tailscale serve --bg <host-port>        # https://<machine>.<tailnet>.ts.net  (tailnet only)
   tailscale serve status
   ```
   Do **not** use `tailscale funnel`: that publishes the service to the whole internet.
5. Open `https://<machine>.<tailnet>.ts.net` on the phone and add it to the home screen.

If you would rather skip `serve`, bind the host to the tailnet address (`tailscale ip -4`) instead of `0.0.0.0` and use `http://100.x.y.z:<port>`. It works, but the page is not installable and nothing but Tailscale's WireGuard protects the traffic.

## Tips

- **ACLs:** limit who can reach the host, e.g. only your phone to tag `tcon-host` on the host port. Default "all to all" is fine for a personal tailnet.
- **Names:** use the MagicDNS name rather than the IP; the IP can change if the device is re-added.
- **Detecting it from tCon (follow-up):** `tailscale status --json` gives `Self.TailscaleIPs`, `Self.DNSName` and `BackendState`. The app should show the address and a "Use Tailscale" toggle when `BackendState` is `Running`. Not implemented in this spike.
- **Container:** run `tailscaled` in the container with a persistent state volume, as in the self-hosting setup (T-59).
- **VPN pitfall:** with an exit node active, tools that probe your NAT (such as `nat-probe`) measure the exit node. Bind to the real interface.

## When the tailnet is down

- Symptoms: the phone shows Tailscale "disconnected", or the MagicDNS name does not resolve.
- Check `tailscale status` on the desktop (`BackendState` should be `Running`, the phone should not be `offline`) and `tailscale netcheck` for UDP/DERP reachability.
- Existing tCon sessions do not survive a tailnet drop but reconnect when it returns. Same-Wi-Fi LAN access still works. WebRTC (when built) is the independent fallback.
