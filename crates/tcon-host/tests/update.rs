//! The self-update API against a release served from local files (`--update-url file://…`).
#![cfg(unix)]
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tcon_host::update::{self, Config, Install, Policy};
use tcon_host::{AppState, Options, router};
use tower::ServiceExt;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
static RESTARTED: AtomicBool = AtomicBool::new(false);

fn fake_bin(path: &Path, version: &str) {
    fs::write(path, format!("#!/bin/sh\necho tcon-host {version}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn sha(path: &Path) -> String {
    update::sha256_file(path).unwrap()
}

async fn call(st: &std::sync::Arc<AppState>, req: Request<Body>) -> (StatusCode, Value) {
    let res = router(st.clone(), None).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn req(method: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn host_updates_itself_from_a_local_release_and_rolls_back() {
    let dir = std::env::temp_dir().join(format!("tcon-host-update-{}", uuid::Uuid::new_v4()));
    let (work, rel) = (dir.join("work"), dir.join("release"));
    let (bin, web) = (dir.join("bin/tcon-host"), dir.join("share/web"));
    for d in [&work, &rel, &web, bin.parent().unwrap()] {
        fs::create_dir_all(d).unwrap();
    }
    // installed: this binary's version, a web app stamped with it
    fake_bin(&bin, update::VERSION);
    fs::write(web.join("index.html"), "old").unwrap();
    fs::write(
        web.join("version.json"),
        format!(r#"{{"version":"{}"}}"#, update::VERSION),
    )
    .unwrap();

    // the release: 99.0.0 binary + web archive + manifest
    let new_bin = rel.join("tcon-host");
    fake_bin(&new_bin, "99.0.0");
    let src = rel.join("web-src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "new").unwrap();
    fs::write(src.join("version.json"), r#"{"version":"99.0.0"}"#).unwrap();
    let tgz = rel.join("tcon-web.tar.gz");
    let ok = Command::new("tar")
        .arg("-czf")
        .arg(&tgz)
        .arg("-C")
        .arg(&src)
        .arg(".")
        .status()
        .unwrap();
    assert!(ok.success());
    let manifest = json!({
        "version": "99.0.0",
        "notes": "Everything is better",
        "assets": {
            update::target_key().unwrap(): { "url": format!("file://{}", new_bin.display()), "sha256": sha(&new_bin) },
            "web": { "url": format!("file://{}", tgz.display()), "sha256": sha(&tgz) },
        }
    });
    fs::write(rel.join("host-latest.json"), manifest.to_string()).unwrap();

    let st = AppState::new(Options {
        work,
        token: TOKEN.into(),
        allow_origins: vec![],
        terminals: true,
        checkouts: None,
        checkout_ttl: None,
        allow_local_remotes: false,
        hook_exe: None,
        desktop: None,
        remote: None,
        host_rule: None,
        tmux_socket: None,
        claude: "claude".into(),
        home: dir.join("home"),
        web: Some(web.clone()),
        update: Some(Config {
            url: format!("file://{}", rel.join("host-latest.json").display()),
            custom_url: true,
            policy: Policy::Notify,
            window: None,
            check_every: Duration::from_secs(3600),
            install: Install {
                bin: bin.clone(),
                web: Some(web.clone()),
                state: dir.join("home/.tcon/host"),
            },
            restart: || RESTARTED.store(true, Ordering::SeqCst),
        }),
    })
    .unwrap();

    // /api/info needs the token and shows the running + served versions
    let res = router(st.clone(), None)
        .oneshot(Request::get("/api/info").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let (s, info) = call(&st, req("GET", "/api/info", json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{info}");
    assert_eq!(info["version"], update::VERSION);
    assert_eq!(info["webVersion"], update::VERSION);
    assert_eq!(info["updateState"], "idle");

    // check: a newer version is available (and announced on the event bus)
    let (s, info) = call(
        &st,
        req("POST", "/api/rpc/host_update", json!({ "action": "check" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{info}");
    assert_eq!(info["latest"], "99.0.0");
    assert_eq!(info["updateAvailable"], true);
    assert_eq!(info["updateState"], "available");
    assert_eq!(info["notes"], "Everything is better");

    // apply: files swapped, the host asks its supervisor to restart
    let (s, info) = call(
        &st,
        req("POST", "/api/rpc/host_update", json!({ "action": "apply" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{info}");
    assert_eq!(info["updateState"], "updated");
    assert_eq!(update::binary_version(&bin).as_deref(), Some("99.0.0"));
    assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "new");
    assert_eq!(info["webVersion"], "99.0.0");
    assert_eq!(info["previous"], update::VERSION);
    tokio::time::sleep(Duration::from_millis(2000)).await;
    assert!(RESTARTED.load(Ordering::SeqCst));

    // a second apply while the restart is pending is refused
    let (s, _) = call(
        &st,
        req("POST", "/api/rpc/host_update", json!({ "action": "apply" })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // the restarted host (fresh state) rolls back
    let st2 = AppState::new(Options {
        work: dir.join("work"),
        token: TOKEN.into(),
        allow_origins: vec![],
        terminals: true,
        checkouts: None,
        checkout_ttl: None,
        allow_local_remotes: false,
        hook_exe: None,
        desktop: None,
        remote: None,
        host_rule: None,
        tmux_socket: None,
        claude: "claude".into(),
        home: dir.join("home"),
        web: Some(web.clone()),
        update: st.update.clone(),
    })
    .unwrap();
    let (s, info) = call(
        &st2,
        req(
            "POST",
            "/api/rpc/host_update",
            json!({ "action": "rollback" }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{info}");
    assert_eq!(
        update::binary_version(&bin).as_deref(),
        Some(update::VERSION)
    );
    assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "old");

    // bad action
    let (s, _) = call(
        &st2,
        req(
            "POST",
            "/api/rpc/host_update",
            json!({ "action": "explode" }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
async fn hosts_without_update_setup_say_so() {
    let dir = std::env::temp_dir().join(format!("tcon-host-noupdate-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(dir.join("work")).unwrap();
    let st = AppState::new(Options {
        work: dir.join("work"),
        token: TOKEN.into(),
        allow_origins: vec![],
        terminals: true,
        checkouts: None,
        checkout_ttl: None,
        allow_local_remotes: false,
        hook_exe: None,
        desktop: None,
        remote: None,
        host_rule: None,
        tmux_socket: None,
        claude: "claude".into(),
        home: dir.join("home"),
        web: None,
        update: None,
    })
    .unwrap();
    let (s, info) = call(&st, req("GET", "/api/info", json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(info["updateState"], "unavailable");
    assert_eq!(info["canUpdate"], false);
    let (s, _) = call(
        &st,
        req("POST", "/api/rpc/host_update", json!({ "action": "apply" })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let _ = fs::remove_dir_all(dir);
}
