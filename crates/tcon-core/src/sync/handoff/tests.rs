//! Bundle round trips between two temporary repositories.
use super::*;

struct Repos {
    dir: PathBuf,
    local: String,
    host: String,
}

impl Drop for Repos {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn run(dir: &str, args: &[&str]) -> String {
    let mut all = vec![
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend(args);
    git(dir, &all).unwrap()
}

fn commit(dir: &str, file: &str, text: &str) -> String {
    std::fs::write(Path::new(dir).join(file), text).unwrap();
    run(dir, &["add", file]);
    run(dir, &["commit", "-q", "-m", text]);
    run(dir, &["rev-parse", "HEAD"])
}

/// A local repository with `tcon/T-1` one commit ahead, and a host clone of its main.
fn repos() -> Repos {
    let dir = std::env::temp_dir().join(format!("tcon-handoff-{}", uuid::Uuid::new_v4()));
    let local = dir.join("local").to_string_lossy().into_owned();
    let host = dir.join("host").to_string_lossy().into_owned();
    std::fs::create_dir_all(&local).unwrap();
    run(&local, &["init", "-q", "-b", "main"]);
    commit(&local, "a.txt", "base");
    run(&local, &["clone", "-q", &local, &host]);
    run(&local, &["checkout", "-q", "-b", "tcon/T-1"]);
    commit(&local, "b.txt", "work");
    run(&local, &["checkout", "-q", "main"]);
    Repos { dir, local, host }
}

fn branch(dir: &str) -> Branch {
    Branch {
        name: "tcon/T-1".into(),
        sha: run(dir, &["rev-parse", "tcon/T-1"]),
    }
}

fn send_branch(r: &Repos) -> Result<(), String> {
    let b = vec![branch(&r.local)];
    let packed = bundle(&r.local, &b, &probe(&r.host))?;
    receive(&r.host, &b, packed.as_deref())
}

fn tip(dir: &str) -> String {
    run(dir, &["rev-parse", "tcon/T-1"])
}

#[test]
fn carries_a_branch_and_then_fast_forwards_it() {
    let r = repos();
    send_branch(&r).unwrap();
    assert_eq!(tip(&r.host), tip(&r.local));
    // Nothing new: no bundle, still fine.
    send_branch(&r).unwrap();
    // More work, the branch checked out in a worktree on the host.
    let wt = r.dir.join("wt").to_string_lossy().into_owned();
    run(&r.host, &["worktree", "add", "-q", &wt, "tcon/T-1"]);
    run(&r.local, &["checkout", "-q", "tcon/T-1"]);
    commit(&r.local, "c.txt", "more");
    send_branch(&r).unwrap();
    assert_eq!(tip(&r.host), tip(&r.local));
    assert!(Path::new(&wt).join("c.txt").exists());
    assert_eq!(run(&r.host, &["for-each-ref", "refs/tcon"]), "");
}

#[test]
fn a_dirty_or_diverged_host_is_left_alone() {
    let r = repos();
    send_branch(&r).unwrap();
    let wt = r.dir.join("wt").to_string_lossy().into_owned();
    run(&r.host, &["worktree", "add", "-q", &wt, "tcon/T-1"]);
    run(&r.local, &["checkout", "-q", "tcon/T-1"]);
    commit(&r.local, "c.txt", "more");
    let before = tip(&r.host);
    std::fs::write(Path::new(&wt).join("b.txt"), "edited").unwrap();
    assert!(send_branch(&r).unwrap_err().contains("uncommitted"));
    run(&wt, &["checkout", "-q", "b.txt"]);
    commit(&wt, "d.txt", "host work");
    assert!(send_branch(&r).unwrap_err().contains("diverged"));
    assert_ne!(tip(&r.host), before);
    assert!(!Path::new(&wt).join("c.txt").exists());
}

#[test]
fn a_missing_base_commit_is_an_error() {
    let r = repos();
    // Main moved here only; the sender believes the host has it.
    let unpushed = commit(&r.local, "e.txt", "unpushed");
    run(&r.local, &["checkout", "-q", "tcon/T-1"]);
    run(&r.local, &["rebase", "-q", "main"]);
    let b = vec![branch(&r.local)];
    let packed = bundle(&r.local, &b, &[unpushed]).unwrap();
    let err = receive(&r.host, &b, packed.as_deref()).unwrap_err();
    assert!(err.contains("lacks a commit"), "{err}");
    assert!(commit_of(&r.host, "tcon/T-1").is_none());
    // With the host's real tips the base travels along.
    send_branch(&r).unwrap();
    assert_eq!(tip(&r.host), tip(&r.local));
}

#[test]
fn a_dirty_local_worktree_keeps_the_card_here() {
    let r = repos();
    let wt = r.dir.join("wt").to_string_lossy().into_owned();
    run(&r.local, &["worktree", "add", "-q", &wt, "tcon/T-1"]);
    let t = Task {
        id: "T-1".into(),
        status: "in-progress".into(),
        ..Task::default()
    };
    let all = vec![t.clone()];
    assert_eq!(
        branches(&r.local, &all, &[&t]).unwrap(),
        vec![branch(&r.local)]
    );
    std::fs::write(Path::new(&wt).join("new.txt"), "x").unwrap();
    assert!(
        branches(&r.local, &all, &[&t])
            .unwrap_err()
            .contains("uncommitted")
    );
}

#[test]
fn only_task_branches_are_written() {
    let r = repos();
    let bad = [Branch {
        name: "main".into(),
        sha: tip(&r.local),
    }];
    assert!(receive(&r.host, &bad, None).is_err());
    assert!(task_branch("tcon/../x").is_err());
}

#[test]
fn a_card_waiting_for_review_is_not_sent() {
    let card = |status: &str, agent: &str| Task {
        id: "T-1".into(),
        status: status.into(),
        agent: agent.into(),
        ..Default::default()
    };
    let ids = ["T-1".to_string()];
    assert!(group(&[card("review", "done")], &ids).is_err());
    assert!(group(&[card("todo", "queued")], &ids).is_ok());
}
