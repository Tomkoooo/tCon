//! Keeping the work folder's code current (`tcon_core::freshen`) over the HTTP API.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tcon_host::{AppState, Options, router};
use tower::ServiceExt;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

struct Env(PathBuf);

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sh(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn publish(other: &Path, file: &str) {
    fs::write(other.join(file), file).unwrap();
    sh(other, &["add", file]);
    sh(other, &["commit", "-q", "-m", file]);
    sh(other, &["push", "-q", "origin", "main"]);
}

async fn rpc(st: &Arc<AppState>, cmd: &str, args: Value) -> (StatusCode, Value) {
    let req = Request::post(format!("/api/rpc/{cmd}"))
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(args.to_string()))
        .unwrap();
    let res = router(st.clone(), None).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_host_updates_clean_projects_and_says_why_it_skips_others() {
    let env = Env(std::env::temp_dir().join(format!("tcon-host-code-{}", uuid::Uuid::new_v4())));
    let work = env.0.join("work");
    fs::create_dir_all(&work).unwrap();
    sh(
        &env.0,
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
    );
    sh(&env.0, &["clone", "-q", "origin.git", "other"]);
    let other = env.0.join("other");
    sh(&other, &["checkout", "-q", "-B", "main"]);
    publish(&other, "a.txt");
    sh(&work, &["clone", "-q", "../origin.git", "demo"]);
    let demo = work.join("demo");
    fs::create_dir_all(demo.join(".tcon")).unwrap();
    let st = AppState::new(Options {
        work: work.clone(),
        token: TOKEN.into(),
        claude: "claude".into(),
        home: env.0.join("home"),
        ..Default::default()
    })
    .unwrap();
    let root = demo.canonicalize().unwrap().to_string_lossy().into_owned();
    let mut events = st.bus.subscribe();

    publish(&other, "b.txt");
    st.sweep_code();
    assert!(demo.join("b.txt").is_file(), "fast-forwarded");
    assert_eq!(st.projects()[0].code.as_ref().unwrap().behind, 0);

    publish(&other, "c.txt");
    fs::write(demo.join("a.txt"), "mine").unwrap();
    st.sweep_code();
    st.sweep_code();
    assert!(!demo.join("c.txt").exists());
    assert_eq!(fs::read_to_string(demo.join("a.txt")).unwrap(), "mine");
    let (s, v) = rpc(&st, "code_status", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v[0]["state"], &v[0]["reason"]),
        (&json!("skipped"), &json!("dirty")),
        "{v}"
    );
    let mut told = 0;
    while let Ok(ev) = events.try_recv() {
        told += usize::from(ev.name == "code.stale");
    }
    assert_eq!(told, 1, "once, not on every check");

    sh(&demo, &["checkout", "-q", "a.txt"]);
    let (s, v) = rpc(&st, "code_update", json!({ "root": root })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "updated", "{v}");
    assert!(demo.join("c.txt").is_file());
}
