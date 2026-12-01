//! On-demand checkouts for servers: a project registered by its git remote (`repo.rs`) is cloned
//! when an agent needs it and deleted when nothing runs and nothing is unpushed, so a small
//! server never collects old clones, `node_modules` or `target/`.
//!
//! Layout (`~/.tcon/checkouts/`): `<id>/` is the project root. It always keeps its board
//! (`.tcon/`), so the board works with no clone; everything else in it is the checkout and is
//! removed by [`dispose`]. `.leases/<id>/<key>` says which agent or stream uses the checkout.
//!
//! [`dispose`] never deletes work: it refuses while a lease exists, a worktree is dirty, a
//! stash exists, or a branch has commits that aren't on the remote (or merged there).
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::agent_worktree::{merge_targets, merged_where};
use crate::process::git;
use crate::repo::RepoRef;

#[derive(Clone, Debug)]
pub struct Layout {
    pub checkouts: PathBuf,
}

impl Layout {
    pub fn new(checkouts: impl Into<PathBuf>) -> Self {
        Self {
            checkouts: checkouts.into(),
        }
    }
    pub fn default_for(home: &Path) -> Self {
        Self::new(home.join(".tcon").join("checkouts"))
    }
    /// Folder name of a project id (`github.com/o/r` → `github.com__o__r`).
    pub fn safe(id: &str) -> String {
        id.replace('/', "__")
    }
    pub fn dir_of(&self, id: &str) -> PathBuf {
        self.checkouts.join(Self::safe(id))
    }
    fn lease_dir(&self, id: &str) -> PathBuf {
        self.checkouts.join(".leases").join(Self::safe(id))
    }
}

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Only the board folder exists.
    None,
    Present,
    /// Present and leased by a running agent.
    Busy,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: String,
    pub path: String,
    pub state: State,
    pub leases: Vec<String>,
    /// Why [`dispose`] would refuse (besides leases).
    pub blockers: Vec<String>,
    /// Seconds since the last lease ended (or the checkout was made).
    pub idle_secs: u64,
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn has_checkout(dir: &Path) -> bool {
    dir.join(".git").exists()
}

fn valid_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 64
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Clone (first time) or update the checkout of `repo`; returns its root. The board in
/// `<root>/.tcon` is kept out of git: sparse checkout skips a tracked `.tcon`, and untracked
/// board files are excluded.
pub fn ensure(layout: &Layout, repo: &RepoRef) -> Result<PathBuf, String> {
    let dir = layout.dir_of(&repo.id);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(layout.lease_dir(&repo.id)).map_err(|e| e.to_string())?;
    let d = s(&dir);
    if has_checkout(&dir) {
        let _ = git(&d, &["fetch", "--prune", "--quiet", "origin"]);
        // Keep the default branch current when nobody changed it.
        let clean = git(&d, &["status", "--porcelain", "--", ".", ":(exclude).tcon"])
            .is_ok_and(|o| o.is_empty());
        let cur = git(&d, &["symbolic-ref", "--short", "HEAD"]).unwrap_or_default();
        if clean && cur == repo.default_branch {
            let _ = git(
                &d,
                &["merge", "--ff-only", "--quiet", &format!("origin/{cur}")],
            );
        }
        return Ok(dir);
    }
    // A failed first attempt leaves a half-made `.git`; start over, but never touch `.tcon`.
    let r = (|| -> Result<(), String> {
        git(&d, &["init", "--quiet"])?;
        git(&d, &["remote", "add", "origin", &repo.remote])?;
        let exclude = dir.join(".git").join("info").join("exclude");
        fs::create_dir_all(exclude.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&exclude, ".tcon\n").map_err(|e| e.to_string())?;
        git(
            &d,
            &["sparse-checkout", "set", "--no-cone", "/*", "!/.tcon"],
        )?;
        git(&d, &["fetch", "--quiet", "--filter=blob:none", "origin"])
            .or_else(|_| git(&d, &["fetch", "--quiet", "origin"]))?;
        let _ = git(&d, &["remote", "set-head", "origin", "--auto"]);
        let branch = git(&d, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
            .ok()
            .and_then(|b| b.strip_prefix("origin/").map(str::to_string))
            .unwrap_or_else(|| repo.default_branch.clone());
        git(
            &d,
            &[
                "checkout",
                "--quiet",
                "-B",
                &branch,
                &format!("origin/{branch}"),
            ],
        )?;
        Ok(())
    })();
    if let Err(e) = r {
        remove_checkout_files(&dir);
        return Err(format!("couldn't clone {}: {e}", repo.remote));
    }
    Ok(dir)
}

pub fn lease(layout: &Layout, id: &str, key: &str) -> Result<(), String> {
    if !valid_key(key) {
        return Err(format!("invalid lease key: {key}"));
    }
    let d = layout.lease_dir(id);
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    fs::write(d.join(key), b"").map_err(|e| e.to_string())
}

pub fn release(layout: &Layout, id: &str, key: &str) {
    if valid_key(key) {
        let _ = fs::remove_file(layout.lease_dir(id).join(key));
    }
}

pub fn leases(layout: &Layout, id: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(layout.lease_dir(id))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Worktree paths of the checkout (the main one first).
fn worktrees(dir: &str) -> Vec<String> {
    git(dir, &["worktree", "list", "--porcelain"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("worktree ").map(str::to_string))
        .collect()
}

/// Everything that would be lost by deleting the checkout. `merged_pr(branch)` says whether the
/// branch's pull request was merged (GitHub squash/rebase merges leave the branch unmerged in
/// git's eyes); the host answers it with `gh`.
pub fn blockers(layout: &Layout, id: &str, merged_pr: &dyn Fn(&str) -> bool) -> Vec<String> {
    let dir = layout.dir_of(id);
    if !has_checkout(&dir) {
        return vec![];
    }
    let d = s(&dir);
    let mut out = vec![];
    let _ = git(&d, &["fetch", "--prune", "--quiet", "origin"]);
    for wt in worktrees(&d) {
        match git(
            &wt,
            &["status", "--porcelain", "--", ".", ":(exclude).tcon"],
        ) {
            Ok(st) if st.is_empty() => {}
            Ok(st) => out.push(format!(
                "{} has uncommitted changes ({} file(s))",
                wt,
                st.lines().count()
            )),
            Err(e) => out.push(format!("can't read {wt}: {e}")),
        }
        // A detached HEAD (a worktree on a bare commit) must be on the remote too.
        if git(&wt, &["symbolic-ref", "--quiet", "HEAD"]).is_err()
            && git(&wt, &["branch", "-r", "--contains", "HEAD"]).is_ok_and(|o| o.is_empty())
        {
            out.push(format!("{wt} has commits that aren't pushed"));
        }
    }
    if git(&d, &["stash", "list"]).is_ok_and(|o| !o.is_empty()) {
        out.push("there are stashed changes".into());
    }
    // HEAD is whatever is checked out (maybe the very branch we test): not a place work landed.
    let targets: Vec<String> = merge_targets(&d)
        .into_iter()
        .filter(|t| t != "HEAD")
        .collect();
    let branches = git(
        &d,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )
    .unwrap_or_default();
    for b in branches.lines().filter(|b| !b.is_empty()) {
        let pushed = git(&d, &["branch", "-r", "--contains", b]).map_or(true, |o| !o.is_empty());
        if !pushed && merged_where(&d, b, &targets).is_none() && !merged_pr(b) {
            out.push(format!(
                "branch {b} has commits that aren't pushed or merged"
            ));
        }
    }
    out
}

fn age(t: SystemTime) -> u64 {
    SystemTime::now()
        .duration_since(t)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}

/// Cheap state (no git calls): for listings.
pub fn state(layout: &Layout, id: &str) -> State {
    if !has_checkout(&layout.dir_of(id)) {
        State::None
    } else if leases(layout, id).is_empty() {
        State::Present
    } else {
        State::Busy
    }
}

/// Seconds since the lease `key` was taken.
pub fn lease_age(layout: &Layout, id: &str, key: &str) -> u64 {
    fs::metadata(layout.lease_dir(id).join(key))
        .and_then(|m| m.modified())
        .map(age)
        .unwrap_or(u64::MAX)
}

/// Seconds since the last agent left (or the checkout was made).
pub fn status_idle(layout: &Layout, id: &str) -> u64 {
    fs::metadata(layout.lease_dir(id))
        .or_else(|_| fs::metadata(layout.dir_of(id)))
        .and_then(|m| m.modified())
        .map(age)
        .unwrap_or(0)
}

pub fn status(layout: &Layout, id: &str, merged_pr: &dyn Fn(&str) -> bool) -> Status {
    let dir = layout.dir_of(id);
    let present = has_checkout(&dir);
    let leases = leases(layout, id);
    let idle = fs::metadata(layout.lease_dir(id))
        .or_else(|_| fs::metadata(&dir))
        .and_then(|m| m.modified())
        .map(age)
        .unwrap_or(0);
    Status {
        id: id.to_string(),
        path: s(&dir),
        state: match (present, leases.is_empty()) {
            (false, _) => State::None,
            (true, true) => State::Present,
            (true, false) => State::Busy,
        },
        blockers: if present {
            blockers(layout, id, merged_pr)
        } else {
            vec![]
        },
        leases,
        idle_secs: idle,
    }
}

fn remove_checkout_files(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name() == ".tcon" {
            continue;
        }
        let p = e.path();
        let _ = if p.is_dir() && !p.is_symlink() {
            fs::remove_dir_all(&p)
        } else {
            fs::remove_file(&p)
        };
    }
}

/// Delete the checkout and its agent worktrees, keeping the board. Refuses, with the reasons,
/// while anything would be lost or an agent holds a lease. Returns whether a checkout existed.
pub fn dispose(
    layout: &Layout,
    id: &str,
    merged_pr: &dyn Fn(&str) -> bool,
) -> Result<bool, Vec<String>> {
    let dir = layout.dir_of(id);
    if !has_checkout(&dir) {
        return Ok(false);
    }
    let l = leases(layout, id);
    if !l.is_empty() {
        return Err(vec![format!("in use by {}", l.join(", "))]);
    }
    let b = blockers(layout, id, merged_pr);
    if !b.is_empty() {
        return Err(b);
    }
    let d = s(&dir);
    for wt in worktrees(&d).into_iter().skip(1) {
        let _ = git(&d, &["worktree", "remove", "--force", &wt]);
        if let Some(parent) = Path::new(&wt).parent() {
            let _ = fs::remove_dir(parent); // only when empty
        }
    }
    remove_checkout_files(&dir);
    // Starts the idle clock of a later checkout.
    let _ = fs::create_dir_all(layout.lease_dir(id));
    Ok(true)
}

/// Ids of the checkout folders that exist (registered or not).
pub fn ids_on_disk(layout: &Layout) -> Vec<String> {
    fs::read_dir(&layout.checkouts)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.file_name().to_string_lossy().replace("__", "/"))
        .collect()
}

/// The projects a host serves by remote (`~/.tcon/host/projects.json`).
#[derive(Clone, Debug)]
pub struct Registry {
    pub path: PathBuf,
}

impl Registry {
    pub fn default_for(home: &Path) -> Self {
        Self {
            path: home.join(".tcon").join("host").join("projects.json"),
        }
    }
    pub fn load(&self) -> Vec<RepoRef> {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    fn save(&self, list: &[RepoRef]) -> Result<(), String> {
        fs::create_dir_all(self.path.parent().unwrap_or(Path::new(".")))
            .map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
    /// Add a project (or return the one already registered with this id).
    pub fn add(&self, repo: RepoRef) -> Result<RepoRef, String> {
        let mut list = self.load();
        if let Some(have) = list.iter().find(|r| r.id == repo.id) {
            return Ok(have.clone());
        }
        list.push(repo.clone());
        self.save(&list)?;
        Ok(repo)
    }
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        let mut list = self.load();
        let n = list.len();
        list.retain(|r| r.id != id);
        if list.len() == n {
            return Ok(false);
        }
        self.save(&list)?;
        Ok(true)
    }
    pub fn find(&self, id: &str) -> Option<RepoRef> {
        self.load().into_iter().find(|r| r.id == id)
    }
    /// The registered project whose root folder is `root`.
    pub fn by_root(&self, layout: &Layout, root: &Path) -> Option<RepoRef> {
        self.load()
            .into_iter()
            .find(|r| layout.dir_of(&r.id) == root)
    }
}

/// `gh` says the pull request of `branch` was merged (false when `gh` or the PR is missing).
pub fn pr_merged(dir: &Path, branch: &str) -> bool {
    crate::agent_worktree::branch_pr_state(&s(dir), branch).is_ok_and(|st| st == "MERGED")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::from_remote;
    use std::process::Command;

    fn sh(dir: &Path, args: &[&str]) {
        let o = Command::new("git")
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

    struct Tmp(PathBuf);
    impl Tmp {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct Env {
        _tmp: Tmp,
        origin: PathBuf,
        layout: Layout,
        repo: RepoRef,
    }

    fn env(with_tcon: bool) -> Env {
        let tmp = Tmp(std::env::temp_dir().join(format!("tcon-checkout-{}", uuid::Uuid::new_v4())));
        fs::create_dir_all(&tmp.0).unwrap();
        let seed = tmp.path().join("seed");
        fs::create_dir_all(&seed).unwrap();
        sh(&seed, &["init", "-q", "-b", "main"]);
        fs::write(seed.join("a.txt"), "a").unwrap();
        if with_tcon {
            fs::create_dir_all(seed.join(".tcon")).unwrap();
            fs::write(seed.join(".tcon/board.json"), "{}").unwrap();
        }
        sh(&seed, &["add", "."]);
        sh(&seed, &["commit", "-q", "-m", "init"]);
        let origin = tmp.path().join("origin.git");
        sh(tmp.path(), &["clone", "-q", "--bare", "seed", "origin.git"]);
        let repo = from_remote(&origin.to_string_lossy(), Some("proj"), true).unwrap();
        Env {
            layout: Layout::new(tmp.path().join("checkouts")),
            _tmp: tmp,
            origin,
            repo,
        }
    }

    fn no_pr(_: &str) -> bool {
        false
    }

    #[test]
    fn clone_then_fetch_then_dispose_keeps_board() {
        let e = env(false);
        let dir = ensure(&e.layout, &e.repo).unwrap();
        assert!(dir.join("a.txt").is_file());
        // The board lives in the same folder and git ignores it.
        fs::create_dir_all(dir.join(".tcon/tasks")).unwrap();
        fs::write(dir.join(".tcon/tasks/T-1.md"), "x").unwrap();
        assert_eq!(git(&s(&dir), &["status", "--porcelain"]).unwrap(), "");
        // A new commit on origin arrives on the next ensure.
        let other = e.origin.parent().unwrap().join("other");
        sh(
            e.origin.parent().unwrap(),
            &["clone", "-q", &s(&e.origin), "other"],
        );
        fs::write(other.join("b.txt"), "b").unwrap();
        sh(&other, &["add", "."]);
        sh(&other, &["commit", "-q", "-m", "b"]);
        sh(&other, &["push", "-q", "origin", "main"]);
        ensure(&e.layout, &e.repo).unwrap();
        assert!(dir.join("b.txt").is_file());
        assert_eq!(status(&e.layout, &e.repo.id, &no_pr).state, State::Present);
        assert_eq!(dispose(&e.layout, &e.repo.id, &no_pr), Ok(true));
        assert!(!dir.join("a.txt").exists() && !dir.join(".git").exists());
        assert!(dir.join(".tcon/tasks/T-1.md").is_file());
        assert_eq!(status(&e.layout, &e.repo.id, &no_pr).state, State::None);
        // And it comes back.
        ensure(&e.layout, &e.repo).unwrap();
        assert!(dir.join("a.txt").is_file());
    }

    #[test]
    fn tracked_board_in_repo_is_not_overwritten() {
        let e = env(true);
        let dir = e.layout.dir_of(&e.repo.id);
        fs::create_dir_all(dir.join(".tcon")).unwrap();
        fs::write(dir.join(".tcon/board.json"), "mine").unwrap();
        ensure(&e.layout, &e.repo).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(".tcon/board.json")).unwrap(),
            "mine"
        );
        assert!(dir.join("a.txt").is_file());
        assert_eq!(dispose(&e.layout, &e.repo.id, &no_pr), Ok(true));
        assert_eq!(
            fs::read_to_string(dir.join(".tcon/board.json")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn refuses_lease_dirty_unpushed_and_stash() {
        let e = env(false);
        let dir = ensure(&e.layout, &e.repo).unwrap();
        let d = s(&dir);
        lease(&e.layout, &e.repo.id, "T-1").unwrap();
        assert_eq!(status(&e.layout, &e.repo.id, &no_pr).state, State::Busy);
        assert!(dispose(&e.layout, &e.repo.id, &no_pr).unwrap_err()[0].contains("T-1"));
        release(&e.layout, &e.repo.id, "T-1");

        fs::write(dir.join("dirty.txt"), "x").unwrap();
        let why = dispose(&e.layout, &e.repo.id, &no_pr).unwrap_err();
        assert!(why[0].contains("uncommitted"), "{why:?}");
        fs::remove_file(dir.join("dirty.txt")).unwrap();

        sh(&dir, &["checkout", "-q", "-b", "tcon/T-1"]);
        fs::write(dir.join("c.txt"), "c").unwrap();
        sh(&dir, &["add", "c.txt"]);
        sh(&dir, &["commit", "-q", "-m", "c"]);
        let why = dispose(&e.layout, &e.repo.id, &no_pr).unwrap_err();
        assert!(why.iter().any(|w| w.contains("tcon/T-1")), "{why:?}");
        // GitHub says its PR was squash-merged: the branch no longer blocks.
        assert_eq!(
            dispose(&e.layout, &e.repo.id, &|b| b == "tcon/T-1"),
            Ok(true)
        );
        assert!(!dir.join(".git").exists());

        ensure(&e.layout, &e.repo).unwrap();
        fs::write(dir.join("a.txt"), "changed").unwrap();
        sh(&dir, &["stash", "push", "-q"]);
        let why = dispose(&e.layout, &e.repo.id, &no_pr).unwrap_err();
        assert!(why.iter().any(|w| w.contains("stash")), "{why:?}");
        assert!(dir.join(".git").exists());
        let _ = d;
    }

    #[test]
    fn pushed_branch_and_worktree_are_removed() {
        let e = env(false);
        let dir = ensure(&e.layout, &e.repo).unwrap();
        let wt = e.origin.parent().unwrap().join("wt/T-2");
        sh(&dir, &["worktree", "add", "-q", "-b", "tcon/T-2", &s(&wt)]);
        fs::write(wt.join("w.txt"), "w").unwrap();
        sh(&wt, &["add", "."]);
        sh(&wt, &["commit", "-q", "-m", "w"]);
        assert!(dispose(&e.layout, &e.repo.id, &no_pr).is_err());
        sh(&wt, &["push", "-q", "origin", "tcon/T-2"]);
        assert_eq!(dispose(&e.layout, &e.repo.id, &no_pr), Ok(true));
        assert!(!wt.exists());
        assert!(!dir.join(".git").exists());
    }
}
