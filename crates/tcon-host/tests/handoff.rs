//! "Send to host" end to end: a local repository, a real host on a loopback port, one stopped
//! and two queued cards. The only test of this file: it points HOME at a temporary folder.
use std::fs;
use std::path::Path;

use tcon_core::process::git;
use tcon_core::sync::remote::{HostConfig, save_config};
use tcon_host::{AppState, Options, router};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

fn run(dir: &Path, args: &[&str]) -> String {
    let mut all = vec![
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend(args);
    git(&dir.to_string_lossy(), &all).unwrap()
}

fn card(root: &Path, id: &str, status: &str, agent: &str, branch: &str) {
    fs::write(
        root.join(format!(".tcon/tasks/{id}.md")),
        format!(
            "---\nid: {id}\ntitle: {id}\nstatus: {status}\nagent: {agent}\nbranch: {branch}\n---\n"
        ),
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_cards_and_their_branch_to_the_host() {
    let dir = std::env::temp_dir().join(format!("tcon-handoff-e2e-{}", uuid::Uuid::new_v4()));
    let (home, local, work) = (dir.join("home"), dir.join("demo"), dir.join("work"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(local.join(".tcon/tasks")).unwrap();
    fs::create_dir_all(&work).unwrap();
    // SAFETY: the only test of this binary, before anything reads the environment.
    unsafe { std::env::set_var("HOME", &home) };

    run(&local, &["init", "-q", "-b", "main"]);
    fs::write(local.join(".gitignore"), ".tcon/\n").unwrap();
    run(&local, &["add", ".gitignore"]);
    run(&local, &["commit", "-q", "-m", "base"]);
    run(&work, &["clone", "-q", &local.to_string_lossy(), "demo"]);
    let host_root = work.join("demo");
    run(&host_root, &["remote", "remove", "origin"]);
    fs::create_dir_all(host_root.join(".tcon")).unwrap();
    run(&local, &["checkout", "-q", "-b", "tcon/T-1"]);
    fs::write(local.join("work.txt"), "half done").unwrap();
    run(&local, &["add", "work.txt"]);
    run(&local, &["commit", "-q", "-m", "T-1: half"]);
    run(&local, &["checkout", "-q", "main"]);
    card(&local, "T-1", "in-progress", "idle", "tcon/T-1");
    card(&local, "T-2", "todo", "queued", "");
    card(&local, "T-3", "todo", "queued", "");

    let st = AppState::new(Options {
        work: work.clone(),
        token: TOKEN.into(),
        claude: "true".into(),
        home: dir.join("host-home"),
        ..Default::default()
    })
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(st, None)).await });
    save_config(&HostConfig {
        url,
        token: TOKEN.into(),
    })
    .unwrap();

    let root = local.clone();
    let ids = ["T-1", "T-2", "T-3"].map(String::from);
    let sent = tokio::task::spawn_blocking(move || tcon_core::sync::handoff::send(&root, &ids))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sent.ids, ["T-1", "T-2", "T-3"]);
    assert_eq!(sent.branches, ["tcon/T-1"]);
    assert_eq!(
        run(&host_root, &["rev-parse", "tcon/T-1"]),
        run(&local, &["rev-parse", "tcon/T-1"])
    );
    for dir in [&local, &host_root] {
        let text = fs::read_to_string(dir.join(".tcon/tasks/T-1.md")).unwrap();
        assert!(
            text.contains("runner: host") && text.contains("agent: queued"),
            "{text}"
        );
        assert!(text.contains("Sent to the host from"), "{text}");
    }
    let _ = fs::remove_dir_all(&dir);
}
