//! T-43 spike: can a phone / laptop reach the desktop through NAT with WebRTC?
//!
//!   webrtc-prototype nat-probe [--bind LOCAL_IP] [host:port ...]
//!   webrtc-prototype host  [--stun URL]... [--turn URL --turn-user U --turn-pass P] [--relay-only]
//!   webrtc-prototype join  (same flags)
//!   webrtc-prototype loopback            (both peers in this process, self-test)
//!
//! `host` prints an offer (one base64 line). Paste it into `join` on the other machine, paste the
//! answer it prints back into `host`. No server is involved in signalling: this is the first-pairing
//! path from the plan (QR / short code). Then a ping/echo runs over an ordered data channel and the
//! result is printed as one JSON line (time to connect, RTT stats, candidate types actually used).
mod nat;

use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use bytes::Bytes;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;
use webrtc::api::APIBuilder;
use webrtc::data_channel::data_channel_message::DataChannelMessage;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_server::RTCIceServer;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::policy::ice_transport_policy::RTCIceTransportPolicy;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;

const PINGS: u32 = 30;

#[derive(Clone, Default)]
struct Opts {
    stun: Vec<String>,
    turn: Option<(String, String, String)>,
    relay_only: bool,
}

fn parse_opts(args: &[String]) -> Result<Opts> {
    let mut o = Opts::default();
    let (mut turn, mut user, mut pass) = (None, String::new(), String::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().context(format!("{a} needs a value"));
        match a.as_str() {
            "--stun" => o.stun.push(val()?),
            "--turn" => turn = Some(val()?),
            "--turn-user" => user = val()?,
            "--turn-pass" => pass = val()?,
            "--relay-only" => o.relay_only = true,
            other => bail!("unknown flag {other}"),
        }
    }
    if o.stun.is_empty() {
        o.stun = vec!["stun:stun.l.google.com:19302".into(), "stun:stun.cloudflare.com:3478".into()];
    }
    o.turn = turn.map(|t| (t, user, pass));
    if o.relay_only && o.turn.is_none() {
        bail!("--relay-only needs --turn");
    }
    Ok(o)
}

fn rtc_config(o: &Opts) -> RTCConfiguration {
    let mut servers = vec![RTCIceServer { urls: o.stun.clone(), ..Default::default() }];
    if let Some((url, username, credential)) = &o.turn {
        servers.push(RTCIceServer { urls: vec![url.clone()], username: username.clone(), credential: credential.clone() });
    }
    RTCConfiguration {
        ice_servers: servers,
        ice_transport_policy: if o.relay_only { RTCIceTransportPolicy::Relay } else { RTCIceTransportPolicy::All },
        ..Default::default()
    }
}

/// Wait for ICE gathering, then return the description with all candidates inside (no trickle: simplest to paste).
async fn complete_local(pc: &RTCPeerConnection, desc: RTCSessionDescription) -> Result<String> {
    let mut gathered = pc.gathering_complete_promise().await;
    pc.set_local_description(desc).await?;
    let _ = tokio::time::timeout(Duration::from_secs(10), gathered.recv()).await;
    let local = pc.local_description().await.context("no local description")?;
    Ok(B64.encode(serde_json::to_vec(&local)?))
}

fn decode(blob: &str) -> Result<RTCSessionDescription> {
    Ok(serde_json::from_slice(&B64.decode(blob.trim())?)?)
}

/// What kind of path ended up being used: host (LAN), srflx (hole punched), prflx, relay (TURN).
async fn selected_path(pc: &RTCPeerConnection) -> String {
    match pc.sctp().transport().ice_transport().get_selected_candidate_pair().await {
        Some(p) => format!("{}<->{}", p.local.typ, p.remote.typ),
        None => "unknown".into(),
    }
}

/// Signalling channel: what to send to the other side, and what comes back.
struct Signal {
    tx: mpsc::Sender<String>,
    rx: mpsc::Receiver<String>,
}

/// Host: create the channel, make the offer, echo whatever the client sends until it says "bye".
async fn host(o: &Opts, mut sig: Signal) -> Result<()> {
    let pc = Arc::new(APIBuilder::new().build().new_peer_connection(rtc_config(o)).await?);
    let dc = pc.create_data_channel("tcon", None).await?;
    let (done_tx, mut done_rx) = mpsc::channel::<()>(1);
    let echo = dc.clone();
    dc.on_message(Box::new(move |m: DataChannelMessage| {
        let (echo, done) = (echo.clone(), done_tx.clone());
        Box::pin(async move {
            if m.data.as_ref() == b"bye" {
                let _ = done.send(()).await;
            } else {
                let _ = echo.send(&m.data).await;
            }
        })
    }));
    let offer = pc.create_offer(None).await?;
    sig.tx.send(complete_local(&pc, offer).await?).await?;
    let answer = sig.rx.recv().await.context("no answer")?;
    pc.set_remote_description(decode(&answer)?).await?;
    tokio::time::timeout(Duration::from_secs(120), done_rx.recv()).await.context("client never finished")?;
    eprintln!("host: path {}", selected_path(&pc).await);
    pc.close().await?;
    Ok(())
}

/// Client: answer the offer, wait for the channel to open, run the ping test.
async fn join(o: &Opts, mut sig: Signal) -> Result<serde_json::Value> {
    let pc = Arc::new(APIBuilder::new().build().new_peer_connection(rtc_config(o)).await?);
    let (chan_tx, mut chan_rx) = mpsc::channel::<Arc<RTCDataChannel>>(1);
    let (pong_tx, mut pong_rx) = mpsc::unbounded_channel::<Bytes>();
    let opened = Arc::new(tokio::sync::Mutex::new(None::<Instant>));
    let opened2 = opened.clone();
    pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
        let (chan_tx, pong_tx, opened) = (chan_tx.clone(), pong_tx.clone(), opened2.clone());
        Box::pin(async move {
            let dc2 = dc.clone();
            dc.on_open(Box::new(move || {
                Box::pin(async move {
                    *opened.lock().await = Some(Instant::now());
                    let _ = chan_tx.send(dc2).await;
                })
            }));
            dc.on_message(Box::new(move |m: DataChannelMessage| {
                let _ = pong_tx.send(m.data);
                Box::pin(async {})
            }));
        })
    }));
    let offer = decode(&sig.rx.recv().await.context("no offer")?)?;
    // Connect time is measured from the moment the offer is applied: it is what a reconnect costs
    // once signalling has delivered the offer (pasting by hand is excluded on purpose).
    let t0 = Instant::now();
    pc.set_remote_description(offer).await?;
    let answer = pc.create_answer(None).await?;
    sig.tx.send(complete_local(&pc, answer).await?).await?;
    let dc = tokio::time::timeout(Duration::from_secs(60), chan_rx.recv())
        .await
        .context("data channel did not open in 60 s (NAT blocked it? try --turn)")?
        .context("closed")?;
    let connect_ms = opened.lock().await.unwrap().duration_since(t0).as_millis();

    let mut rtts = Vec::new();
    for i in 0..PINGS {
        let sent = Instant::now();
        dc.send(&Bytes::from(format!("ping:{i}"))).await?;
        if let Ok(Some(_)) = tokio::time::timeout(Duration::from_secs(2), pong_rx.recv()).await {
            rtts.push(sent.elapsed().as_secs_f64() * 1000.0);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Throughput probe: 2 MB in 16 KB messages, echoed back. Terminal traffic is ~1-10 KB/s, this is headroom only.
    let blob = Bytes::from(vec![0u8; 16 * 1024]);
    let started = Instant::now();
    let mut got = 0usize;
    for _ in 0..128 {
        dc.send(&blob).await?;
    }
    while got < 128 * blob.len() {
        match tokio::time::timeout(Duration::from_secs(5), pong_rx.recv()).await {
            Ok(Some(b)) => got += b.len(),
            _ => break,
        }
    }
    let mbit = got as f64 * 8.0 / started.elapsed().as_secs_f64() / 1e6;
    let path = selected_path(&pc).await;
    dc.send(&Bytes::from_static(b"bye")).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    pc.close().await?;

    rtts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| rtts.get(((rtts.len() as f64 - 1.0) * p) as usize).copied().unwrap_or(f64::NAN);
    Ok(serde_json::json!({
        "ok": true, "path": path, "connect_ms": connect_ms,
        "rtt_ms": {"min": pct(0.0), "p50": pct(0.5), "p95": pct(0.95), "lost": PINGS as usize - rtts.len()},
        "echo_mbit_s": (mbit * 10.0).round() / 10.0,
    }))
}

/// Manual signalling over the terminal: print what we send, read what the other side pasted.
fn terminal_signal(host_side: bool) -> Signal {
    let (tx, mut out_rx) = mpsc::channel::<String>(1);
    let (in_tx, rx) = mpsc::channel::<String>(1);
    tokio::spawn(async move {
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        let ask = |what: &str| eprintln!("\n--- paste the {what} here, then Enter ---");
        if !host_side {
            ask("OFFER from the host");
            if let Ok(Some(l)) = lines.next_line().await {
                let _ = in_tx.send(l).await;
            }
        }
        if let Some(m) = out_rx.recv().await {
            eprintln!("\n--- send this {} to the other side ---", if host_side { "OFFER" } else { "ANSWER" });
            println!("{m}");
        }
        if host_side {
            ask("ANSWER from the client");
            if let Ok(Some(l)) = lines.next_line().await {
                let _ = in_tx.send(l).await;
            }
        }
    });
    Signal { tx, rx }
}

/// In-process signalling for the self-test.
fn pipe() -> (Signal, Signal) {
    let (a_tx, b_rx) = mpsc::channel(1);
    let (b_tx, a_rx) = mpsc::channel(1);
    (Signal { tx: a_tx, rx: a_rx }, Signal { tx: b_tx, rx: b_rx })
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "nat-probe" => {
            let mut rest = args[1..].to_vec();
            let bind = match rest.iter().position(|a| a == "--bind") {
                Some(i) => {
                    let ip = rest.get(i + 1).context("--bind needs an IP")?.parse()?;
                    rest.drain(i..=i + 1);
                    Some(ip)
                }
                None => None,
            };
            let servers = if rest.is_empty() { nat::DEFAULT_SERVERS.iter().map(|s| s.to_string()).collect() } else { rest };
            nat::run(servers, bind).await
        }
        "host" => host(&parse_opts(&args[1..])?, terminal_signal(true)).await,
        "join" => {
            let r = join(&parse_opts(&args[1..])?, terminal_signal(false)).await?;
            println!("{r}");
            Ok(())
        }
        "loopback" => {
            let o = parse_opts(&args[1..])?;
            let (hs, js) = pipe();
            let o2 = o.clone();
            let h = tokio::spawn(async move { host(&o2, hs).await });
            let r = join(&o, js).await?;
            h.await??;
            println!("{r}");
            Ok(())
        }
        _ => {
            eprintln!("usage: webrtc-prototype nat-probe | host | join | loopback  (see src/main.rs header)");
            Ok(())
        }
    }
}
