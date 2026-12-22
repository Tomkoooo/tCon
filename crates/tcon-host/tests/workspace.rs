//! Workspace sync end to end: a real host on a local port, a desktop folder without git.
use std::fs;
use std::path::Path;

use tcon_core::sync::engine::load_state;
use tcon_core::sync::remote::HostConfig;
use tcon_core::workspace::remote::run_with;
use tcon_host::{AppState, Options, router};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

fn git(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "{args:?}: {o:?}");
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_goes_to_the_host_and_its_new_files_come_back() {
    let dir = std::env::temp_dir().join(format!("tcon-ws-host-{}", uuid::Uuid::new_v4()));
    let (work, local) = (dir.join("work"), dir.join("desk/SIRO"));
    fs::create_dir_all(&work).unwrap();
    put(&local, "reports/one.md", "one");
    put(&local, ".env", "SECRET=1");
    // Several chunks, so the host's request size limit is exercised.
    let big = "x".repeat(3 * 1024 * 1024 + 7);
    put(&local, "sources/big.txt", &big);
    put(&dir, "seed/a.txt", "a");
    git(&dir.join("seed"), &["init", "-q", "-b", "main"]);
    git(&dir.join("seed"), &["add", "."]);
    git(&dir.join("seed"), &["commit", "-q", "-m", "init"]);
    git(&dir, &["clone", "-q", "--bare", "seed", "origin.git"]);
    git(&local, &["clone", "-q", "../../origin.git", "sites"]);

    let st = AppState::new(Options {
        work: work.clone(),
        token: TOKEN.into(),
        home: dir.join("home"),
        allow_local_remotes: true,
        ..Default::default()
    })
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = HostConfig {
        url: format!("http://{}", listener.local_addr().unwrap()),
        token: TOKEN.into(),
    };
    tokio::spawn(async move { axum::serve(listener, router(st, None)).await });

    tokio::task::spawn_blocking(move || {
        let run = |action, yes| run_with(&local, action, yes, cfg.clone()).unwrap();
        let far = work.canonicalize().unwrap().join("SIRO");

        let r = run("status", false);
        assert_eq!((r.host_root.as_str(), r.to_push.files), ("", 2), "{r:?}");
        let r = run("push", false);
        assert!(r.needs_confirm && !far.exists(), "{r:?}");

        let r = run("push", true);
        assert_eq!(
            r.copied.paths,
            ["reports/one.md", "sources/big.txt"],
            "{r:?}"
        );
        assert_eq!(
            fs::read_to_string(far.join("sources/big.txt")).unwrap(),
            big
        );
        assert!(!far.join(".tcon/ws-tmp").exists());
        assert_eq!(r.cloned, ["sites"], "{r:?}");
        assert!(far.join("sites/a.txt").is_file() && !far.join(".env").exists());
        // The match is stored for the board sync too.
        assert_eq!(load_state(&local).host_root, far.to_string_lossy());

        put(&far, "reports/two.md", "two");
        put(&far, "sites/b.txt", "b");
        let r = run("pull", false);
        assert_eq!(r.copied.paths, ["reports/two.md"], "{r:?}");
        assert!(!local.join("sites/b.txt").exists());
        assert!(
            r.notes
                .iter()
                .any(|n| n.contains("uncommitted changes on the host")),
            "{r:?}"
        );
        let r = run("status", false);
        assert_eq!((r.to_push.files, r.to_pull.files), (0, 0), "{r:?}");
        let _ = fs::remove_dir_all(dir);
    })
    .await
    .unwrap();
}
