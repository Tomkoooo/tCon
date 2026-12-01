//! Simulates N terminal sessions against a running relay and reports latency + throughput.
//!   cargo run --release --bin relay &           (then note its PID for `ps -o rss,%cpu -p PID`)
//!   cargo run --release --bin loadtest -- [sessions=100] [seconds=20] [bytes_per_sec=5000] [ws://127.0.0.1:8787]
//! Each session = one host + one client. The client sends 100-byte frames at the target rate, the host
//! echoes them (as a terminal would answer with output), so every frame crosses the relay twice.
use futures_util::{SinkExt, StreamExt};
use std::time::{Duration, Instant};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n: usize = a.first().and_then(|v| v.parse().ok()).unwrap_or(100);
    let secs: u64 = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(20);
    let rate: usize = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(5000);
    let base = a.get(3).cloned().unwrap_or("ws://127.0.0.1:8787".into());
    let frame = 100usize;
    let interval = Duration::from_secs_f64(frame as f64 / rate as f64);

    let mut tasks = Vec::new();
    for i in 0..n {
        let key = format!("{:064x}", i + 1);
        let (host, _) = connect_async(format!("{base}/host/{key}")).await?;
        let (mut hs, mut hr) = host.split();
        // host: wait for `open:<id>`, echo every binary frame back (id prefix is kept)
        tokio::spawn(async move {
            while let Some(Ok(m)) = hr.next().await {
                if let Message::Binary(b) = m {
                    let _ = hs.send(Message::Binary(b)).await;
                }
            }
        });
        let url = format!("{base}/client/{key}");
        tasks.push(tokio::spawn(async move {
            let (c, _) = connect_async(url).await?;
            let (mut cs, mut cr) = c.split();
            let started = Instant::now();
            let reader = tokio::spawn(async move {
                let mut lat = Vec::new();
                while let Some(Ok(Message::Binary(b))) = cr.next().await {
                    if b.len() >= 8 {
                        let sent = u64::from_be_bytes(b[0..8].try_into().unwrap());
                        let now = started.elapsed().as_micros() as u64;
                        lat.push(now.saturating_sub(sent) as f64 / 1000.0);
                    }
                }
                lat
            });
            let mut tick = tokio::time::interval(interval);
            while started.elapsed() < Duration::from_secs(secs) {
                tick.tick().await;
                let mut f = vec![0u8; frame];
                f[0..8].copy_from_slice(&(started.elapsed().as_micros() as u64).to_be_bytes());
                if cs.send(Message::Binary(f.into())).await.is_err() {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            let _ = cs.close().await;
            Ok::<_, anyhow::Error>(reader.await.unwrap_or_default())
        }));
    }
    let mut lat: Vec<f64> = Vec::new();
    let mut failed = 0;
    for t in tasks {
        match t.await {
            Ok(Ok(l)) => lat.extend(l),
            _ => failed += 1,
        }
    }
    lat.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p = |q: f64| lat.get(((lat.len() as f64 - 1.0) * q) as usize).copied().unwrap_or(f64::NAN);
    println!(
        "{{\"sessions\":{n},\"failed\":{failed},\"seconds\":{secs},\"target_bytes_per_s_each\":{rate},\"echoed_frames\":{},\"lat_ms\":{{\"p50\":{:.2},\"p95\":{:.2},\"p99\":{:.2},\"max\":{:.2}}}}}",
        lat.len(), p(0.5), p(0.95), p(0.99), p(1.0)
    );
    Ok(())
}
