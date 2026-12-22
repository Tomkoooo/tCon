//! HTTP-level tests against a temp work folder. tmux tests only run when tmux is installed.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tcon_host::{AppState, Options, router};
use tower::ServiceExt;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

struct Env {
    dir: PathBuf,
    work: PathBuf,
    proj: String,
    st: Arc<AppState>,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn env(claude: &str, socket: Option<String>) -> Env {
    let dir = std::env::temp_dir().join(format!("tcon-host-test-{}", uuid::Uuid::new_v4()));
    let work = dir.join("work");
    let proj = work.join("demo");
    fs::create_dir_all(proj.join(".tcon")).unwrap();
    fs::create_dir_all(work.join("no-board")).unwrap();
    let st = AppState::new(Options {
        work: work.clone(),
        token: TOKEN.into(),
        allow_origins: vec!["http://localhost:5173".into()],
        terminals: true,
        tmux_socket: socket,
        claude: claude.into(),
        home: dir.join("home"),
        web: None,
        update: None,
        checkouts: None,
        checkout_ttl: Some(std::time::Duration::from_secs(0)),
        allow_local_remotes: true,
        ..Default::default()
    })
    .unwrap();
    let proj = proj.canonicalize().unwrap().to_string_lossy().into_owned();
    Env {
        work: work.canonicalize().unwrap(),
        dir,
        proj,
        st,
    }
}

async fn call(st: &Arc<AppState>, req: Request<Body>) -> (StatusCode, Value) {
    let res = router(st.clone(), None).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn rpc_req(cmd: &str, args: Value) -> Request<Body> {
    Request::post(format!("/api/rpc/{cmd}"))
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(args.to_string()))
        .unwrap()
}

async fn rpc(st: &Arc<AppState>, cmd: &str, args: Value) -> (StatusCode, Value) {
    call(st, rpc_req(cmd, args)).await
}

#[tokio::test]
async fn rpc_round_trip_on_a_temp_board() {
    let e = env("claude", None);
    let (s, v) = call(
        &e.st,
        Request::get("/api/projects")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v, json!([{ "name": "demo", "root": e.proj }]));

    let (s, v) = rpc(&e.st, "tasks_init", json!({ "root": e.proj })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["initialized"], true);

    let (s, t) = rpc(&e.st, "task_create", json!({ "root": e.proj, "title": "Hello", "description": "from the phone", "status": "todo" })).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["id"], "T-1");

    let (s, t) = rpc(&e.st, "task_update", json!({ "root": e.proj, "id": "T-1", "patch": { "priority": "high", "log": "Edited remotely" } })).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["priority"], "high");

    let (s, st) = rpc(
        &e.st,
        "task_move",
        json!({ "root": e.proj, "id": "T-1", "column": "review", "index": 0 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(st["columns"]["review"], json!(["T-1"]));

    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": e.proj })).await;
    assert_eq!(st["tasks"][0]["status"], "review");
    assert!(
        st["tasks"][0]["sections"]
            .as_str()
            .unwrap()
            .contains("Edited remotely")
    );

    let (s, b) = rpc(
        &e.st,
        "tasks_set_queue",
        json!({ "root": e.proj, "queue": ["T-1", "T-9"] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b["runQueue"], json!(["T-1"]));

    let (s, r) = rpc(
        &e.st,
        "task_bulk",
        json!({ "root": e.proj, "ops": [{ "id": "T-1", "column": "done" }] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["state"]["columns"]["done"], json!(["T-1"]));

    let (s, v) = rpc(&e.st, "task_delete", json!({ "root": e.proj, "id": "T-1" })).await;
    assert_eq!((s, v), (StatusCode::OK, Value::Null));

    // Errors: unknown command, missing args, a root outside the work folder.
    let (s, v) = rpc(&e.st, "fs_read", json!({ "root": e.proj })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(v["error"].as_str().unwrap().contains("unknown command"));
    let (s, v) = rpc(&e.st, "task_update", json!({ "root": e.proj })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let outside = e.dir.to_string_lossy().into_owned();
    let (s, _) = rpc(&e.st, "tasks_load", json!({ "root": outside })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let sneaky = format!("{}/../..", e.proj);
    let (s, _) = rpc(&e.st, "tasks_init", json!({ "root": sneaky })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = rpc(
        &e.st,
        "tasks_load",
        json!({ "root": e.work.to_string_lossy() }),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn auth_rejects_missing_or_wrong_token_and_foreign_origin() {
    let e = env("claude", None);
    let load = |auth: Option<&str>, origin: Option<&str>| {
        let mut b = Request::post("/api/rpc/tasks_load").header("host", "box:8787");
        if let Some(a) = auth {
            b = b.header("authorization", a);
        }
        if let Some(o) = origin {
            b = b.header("origin", o);
        }
        b.body(Body::from(json!({ "root": e.proj }).to_string()))
            .unwrap()
    };
    let good = format!("Bearer {TOKEN}");
    assert_eq!(
        call(&e.st, load(None, None)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&e.st, load(Some("Bearer nope"), None)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&e.st, load(Some(TOKEN), None)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&e.st, load(Some(&good), Some("https://evil.example")))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&e.st, load(Some(&good), Some("http://box:8787")))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&e.st, load(Some(&good), Some("http://localhost:5173")))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(call(&e.st, load(Some(&good), None)).await.0, StatusCode::OK);
    // Unknown /api paths still need the token.
    assert_eq!(
        call(
            &e.st,
            Request::get("/api/nope").body(Body::empty()).unwrap()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );

    // The events stream takes ?token= (EventSource can't send headers).
    let res = router(e.st.clone(), None)
        .oneshot(
            Request::get(format!("/api/events?token={TOKEN}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "text/event-stream");
    let res = router(e.st.clone(), None)
        .oneshot(
            Request::get(format!("/api/rpc/tasks_load?token={TOKEN}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // Failed logins: after the limit, even the right token is refused for a while.
    for _ in 0..10 {
        call(&e.st, load(Some("Bearer nope"), None)).await;
    }
    assert_eq!(
        call(&e.st, load(Some(&good), None)).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn reaper_marks_vanished_tmux_agents_interrupted() {
    // A socket nobody uses: no session from this test exists there.
    let e = env(
        "claude",
        Some(format!("tcon-test-{}", uuid::Uuid::new_v4().simple())),
    );
    let r = &e.proj;
    let patch = |pane: &str, agent: &str, session: &str| json!({ "agent": agent, "paneId": pane, "session": session });
    for (title, p) in [
        (
            "host agent",
            patch(
                "tmux:tcon-demo-T-1",
                "running",
                "0f8fad5b-d9cb-469f-a165-70867728950e",
            ),
        ),
        (
            "desktop agent",
            patch(
                "pane-123",
                "running",
                "0f8fad5b-d9cb-469f-a165-70867728950e",
            ),
        ),
        ("host planner", patch("tmux:tcon-demo-T-3", "planning", "")),
        (
            "finished",
            patch(
                "tmux:tcon-demo-T-4",
                "done",
                "0f8fad5b-d9cb-469f-a165-70867728950e",
            ),
        ),
    ] {
        let (_, t) = rpc(
            &e.st,
            "task_create",
            json!({ "root": r, "title": title, "status": "todo" }),
        )
        .await;
        rpc(
            &e.st,
            "task_update",
            json!({ "root": r, "id": t["id"], "patch": p }),
        )
        .await;
    }
    let mut rx = e.st.bus.subscribe();
    let mut changed = e.st.runner.reap(r);
    changed.sort();
    assert_eq!(changed, vec!["T-1".to_string(), "T-3".to_string()]);
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let agent = |id: &str| {
        st["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap()["agent"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(agent("T-1"), "interrupted");
    assert_eq!(agent("T-2"), "running"); // not the host's: left alone
    assert_eq!(agent("T-3"), "idle");
    assert_eq!(agent("T-4"), "done");
    let evs: Vec<Value> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|e| e.name == "agent")
        .map(|e| e.event.data)
        .collect();
    assert_eq!(evs.len(), 2);
    assert!(evs.contains(&json!({ "root": r, "id": "T-1", "state": "interrupted" })));
}

#[tokio::test]
async fn watcher_sends_board_changed() {
    let e = env("claude", None);
    e.st.sweep();
    let mut rx = e.st.bus.subscribe();
    tokio::time::sleep(Duration::from_millis(200)).await;
    rpc(
        &e.st,
        "task_create",
        json!({ "root": e.proj, "title": "x", "status": "inbox" }),
    )
    .await;
    let ev = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let ev = rx.recv().await.unwrap();
            if ev.name == "board-changed" {
                return ev;
            }
        }
    })
    .await
    .expect("no board-changed event");
    assert_eq!(ev.data["root"], e.proj);
}

fn has_tmux() -> bool {
    std::process::Command::new("tmux")
        .arg("-V")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// A stand-in for `claude`: prints its arguments and waits.
fn fake_claude(dir: &Path) -> String {
    let p = dir.join("fake-claude");
    fs::write(&p, "#!/bin/sh\necho \"FAKE CLAUDE $*\"\nexec sleep 600\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    p.to_string_lossy().into_owned()
}

#[tokio::test]
async fn tmux_start_tail_stop_resume() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    Arc::get_mut(&mut e.st).unwrap().runner.stop_grace = Duration::from_millis(500);
    let r = e.proj.clone();
    rpc(
        &e.st,
        "task_create",
        json!({ "root": r, "title": "Dummy it's", "status": "todo" }),
    )
    .await;
    // T-10 exists so a prefix match on "tcon-demo-T-1" would hit the wrong session.
    for _ in 0..9 {
        rpc(
            &e.st,
            "task_create",
            json!({ "root": r, "title": "filler", "status": "inbox" }),
        )
        .await;
    }

    let (s, info) = rpc(&e.st, "agent_start", json!({ "root": r, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK, "{info}");
    assert_eq!(info["tmux"], "tcon-demo-T-1");
    assert_eq!(info["alive"], true);
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    // read_dir order differs between platforms: find the task by id
    let t = st["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "T-1")
        .unwrap();
    assert_eq!(
        (
            t["agent"].as_str(),
            t["status"].as_str(),
            t["paneId"].as_str()
        ),
        (
            Some("running"),
            Some("in-progress"),
            Some("tmux:tcon-demo-T-1")
        )
    );
    assert_eq!(t["session"], info["session"]);

    let (s, _) = rpc(&e.st, "agent_start", json!({ "root": r, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a second start must fail");
    let (s, v) = rpc(&e.st, "agent_tail", json!({ "root": r, "id": "T-10" })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "T-10 has no session: {v}");

    let mut text = String::new();
    for _ in 0..40 {
        text = rpc(
            &e.st,
            "agent_tail",
            json!({ "root": r, "id": "T-1", "lines": 50 }),
        )
        .await
        .1["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if text.contains("FAKE CLAUDE") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(text.contains("FAKE CLAUDE --session-id"), "{text}");
    assert!(
        text.contains("Work on tCon task T-1 (\"Dummy it's\")"),
        "{text}"
    );

    let (_, status) = rpc(&e.st, "agent_status", json!({ "root": r })).await;
    assert_eq!(status.as_array().unwrap().len(), 1);
    assert_eq!(
        e.st.runner.reap(&r),
        Vec::<String>::new(),
        "a live agent is not reaped"
    );

    let (s, t) = rpc(&e.st, "agent_stop", json!({ "root": r, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["agent"], "idle");
    let mut gone = false;
    for _ in 0..40 {
        if !e.st.runner.alive("tcon-demo-T-1") {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(gone, "the tmux session should be gone after stop");

    let (s, info) = rpc(&e.st, "agent_resume", json!({ "root": r, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK, "{info}");
    let mut text = String::new();
    for _ in 0..40 {
        text = rpc(&e.st, "agent_tail", json!({ "root": r, "id": "T-1" }))
            .await
            .1["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if text.contains("FAKE CLAUDE") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(text.contains("--resume"), "{text}");

    // Host restart: a task that lost its pane is adopted again.
    rpc(
        &e.st,
        "task_update",
        json!({ "root": r, "id": "T-1", "patch": { "agent": "interrupted", "paneId": "" } }),
    )
    .await;
    assert_eq!(e.st.runner.adopt(&r), vec!["T-1".to_string()]);
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let t1 = st["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "T-1")
        .unwrap();
    assert_eq!(t1["agent"], "running");

    // Killing the session makes the reaper mark it interrupted.
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
    assert_eq!(e.st.runner.reap(&r), vec!["T-1".to_string()]);
}

#[tokio::test]
async fn queue_pump_starts_up_to_max_agents_in_tmux() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    let r = e.proj.clone();
    for i in 0..3 {
        rpc(
            &e.st,
            "task_create",
            json!({ "root": r, "title": format!("job {i}"), "status": "todo" }),
        )
        .await;
    }
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let mut settings = st["board"]["settings"].clone();
    settings["maxAgents"] = json!(2);
    settings["minFreeMemMb"] = json!(-1); // the test machine's free memory must not matter
    rpc(
        &e.st,
        "tasks_save_settings",
        json!({ "root": r, "settings": settings }),
    )
    .await;
    let mut rx = e.st.bus.subscribe();
    for id in ["T-1", "T-2", "T-3"] {
        rpc(
            &e.st,
            "task_update",
            json!({ "root": r, "id": id, "patch": { "agent": "queued" } }),
        )
        .await;
    }
    let by_id = |st: &Value, id: &str| -> Value {
        st["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap()
            .clone()
    };
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    assert_eq!(by_id(&st, "T-1")["agent"], "running");
    assert_eq!(by_id(&st, "T-2")["agent"], "running");
    assert_eq!(by_id(&st, "T-3")["agent"], "queued");
    assert!(e.st.runner.alive("tcon-demo-T-1") && e.st.runner.alive("tcon-demo-T-2"));
    assert!(!e.st.runner.alive("tcon-demo-T-3"));
    let mut names = vec![];
    while let Ok(ev) = rx.try_recv() {
        names.push(ev.name);
    }
    assert!(names.contains(&"queue.changed"), "{names:?}");
    assert!(names.contains(&"agent.started"), "{names:?}");

    // Stopping one frees a slot: the queue starts the third.
    rpc(&e.st, "agent_stop", json!({ "root": r, "id": "T-1" })).await;
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    assert_eq!(by_id(&st, "T-3")["agent"], "running");

    // The explicit command reports nothing left to start.
    let (s, rep) = rpc(&e.st, "queue_pump", json!({ "root": r })).await;
    assert_eq!(s, StatusCode::OK, "{rep}");
    assert_eq!(rep["started"], json!([]));
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

#[tokio::test]
async fn usage_limit_pauses_the_queue_and_resumes_after_the_reset() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    // A stand-in that prints Claude's limit message (reset one hour from now) and waits.
    let reset = chrono::Local::now().timestamp() + 3600;
    let p = e.dir.join("limit-claude");
    fs::write(
        &p,
        format!("#!/bin/sh\necho \"Claude AI usage limit reached|{reset}\"\nexec sleep 600\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    Arc::get_mut(&mut e.st).unwrap().runner.claude = p.to_string_lossy().into_owned();
    let r = e.proj.clone();
    rpc(
        &e.st,
        "task_create",
        json!({ "root": r, "title": "limited", "status": "todo" }),
    )
    .await;
    let (s, v) = rpc(&e.st, "agent_start", json!({ "root": r, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let task = |st: &Value| -> Value {
        st["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "T-1")
            .unwrap()
            .clone()
    };
    let mut hit = vec![];
    for _ in 0..40 {
        hit = e.st.limits.scan(&e.st.runner, &r);
        if !hit.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(hit, vec!["T-1".to_string()]);
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    assert_eq!(task(&st)["agent"], "limited");
    assert_eq!(
        st["board"]["settings"]["paused"], true,
        "the limit pauses the queue"
    );

    // Not due yet.
    assert!(e.st.limits.resume_due(&e.st.runner, &r).is_empty());
    // Two hours later: the live agent is nudged and the queue is unpaused.
    e.st.limits
        .skew_ms
        .store(2 * 3600 * 1000, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        e.st.limits.resume_due(&e.st.runner, &r),
        vec!["T-1".to_string()]
    );
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    assert_eq!(task(&st)["agent"], "running");
    assert_eq!(st["board"]["settings"]["paused"], false);
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

#[tokio::test]
async fn restart_adopts_live_agents_and_resumes_interrupted_ones() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    let r = e.proj.clone();
    for _ in 0..3 {
        rpc(
            &e.st,
            "task_create",
            json!({ "root": r, "title": "x", "status": "todo" }),
        )
        .await;
    }
    // T-1 runs and survives the "restart", T-2 died with its session id, T-3 died without one.
    rpc(&e.st, "agent_start", json!({ "root": r, "id": "T-1" })).await;
    let sid = "0b0b0b0b-1111-4222-8333-444444444444";
    rpc(&e.st, "task_update", json!({ "root": r, "id": "T-2", "patch": { "agent": "running", "session": sid, "paneId": "tmux:tcon-demo-T-2" } })).await;
    rpc(&e.st, "task_update", json!({ "root": r, "id": "T-3", "patch": { "agent": "running", "paneId": "tmux:tcon-demo-T-3" } })).await;
    rpc(
        &e.st,
        "task_update",
        json!({ "root": r, "id": "T-1", "patch": { "paneId": "" } }),
    )
    .await;

    // "ask": nothing is resumed on its own.
    e.st.adopt_all();
    let agent_of = |st: &Value, id: &str| -> String {
        st["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap()["agent"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    assert_eq!(agent_of(&st, "T-1"), "running");
    assert_eq!(
        st["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "T-1")
            .unwrap()["paneId"],
        "tmux:tcon-demo-T-1"
    );
    assert_eq!(agent_of(&st, "T-2"), "interrupted");
    assert_eq!(agent_of(&st, "T-3"), "idle");
    assert!(!e.st.runner.alive("tcon-demo-T-2"));

    // "auto": a second restart resumes the one with a session.
    let mut settings = st["board"]["settings"].clone();
    settings["resumeInterrupted"] = json!("auto");
    rpc(
        &e.st,
        "tasks_save_settings",
        json!({ "root": r, "settings": settings }),
    )
    .await;
    assert_eq!(e.st.restore(&r, None), vec!["T-2".to_string()]);
    assert!(e.st.runner.alive("tcon-demo-T-2"));
    assert!(e.st.restore(&r, None).is_empty(), "tried once per run");
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

#[tokio::test]
async fn usage_reserve_holds_the_queue() {
    let e = env("claude", None);
    let r = e.proj.clone();
    rpc(
        &e.st,
        "task_create",
        json!({ "root": r, "title": "held", "status": "todo" }),
    )
    .await;
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let mut settings = st["board"]["settings"].clone();
    settings["usageReserve5h"] = json!(20);
    settings["usageResume"] = json!("off");
    rpc(
        &e.st,
        "tasks_save_settings",
        json!({ "root": r, "settings": settings }),
    )
    .await;
    // Claude printed "You've used 85% of your 5-hour limit" in an agent's terminal.
    let now = chrono::Local::now();
    let note =
        tcon_core::limits::detect_usage("You've used 85% of your 5-hour limit ∙ resets 11pm", now)
            .expect("usage note");
    e.st.limits
        .usage
        .tracker
        .record("", &note, now.timestamp_millis());
    let mut rx = e.st.bus.subscribe();
    rpc(
        &e.st,
        "task_update",
        json!({ "root": r, "id": "T-1", "patch": { "agent": "queued" } }),
    )
    .await;
    let (_, rep) = rpc(&e.st, "queue_pump", json!({ "root": r })).await;
    assert_eq!(rep["started"], json!([]));
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    assert_eq!(st["tasks"][0]["agent"], "queued");
    assert_eq!(
        st["board"]["settings"]["paused"], true,
        "resume off: the queue stays stopped"
    );
    let mut names = vec![];
    while let Ok(ev) = rx.try_recv() {
        names.push(ev.name);
    }
    assert!(names.contains(&"queue.held"), "{names:?}");
}

#[tokio::test]
async fn approved_plan_stream_runs_in_one_worktree_session() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    let r = e.proj.clone();
    let git = |args: &[&str]| {
        let o = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(&r)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    };
    git(&["init", "-q", "-b", "main"]);
    fs::write(Path::new(&r).join("a.txt"), "a").unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-q", "-m", "init"]);
    for i in 0..2 {
        rpc(
            &e.st,
            "task_create",
            json!({ "root": r, "title": format!("job {i}"), "status": "todo" }),
        )
        .await;
    }
    let (_, st0) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let mut settings0 = st0["board"]["settings"].clone();
    settings0["minFreeMemMb"] = json!(-1); // the test machine's free memory must not matter
    rpc(
        &e.st,
        "tasks_save_settings",
        json!({ "root": r, "settings": settings0 }),
    )
    .await;
    fs::create_dir_all(Path::new(&r).join(".tcon/plans")).unwrap();
    fs::write(
        Path::new(&r).join(".tcon/plans/p1.json"),
        r#"{"id":"p1","status":"approved","phases":[{"id":1,"streams":[{"id":"a","title":"A","tasks":["T-1","T-2"],"files":["src"]}]}]}"#,
    )
    .unwrap();
    for id in ["T-1", "T-2"] {
        rpc(
            &e.st,
            "task_update",
            json!({ "root": r, "id": id, "patch": {
                "agent": "queued",
                "planKeys": [["plan", "p1"], ["phase", "1"], ["stream", "a"]]
            } }),
        )
        .await;
    }
    let (_, rep) = rpc(&e.st, "queue_pump", json!({ "root": r })).await;
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let t = |id: &str| -> Value {
        st["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(t("T-1")["agent"], "running", "{rep} {st}");
    assert_eq!(t("T-1")["branch"], "tcon/p1-a");
    assert_eq!(t("T-2")["agent"], "queued");
    assert_eq!(t("T-2")["branch"], "tcon/p1-a");
    assert!(e.st.runner.alive("tcon-demo-T-1"));
    assert!(
        !e.st.runner.alive("tcon-demo-T-2"),
        "one session per stream"
    );

    // T-1 is done while its terminal is open: T-2 takes the terminal over.
    rpc(
        &e.st,
        "task_update",
        json!({ "root": r, "id": "T-1", "patch": { "agent": "done", "status": "review" } }),
    )
    .await;
    e.st.pump(&r, false);
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let t2 = st["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "T-2")
        .unwrap()
        .clone();
    assert_eq!(t2["agent"], "running");
    assert_eq!(t2["paneId"], "tmux:tcon-demo-T-1");
    let (s, tail) = rpc(&e.st, "agent_tail", json!({ "root": r, "id": "T-2" })).await;
    assert_eq!(s, StatusCode::OK, "{tail}");
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
    let wt = e.dir.join("home");
    let _ = std::process::Command::new("git")
        .args(["worktree", "prune"])
        .current_dir(&r)
        .output();
    let _ = fs::remove_dir_all(wt);
}

#[tokio::test]
async fn project_model_and_account_switch_reach_the_claude_command() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    // A stand-in that prints its environment and arguments, then Claude's limit message.
    let reset = chrono::Local::now().timestamp() + 3600;
    let p = e.dir.join("limit-claude");
    fs::write(
        &p,
        format!(
            "#!/bin/sh\necho \"CFG=$CLAUDE_CONFIG_DIR ARGS=$*\"\necho \"NODIALOG=$CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG\"\necho \"Claude AI usage limit reached|{reset}\"\nexec sleep 600\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    Arc::get_mut(&mut e.st).unwrap().runner.claude = p.to_string_lossy().into_owned();
    let home = e.dir.join("home");
    fs::create_dir_all(home.join(".tcon")).unwrap();
    let acc = e.dir.join("acc-b").to_string_lossy().into_owned();
    fs::write(
        home.join(".tcon/settings.json"),
        json!({ "claude.model": "sonnet", "agents.accounts": [acc] }).to_string(),
    )
    .unwrap();
    let r = e.proj.clone();
    rpc(
        &e.st,
        "task_create",
        json!({ "root": r, "title": "x", "status": "todo" }),
    )
    .await;
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    let mut settings = st["board"]["settings"].clone();
    settings["autoSwitchAccount"] = json!(true);
    rpc(
        &e.st,
        "tasks_save_settings",
        json!({ "root": r, "settings": settings }),
    )
    .await;
    let (s, v) = rpc(&e.st, "agent_start", json!({ "root": r, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mut switched = false;
    for _ in 0..50 {
        e.st.limits.scan(&e.st.runner, &r);
        if e.st.runner.config_dir().is_some() {
            switched = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(switched, "the limit switches to the next account");
    assert_eq!(e.st.runner.config_dir().as_deref(), Some(acc.as_str()));
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
    assert_eq!(
        st["tasks"][0]["agent"], "running",
        "resumed on the new account"
    );
    assert_eq!(st["board"]["settings"]["paused"], false);
    // The resumed agent got the new config dir and the global model.
    let mut text = String::new();
    for _ in 0..30 {
        let (_, t) = rpc(&e.st, "agent_tail", json!({ "root": r, "id": "T-1" })).await;
        text = t.to_string();
        if text.contains(&format!("CFG={acc}")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(text.contains(&format!("CFG={acc}")), "{text}");
    assert!(text.contains("NODIALOG=1"), "{text}");
    assert!(text.contains("--model sonnet"), "{text}");
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

/// Read the SSE body until `pred` matches the text so far (or 5 s pass).
async fn read_sse(res: axum::response::Response, pred: impl Fn(&str) -> bool) -> String {
    let mut body = res.into_body();
    let mut text = String::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(frame)) = body.frame().await {
            if let Some(d) = frame.data_ref() {
                text.push_str(&String::from_utf8_lossy(d));
                if pred(&text) {
                    return;
                }
            }
        }
    })
    .await;
    text
}

async fn events_req(st: &Arc<AppState>, last: Option<(&str, String)>) -> axum::response::Response {
    let mut url = format!("/api/events?token={TOKEN}");
    let mut req = Request::get("/");
    match last {
        Some(("header", id)) => req = req.header("last-event-id", id),
        Some((_, id)) => url.push_str(&format!("&since={id}")),
        None => {}
    }
    let req = req.uri(url).body(Body::empty()).unwrap();
    router(st.clone(), None).oneshot(req).await.unwrap()
}

#[tokio::test]
async fn events_replay_after_reconnect() {
    let e = env("claude", None);
    let ev = |id: &str| tcon_host::events::agent(&e.proj, id, "running");
    let first = e.st.bus.send(ev("T-1"));
    let second = e.st.bus.send(ev("T-2"));
    let third = e.st.bus.send(ev("T-3"));

    // Last-Event-ID: only what came after it, each with its id.
    let text = read_sse(
        events_req(&e.st, Some(("header", first.to_string()))).await,
        |t| t.contains("T-3"),
    )
    .await;
    assert!(!text.contains("T-1"), "{text}");
    assert!(text.contains(&format!("id: {second}")), "{text}");
    assert!(text.contains(&format!("id: {third}")), "{text}");
    assert!(text.find("T-2") < text.find("T-3"));

    // ?since= works the same; live events follow the replay.
    let res = events_req(&e.st, Some(("query", second.to_string()))).await;
    let bus = e.st.bus.clone();
    let proj = e.proj.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        bus.send(tcon_host::events::agent(&proj, "T-4", "idle"));
    });
    let text = read_sse(res, |t| t.contains("T-4")).await;
    assert!(
        !text.contains("T-2") && text.contains("T-3") && text.contains("T-4"),
        "{text}"
    );

    // A first connection gets a cursor to resume from.
    let text = read_sse(events_req(&e.st, None).await, |t| t.contains("hello")).await;
    assert!(text.contains("event: hello"), "{text}");
    assert!(
        text.contains(&format!("id: {}", e.st.bus.next_id() - 1)),
        "{text}"
    );

    // An id from another host run: resync instead of a replay.
    let text = read_sse(events_req(&e.st, Some(("query", "7".into()))).await, |t| {
        t.contains("resync")
    })
    .await;
    assert!(text.contains("event: resync"), "{text}");
    assert!(!text.contains("T-3"), "{text}");
}

#[tokio::test]
async fn agent_watch_needs_a_valid_root() {
    let e = env("claude", None);
    let (s, v) = rpc(&e.st, "agent_watch", json!({ "root": e.proj, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v, json!({ "text": "" })); // no agent runs: empty, not an error
    let (s, _) = rpc(&e.st, "agent_watch", json!({ "root": "/etc", "id": "T-1" })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn push_rpcs_never_reveal_keys_or_endpoints() {
    let e = env("claude", None);
    let (st, key) = rpc(&e.st, "push_public_key", json!({})).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        key["key"].as_str().unwrap().len(),
        87,
        "uncompressed P-256 point, base64url"
    );
    let vapid = fs::read_to_string(e.dir.join("home/.tcon/push-vapid.json")).unwrap();
    assert!(!key.to_string().contains(vapid.split('"').nth(3).unwrap()));

    // not a public https endpoint: refused
    let bad = json!({ "endpoint": "http://192.168.0.5/x", "keys": { "p256dh": "a", "auth": "b" } });
    assert_eq!(
        rpc(&e.st, "push_subscribe", bad).await.0,
        StatusCode::BAD_REQUEST
    );

    let sub = json!({
        "endpoint": "https://push.example.com/very-secret-endpoint",
        "keys": { "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg" },
        "label": "iPhone app",
        "settings": { "kinds": { "agentFinished": false } },
    });
    let (st, out) = rpc(&e.st, "push_subscribe", sub).await;
    assert_eq!(st, StatusCode::OK);
    let device = out["device"].as_str().unwrap().to_string();

    let (_, got) = rpc(&e.st, "notify_settings_get", json!({ "device": device })).await;
    assert!(
        !got.to_string().contains("very-secret-endpoint"),
        "endpoint leaked"
    );
    assert!(
        !got.to_string().contains("BTBZMqHH6r4Tts7J_aSIgg"),
        "auth secret leaked"
    );
    assert_eq!(got["device"]["kinds"]["agentFinished"], json!(false));
    assert_eq!(got["devices"][0]["label"], json!("iPhone app"));
    assert!(got["kinds"].as_array().unwrap().len() >= 10);

    // the subscriptions file is private
    let path = e.dir.join("home/.tcon/push-subscriptions.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let (st, _) = rpc(&e.st, "notify_settings_set", json!({ "device": device, "kinds": { "agentBlocked": false }, "quiet": { "start": 60, "end": 120, "tz": 0 } })).await;
    assert_eq!(st, StatusCode::OK);
    let (_, got) = rpc(&e.st, "notify_settings_get", json!({ "device": device })).await;
    assert_eq!(got["device"]["kinds"]["agentBlocked"], json!(false));
    assert_eq!(got["device"]["quiet"]["end"], json!(120));
    assert_eq!(
        rpc(
            &e.st,
            "notify_settings_set",
            json!({ "kinds": { "bogus": true } })
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        rpc(&e.st, "notify_settings_set", json!({ "device": "nope" }))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    let (st, out) = rpc(
        &e.st,
        "push_unsubscribe",
        json!({ "endpoint": "https://push.example.com/very-secret-endpoint" }),
    )
    .await;
    assert_eq!((st, out["removed"].clone()), (StatusCode::OK, json!(true)));
}

#[tokio::test]
async fn dashboard_get_matches_the_core_numbers() {
    let e = env("claude", None);
    rpc(&e.st, "tasks_init", json!({ "root": e.proj })).await;
    for (title, status) in [
        ("A", "todo"),
        ("B", "review"),
        ("C", "review"),
        ("D", "done"),
    ] {
        rpc(
            &e.st,
            "task_create",
            json!({ "root": e.proj, "title": title, "status": status }),
        )
        .await;
    }
    rpc(&e.st, "task_update", json!({ "root": e.proj, "id": "T-1", "patch": { "status": "in-progress", "agent": "blocked" } })).await;

    let (s, v) = rpc(&e.st, "dashboard_get", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // the desktop calls the same function with the same project list
    let core = tcon_core::tasks::dashboard::dashboard(
        &[tcon_core::tasks::dashboard::DashProject {
            root: e.proj.clone(),
            name: "demo".into(),
            color: None,
            open: false,
        }],
        &Default::default(),
    );
    let core = serde_json::to_value(core).unwrap();
    for k in ["projects", "totals", "needsYou", "running", "wip"] {
        assert_eq!(v[k], core[k], "{k}");
    }
    // 1 blocked agent needs you; the 2 cards in Review are listed apart
    let ids: Vec<&str> = v["needsYou"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["taskId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["T-1"]);
    assert_eq!(v["review"].as_array().unwrap().len(), 2);
    assert_eq!(v["projects"][0]["needsYou"], 1);
    assert_eq!(v["projects"][0]["toReview"], 2);
    // `no-board` has no .tcon, so it is not a project; a root outside the work folder is refused
    let (s, _) = rpc(&e.st, "dashboard_get", json!({ "roots": ["/etc"] })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v2) = rpc(&e.st, "dashboard_get", json!({ "roots": [e.proj] })).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v2["projects"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn appearance_returns_the_host_theme_settings() {
    let e = env("", None);
    let get = || {
        Request::get("/api/appearance")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap()
    };
    let (s, v) = call(&e.st, get()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["colorTheme"], Value::Null);
    assert_eq!(v["autoDetectColorScheme"], true);
    let home = e.dir.join("home");
    fs::create_dir_all(home.join(".tcon")).unwrap();
    fs::write(
        home.join(".tcon/settings.json"),
        json!({ "workbench.colorTheme": "tCon Light", "window.autoDetectColorScheme": false })
            .to_string(),
    )
    .unwrap();
    let (_, v) = call(&e.st, get()).await;
    assert_eq!(v["colorTheme"], "tCon Light");
    assert_eq!(v["autoDetectColorScheme"], false);
    let (s, _) = call(
        &e.st,
        Request::get("/api/appearance").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

// ---------- Terminals (T-87) ----------

fn ws_req(uri: &str, token: Option<&str>, origin: Option<&str>) -> Request<Body> {
    let mut b = Request::get(uri)
        .header("host", "box:8787")
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    if let Some(o) = origin {
        b = b.header("origin", o);
    }
    b.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn terminal_socket_refuses_bad_token_foreign_origin_and_foreign_sessions() {
    let e = env("claude", None);
    let (s, _) = call(
        &e.st,
        ws_req("/api/term/ws?id=tcon-demo-term-1", None, None),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "no token");
    let (s, _) = call(
        &e.st,
        ws_req("/api/term/ws?id=tcon-demo-term-1", Some("wrong"), None),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "wrong token");
    let (s, _) = call(
        &e.st,
        ws_req(
            "/api/term/ws?id=tcon-demo-term-1",
            Some(TOKEN),
            Some("https://evil.example"),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "foreign origin");
    // The token may come in the query (browsers can't set headers on a WebSocket).
    let (s, _) = call(
        &e.st,
        ws_req(
            &format!("/api/term/ws?id=tcon-demo-term-1&token={TOKEN}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "right token, no such terminal");
    let (s, _) = call(
        &e.st,
        ws_req(&format!("/api/term/ws?id=work&token={TOKEN}"), None, None),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "not one of the host's sessions");
    let (s, _) = call(
        &e.st,
        ws_req(
            &format!("/api/term/ws?id=tcon-a%3A0.1&token={TOKEN}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "tmux target syntax is refused");
}

#[tokio::test]
async fn terminals_can_be_turned_off() {
    let mut e = env("claude", None);
    Arc::get_mut(&mut e.st).unwrap().terminals = false;
    let (s, _) = rpc(&e.st, "term_open", json!({ "root": e.proj })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(
        &e.st,
        ws_req(
            &format!("/api/term/ws?id=tcon-demo-term-1&token={TOKEN}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn terminal_arguments_are_checked() {
    let e = env("claude", None);
    let r = e.proj.clone();
    for args in [
        json!({ "root": r, "kind": "root-shell" }),
        json!({ "root": r, "kind": "claude", "resume": "not-a-uuid" }),
        json!({ "root": r, "kind": "claude", "model": "a b; rm" }),
        json!({ "root": r, "kind": "claude", "account": "/etc" }),
    ] {
        let (s, v) = rpc(&e.st, "term_open", args.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{args}: {v}");
    }
    let (s, _) = rpc(
        &e.st,
        "term_send",
        json!({ "root": r, "id": "tcon-demo-term-9", "keys": ["Enter"] }),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

fn pane(socket: &str, name: &str) -> String {
    let o = std::process::Command::new("tmux")
        .args([
            "-L",
            socket,
            "capture-pane",
            "-p",
            "-t",
            &format!("={name}:"),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[tokio::test]
async fn tmux_terminals_open_list_send_reattach_close() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    let r = e.proj.clone();

    let (s, a) = rpc(&e.st, "term_open", json!({ "root": r, "kind": "shell" })).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["id"], "tcon-demo-term-1");
    assert_eq!(a["kind"], "shell");
    let sid = uuid::Uuid::new_v4().to_string();
    let (s, b) = rpc(
        &e.st,
        "term_open",
        json!({ "root": r, "kind": "claude", "resume": sid, "model": "opus" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["id"], "tcon-demo-term-2");
    assert_eq!(b["kind"], "claude");

    // Listing again (a "reopened tab") finds both, still running.
    let (_, l) = rpc(&e.st, "term_list", json!({ "root": r })).await;
    let ids: Vec<&str> = l["terminals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["tcon-demo-term-1", "tcon-demo-term-2"]);

    // Type into the shell, read it back from the pane.
    let (s, v) = rpc(
        &e.st,
        "term_send",
        json!({ "root": r, "id": "tcon-demo-term-1", "text": "echo reattach-$((20+22))", "keys": ["Enter"] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mut seen = false;
    for _ in 0..40 {
        let out = pane(&socket, "tcon-demo-term-1");
        if out.contains("reattach-42") {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(seen, "the typed command ran in the terminal");
    let mut out = String::new();
    for _ in 0..40 {
        out = pane(&socket, "tcon-demo-term-2");
        if out.contains("FAKE CLAUDE") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        out.contains(&format!("--resume {sid}")) || out.contains("FAKE CLAUDE"),
        "{out}"
    );

    let (s, _) = rpc(
        &e.st,
        "term_close",
        json!({ "root": r, "id": "tcon-demo-term-1" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, l) = rpc(&e.st, "term_list", json!({ "root": r })).await;
    assert_eq!(l["terminals"].as_array().unwrap().len(), 1);
    // The next terminal reuses the free number.
    let (_, c) = rpc(&e.st, "term_open", json!({ "root": r })).await;
    assert_eq!(c["id"], "tcon-demo-term-1");
    // Idle reaping leaves attached/recent terminals alone and closes old unattached ones.
    assert!(
        e.st.runner
            .reap_terminals(&r, Duration::from_secs(3600))
            .is_empty()
    );
    assert_eq!(e.st.runner.reap_terminals(&r, Duration::ZERO).len(), 2);

    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

#[tokio::test]
async fn sync_commands_serve_only_board_files() {
    let e = env("claude", None);
    let card = "---\nid: T-1\ntitle: x\nstatus: todo\n---\n\nd\n";
    let (s, v) = rpc(
        &e.st,
        "sync_push",
        json!({ "root": e.proj, "files": [
            { "path": ".tcon/tasks/T-1.md", "text": card },
            { "path": ".env", "text": "KEY=secret" },
            { "path": ".tcon/tasks/../../x.md", "text": "x" },
        ]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v[0]["status"], "ok");
    assert!(v[1]["status"].as_str().unwrap().starts_with("refused"));
    assert!(v[2]["status"].as_str().unwrap().starts_with("refused"));
    assert!(!Path::new(&e.proj).join(".env").exists());

    let (_, m) = rpc(&e.st, "sync_manifest", json!({ "root": e.proj })).await;
    assert_eq!(m.as_object().unwrap().len(), 1);
    let (_, p) = rpc(
        &e.st,
        "sync_pull",
        json!({ "root": e.proj, "paths": [".tcon/tasks/T-1.md"] }),
    )
    .await;
    assert_eq!(p[".tcon/tasks/T-1.md"], card);
    let (s, _) = rpc(
        &e.st,
        "sync_pull",
        json!({ "root": e.proj, "paths": ["../../etc/passwd"] }),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // A stale push (wrong base hash) is reported, not applied.
    let (_, v) = rpc(
        &e.st,
        "sync_push",
        json!({ "root": e.proj, "files": [{ "path": ".tcon/tasks/T-1.md", "text": "z", "baseHash": "0000000000000000" }]}),
    )
    .await;
    assert_eq!(v[0]["status"], "stale");
    let outside = e.dir.to_string_lossy().into_owned();
    let (s, _) = rpc(&e.st, "sync_manifest", json!({ "root": outside })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Projects are matched by name when asked (the temp project has no git remote).
    let (_, v) = rpc(
        &e.st,
        "projects_match",
        json!({ "name": "Demo", "remote": null, "byName": true }),
    )
    .await;
    assert_eq!(v[0]["root"], e.proj);
    let (_, v) = rpc(&e.st, "projects_match", json!({ "name": "Demo" })).await;
    assert_eq!(v, json!([]));
}

fn git_in(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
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

/// A bare "origin" with one commit, outside the work folder.
fn bare_origin(e: &Env) -> String {
    let seed = e.dir.join("seed");
    fs::create_dir_all(&seed).unwrap();
    git_in(&seed, &["init", "-q", "-b", "main"]);
    fs::write(seed.join("a.txt"), "a").unwrap();
    git_in(&seed, &["add", "."]);
    git_in(&seed, &["commit", "-q", "-m", "init"]);
    git_in(&e.dir, &["clone", "-q", "--bare", "seed", "origin.git"]);
    e.dir.join("origin.git").to_string_lossy().into_owned()
}

#[tokio::test]
async fn registered_project_serves_its_board_without_a_clone() {
    let e = env("claude", None);
    let origin = bare_origin(&e);
    for bad in [
        "https://u:tok@github.com/o/r",
        "ftp://h/o/r",
        "ext::sh -c x",
    ] {
        let (s, _) = rpc(&e.st, "project_register", json!({ "remote": bad })).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (s, p) = rpc(
        &e.st,
        "project_register",
        json!({ "remote": origin, "name": "far" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let root = p["root"].as_str().unwrap().to_string();
    let id = p["id"].as_str().unwrap().to_string();

    // Board sync finds it by its remote, and the dashboard counts its cards.
    let (_, m) = rpc(
        &e.st,
        "projects_match",
        json!({ "name": "far", "remote": id }),
    )
    .await;
    assert_eq!(m[0]["root"], root, "{m}");
    rpc(&e.st, "tasks_init", json!({ "root": root })).await;
    let (_, d) = rpc(&e.st, "dashboard_get", json!({ "roots": [root] })).await;
    assert_eq!(d["projects"].as_array().unwrap().len(), 1, "{d}");

    let (_, list) = call(
        &e.st,
        Request::get("/api/projects")
            .header("authorization", format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let far = list
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "far")
        .unwrap();
    assert_eq!(far["checkout"], "none");
    assert_eq!(far["remote"], id);

    // The board works with no clone, and a folder that isn't registered is still refused.
    let (s, v) = rpc(&e.st, "tasks_init", json!({ "root": root })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, t) = rpc(
        &e.st,
        "task_create",
        json!({ "root": root, "title": "Remote card", "status": "todo" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    let sibling = Path::new(&root).parent().unwrap().join("other");
    fs::create_dir_all(&sibling).unwrap();
    let (s, _) = rpc(&e.st, "tasks_load", json!({ "root": sibling })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, d) = rpc(&e.st, "checkout_dispose", json!({ "id": id })).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(d["disposed"], false);
    let (s, _) = rpc(&e.st, "project_unregister", json!({ "id": id })).await;
    assert_eq!(s, StatusCode::OK);
    assert!(Path::new(&root).join(".tcon").is_dir(), "the board stays");
}

#[tokio::test]
async fn agent_clones_on_demand_and_the_clone_goes_away_afterwards() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    Arc::get_mut(&mut e.st).unwrap().runner.stop_grace = Duration::from_millis(300);
    let origin = bare_origin(&e);
    let (_, p) = rpc(
        &e.st,
        "project_register",
        json!({ "remote": origin, "name": "far" }),
    )
    .await;
    let root = p["root"].as_str().unwrap().to_string();
    let id = p["id"].as_str().unwrap().to_string();
    rpc(
        &e.st,
        "task_create",
        json!({ "root": root, "title": "Work", "status": "todo" }),
    )
    .await;
    assert!(!Path::new(&root).join(".git").exists());

    let (s, v) = rpc(&e.st, "agent_start", json!({ "root": root, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        Path::new(&root).join("a.txt").is_file(),
        "cloned when the agent started"
    );
    let (_, st) = rpc(&e.st, "checkout_status", json!({ "id": id })).await;
    assert_eq!(st[0]["state"], "busy");
    assert_eq!(st[0]["leases"], json!(["T-1"]));
    // In use: nothing may delete it, not even the TTL sweep.
    let (s, why) = rpc(&e.st, "checkout_dispose", json!({ "id": id })).await;
    assert_eq!(s, StatusCode::CONFLICT, "{why}");
    e.st.sweep_checkouts();
    assert!(Path::new(&root).join("a.txt").is_file());

    let (s, v) = rpc(&e.st, "agent_stop", json!({ "root": root, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // An uncommitted file keeps the clone, and says why.
    let wt = fs::read_dir(e.dir.join("home/.tcon/worktrees"))
        .ok()
        .and_then(|mut d| d.next())
        .map(|x| x.unwrap().path().join("T-1"));
    let dirty = wt
        .filter(|w| w.is_dir())
        .unwrap_or_else(|| Path::new(&root).to_path_buf())
        .join("dirty.txt");
    fs::write(&dirty, "x").unwrap();
    e.st.sweep_checkouts();
    assert!(
        Path::new(&root).join(".git").exists(),
        "dirty work is never deleted"
    );
    let (_, st) = rpc(&e.st, "checkout_status", json!({ "id": id })).await;
    assert!(
        st[0]["blockers"][0]
            .as_str()
            .unwrap()
            .contains("uncommitted"),
        "{st}"
    );
    fs::remove_file(&dirty).unwrap();

    e.st.sweep_checkouts();
    assert!(
        !Path::new(&root).join(".git").exists(),
        "clone deleted after the TTL"
    );
    assert!(!Path::new(&root).join("a.txt").exists());
    assert!(
        Path::new(&root).join(".tcon/tasks/T-1.md").is_file(),
        "board and card remain"
    );
}

#[tokio::test]
async fn scheduled_cards_are_saved_stopped_and_continued() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    let r = e.proj.clone();
    for title in ["night job", "other night job"] {
        rpc(
            &e.st,
            "task_create",
            json!({ "root": r, "title": title, "status": "todo" }),
        )
        .await;
    }
    // Open around the clock, or closed (no window at all).
    let window = |open: bool| {
        let mut s = tcon_core::tasks::load(&r).board.settings;
        s.max_agents = 2;
        s.min_free_mem_mb = -1;
        s.schedule_grace_min = 0;
        s.schedule_start = if open { "00:00".into() } else { String::new() };
        s.schedule_end = s.schedule_start.clone();
        tcon_core::tasks::save_settings(&r, s).unwrap();
    };
    let task = |id: &str| {
        tcon_core::tasks::load(&r)
            .tasks
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    };
    window(false);
    for id in ["T-1", "T-2"] {
        rpc(
            &e.st,
            "task_update",
            json!({ "root": r, "id": id, "patch": { "agent": "queued", "schedule": "window" } }),
        )
        .await;
    }
    assert_eq!(task("T-1").agent, "queued", "waits while closed");

    window(true);
    e.st.pump(&r, false);
    let session = task("T-1").session;
    assert_eq!(task("T-1").agent, "running");
    assert_eq!(task("T-2").agent, "running");

    window(false);
    e.st.schedule_tick(&r); // told to save
    assert!(e.st.runner.alive("tcon-demo-T-1"));
    let tail = e.st.runner.tail(&r, "T-1", 100).unwrap();
    assert!(tail.contains("time window has closed"), "{tail}");
    e.st.schedule_tick(&r); // grace over
    assert!(!e.st.runner.alive("tcon-demo-T-1"));
    let t = task("T-1");
    assert_eq!((t.agent.as_str(), t.schedule()), ("queued", "paused"));
    assert_eq!(t.session, session);
    e.st.sweep();
    assert_eq!(task("T-1").agent, "queued", "stays put while closed");

    window(true);
    e.st.pump(&r, false);
    let t = task("T-1");
    assert_eq!((t.agent.as_str(), t.schedule()), ("running", "window"));
    assert_eq!(t.session, session);
    let mut text = String::new();
    for _ in 0..40 {
        text = e.st.runner.tail(&r, "T-1", 100).unwrap_or_default();
        if text.contains("--resume") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(text.contains(&format!("--resume {session}")), "{text}");

    // Started by hand, a card leaves the schedule and the window no longer touches it.
    rpc(&e.st, "agent_stop", json!({ "root": r, "id": "T-2" })).await;
    let (s, v) = rpc(&e.st, "agent_start", json!({ "root": r, "id": "T-2" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(task("T-2").schedule(), "");
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

/// The `tcon` socket on a host: agent tools work without the desktop app, and cards whose
/// session no process runs become `interrupted`.
#[cfg(unix)]
#[tokio::test]
async fn host_socket_resumes_agents_and_reconciles_dead_ones() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    use tcon_core::tools::ipc;
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let claude = fake_claude(&e.dir);
    Arc::get_mut(&mut e.st).unwrap().runner.claude = claude;
    let r = e.proj.clone();
    rpc(
        &e.st,
        "task_create",
        json!({ "root": r, "title": "x", "status": "todo" }),
    )
    .await;
    let sid = uuid::Uuid::new_v4().to_string();
    rpc(
        &e.st,
        "task_update",
        json!({ "root": r, "id": "T-1", "patch": { "agent": "running", "session": sid } }),
    )
    .await;

    // No transcript on this machine: the card may belong to another one.
    assert!(e.st.reconcile(&r).is_empty());
    let dir = e.st.runner.home.join(".claude/projects/p");
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = std::fs::File::create(dir.join(format!("{sid}.jsonl"))).unwrap();
    assert!(e.st.reconcile(&r).is_empty(), "written just now");
    transcript
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    assert_eq!(e.st.reconcile(&r), ["T-1"]);

    // Unix socket paths are short: not inside the (deep) test folder.
    let run = std::path::PathBuf::from(format!("/tmp/{}", &socket[..24]));
    e.st.serve_tools(&run);
    let args = json!({ "root": r, "id": "T-1" });
    let call = move |run: std::path::PathBuf| {
        tokio::task::spawn_blocking(move || ipc::call(&run, "agent_resume", &args))
    };
    let Ok(out) = call(run.clone()).await.unwrap() else {
        panic!("agent_resume over the socket failed");
    };
    assert_eq!(out["agent"], "running");
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
    let _ = std::fs::remove_dir_all(&run);
}

#[tokio::test]
async fn a_pinned_board_uses_its_own_account_and_never_switches() {
    if !has_tmux() {
        eprintln!("skipped: tmux is not installed");
        return;
    }
    let socket = format!("tcon-test-{}", uuid::Uuid::new_v4().simple());
    let mut e = env("", Some(socket.clone()));
    let home = e.dir.join("home");
    fs::create_dir_all(home.join(".tcon")).unwrap();
    let dir = |n: &str| e.dir.join(n).to_string_lossy().into_owned();
    let (acc_b, acc_c) = (dir("acc-b"), dir("acc-c"));
    fs::create_dir_all(&acc_b).unwrap();
    fs::create_dir_all(&acc_c).unwrap();
    fs::write(
        home.join(".tcon/settings.json"),
        json!({ "agents.accounts": [acc_b, acc_c] }).to_string(),
    )
    .unwrap();
    // A stand-in that prints its config dir; only account b is at its limit.
    let reset = chrono::Local::now().timestamp() + 3600;
    let p = e.dir.join("pin-claude");
    fs::write(
        &p,
        format!(
            "#!/bin/sh\necho \"CFG=$CLAUDE_CONFIG_DIR.\"\ncase \"$CLAUDE_CONFIG_DIR\" in *acc-b) echo \"Claude AI usage limit reached|{reset}\";; esac\nexec sleep 600\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    Arc::get_mut(&mut e.st).unwrap().runner.claude = p.to_string_lossy().into_owned();

    let pinned = e.proj.clone();
    let other = e.work.join("other");
    fs::create_dir_all(other.join(".tcon")).unwrap();
    let other = other.to_string_lossy().into_owned();
    for r in [&pinned, &other] {
        rpc(
            &e.st,
            "task_create",
            json!({ "root": r, "title": "x", "status": "todo" }),
        )
        .await;
        let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": r })).await;
        let mut settings = st["board"]["settings"].clone();
        settings["autoSwitchAccount"] = json!(true);
        rpc(
            &e.st,
            "tasks_save_settings",
            json!({ "root": r, "settings": settings }),
        )
        .await;
    }
    let (s, v) = rpc(
        &e.st,
        "queue_account_set",
        json!({ "root": pinned, "account": "acc-b" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["account"], acc_b.as_str());

    for r in [&pinned, &other] {
        let (s, v) = rpc(&e.st, "agent_start", json!({ "root": r, "id": "T-1" })).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let tail = |r: String| {
        let st = e.st.clone();
        async move {
            let mut text = String::new();
            for _ in 0..50 {
                let (_, t) = rpc(&st, "agent_tail", json!({ "root": r, "id": "T-1" })).await;
                text = t["text"].as_str().unwrap_or("").to_string();
                if text.contains("CFG=") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            text
        }
    };
    let text = tail(pinned.clone()).await;
    assert!(text.contains("acc-b."), "{text}");
    let text = tail(other.clone()).await;
    assert!(text.contains("CFG=."), "{text}");

    let mut hit = false;
    for _ in 0..50 {
        if !e.st.limits.scan(&e.st.runner, &pinned).is_empty() {
            hit = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(hit, "the pinned board's agent hits the limit");
    assert!(e.st.limits.scan(&e.st.runner, &other).is_empty());
    assert_eq!(e.st.runner.config_dir(), None, "no account switch");
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": pinned })).await;
    assert_eq!(st["tasks"][0]["agent"], "limited");
    assert_eq!(st["board"]["settings"]["paused"], true);
    let (_, st) = rpc(&e.st, "tasks_load", json!({ "root": other })).await;
    assert_eq!(st["tasks"][0]["agent"], "running");
    assert_eq!(st["board"]["settings"]["paused"], false);

    // A pinned account that is gone: nothing starts on another one.
    fs::remove_dir_all(&acc_b).unwrap();
    rpc(&e.st, "agent_stop", json!({ "root": pinned, "id": "T-1" })).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (_, v) = rpc(&e.st, "queue_account_get", json!({ "root": pinned })).await;
    assert_eq!(v["missing"], true);
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-session", "-a"])
        .output();
    let (s, v) = rpc(&e.st, "agent_start", json!({ "root": pinned, "id": "T-1" })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"].as_str().unwrap().contains("pinned"), "{v}");
    let _ = std::process::Command::new("tmux")
        .args(["-L", &socket, "kill-server"])
        .output();
}

/// `tcon queue add` through the host's socket schedules a card only with `scheduled`, and takes
/// it off the schedule without, as the desktop's queue does.
#[cfg(unix)]
#[tokio::test]
async fn socket_queue_add_sets_and_clears_the_schedule() {
    let e = env("claude", None);
    let r = e.proj.clone();
    rpc(
        &e.st,
        "task_create",
        json!({ "root": r, "title": "x", "status": "todo" }),
    )
    .await;
    // Paused: the card only waits, no agent is started.
    let mut settings = tcon_core::tasks::load(&r).board.settings;
    settings.paused = true;
    tcon_core::tasks::save_settings(&r, settings).unwrap();
    let schedule = || tcon_core::tasks::load(&r).tasks[0].schedule().to_string();
    for (scheduled, want) in [(true, "window"), (false, ""), (true, "window")] {
        e.st.tool_call(
            "queue_add",
            &json!({ "root": r, "ids": ["T-1"], "scheduled": scheduled }),
        )
        .unwrap();
        assert_eq!(schedule(), want);
    }
}
