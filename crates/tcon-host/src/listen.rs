//! Where host mode listens (loopback or the tailnet address) and the `Host` header rule that
//! stops DNS rebinding. Used by the desktop app; the headless binary binds where it is told.
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::AppState;
use crate::error::ApiError;

/// Which interface host mode binds to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Bind {
    Loopback,
    /// The Tailscale address: the hop is WireGuard-encrypted end to end.
    Tailnet,
    /// Plain LAN: refused until the end-to-end channel exists (docs/remote-security.md, T-43).
    Lan,
}

impl Bind {
    pub fn parse(s: &str) -> Bind {
        match s {
            "tailnet" => Bind::Tailnet,
            "lan" => Bind::Lan,
            _ => Bind::Loopback,
        }
    }
}

/// The address to listen on for `bind`, or why that isn't possible.
pub fn bind_ip(
    bind: Bind,
    tailscale_ip: impl FnOnce() -> Option<Ipv4Addr>,
) -> Result<IpAddr, String> {
    match bind {
        Bind::Loopback => Ok(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        Bind::Tailnet => tailscale_ip().map(IpAddr::V4).ok_or_else(|| {
            "Tailscale isn't running (no tailnet address found). Start Tailscale, or use loopback."
                .to_string()
        }),
        Bind::Lan => Err(
            "LAN access needs the end-to-end encrypted channel, which isn't built yet. Use your \
             tailnet instead (it is already encrypted)."
                .to_string(),
        ),
    }
}

/// `tailscale ip -4` (CLI in PATH, or the macOS app's bundled one), only a 100.64.0.0/10 address.
pub fn tailscale_ipv4() -> Option<Ipv4Addr> {
    for bin in [
        "tailscale",
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
    ] {
        let Ok(out) = std::process::Command::new(bin).args(["ip", "-4"]).output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        if let Some(ip) = String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|l| l.trim().parse::<Ipv4Addr>().ok())
            && is_cgnat(ip)
        {
            return Some(ip);
        }
    }
    None
}

fn is_cgnat(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

/// The host part of `host:port` / `[::1]:port`.
fn host_part(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    authority.rsplit_once(':').map_or(authority, |(h, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            authority
        }
    })
}

/// What the `Host` header may name on a desktop listener.
#[derive(Clone, Copy, Debug)]
pub struct HostRule {
    pub bind: Bind,
    pub ip: IpAddr,
}

impl HostRule {
    /// Anything other than loopback names, the bound IP, MagicDNS names (`*.ts.net`) and
    /// single-label tailnet names is refused: an attacker's domain pointed at this address
    /// (DNS rebinding) can't reach the API or the web app.
    pub fn allows(&self, authority: &str) -> bool {
        let h = host_part(authority).to_ascii_lowercase();
        if h.is_empty() {
            return false;
        }
        if matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1") || h == self.ip.to_string() {
            return true;
        }
        self.bind == Bind::Tailnet
            && (h.ends_with(".ts.net") || (!h.contains('.') && !h.contains(':')))
    }
}

pub async fn host_guard(State(st): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if let Some(rule) = st.host_rule {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        if !rule.allows(host) {
            return ApiError::forbidden("unknown host name").into_response();
        }
    }
    next.run(req).await
}

/// A running listener. Dropping it (or [`stop`](Self::stop)) shuts the server down.
pub struct Running {
    pub addr: SocketAddr,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    watch: Option<tokio::task::JoinHandle<()>>,
}

impl Running {
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(w) = self.watch.take() {
            w.abort();
        }
    }
}

/// Bind `addr` and serve the host on the current tokio runtime.
pub async fn serve(
    st: Arc<AppState>,
    addr: SocketAddr,
    web: Option<PathBuf>,
) -> Result<Running, String> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("can't listen on {addr}: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    // The desktop's project list changes while it runs: keep watching the boards it has.
    let watch = st.desktop.is_some().then(|| {
        let st = st.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(crate::REAP_EVERY / 6);
            loop {
                tick.tick().await;
                let s = st.clone();
                let _ = tokio::task::spawn_blocking(move || s.watch_projects()).await;
            }
        })
    });
    let app = crate::router(st, web).into_make_service_with_connect_info::<SocketAddr>();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });
    Ok(Running {
        addr,
        stop: Some(tx),
        watch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_is_refused_and_tailnet_needs_tailscale() {
        assert!(bind_ip(Bind::Lan, || None).is_err());
        assert!(bind_ip(Bind::Tailnet, || None).is_err());
        let ts = Ipv4Addr::new(100, 101, 102, 103);
        assert_eq!(bind_ip(Bind::Tailnet, || Some(ts)).unwrap(), IpAddr::V4(ts));
        assert!(bind_ip(Bind::Loopback, || None).unwrap().is_loopback());
    }

    #[test]
    fn only_cgnat_addresses_count_as_tailnet() {
        assert!(is_cgnat(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(is_cgnat(Ipv4Addr::new(100, 127, 255, 1)));
        assert!(!is_cgnat(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_cgnat(Ipv4Addr::new(192, 168, 1, 2)));
    }

    #[test]
    fn host_header_blocks_dns_rebinding() {
        let lo = HostRule {
            bind: Bind::Loopback,
            ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        };
        assert!(lo.allows("127.0.0.1:7878"));
        assert!(lo.allows("localhost:7878"));
        assert!(lo.allows("[::1]:7878"));
        assert!(!lo.allows("evil.example:7878"));
        assert!(!lo.allows("mybox:7878"));
        assert!(!lo.allows(""));
        let ts = HostRule {
            bind: Bind::Tailnet,
            ip: IpAddr::V4(Ipv4Addr::new(100, 100, 1, 2)),
        };
        assert!(ts.allows("100.100.1.2:7878"));
        assert!(ts.allows("mybox.tail1234.ts.net:7878"));
        assert!(ts.allows("mybox:7878"));
        assert!(!ts.allows("evil.example:7878"));
    }
}
