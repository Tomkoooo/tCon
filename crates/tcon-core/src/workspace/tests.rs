use std::fs;
use std::path::{Path, PathBuf};

use super::scan::{allowed, scan};
use super::store::{CHUNK, Dir, Side};
use super::sync::{Base, Direction, copy_name, plan, repo_notes, transfer};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tcon-ws-{name}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn put(root: &Path, rel: &str, text: impl AsRef<[u8]>) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let mut all = vec![
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend(args);
    crate::process::git(dir.to_str().unwrap(), &all).unwrap();
}

fn go(dir: Direction, local: &Path, host: &Path, base: &mut Base) -> super::sync::Copied {
    let (l, h) = (Dir::new(local), Dir::new(host));
    let items = plan(local, dir, &l.scan().unwrap(), &h.scan().unwrap(), base);
    let done = transfer(dir, &items, &l, &h, base, &|| {});
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    done
}

#[test]
fn scan_applies_ignore_files_and_the_deny_list() {
    let w = tmp("scan");
    put(&w, "reports/a.md", "a");
    put(&w, ".gitignore", "*.log\n");
    put(&w, "x.log", "no");
    put(&w, "sources/.gitignore", "cache/\n");
    put(&w, "sources/cache/big", "no");
    put(&w, ".tcon/sync-ignore", "private/\n");
    put(&w, "private/notes", "no");
    put(&w, ".tcon/tasks/T-1.md", "board");
    put(&w, ".env", "no");
    put(&w, "sub/.env.local", "no");
    put(&w, ".env.example", "yes");
    put(&w, "node_modules/p/i.js", "no");
    put(&w, "app/.next/x", "no");
    put(&w, "key.pem", "no");
    put(&w, ".claude/settings.json", "no");
    put(&w, "site/index.html", "in a repo");
    git(&w.join("site"), &["init", "-q", "-b", "main"]);
    git(&w.join("site"), &["add", "."]);
    git(&w.join("site"), &["commit", "-q", "-m", "one"]);
    let s = scan(&w);
    let files: Vec<&str> = s.files.keys().map(String::as_str).collect();
    assert_eq!(
        files,
        [
            ".env.example",
            ".gitignore",
            ".tcon/sync-ignore",
            "reports/a.md",
            "sources/.gitignore"
        ]
    );
    assert_eq!(s.repos.len(), 1);
    assert_eq!(
        (s.repos[0].path.as_str(), s.repos[0].branch.as_str()),
        ("site", "main")
    );
    assert_eq!(s.repos[0].unpushed, 1);
    assert!(repo_notes(&s.repos, &[])[0].contains("1 unpushed"));
}

#[test]
fn nothing_is_overwritten_and_nothing_comes_twice() {
    let (l, h) = (tmp("local"), tmp("host"));
    put(&l, "r/a.md", "one");
    put(&l, "r/b.md", "same");
    put(&h, "r/b.md", "same");
    let big = vec![7u8; CHUNK * 2 + 5];
    put(&l, "big.bin", &big);
    let mut base = Base::new();
    let done = go(Direction::Push, &l, &h, &mut base);
    assert_eq!(done.paths, ["big.bin", "r/a.md"]);
    assert_eq!(fs::read(h.join("big.bin")).unwrap(), big);

    // The host creates a file and edits one; only it changed, so push leaves both alone.
    put(&h, "shots/s.png", "png");
    put(&h, "r/a.md", "host edit");
    assert!(go(Direction::Push, &l, &h, &mut base).paths.is_empty());
    let done = go(Direction::Pull, &l, &h, &mut base);
    assert_eq!(done.paths.len(), 2, "{done:?}");
    assert_eq!(done.copies.len(), 1);
    assert_eq!(fs::read_to_string(l.join("r/a.md")).unwrap(), "one");
    assert_eq!(
        fs::read_to_string(l.join(&done.copies[0])).unwrap(),
        "host edit"
    );
    assert!(go(Direction::Pull, &l, &h, &mut base).paths.is_empty());

    // Deleted here stays deleted.
    fs::remove_file(l.join("shots/s.png")).unwrap();
    assert!(go(Direction::Pull, &l, &h, &mut base).paths.is_empty());
}

#[test]
fn a_side_refuses_to_leave_its_folder_or_overwrite() {
    let (w, outside) = (tmp("safe"), tmp("outside"));
    let side = Dir::new(&w);
    for bad in [
        "../x",
        "/etc/x",
        ".git/hooks/pre-push",
        "a/.GIT/c",
        ".env",
        "",
    ] {
        assert!(!allowed(bad), "{bad}");
        assert!(side.write(bad, 0, b"x", None).is_err(), "{bad}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, w.join("link")).unwrap();
        assert!(side.write("link/x", 0, b"x", None).is_err());
    }
    put(&w, "a.txt", "mine");
    let hash = {
        put(&outside, "h", "theirs");
        super::scan::hash_file(&outside.join("h")).unwrap()
    };
    assert!(side.write("a.txt", 0, b"theirs", Some(&hash)).is_err());
    assert_eq!(fs::read_to_string(w.join("a.txt")).unwrap(), "mine");
    assert_eq!(
        copy_name("a/.hidden", "host", "0123456789"),
        "a/.hidden.sync-conflict-host-01234567"
    );
    assert_eq!(
        copy_name("a.b/c.tar.gz", "local", "ab"),
        "a.b/c.tar.sync-conflict-local-ab.gz"
    );
}
