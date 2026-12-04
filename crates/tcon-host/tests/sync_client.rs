//! The desktop's sync client (`tcon_core::sync::remote`) against a real tcon-host on a local
//! port: a board sync over HTTP, and the live `board-changed` event the desktop's live sync
//! (T-104) reacts to.
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tcon_core::sync::remote::{HostConfig, HttpHost, sync_now};
use tcon_host::{AppState, Options, router};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CARD: &str = "---\nid: T-1\ntitle: from the laptop\nstatus: todo\npriority: none\nlabels: []\ncreated: 2026-12-04T10:00:00Z\nupdated: 2026-12-04T10:00:00Z\nagent: running\n---\n\nhello\n\n## Progress log\n- 2026-12-04 11:00 — Created\n";

#[tokio::test(flavor = "multi_thread")]
async fn live_sync_client_pushes_and_hears_board_changed() {
    let dir = Dir(std::env::temp_dir().join(format!("tcon-sync-client-{}", uuid::Uuid::new_v4())));
    let work = dir.0.join("work");
    let host_proj = work.join("demo");
    fs::create_dir_all(host_proj.join(".tcon/tasks")).unwrap();
    let local = dir.0.join("laptop").join("demo");
    fs::create_dir_all(local.join(".tcon/tasks")).unwrap();
    fs::write(local.join(".tcon/tasks/T-1.md"), CARD).unwrap();

    let st = AppState::new(Options {
        work: work.clone(),
        token: TOKEN.into(),
        home: dir.0.join("home"),
        ..Default::default()
    })
    .unwrap();
    st.sweep();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = router(st.clone(), None);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    // `sync_now` reads the host from these (the process is this test file's own).
    unsafe {
        std::env::set_var("TCON_SYNC_URL", &url);
        std::env::set_var("TCON_SYNC_TOKEN", TOKEN);
    }
    let host_root = host_proj
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let local2 = local.clone();
    let host_root2 = host_root.clone();
    let got = tokio::task::spawn_blocking(move || {
        let host = HttpHost::new(HostConfig {
            url,
            token: TOKEN.into(),
        });
        let mut events = host.events(None).expect("event stream");
        // The stream is open once `hello` arrives.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if let Ok(Some(ev)) = events.read()
                && ev.event == "hello"
            {
                break;
            }
        }
        // A project without a git remote matches by folder name.
        let report = sync_now(&local2, true).expect("sync");
        assert_eq!(report.pushed, vec![".tcon/tasks/T-1.md".to_string()]);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            match events.read() {
                Ok(Some(ev)) if ev.event == "board-changed" && ev.data.contains(&host_root2) => {
                    return Some(ev);
                }
                Ok(_) => {}
                Err(e) => panic!("stream ended: {e}"),
            }
        }
        None
    })
    .await
    .unwrap();
    assert!(got.is_some(), "no board-changed event after the push");
    let pushed = fs::read_to_string(host_proj.join(".tcon/tasks/T-1.md")).unwrap();
    assert!(pushed.contains("from the laptop") && pushed.contains("agent: running"));
    // A second round has nothing to do: what the event triggers on the desktop is a no-op.
    let again = tokio::task::spawn_blocking(move || sync_now(&local, false).unwrap())
        .await
        .unwrap();
    assert!(again.pushed.is_empty() && again.pulled.is_empty());
}
