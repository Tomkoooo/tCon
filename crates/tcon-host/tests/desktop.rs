//! Host mode as the desktop app runs it: a real listener, a paired device, scopes, agent
//! actions handed to the desktop, revoke, and a shared terminal on a real PTY.
use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tcon_core::pty::{PtyManager, PtySink, SpawnOptions};
use tcon_host::desktop::{AgentAction, BoxFuture, Desktop};
use tcon_host::devices::{AuditLog, DeviceKey, DeviceStore, HostIdentity, PairingOffer, Scope};
use tcon_host::listen::{Bind, HostRule, Running, serve};
use tcon_host::remote::{Remote, SESSION_BODY};
use tcon_host::{AppState, Options};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

#[derive(Default)]
struct FakeDesktop {
    roots: Vec<String>,
    pty: PtyManager,
    actions: Mutex<Vec<(String, String, AgentAction)>>,
}

impl Desktop for FakeDesktop {
    fn projects(&self) -> Vec<String> {
        self.roots.clone()
    }
    fn agent(&self, root: &str, id: &str, action: AgentAction) -> Result<(), String> {
        self.actions.lock().push((root.into(), id.into(), action));
        Ok(())
    }
    fn pty(&self) -> &PtyManager {
        &self.pty
    }
    fn extra_scope(&self, cmd: &str) -> Option<Scope> {
        (cmd == "fs_list_dir").then_some(Scope::View)
    }
    fn call(&self, _cmd: &str, args: Value) -> BoxFuture<Result<Value, String>> {
        Box::pin(async move { Ok(json!({ "listed": args["path"] })) })
    }
}

struct NoSink;
impl PtySink for NoSink {
    fn emit(&self, _: &str, _: Value) {}
    fn emit_to_main(&self, _: &str, _: Value) {}
}

struct Rig {
    dir: PathBuf,
    proj: String,
    desktop: Arc<FakeDesktop>,
    remote: Arc<Remote>,
    running: Option<Running>,
    addr: SocketAddr,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.desktop.pty.kill_all();
        if let Some(r) = self.running.take() {
            r.stop();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn rig() -> Rig {
    let dir = std::env::temp_dir().join(format!("tcon-desktop-test-{}", uuid::Uuid::new_v4()));
    let proj = dir.join("demo");
    fs::create_dir_all(proj.join(".tcon")).unwrap();
    fs::create_dir_all(dir.join("outside")).unwrap();
    let proj = proj.canonicalize().unwrap().to_string_lossy().into_owned();
    tcon_core::tasks::init(&proj).unwrap();
    tcon_core::tasks::create(&proj, "Remote card", "", "todo").unwrap();
    let desktop = Arc::new(FakeDesktop {
        roots: vec![proj.clone()],
        ..Default::default()
    });
    let remote = Remote::new(
        HostIdentity::generate(),
        DeviceStore::in_memory(),
        AuditLog::new(dir.join("audit.log")),
        None,
    );
    let st = AppState::new(Options {
        work: dir.clone(),
        token: TOKEN.into(),
        home: dir.join("home"),
        desktop: Some(desktop.clone()),
        remote: Some(remote.clone()),
        host_rule: Some(HostRule {
            bind: Bind::Loopback,
            ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        }),
        ..Default::default()
    })
    .unwrap();
    let running = serve(st, "127.0.0.1:0".parse().unwrap(), None)
        .await
        .unwrap();
    Rig {
        dir,
        proj,
        desktop,
        remote,
        addr: running.addr,
        running: Some(running),
    }
}

/// Minimal HTTP/1.1 client: returns (status, JSON body).
async fn http(
    addr: SocketAddr,
    host: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (u16, Value) {
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    let text = String::from_utf8_lossy(&out);
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

async fn post(addr: SocketAddr, path: &str, token: Option<&str>, body: Value) -> (u16, Value) {
    http(addr, &addr.to_string(), "POST", path, token, Some(body)).await
}

/// Pair over HTTP, approve on the "desktop", open a session. Returns (key, session token).
async fn pair(r: &Rig, scope: Scope) -> (DeviceKey, String) {
    let offer = r.remote.start_pairing().unwrap();
    let link = offer.to_link();
    let offer = PairingOffer::from_link(&link, offer.expires_at).unwrap();
    let mut dk = DeviceKey::generate();
    let req = serde_json::to_value(dk.pair_request(&offer, "Phone").unwrap()).unwrap();
    let (code, pending) = post(r.addr, "/api/pair", None, req).await;
    assert_eq!(code, 200, "{pending}");
    assert_eq!(
        pending["terminalCode"], "",
        "the device never sees the code"
    );
    // Not approved yet.
    let host = r.remote.host_public();
    let s = dk.sign_request(&host, SESSION_BODY, r.remote.now());
    let early = json!({"deviceId": s.device_id, "counter": s.counter, "timestamp": s.timestamp, "signature": s.signature});
    assert_eq!(post(r.addr, "/api/session", None, early).await.0, 403);
    let p = &r.remote.pending()[0];
    let code = (scope == Scope::Terminal).then(|| p.terminal_code.clone());
    r.remote
        .confirm(&p.id, scope, code.as_deref(), None, false)
        .unwrap();
    let s = dk.sign_request(&host, SESSION_BODY, r.remote.now());
    let req = json!({"deviceId": s.device_id, "counter": s.counter, "timestamp": s.timestamp, "signature": s.signature});
    let (code, grant) = post(r.addr, "/api/session", None, req).await;
    assert_eq!(code, 200, "{grant}");
    (dk, grant["token"].as_str().unwrap().to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn paired_devices_get_their_scope_and_agents_go_to_the_desktop() {
    let r = rig().await;
    let root = r.proj.clone();

    // A view device reads the board but can't change it.
    let (_, view) = pair(&r, Scope::View).await;
    let (code, state) = post(
        r.addr,
        "/api/rpc/tasks_load",
        Some(&view),
        json!({"root": root}),
    )
    .await;
    assert_eq!(code, 200, "{state}");
    let id = state["tasks"][0]["id"].as_str().unwrap().to_string();
    let upd = json!({"root": root, "id": id, "patch": {"title": "x"}});
    assert_eq!(
        post(r.addr, "/api/rpc/task_update", Some(&view), upd)
            .await
            .0,
        403
    );
    let (code, projects) = http(
        r.addr,
        &r.addr.to_string(),
        "GET",
        "/api/projects",
        Some(&view),
        None,
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(projects.as_array().unwrap().len(), 1, "{projects}");

    // A tasks device queues a task; it can't steer where an agent runs.
    let (dk, tasks) = pair(&r, Scope::Tasks).await;
    let queue = json!({"root": root, "id": id, "patch": {"agent": "queued"}});
    let (code, t) = post(r.addr, "/api/rpc/task_update", Some(&tasks), queue).await;
    assert_eq!(code, 200, "{t}");
    let steer = json!({"root": root, "id": id, "patch": {"worktree": "/tmp/x"}});
    assert_eq!(
        post(r.addr, "/api/rpc/task_update", Some(&tasks), steer)
            .await
            .0,
        403
    );
    let run = json!({"root": root, "id": id, "patch": {"agent": "running"}});
    assert_eq!(
        post(r.addr, "/api/rpc/task_update", Some(&tasks), run)
            .await
            .0,
        403
    );
    // Starting an agent goes to the desktop's runner, never tmux.
    let (code, info) = post(
        r.addr,
        "/api/rpc/agent_start",
        Some(&tasks),
        json!({"root": root, "id": id}),
    )
    .await;
    assert_eq!(code, 200, "{info}");
    let actions = r.desktop.actions.lock().clone();
    assert!(actions.contains(&(
        root.clone(),
        String::new(),
        AgentAction::Pump { one_shot: false }
    )));
    assert!(actions.contains(&(
        root.clone(),
        id.clone(),
        AgentAction::Start {
            mode: "work".into()
        }
    )));
    // Terminal text needs the terminal scope.
    let tail = json!({"root": root, "id": id});
    assert_eq!(
        post(r.addr, "/api/rpc/agent_tail", Some(&tasks), tail)
            .await
            .0,
        403
    );

    // Desktop read commands are confined to open projects.
    let inside = json!({"path": root, "showHidden": false});
    assert_eq!(
        post(r.addr, "/api/rpc/fs_list_dir", Some(&tasks), inside)
            .await
            .0,
        200
    );
    let outside =
        json!({"path": r.dir.join("outside").canonicalize().unwrap(), "showHidden": false});
    assert_eq!(
        post(r.addr, "/api/rpc/fs_list_dir", Some(&tasks), outside)
            .await
            .0,
        403
    );
    assert_eq!(
        post(r.addr, "/api/rpc/pty_write", Some(&tasks), json!({}))
            .await
            .0,
        404
    );

    // Another site's page, or a rebinding host name, gets nowhere.
    let (code, _) = http(
        r.addr,
        "evil.example:80",
        "GET",
        "/api/projects",
        Some(&tasks),
        None,
    )
    .await;
    assert_eq!(code, 403);

    // Revoked: the session stops working at once; the other device is unaffected.
    r.remote.revoke(&dk.id()).unwrap();
    let again = json!({"root": root});
    assert_eq!(
        post(r.addr, "/api/rpc/tasks_load", Some(&tasks), again.clone())
            .await
            .0,
        401
    );
    assert_eq!(
        post(r.addr, "/api/rpc/tasks_load", Some(&view), again.clone())
            .await
            .0,
        200
    );
    // The owner's host token keeps full access.
    assert_eq!(
        post(r.addr, "/api/rpc/tasks_load", Some(TOKEN), again)
            .await
            .0,
        200
    );
}

async fn next_text(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> Value {
    loop {
        match tokio::time::timeout(Duration::from_secs(10), ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => return serde_json::from_str(&t).unwrap(),
            Ok(Some(Ok(_))) => continue,
            other => panic!("no text frame: {other:?}"),
        }
    }
}

/// Read binary frames until `needle` shows up in the accumulated output.
async fn read_until(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    needle: &str,
) {
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(Message::Binary(b)))) =
            tokio::time::timeout(Duration::from_millis(500), ws.next()).await
        {
            seen.extend_from_slice(&b);
            if String::from_utf8_lossy(&seen).contains(needle) {
                return;
            }
        }
    }
    panic!("{needle} never arrived: {}", String::from_utf8_lossy(&seen));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_is_shared_view_only_until_control_and_revoke_closes_it() {
    let r = rig().await;
    let root = r.proj.clone();
    let id = tcon_core::tasks::load(&root).tasks[0].id.clone();
    r.desktop
        .pty
        .spawn(
            Arc::new(NoSink),
            SpawnOptions {
                pane_id: "pane-1".into(),
                cwd: root.clone(),
                cols: 80,
                rows: 24,
                env: HashMap::new(),
                startup_command: Some("echo before-attach".into()),
                version: "test".into(),
            },
            Box::new(|_| true),
        )
        .unwrap();
    tcon_core::tasks::update(
        &root,
        &id,
        tcon_core::tasks::TaskPatch {
            pane_id: Some("pane-1".into()),
            ..Default::default()
        },
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;

    let q = format!("root={}&id={id}", root.replace('/', "%2F"));
    // A tasks device may not attach.
    let (_, tasks) = pair(&r, Scope::Tasks).await;
    let url = format!("ws://{}/api/term?{q}&token={tasks}", r.addr);
    assert!(tokio_tungstenite::connect_async(&url).await.is_err());

    let (dk, term) = pair(&r, Scope::Terminal).await;
    let url = format!("ws://{}/api/term?{q}&token={term}", r.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    assert_eq!(next_text(&mut ws).await["type"], "reset");
    read_until(&mut ws, "before-attach").await;
    assert_eq!(r.remote.clients().len(), 1);

    // View-only until control.
    let input = json!({"type": "input", "data": "echo remote-typed\r"}).to_string();
    ws.send(Message::Text(input.clone().into())).await.unwrap();
    assert_eq!(next_text(&mut ws).await["type"], "error");
    ws.send(Message::Text(json!({"type": "control"}).to_string().into()))
        .await
        .unwrap();
    assert_eq!(next_text(&mut ws).await["holder"], true);
    ws.send(Message::Text(input.into())).await.unwrap();
    read_until(&mut ws, "remote-typed").await;

    // Revoking the device closes its socket.
    r.remote.revoke(&dk.id()).unwrap();
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match ws.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                _ => {}
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "the socket stays open after revoke");
}
