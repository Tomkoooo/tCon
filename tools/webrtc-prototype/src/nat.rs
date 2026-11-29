//! `nat-probe`: classify the NAT in front of this machine with plain STUN.
//!
//! One UDP socket asks several STUN servers "what address do you see me as?".
//! If every server sees the same public port the NAT keeps one mapping per local
//! socket (endpoint-independent, "cone"): WebRTC can punch through it.
//! If the port changes per destination the mapping is endpoint-dependent
//! ("symmetric"): direct connections only work when the *other* side is a cone NAT
//! with an open filter, and usually need a relay (TURN) when both sides are like this.
use anyhow::{bail, Context, Result};
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::net::{lookup_host, UdpSocket};

pub const DEFAULT_SERVERS: &[&str] = &["stun.l.google.com:19302", "stun1.l.google.com:19302", "stun.cloudflare.com:3478"];

pub struct Mapping {
    pub server: String,
    pub mapped: SocketAddr,
    pub rtt_ms: u128,
}

/// Build a STUN Binding request (RFC 5389): type 0x0001, no attributes.
fn binding_request(txid: [u8; 12]) -> Vec<u8> {
    let mut m = vec![0x00, 0x01, 0x00, 0x00, 0x21, 0x12, 0xA4, 0x42];
    m.extend_from_slice(&txid);
    m
}

/// Pull the (XOR-)MAPPED-ADDRESS out of a Binding success response.
fn parse_mapped(buf: &[u8], txid: &[u8; 12]) -> Option<SocketAddr> {
    if buf.len() < 20 || buf[0] != 0x01 || buf[1] != 0x01 || &buf[8..20] != txid {
        return None;
    }
    let end = (20 + u16::from_be_bytes([buf[2], buf[3]]) as usize).min(buf.len());
    let mut i = 20;
    while i + 4 <= end {
        let (t, l) = (u16::from_be_bytes([buf[i], buf[i + 1]]), u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize);
        let v = buf.get(i + 4..i + 4 + l)?;
        if (t == 0x0020 || t == 0x0001) && v.len() >= 8 && v[1] == 0x01 {
            let xor = t == 0x0020;
            let mut port = u16::from_be_bytes([v[2], v[3]]);
            let mut ip = [v[4], v[5], v[6], v[7]];
            if xor {
                port ^= 0x2112;
                for (b, k) in ip.iter_mut().zip([0x21, 0x12, 0xA4, 0x42]) {
                    *b ^= k;
                }
            }
            return Some(SocketAddr::new(IpAddr::from(ip), port));
        }
        i += 4 + ((l + 3) & !3);
    }
    None
}

async fn ask(sock: &UdpSocket, server: &str) -> Result<Mapping> {
    let target = lookup_host(server).await?.find(|a| a.is_ipv4()).context("no IPv4 address")?;
    let mut txid = [0u8; 12];
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) ^ std::process::id() as u64 ^ target.port() as u64;
    for (i, b) in txid.iter_mut().enumerate() {
        *b = (seed.rotate_left(i as u32 * 5) >> 3) as u8 ^ (i as u8).wrapping_mul(31);
    }
    let started = Instant::now();
    for _ in 0..3 {
        sock.send_to(&binding_request(txid), target).await?;
        let mut buf = [0u8; 512];
        if let Ok(Ok((n, from))) = tokio::time::timeout(Duration::from_millis(1200), sock.recv_from(&mut buf)).await {
            if from == target {
                if let Some(mapped) = parse_mapped(&buf[..n], &txid) {
                    return Ok(Mapping { server: server.into(), mapped, rtt_ms: started.elapsed().as_millis() });
                }
            }
        }
    }
    bail!("{server}: no STUN answer (UDP blocked?)")
}

fn local_ip() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("1.1.1.1:53").ok()?; // no packet is sent, this only selects the route
    Some(s.local_addr().ok()?.ip())
}

fn is_cgnat(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
}
fn is_private(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.is_private() || v4.is_link_local() || is_cgnat(IpAddr::V4(v4)))
}

pub async fn run(servers: Vec<String>, bind: Option<IpAddr>) -> Result<()> {
    let sock = UdpSocket::bind(SocketAddr::new(bind.unwrap_or_else(|| IpAddr::from([0, 0, 0, 0])), 0)).await?;
    let local = bind.or_else(local_ip);
    if matches!(local, Some(ip) if is_cgnat(ip)) {
        eprintln!("note: the default route goes through a VPN/Tailscale interface ({}). That measures the VPN exit, not your home NAT. Re-run with --bind <your LAN or Wi-Fi IP>.", local.unwrap());
    }
    let mut maps = Vec::new();
    for s in &servers {
        match ask(&sock, s).await {
            Ok(m) => maps.push(m),
            Err(e) => eprintln!("  ! {e}"),
        }
    }
    if maps.is_empty() {
        bail!("no STUN server answered: UDP is blocked on this network, WebRTC direct is impossible, use TURN over TCP/443 or Tailscale");
    }
    println!("local address : {}", local.map(|l| l.to_string()).unwrap_or("?".into()));
    for m in &maps {
        println!("  {:<28} sees {}  ({} ms)", m.server, m.mapped, m.rtt_ms);
    }
    let ports: std::collections::BTreeSet<u16> = maps.iter().map(|m| m.mapped.port()).collect();
    let ips: std::collections::BTreeSet<IpAddr> = maps.iter().map(|m| m.mapped.ip()).collect();
    let behaviour = if maps.len() < 2 {
        "unknown (only one server answered)"
    } else if ports.len() == 1 && ips.len() == 1 {
        "endpoint-independent (cone): hole punching works"
    } else {
        "endpoint-dependent (symmetric): hole punching fails against another symmetric NAT"
    };
    let public_ip = maps[0].mapped.ip();
    let cgnat_wan = is_private(public_ip);
    let no_nat = local == Some(public_ip);
    println!("public address: {}{}", public_ip, if cgnat_wan { "  <- private/CGNAT range: carrier-grade NAT, you cannot forward a port" } else { "" });
    println!("NAT in front  : {}", if no_nat { "none (public address on this interface)" } else { "yes" });
    println!("mapping       : {behaviour}");
    let verdict = if no_nat { "direct" } else if maps.len() >= 2 && ports.len() == 1 && ips.len() == 1 { "punchable" } else if maps.len() < 2 { "unknown" } else { "needs-relay" };
    println!(
        "{}",
        serde_json::json!({"nat":!no_nat,"mapping":behaviour.split(' ').next(),"cgnat":cgnat_wan,"public_ip_private_range":cgnat_wan,"verdict":verdict,"stun_rtt_ms":maps.iter().map(|m|m.rtt_ms).min()})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_xor_mapped_address() {
        let txid = [7u8; 12];
        // 203.0.113.9:54321 XOR-encoded
        let port = 54321u16 ^ 0x2112;
        let ip = [203 ^ 0x21, 0 ^ 0x12, 113 ^ 0xA4, 9 ^ 0x42];
        let mut m = vec![0x01, 0x01, 0x00, 0x0C, 0x21, 0x12, 0xA4, 0x42];
        m.extend_from_slice(&txid);
        m.extend_from_slice(&[0x00, 0x20, 0x00, 0x08, 0x00, 0x01]);
        m.extend_from_slice(&port.to_be_bytes());
        m.extend_from_slice(&ip);
        assert_eq!(parse_mapped(&m, &txid), Some("203.0.113.9:54321".parse().unwrap()));
        assert_eq!(parse_mapped(&m, &[1u8; 12]), None);
    }
    #[test]
    fn cgnat_range() {
        assert!(is_cgnat("100.64.0.1".parse().unwrap()));
        assert!(is_cgnat("100.127.255.1".parse().unwrap()));
        assert!(!is_cgnat("100.128.0.1".parse().unwrap()));
    }
}
