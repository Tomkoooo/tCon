use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;

fn temp_project() -> PathBuf {
    let d = std::env::temp_dir().join(format!("tcon-tools-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn call(root: &Path, tool: &str, mut args: Value) -> Result<Value, ToolError> {
    args["root"] = json!(root.to_string_lossy());
    execute_file(tool, &args, "test")
}

#[test]
fn registry_is_consistent() {
    let tools = registry();
    let mut names: Vec<&str> = tools.iter().map(|t| t.name).collect();
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n, "duplicate tool names");
    for t in &tools {
        assert_eq!(t.schema["type"], "object", "{}", t.name);
        assert_eq!(t.schema["additionalProperties"], false, "{}", t.name);
        assert!(t.schema["properties"]["root"].is_object(), "{}", t.name);
        for r in t.schema["required"].as_array().unwrap() {
            assert!(
                t.schema["properties"][r.as_str().unwrap()].is_object(),
                "{}: {r}",
                t.name
            );
        }
        assert!(!t.description.is_empty());
    }
    for n in [
        "tasks_list",
        "queue_add",
        "plan_create",
        "agent_start",
        "board_settings_set",
        "worktrees_clean",
    ] {
        assert!(find(n).is_some(), "{n}");
    }
}

#[test]
fn schema_rejects_bad_arguments() {
    let bad = |tool: &str, a: Value| check_call(tool, &a).unwrap_err();
    assert!(matches!(bad("nope", json!({})), ToolError::Unknown(_)));
    assert!(matches!(bad("tasks_get", json!({})), ToolError::Invalid(_)));
    assert!(matches!(
        bad("tasks_get", json!({"id": 3})),
        ToolError::Invalid(_)
    ));
    assert!(matches!(
        bad("tasks_get", json!({"id": "T-1", "shell": "rm"})),
        ToolError::Invalid(_)
    ));
    assert!(matches!(
        bad("tasks_update", json!({"id": "T-1", "status": "weird"})),
        ToolError::Invalid(_)
    ));
    assert!(matches!(
        bad("queue_add", json!({"ids": [1]})),
        ToolError::Invalid(_)
    ));
    assert!(check_call("tasks_get", &json!({"id": "T-1"})).is_ok());
}

#[test]
fn destructive_tools_need_confirm() {
    let root = temp_project();
    call(&root, "tasks_create", json!({"title": "one"})).unwrap();
    let no = call(&root, "tasks_delete", json!({"id": "T-1", "confirm": ""})).unwrap_err();
    assert!(matches!(no, ToolError::Invalid(_)));
    let wrong = call(
        &root,
        "tasks_delete",
        json!({"id": "T-1", "confirm": "T-2"}),
    )
    .unwrap_err();
    assert!(matches!(wrong, ToolError::Invalid(_)));
    assert_eq!(
        call(&root, "tasks_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    call(
        &root,
        "tasks_delete",
        json!({"id": "T-1", "confirm": "T-1"}),
    )
    .unwrap();
    assert!(
        call(&root, "tasks_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        call(&root, "worktrees_clean", json!({"confirm": "yes"})).unwrap_err(),
        ToolError::Invalid(_)
    ));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn file_tools_work_on_a_temp_board() {
    let root = temp_project();
    let t = call(
        &root,
        "tasks_create",
        json!({"title": "First", "status": "todo", "priority": "high", "labels": ["a"]}),
    )
    .unwrap();
    assert_eq!(t["id"], "T-1");
    assert_eq!(t["priority"], "high");
    call(&root, "tasks_create", json!({"title": "Second"})).unwrap();
    call(
        &root,
        "tasks_comment",
        json!({"id": "T-1", "text": "hello"}),
    )
    .unwrap();
    call(
        &root,
        "tasks_update",
        json!({"id": "T-2", "status": "todo", "depends": ["T-1"]}),
    )
    .unwrap();
    call(
        &root,
        "tasks_move",
        json!({"id": "T-1", "column": "review"}),
    )
    .unwrap();
    let got = call(&root, "tasks_get", json!({"id": "T-1"})).unwrap();
    assert_eq!(got["status"], "review");
    assert!(got["sections"].as_str().unwrap().contains("hello"));
    let todo = call(&root, "tasks_list", json!({"status": "todo"})).unwrap();
    assert_eq!(todo.as_array().unwrap().len(), 1);
    assert_eq!(todo[0]["depends"], json!(["T-1"]));
    let q = call(&root, "queue_get", json!({})).unwrap();
    assert_eq!(q["queue"], json!([]));
    let s = call(
        &root,
        "board_settings_set",
        json!({"settings": {"maxAgents": 3, "runMode": "batch"}}),
    )
    .unwrap();
    assert_eq!(s["maxAgents"], 3);
    assert_eq!(
        call(&root, "board_settings_get", json!({})).unwrap()["runMode"],
        "batch"
    );
    assert!(matches!(
        call(
            &root,
            "board_settings_set",
            json!({"settings": {"nope": 1}})
        )
        .unwrap_err(),
        ToolError::Invalid(_)
    ));
    assert!(
        call(&root, "plan_get", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        call(&root, "agent_status", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        call(&root, "tasks_get", json!({"id": "T-9"})).unwrap_err(),
        ToolError::Failed(_)
    ));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn live_tools_need_the_app() {
    let root = temp_project();
    let e = call(&root, "queue_add", json!({"ids": ["T-1"]})).unwrap_err();
    assert!(matches!(e, ToolError::NeedsApp(_)));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn plan_get_lists_plans_sorted() {
    let root = temp_project();
    let dir = root.join(".tcon/plans");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.json"), r#"{"status":"approved"}"#).unwrap();
    std::fs::write(dir.join("a.json"), r#"{"status":"draft"}"#).unwrap();
    let l = call(&root, "plan_get", json!({})).unwrap();
    assert_eq!(l[0]["id"], "a");
    assert_eq!(l[1]["status"], "approved");
    assert_eq!(
        call(&root, "plan_get", json!({"id": "b"})).unwrap()["status"],
        "approved"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn audit_line_has_no_free_text() {
    let dir = temp_project();
    let log = dir.join("log");
    let args = json!({"root": "/p\nforged", "id": "T-1", "text": "secret comment"});
    audit::write_line(&log, "cli", "tasks_comment", &args, None);
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("tasks_comment") && text.contains("T-1") && text.ends_with("ok\n"));
    assert!(!text.contains("secret"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn mcp_lists_and_calls_tools() {
    let cwd = std::env::temp_dir();
    let seen = std::cell::RefCell::new(String::new());
    let call = |n: &str, a: &Value| -> Result<Value, ToolError> {
        *seen.borrow_mut() = format!("{n} {}", a["root"]);
        if n == "tasks_get" {
            Err(ToolError::Failed("boom".into()))
        } else {
            Ok(json!({"ok": 1}))
        }
    };
    let init = mcp::handle(
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        &cwd,
        &call,
    )
    .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "tcon");
    assert!(
        mcp::handle(
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            &cwd,
            &call
        )
        .is_none()
    );
    let list = mcp::handle(
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        &cwd,
        &call,
    )
    .unwrap();
    assert_eq!(
        list["result"]["tools"].as_array().unwrap().len(),
        registry().len()
    );
    let ok = mcp::handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"queue_get","arguments":{"root":"/x"}}}), &cwd, &call).unwrap();
    assert!(ok["result"]["isError"].is_null());
    assert_eq!(*seen.borrow(), "queue_get \"/x\"");
    let bad = mcp::handle(&json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tasks_get","arguments":{}}}), &cwd, &call).unwrap();
    assert_eq!(bad["result"]["isError"], true);
    let unk = mcp::handle(
        &json!({"jsonrpc":"2.0","id":5,"method":"nope"}),
        &cwd,
        &call,
    )
    .unwrap();
    assert_eq!(unk["error"]["code"], -32601);
}

#[test]
fn cli_recognises_its_commands() {
    let a = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    assert!(cli::is_cli(&a("tasks list")));
    assert!(cli::is_cli(&a("graphify on")));
    assert!(cli::is_cli(&a("--version")));
    assert!(!cli::is_cli(&[]));
    // Mistyped commands stay in the CLI: they must not start a second app.
    assert!(cli::is_cli(&a("reviews --help")));
    assert!(cli::is_cli(&a("task-list")));
    for launch in ["--autostart", "--hidden", "-psn_0_123"] {
        assert!(!cli::is_cli(&a(launch)), "{launch}");
    }
    assert!(cli::is_bare_command(&[], "tcon", true));
    assert!(cli::is_bare_command(&[], "/home/x/.local/bin/tcon", true));
    assert!(!cli::is_bare_command(&[], "tcon", false));
    assert!(!cli::is_bare_command(&[], "target/debug/tcon", true));
    assert!(!cli::is_bare_command(&a("--hidden"), "tcon", true));
}

/// `review` and `ship` are real commands: they must not be rejected as unknown (T-134).
#[test]
fn cli_knows_review_and_ship() {
    let cwd = std::env::temp_dir();
    for cmd in ["review --help", "ship --help"] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args: Vec<String> = cmd.split(' ').map(Into::into).collect();
        assert_eq!(cli::run(&args, &cwd, &mut out, &mut err), 0, "{cmd}");
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("tcon review start|stop")
        );
    }
}

/// A job's command keeps its own options also behind `--root` (T-134).
#[cfg(unix)]
#[test]
fn cli_job_accepts_leading_options() {
    let cwd = std::env::temp_dir();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args: Vec<String> = ["--root", "/nowhere", "job", "--bogus"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let code = cli::run(&args, &cwd, &mut out, &mut err);
    let err = String::from_utf8(err).unwrap();
    assert!(code != 0 && !err.contains("unknown command"), "{err}");
    assert!(!err.contains("needs a value"), "{err}");
}

#[test]
fn cli_rejects_an_unknown_command_even_with_help() {
    let cwd = std::env::temp_dir();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["reviews".to_string(), "--help".to_string()];
    assert_eq!(cli::run(&args, &cwd, &mut out, &mut err), 2);
    let err = String::from_utf8(err).unwrap();
    assert!(err.contains("unknown command: tcon reviews") && err.contains("tcon tasks list"));
    for version in ["--version", "-V"] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(cli::run(&[version.into()], &cwd, &mut out, &mut err), 0);
        assert!(String::from_utf8(out).unwrap().starts_with("tcon "));
    }
}

#[test]
fn cli_runs_help_and_tools() {
    let cwd = std::env::temp_dir();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(cli::run(&["tools".into()], &cwd, &mut out, &mut err), 0);
    assert!(String::from_utf8(out).unwrap().contains("queue_add"));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        cli::run(&["tasks".into(), "bogus".into()], &cwd, &mut out, &mut err),
        2
    );
    assert!(String::from_utf8(err).unwrap().contains("unknown command"));
}

#[test]
fn doctor_reports_checks_and_fixes() {
    let none = temp_project();
    let checks = doctor::run_checks(&none);
    let names: Vec<_> = checks.iter().map(|c| c.name).collect();
    assert_eq!(names, ["project", "skill", "router", "cli", "mcp", "app"]);
    // A folder without .tcon/ or .git is a failure with a fix.
    assert!(checks[0].level == doctor::Level::Fail && !checks[0].fix.is_empty());
    assert_eq!(doctor::exit_code(&checks), 1);
    let j = doctor::to_json(&checks);
    assert_eq!(j["status"], "fail");
    assert_eq!(j["checks"].as_array().unwrap().len(), 6);
    assert!(doctor::to_text(&checks).contains("fix:"));
    assert_eq!(
        doctor::skill_version("---\nname: x\nmetadata:\n  version: \"1.2.3\"\n---\n").as_deref(),
        Some("1.2.3")
    );
}

#[cfg(unix)]
mod socket {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    fn run_dir() -> PathBuf {
        // Unix socket paths are short (104 bytes on macOS): keep the name small.
        PathBuf::from("/tmp").join(format!(
            "tc{}",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ))
    }

    #[test]
    fn the_app_takes_over_a_host_and_nobody_removes_anothers_socket() {
        let dir = run_dir();
        let by = |name: &'static str| -> ipc::Handler { Arc::new(move |_, _| Ok(json!(name))) };
        let ask = || match ipc::call(&dir, "queue_get", &json!({"root": "/x"})) {
            Ok(v) => v.as_str().unwrap_or("").to_string(),
            Err(_) => String::new(),
        };
        let host = ipc::serve_as(&dir, ipc::Owner::Host, by("host")).unwrap();
        assert_eq!(ask(), "host");
        let app = ipc::serve(&dir, by("app")).unwrap();
        assert_eq!(ask(), "app");
        assert_eq!(host.check(), ipc::State::OtherOwner);
        // A second app instance leaves the first one's socket alone.
        let app2 = ipc::serve(&dir, by("app2")).unwrap();
        assert_eq!(app2.state(), ipc::State::OtherOwner);
        assert_eq!(ask(), "app");
        drop(app2);
        drop(app);
        assert_eq!(host.check(), ipc::State::Listening);
        assert_eq!(ask(), "host");
        drop(host);
        assert!(!dir.join("owner").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn socket_checks_the_token_and_the_allowlist() {
        let dir = run_dir();
        let handler: ipc::Handler = Arc::new(|tool, args| Ok(json!({"tool": tool, "args": args})));
        let server = ipc::serve(&dir, handler).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("token")), 0o600);
        assert_eq!(mode(&dir.join("tcon.sock")), 0o600);

        let good = ipc::call(&dir, "queue_get", &json!({"root": "/x"}));
        assert!(matches!(&good, Ok(v) if v["tool"] == "queue_get"));

        // Unknown tools and bad arguments never reach the handler.
        assert!(matches!(
            ipc::call(&dir, "rm_rf", &json!({})),
            Err(ipc::CallError::Tool(ToolError::Unknown(_)))
        ));
        assert!(matches!(
            ipc::call(
                &dir,
                "tasks_delete",
                &json!({"root": "/x", "id": "T-1", "confirm": ""})
            ),
            Err(ipc::CallError::Tool(ToolError::Invalid(_)))
        ));

        // A wrong token is refused.
        use std::io::{BufRead, BufReader, Write};
        let mut c = std::os::unix::net::UnixStream::connect(dir.join("tcon.sock")).unwrap();
        c.write_all(b"{\"token\":\"nope\",\"tool\":\"queue_get\",\"args\":{\"root\":\"/x\"}}\n")
            .unwrap();
        let mut line = String::new();
        BufReader::new(&c).read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["kind"], "unauthorized");

        drop(server);
        assert!(!dir.join("tcon.sock").exists() && !dir.join("token").exists());
        assert!(matches!(
            ipc::call(&dir, "queue_get", &json!({"root": "/x"})),
            Err(ipc::CallError::Unavailable)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn echo() -> ipc::Handler {
        Arc::new(|tool, args| Ok(json!({"tool": tool, "args": args})))
    }

    fn serve(dir: &Path) -> ipc::Server {
        ipc::serve_every(dir, echo(), Duration::from_millis(20)).unwrap()
    }

    fn reachable(dir: &Path) -> bool {
        ipc::call(dir, "queue_get", &json!({"root": "/x"})).is_ok()
    }

    fn eventually(what: &str, ok: impl Fn() -> bool) {
        for _ in 0..250 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{what}");
    }

    #[test]
    fn a_second_server_leaves_a_live_socket_alone_and_takes_over_later() {
        let dir = run_dir();
        let first = serve(&dir);
        let token = std::fs::read_to_string(dir.join("token")).unwrap();
        let second = serve(&dir);
        assert_eq!(second.state(), ipc::State::OtherOwner);
        assert_eq!(second.restart(), ipc::State::OtherOwner);
        assert_eq!(std::fs::read_to_string(dir.join("token")).unwrap(), token);
        assert_eq!(first.state(), ipc::State::Listening);
        assert!(reachable(&dir));
        drop(first);
        eventually("the second takes over", || {
            second.state() == ipc::State::Listening && reachable(&dir)
        });
        drop(second);
        assert!(!dir.join("tcon.sock").exists() && !dir.join("token").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dead_or_missing_socket_is_repaired() {
        let dir = run_dir();
        let server = serve(&dir);
        let sock = dir.join("tcon.sock");

        std::fs::remove_file(&sock).unwrap();
        eventually("deleted socket", || reachable(&dir));

        // What a second app used to leave behind: a socket file nobody listens on.
        std::fs::remove_file(&sock).unwrap();
        drop(std::os::unix::net::UnixListener::bind(&sock).unwrap());
        eventually("stale socket", || reachable(&dir));

        std::fs::remove_file(dir.join("token")).unwrap();
        eventually("deleted token", || reachable(&dir));

        let before = std::fs::read_to_string(dir.join("token")).unwrap();
        assert_eq!(server.restart(), ipc::State::Listening);
        assert_ne!(std::fs::read_to_string(dir.join("token")).unwrap(), before);
        assert!(reachable(&dir));
        drop(server);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dropping_a_server_keeps_files_that_are_no_longer_its_own() {
        let dir = run_dir();
        // A long interval: the server must not repair before it is dropped.
        let server = ipc::serve_every(&dir, echo(), Duration::from_secs(60)).unwrap();
        std::fs::remove_file(dir.join("tcon.sock")).unwrap();
        let _other = std::os::unix::net::UnixListener::bind(dir.join("tcon.sock")).unwrap();
        std::fs::write(dir.join("token"), "theirs").unwrap();
        drop(server);
        assert!(dir.join("tcon.sock").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("token")).unwrap(),
            "theirs"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn host_tools_need_no_root_and_refuse_unsafe_remotes() {
    for n in [
        "projects_list",
        "project_register",
        "project_unregister",
        "checkouts_list",
        "checkouts_dispose",
        "code_status",
    ] {
        assert!(find(n).is_some(), "{n}");
        assert!(is_host_tool(n), "{n}");
    }
    // Refused before anything is written.
    for bad in ["https://u:tok@github.com/o/r", "file:///etc", "/srv/x.git"] {
        let e = file::run("project_register", &json!({ "remote": bad })).unwrap_err();
        assert!(matches!(e, ToolError::Invalid(_)), "{bad}: {e:?}");
    }
}

/// `tcon job -- cmd…` hands the command line over untouched: its options are not the CLI's.
#[test]
fn cli_leaves_job_options_to_the_job_command() {
    let cwd = std::env::temp_dir();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    // Unparsed by the CLI ("--frozen needs a value" before), and no command: a job usage error.
    let args = ["job", "--frozen"].map(String::from);
    assert_eq!(cli::run(&args, &cwd, &mut out, &mut err), 2);
    let err = String::from_utf8(err).unwrap();
    assert!(err.starts_with("tcon job"), "{err}");
}

/// `tcon review status` answers from the files, with the stage of each card (T-135).
#[test]
fn review_status_names_what_the_final_review_waits_for() {
    let root = temp_project();
    let add = |status: &str, agent: &str| {
        let t = crate::tasks::create(&root.to_string_lossy(), "x", "", status).unwrap();
        let patch = crate::tasks::TaskPatch {
            agent: Some(agent.into()),
            branch: Some(format!("tcon/{}", t.id)),
            ..Default::default()
        };
        crate::tasks::update(&root.to_string_lossy(), &t.id, patch).unwrap();
        t.id
    };
    // An empty board has nothing to say.
    let empty = call(&root, "review_status", json!({})).unwrap();
    assert_eq!(empty, json!({"summary": "", "cards": []}));

    let done = add("review", "done");
    let busy = add("in-progress", "running");
    let stuck = add("in-progress", "blocked");
    call(
        &root,
        "board_settings_set",
        json!({"settings": {"reviewMode": "auto"}}),
    )
    .unwrap();
    let res = call(&root, "review_status", json!({})).unwrap();
    let wait = format!("Final review starts when {busy} finishes");
    assert_eq!(
        res["summary"],
        format!("{wait}. Left out: {stuck} (blocked)")
    );
    assert_eq!(res["cards"].as_array().unwrap().len(), 1);
    assert_eq!(res["cards"][0]["id"], done);
    assert_eq!(res["cards"][0]["stage"], wait);

    for cmd in [vec!["review"], vec!["review", "status"]] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut args: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
        args.extend(["--root".into(), root.to_string_lossy().into_owned()]);
        assert_eq!(cli::run(&args, &root, &mut out, &mut err), 0, "{cmd:?}");
        assert!(String::from_utf8(out).unwrap().contains(&wait), "{cmd:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_card_role_is_set_read_and_cleared() {
    let root = temp_project();
    let t = call(
        &root,
        "tasks_create",
        json!({"title": "one", "role": "security"}),
    )
    .unwrap();
    assert_eq!(t["role"], "security");
    let id = t["id"].as_str().unwrap().to_string();
    let t = call(&root, "tasks_update", json!({"id": id, "role": "docs"})).unwrap();
    assert_eq!(t["role"], "docs");
    assert_eq!(
        call(&root, "tasks_list", json!({})).unwrap()[0]["role"],
        "docs"
    );
    let t = call(&root, "tasks_update", json!({"id": id, "role": ""})).unwrap();
    assert_eq!(t["role"], "");
    assert!(check_call("tasks_update", &json!({"id": "T-1", "role": "nope"})).is_err());
    // The CLI flag reaches the same key, on create and update, and refuses unknown roles.
    let run = |args: &[&str]| {
        let mut args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        args.extend(["--root".into(), root.to_string_lossy().into_owned()]);
        cli::run(&args, &root, &mut Vec::new(), &mut Vec::new())
    };
    let role_of = |id: &str| call(&root, "tasks_get", json!({"id": id})).unwrap()["role"].clone();
    assert_eq!(run(&["tasks", "update", &id, "--role", "tdd"]), 0);
    assert_eq!(role_of(&id), "tdd");
    assert_ne!(run(&["tasks", "update", &id, "--role", "nope"]), 0);
    assert_eq!(role_of(&id), "tdd");
    assert_eq!(run(&["tasks", "create", "two", "--role", "e2e"]), 0);
    let all = call(&root, "tasks_list", json!({})).unwrap();
    assert!(all.as_array().unwrap().iter().any(|t| t["role"] == "e2e"));
    let _ = std::fs::remove_dir_all(root);
}
