use super::*;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use tcon_core::pty::PtyManager;
use tcon_host::desktop::{AgentAction, BoxFuture, Desktop};
use tcon_host::devices::{AuditLog, DeviceStore, HostIdentity};
use tcon_host::listen::{Bind, HostRule, Running, serve};
use tcon_host::remote::Remote;
use tcon_host::{AppState, Options};

// ───────────────────────────── units ─────────────────────────────

#[test]
fn virtual_paths_round_trip() {
    assert_eq!(
        split_remote("tcon-remote://ab12/Users/me/p"),
        Some(("ab12", "/Users/me/p"))
    );
    assert_eq!(split_remote("tcon-remote://ab12"), Some(("ab12", "/")));
    assert_eq!(split_remote("tcon-remote:///x"), None);
    assert_eq!(split_remote("/Users/me"), None);

    let mut args = json!({
        "root": "tcon-remote://h1/srv/p",
        "opts": { "paths": ["tcon-remote://h1/srv/p/a", "rel/b"] },
        "content": "tcon-remote://h1/must-stay",
        "n": 3
    });
    assert_eq!(strip_args(&mut args).unwrap().as_deref(), Some("h1"));
    assert_eq!(args["root"], "/srv/p");
    assert_eq!(args["opts"]["paths"][0], "/srv/p/a");
    assert_eq!(args["opts"]["paths"][1], "rel/b");
    assert_eq!(args["content"], "tcon-remote://h1/must-stay");

    let mut mixed = json!({ "a": "tcon-remote://h1/x", "b": "tcon-remote://h2/y" });
    assert!(strip_args(&mut mixed).is_err());
    let mut local = json!({ "path": "/x" });
    assert_eq!(strip_args(&mut local).unwrap(), None);

    let mut reply = json!([
        { "path": "/srv/p/a.rs", "name": "a.rs" },
        { "path": "src/rel.rs", "worktree": "/srv/wt", "body": "/not/a/path/key" }
    ]);
    prefix_paths(&mut reply, "h1");
    assert_eq!(reply[0]["path"], "tcon-remote://h1/srv/p/a.rs");
    assert_eq!(reply[0]["name"], "a.rs");
    assert_eq!(reply[1]["path"], "src/rel.rs");
    assert_eq!(reply[1]["worktree"], "tcon-remote://h1/srv/wt");
    assert_eq!(reply[1]["body"], "/not/a/path/key");
}

#[test]
fn host_pane_ids_are_hidden() {
    let mut v =
        json!({ "tasks": [{ "id": "T-1", "paneId": "abc", "agent": "running" }], "paneId": 3 });
    hide_host_panes(&mut v);
    assert_eq!(v["tasks"][0]["paneId"], "");
    assert_eq!(v["tasks"][0]["agent"], "running");
    assert_eq!(v["paneId"], 3, "only string ids are touched");
}

#[test]
fn addresses_are_normalized() {
    assert_eq!(
        normalize_url("100.64.0.2:7878").unwrap(),
        "http://100.64.0.2:7878"
    );
    assert_eq!(
        normalize_url(" http://box:7878/ ").unwrap(),
        "http://box:7878"
    );
    assert_eq!(
        normalize_url("https://box.ts.net/x").unwrap(),
        "https://box.ts.net"
    );
    assert!(normalize_url("").is_err());
    assert!(normalize_url("http://user@box:1").is_err());
    assert!(normalize_url("box with space").is_err());
}

#[test]
fn sse_parser_handles_split_chunks_and_keepalives() {
    let mut p = SseParser::default();
    assert!(p.feed(b": keep-alive\n\n").is_empty());
    assert!(p.feed(b"event: board-changed\ndata: {\"ro").is_empty());
    let got = p.feed(b"ot\":\"/w/a\"}\n\nevent: agent\r\ndata: 1\r\n\r\n");
    assert_eq!(
        got,
        vec![
            (
                "board-changed".to_string(),
                "{\"root\":\"/w/a\"}".to_string()
            ),
            ("agent".to_string(), "1".to_string()),
        ]
    );
}

#[test]
fn host_events_become_local_fs_changes() {
    let ev = local_events("h1", "board-changed", &json!({ "root": "/w/a" }));
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].0, "fs-changed");
    assert_eq!(ev[0].1["root"], "tcon-remote://h1/w/a");
    assert_eq!(ev[0].1["paths"][0], "tcon-remote://h1/w/a/.tcon");
    assert_eq!(
        local_events("h1", "agent", &json!({ "root": "/w/a", "id": "T-1" })).len(),
        1
    );
    assert!(local_events("h1", "other", &json!({ "root": "/w/a" })).is_empty());
    assert!(local_events("h1", "agent", &Value::Null).is_empty());
}

#[test]
fn host_store_is_private_and_drops_stale_pairings() {
    let dir = std::env::temp_dir().join(format!("tcon-hosts-{}", uuid::Uuid::new_v4()));
    let path = dir.join("hosts.json");
    let store = HostStore::load(path.clone());
    let rec = |id: &str, pending| HostRecord {
        id: id.into(),
        name: "box".into(),
        url: "http://box:7878".into(),
        host_public: "k".into(),
        device_secret: "s".into(),
        counter: 7,
        scope: None,
        pending,
        enabled: true,
    };
    store.put(rec("a", false)).unwrap();
    store.put(rec("b", true)).unwrap();
    store.update("a", |r| r.counter = 9).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let again = HostStore::load(path);
    let list = again.list();
    assert_eq!(list.len(), 1, "a pairing still waiting at quit is dropped");
    assert_eq!(list[0].counter, 9);
    let _ = fs::remove_dir_all(dir);
}

/// Every command in `generate_handler!` is either served by the host, a no-op for a remote
/// folder, or listed here as staying on this machine. A new command fails this test until it is
/// classified.
const LOCAL_COMMANDS: &[&str] = &[
    "app_set_icon",
    "app_set_unsaved",
    "tool_reply",
    "integration_cli_status",
    "integration_install_cli",
    "integration_install_mcp",
    "app_icon_preview",
    "clipboard_file_paths",
    "fs_resolve_paths",
    "board_sync_set",
    "board_sync_status",
    "board_sync_now",
    "board_sync_start",
    "board_sync_handoff",
    "board_sync_connect",
    "board_sync_disconnect",
    "workspace_sync",
    "sync_clone_project",
    "sync_export",
    "sync_import",
    "claude_pane_sessions",
    "claude_forget_panes",
    "claude_copy_session",
    "claude_session_exists",
    "claude_session_limit_state",
    "agent_schedule",
    "agent_machine",
    "agent_take_over",
    "agent_schedule_streams",
    "agent_plan_meta",
    "agent_insert_queue",
    "agent_window",
    "agent_window_steps",
    "agent_window_park",
    "task_worktree_add",
    "task_worktree_remove",
    "task_worktree_clean",
    "task_worktree_remove_leftover",
    "task_sync_base",
    "task_pr_state",
    "task_ci_warning",
    "task_worktree_merge",
    "task_worktree_pr",
    "task_integrate_prepare",
    "task_integrate_land",
    "task_integrate_pr_state",
    "pty_spawn",
    "pty_write",
    "pty_resize",
    "pty_kill",
    "pty_foreground",
    "recent_list",
    "recent_pin",
    "recent_remove",
    "profiles_list",
    "profile_save",
    "profile_delete",
    "setting_get",
    "setting_set",
    "home_dir",
    "git_op",
    "claude_auth_status",
    "claude_auth_logout",
    "account_prepare_dir",
    "account_check_links",
    "account_repair_links",
    "account_orphans",
    "account_remove_orphan",
    "security_audit",
    "security_fix_permissions",
    "security_keychain_acl",
    "themes_scan",
    "theme_load",
    "icon_theme_load",
    "theme_asset",
    "config_init",
    "config_read",
    "config_write",
    "fs_create_project_dir",
    "fs_move",
    "fs_copy",
    "fs_import",
    "fs_undo_move",
    "fs_drag_out",
    "fs_create",
    "fs_rename",
    "fs_trash",
    "net_check",
    "plan_save",
    "plan_delete",
    "skill_status",
    "graphify_status",
    "graphify_set",
    "graphify_build",
    "graphify_install",
    "skill_sync",
    "skill_install_repo",
    "tasks_dashboard",
    "background_apply",
    "background_status",
    "background_check_shortcut",
    "quick_toggle",
    "tray_refresh",
    "quick_projects",
    "quick_hide",
    "quick_open",
    "quick_start_drag",
    "quick_reset_position",
    "browser_info",
    "browser_create",
    "browser_set_bounds",
    "browser_navigate",
    "browser_action",
    "browser_url",
    "browser_close",
    "browser_clear_data",
    "chrome_status",
    "chrome_launch",
    "chrome_tabs",
    "chrome_open",
    "chrome_activate",
    "chrome_close",
    "chrome_link_native_hosts",
    "browser_import_sources",
    "browser_import",
    "remote_apply",
    "remote_status",
    "remote_set_projects",
    "remote_token",
    "remote_pair_start",
    "remote_pair_cancel",
    "remote_pair_confirm",
    "remote_pair_reject",
    "remote_revoke",
    "remote_forget",
    "remote_disconnect_all",
    "keepawake_set",
    "remote_call",
    "remote_hosts",
    "remote_host_pair",
    "remote_host_connect",
    "remote_host_disconnect",
    "remote_host_forget",
    "remote_host_projects",
    "integration_socket_status",
    "integration_restart_socket",
    "queue_account_bring",
    "queue_account_publish",
    "tasks_reconcile",
];

fn registered() -> Vec<String> {
    let lib = include_str!("../../lib.rs");
    let start = lib.find("generate_handler![").expect("generate_handler!");
    let body = &lib[start + "generate_handler![".len()..];
    let body = &body[..body.find(']').unwrap()];
    body.lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .flat_map(|l| l.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.rsplit("::").next().unwrap().to_string())
        .collect()
}

#[test]
fn every_command_is_routed() {
    let reg = registered();
    assert!(reg.len() > 100, "parsed {} commands", reg.len());
    for c in &reg {
        let listed = LOCAL_COMMANDS.contains(&c.as_str());
        match route(c) {
            Route::Local => assert!(
                listed,
                "{c}: say whether it runs on the host or stays local"
            ),
            r => assert!(!listed, "{c} is listed as local but routes {r:?}"),
        }
    }
    for c in LOCAL_COMMANDS {
        assert!(reg.iter().any(|r| r == c), "stale LOCAL_COMMANDS entry {c}");
    }
    // Credentials, settings, terminals and the host's own controls never go to a host.
    for c in [
        "setting_set",
        "claude_auth_status",
        "pty_spawn",
        "git_op",
        "remote_pair_confirm",
    ] {
        assert_eq!(route(c), Route::Local, "{c}");
    }
    for c in [
        "tasks_load",
        "task_update",
        "agent_start",
        "queue_pump",
        "fs_read_text",
        "fs_read_bytes",
        "fs_write_text",
        "git_status",
    ] {
        assert_eq!(route(c), Route::Host, "{c}");
    }
}

// ───────────────────────────── against a real host ─────────────────────────────

/// The desktop side of host mode, serving the real allowlisted commands (`crate::remote`).
struct TestDesktop {
    roots: Vec<String>,
    pty: PtyManager,
    actions: Mutex<Vec<(String, String, AgentAction)>>,
}

impl Desktop for TestDesktop {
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
        crate::remote::remote_scope(cmd)
    }
    fn call(&self, cmd: &str, args: Value) -> BoxFuture<Result<Value, String>> {
        let cmd = cmd.to_string();
        Box::pin(async move { crate::remote::dispatch(&cmd, args).await })
    }
}

struct Rig {
    dir: PathBuf,
    proj: String,
    desktop: Arc<TestDesktop>,
    remote: Arc<Remote>,
    running: Option<Running>,
    addr: SocketAddr,
    events: Arc<Mutex<Vec<(String, Value)>>>,
    hub: ClientHub,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.hub.shutdown();
        if let Some(r) = self.running.take() {
            r.stop();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn rig() -> Rig {
    let dir = std::env::temp_dir().join(format!("tcon-client-test-{}", uuid::Uuid::new_v4()));
    let proj = dir.join("demo");
    fs::create_dir_all(proj.join(".tcon")).unwrap();
    fs::write(proj.join("hello.txt"), "hi from the host").unwrap();
    let proj = proj.canonicalize().unwrap().to_string_lossy().into_owned();
    tcon_core::tasks::init(&proj).unwrap();
    tcon_core::tasks::create(&proj, "Remote card", "", "todo").unwrap();
    let desktop = Arc::new(TestDesktop {
        roots: vec![proj.clone()],
        pty: PtyManager::default(),
        actions: Default::default(),
    });
    let remote = Remote::new(
        HostIdentity::generate(),
        DeviceStore::in_memory(),
        AuditLog::new(dir.join("audit.log")),
        None,
    );
    let st = AppState::new(Options {
        work: dir.clone(),
        token: "0123456789abcdef0123456789abcdef".into(),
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
    let events: Arc<Mutex<Vec<(String, Value)>>> = Default::default();
    let sink = events.clone();
    let emit: Emit = Arc::new(move |ev, payload| sink.lock().push((ev.to_string(), payload)));
    let hub = ClientHub::new(HostStore::load(dir.join("client").join("hosts.json")), emit);
    Rig {
        dir,
        proj,
        desktop,
        remote,
        addr: running.addr,
        running: Some(running),
        events,
        hub,
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn state_of(hub: &ClientHub, id: &str) -> LinkState {
    hub.hosts()
        .into_iter()
        .find(|h| h.id == id)
        .map(|h| h.status.state)
        .unwrap_or(LinkState::Offline)
}

/// Pair with the rig's host and approve with `scope`. Returns the host id.
async fn pair(r: &Rig, scope: Scope) -> String {
    let link = r.remote.start_pairing().unwrap().to_link();
    let started = r
        .hub
        .pair(&r.addr.to_string(), &link, "Laptop")
        .await
        .unwrap();
    assert_eq!(started.host_fingerprint, r.remote.fingerprint());
    assert_eq!(state_of(&r.hub, &started.host_id), LinkState::Pairing);
    let pending = r.remote.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].fingerprint, started.device_fingerprint);
    let code = (scope == Scope::Terminal).then_some(pending[0].terminal_code.as_str());
    r.remote
        .confirm(&pending[0].id, scope, code, None, false)
        .unwrap();
    let id = started.host_id.clone();
    until("approval", || state_of(&r.hub, &id) == LinkState::Online).await;
    id
}

fn run<F: std::future::Future>(f: F) -> F::Output {
    tauri::async_runtime::block_on(f)
}

#[test]
fn works_on_a_project_of_another_tcon() {
    run(async {
        let r = rig().await;
        let id = pair(&r, Scope::Terminal).await;
        let vroot = remote_path(&id, &r.proj);

        // The project list and the board, with virtual paths both ways.
        let projects = r.hub.projects(&id).await.unwrap();
        assert_eq!(projects[0]["root"], vroot.as_str());
        let board = r
            .hub
            .call("tasks_load", json!({ "root": vroot }))
            .await
            .unwrap();
        let task = &board["tasks"][0];
        assert_eq!(task["title"], "Remote card");
        let tid = task["id"].as_str().unwrap().to_string();

        // Files: list, read, save.
        let list = r
            .hub
            .call("fs_list_dir", json!({ "path": vroot, "showHidden": false }))
            .await
            .unwrap();
        let hello = list
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "hello.txt")
            .expect("hello.txt listed");
        let vfile = format!("{vroot}/hello.txt");
        assert_eq!(hello["path"], vfile.as_str());
        let read = r
            .hub
            .call("fs_read_text", json!({ "path": vfile }))
            .await
            .unwrap();
        assert!(read.to_string().contains("hi from the host"), "{read}");
        r.hub
            .call(
                "fs_write_text",
                json!({ "path": vfile, "content": "edited remotely" }),
            )
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(format!("{}/hello.txt", r.proj)).unwrap(),
            "edited remotely"
        );

        // A board change on the host arrives as a local fs-changed for the virtual root.
        r.events.lock().clear();
        r.hub
            .call(
                "task_update",
                json!({ "root": vroot, "id": tid, "patch": { "title": "Renamed" } }),
            )
            .await
            .unwrap();
        let ev = r.events.clone();
        let want = vroot.clone();
        until("board-changed event", || {
            ev.lock()
                .iter()
                .any(|(n, p)| n == "fs-changed" && p["root"] == want.as_str())
        })
        .await;

        // Agents start with the host's runner (here: handed to its desktop).
        r.hub
            .call("agent_start", json!({ "root": vroot, "id": tid }))
            .await
            .unwrap();
        assert_eq!(r.desktop.actions.lock().len(), 1);

        // Local-only commands and folders outside the host's open projects are refused.
        let err = r
            .hub
            .call("pty_spawn", json!({ "cwd": vroot }))
            .await
            .unwrap_err();
        assert!(err.contains("isn't available"), "{err}");
        let outside = remote_path(&id, &r.dir.to_string_lossy());
        let err = r
            .hub
            .call(
                "fs_list_dir",
                json!({ "path": outside, "showHidden": false }),
            )
            .await
            .unwrap_err();
        assert!(err.contains("not inside a project"), "{err}");
        // Watching is a no-op; plans have nothing to show yet.
        assert_eq!(
            r.hub
                .call("fs_watch", json!({ "path": vroot }))
                .await
                .unwrap(),
            Value::Null
        );
        assert_eq!(
            r.hub
                .call("plans_load", json!({ "root": vroot }))
                .await
                .unwrap(),
            json!([])
        );

        // Revoked on the host: the link stops for good instead of retrying.
        let device = r.remote.devices()[0].id.clone();
        r.remote.revoke(&device).unwrap();
        let err = r
            .hub
            .call("tasks_load", json!({ "root": vroot }))
            .await
            .unwrap_err();
        assert!(!err.is_empty());
        until("denied", || state_of(&r.hub, &id) == LinkState::Denied).await;

        r.hub.forget(&id).unwrap();
        assert!(r.hub.hosts().is_empty());
        let err = r
            .hub
            .call("tasks_load", json!({ "root": vroot }))
            .await
            .unwrap_err();
        assert!(err.contains("isn't paired"), "{err}");
    });
}

#[test]
fn a_view_device_cannot_save_files() {
    run(async {
        let r = rig().await;
        let id = pair(&r, Scope::View).await;
        let vfile = remote_path(&id, &format!("{}/hello.txt", r.proj));
        assert!(
            r.hub
                .call("fs_read_text", json!({ "path": vfile }))
                .await
                .is_ok()
        );
        let err = r
            .hub
            .call("fs_write_text", json!({ "path": vfile, "content": "x" }))
            .await
            .unwrap_err();
        assert!(err.contains("doesn't allow"), "{err}");
        assert_eq!(
            fs::read_to_string(format!("{}/hello.txt", r.proj)).unwrap(),
            "hi from the host"
        );
    });
}

#[test]
fn bad_links_and_unreachable_hosts_give_clear_errors() {
    run(async {
        let r = rig().await;
        let err = r
            .hub
            .pair(&r.addr.to_string(), "hello", "x")
            .await
            .unwrap_err();
        assert!(err.contains("pairing link"), "{err}");
        let link = r.remote.start_pairing().unwrap().to_link();
        // Nothing listens on port 9 of loopback.
        let err = r.hub.pair("127.0.0.1:9", &link, "x").await.unwrap_err();
        assert!(err.contains("reach"), "{err}");
        assert!(r.hub.hosts().is_empty());
    });
}

#[test]
fn reconnects_after_the_host_restarts() {
    run(async {
        let mut r = rig().await;
        let id = pair(&r, Scope::View).await;
        let addr = r.addr;
        r.running.take().unwrap().stop();
        until("reconnecting", || {
            state_of(&r.hub, &id) == LinkState::Reconnecting
        })
        .await;
        // Same pairing state on a new listener at the same address (sessions are kept in Remote).
        let st = AppState::new(Options {
            work: r.dir.clone(),
            token: "0123456789abcdef0123456789abcdef".into(),
            home: r.dir.join("home"),
            desktop: Some(r.desktop.clone()),
            remote: Some(r.remote.clone()),
            host_rule: Some(HostRule {
                bind: Bind::Loopback,
                ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            }),
            ..Default::default()
        })
        .unwrap();
        r.running = Some(serve(st, addr, None).await.unwrap());
        for _ in 0..400 {
            if state_of(&r.hub, &id) == LinkState::Online {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(state_of(&r.hub, &id), LinkState::Online);
    });
}
