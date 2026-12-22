//! Keeping a server's project code current: fetch `origin`, then fast-forward the checked-out
//! branch. It never merges, rebases, resets or overwrites anything; when it can't update a
//! project it says why, and the answer is kept in `~/.tcon/host/code-status.json` so the host
//! API, the phone app and the `code_status` tool can show it.
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::process::{git, login_path, which};

const FETCH_TIMEOUT: Duration = Duration::from_secs(120);
const PROBE_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Nothing new on the remote.
    #[default]
    Current,
    Updated,
    /// Behind (or can't tell), and left alone; `reason` says why.
    Skipped,
    FetchFailed,
    NoRemote,
    NotGit,
    /// Registered by remote and not cloned now; the remote answers.
    OnDemand,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Freshness {
    pub root: String,
    pub state: State,
    /// For `skipped`: `dirty`, `diverged`, `detached`, `no-upstream`, `busy` or `merge`.
    pub reason: String,
    /// One line for a person.
    pub message: String,
    pub branch: String,
    /// Commits still missing after this check, and local commits the remote doesn't have.
    pub behind: u32,
    pub ahead: u32,
    pub checked: String,
}

impl Freshness {
    /// Something the user should hear about. An update put off while an agent works isn't.
    pub fn problem(&self) -> bool {
        match self.state {
            State::FetchFailed | State::NotGit => true,
            State::Skipped => self.reason != "busy",
            _ => false,
        }
    }

    fn new(root: &str, state: State, reason: &str, message: impl Into<String>) -> Self {
        Self {
            root: root.to_string(),
            state,
            reason: reason.into(),
            message: message.into(),
            checked: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            ..Default::default()
        }
    }
}

/// One fetch / merge per folder at a time (the periodic check and an agent start can meet).
fn lock_of(root: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(root.to_string())
        .or_default()
        .clone()
}

/// The line of git's stderr that says what went wrong, without any credentials in URLs.
fn reason_line(stderr: &str) -> String {
    let lines = || stderr.lines().map(str::trim).filter(|l| !l.is_empty());
    let line = lines()
        .find(|l| l.starts_with("fatal:") || l.starts_with("error:") || l.starts_with("ERROR:"))
        .or_else(|| lines().next_back())
        .unwrap_or("git failed");
    let clean: Vec<String> = line
        .split(' ')
        .map(|w| match w.split_once("://") {
            Some((scheme, rest)) => match rest.rsplit_once('@') {
                Some((_, host)) => format!("{scheme}://{host}"),
                None => w.to_string(),
            },
            None => w.to_string(),
        })
        .collect();
    clean.join(" ").chars().take(300).collect()
}

/// A git command that talks to the network: never prompts, and is killed after `timeout`.
fn git_net(dir: &str, args: &[&str], timeout: Duration) -> Result<(), String> {
    let exe = which("git").ok_or("`git` not found on PATH")?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let err_file = std::env::temp_dir().join(format!("tcon-git-{}-{n}", std::process::id()));
    let err = fs::File::create(&err_file).map_err(|e| e.to_string())?;
    let result = (|| {
        let mut child = Command::new(exe)
            .args(args)
            .current_dir(dir)
            .env("PATH", login_path())
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(err)
            .spawn()
            .map_err(|e| e.to_string())?;
        let start = Instant::now();
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(s) if s.success() => return Ok(()),
                Some(_) => {
                    return Err(reason_line(
                        &fs::read_to_string(&err_file).unwrap_or_default(),
                    ));
                }
                None if start.elapsed() > timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("no answer after {} s", timeout.as_secs()));
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    })();
    let _ = fs::remove_file(&err_file);
    result
}

fn count(dir: &str, range: &str) -> u32 {
    git(dir, &["rev-list", "--count", range])
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
}

/// Fetch and, when `update` and nothing would be lost, fast-forward the branch checked out in
/// `root`. Tracked changes, local commits the remote lacks, a detached HEAD or a branch that
/// isn't on the remote leave the folder exactly as it was. The board (`.tcon`) is ignored.
pub fn freshen(root: &Path, update: bool) -> Freshness {
    let r = root.to_string_lossy().into_owned();
    let lock = lock_of(&r);
    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !root.join(".git").exists() {
        return Freshness::new(
            &r,
            State::NotGit,
            "",
            "Not a git repository here, so its code is never updated.",
        );
    }
    let branch = git(&r, &["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default();
    let setting = |key: &str| git(&r, &["config", &format!("branch.{branch}.{key}")]).ok();
    let remote = setting("remote")
        .filter(|n| n != ".")
        .unwrap_or_else(|| "origin".into());
    if git(&r, &["remote", "get-url", &remote]).is_err() {
        return Freshness::new(&r, State::NoRemote, "", "No git remote to update from.");
    }
    let with_branch = |mut f: Freshness| {
        f.branch = branch.clone();
        f
    };
    if let Err(e) = git_net(&r, &["fetch", "--prune", "--quiet", &remote], FETCH_TIMEOUT) {
        return with_branch(Freshness::new(
            &r,
            State::FetchFailed,
            "",
            format!("Couldn't fetch from {remote}: {e}"),
        ));
    }
    if branch.is_empty() {
        return Freshness::new(
            &r,
            State::Skipped,
            "detached",
            "Not on a branch (detached HEAD), so it wasn't updated.",
        );
    }
    let merge_ref = setting("merge")
        .and_then(|m| m.strip_prefix("refs/heads/").map(str::to_string))
        .unwrap_or_else(|| branch.clone());
    let upstream = format!("refs/remotes/{remote}/{merge_ref}");
    if git(&r, &["rev-parse", "--verify", "--quiet", &upstream]).is_err() {
        return with_branch(Freshness::new(
            &r,
            State::Skipped,
            "no-upstream",
            format!("Branch {branch} isn't on {remote}, so it wasn't updated."),
        ));
    }
    let behind = count(&r, &format!("HEAD..{upstream}"));
    let ahead = count(&r, &format!("{upstream}..HEAD"));
    let done = |state, reason: &str, message: String, behind| {
        let mut f = with_branch(Freshness::new(&r, state, reason, message));
        (f.behind, f.ahead) = (behind, ahead);
        f
    };
    if behind == 0 {
        let note = if ahead > 0 {
            format!("Up to date; {ahead} commit(s) here aren't pushed.")
        } else {
            "Up to date.".into()
        };
        return done(State::Current, "", note, 0);
    }
    let behind_of = format!("{behind} commit(s) behind {remote}/{merge_ref}");
    if ahead > 0 {
        return done(
            State::Skipped,
            "diverged",
            format!("{behind_of} with {ahead} unpushed commit(s): pull or push it by hand."),
            behind,
        );
    }
    // Untracked files stay (git refuses the fast-forward if one is in the way).
    let dirty = git(
        &r,
        &[
            "status",
            "--porcelain",
            "--untracked-files=no",
            "--",
            ".",
            ":(exclude).tcon",
        ],
    );
    match dirty {
        Ok(s) if s.is_empty() => {}
        Ok(s) => {
            return done(
                State::Skipped,
                "dirty",
                format!(
                    "{behind_of} with uncommitted changes in {} file(s): commit or discard them.",
                    s.lines().count()
                ),
                behind,
            );
        }
        Err(e) => return done(State::Skipped, "merge", reason_line(&e), behind),
    }
    if !update {
        return done(
            State::Skipped,
            "busy",
            format!("{behind_of}; it is updated once no agent works in this folder."),
            behind,
        );
    }
    match git(
        &r,
        &[
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--quiet",
            &upstream,
        ],
    ) {
        Ok(_) => done(
            State::Updated,
            "",
            format!("Updated {branch} with {behind} commit(s) from {remote}."),
            0,
        ),
        Err(e) => done(
            State::Skipped,
            "merge",
            format!(
                "{behind_of}; git refused the fast-forward: {}",
                reason_line(&e)
            ),
            behind,
        ),
    }
}

/// A registered project without a clone: can this machine reach its remote at all?
pub fn probe(root: &str, remote: &str) -> Freshness {
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    match git_net(
        &tmp,
        &["ls-remote", "--quiet", "--", remote, "HEAD"],
        PROBE_TIMEOUT,
    ) {
        Ok(()) => Freshness::new(
            root,
            State::OnDemand,
            "",
            "Cloned when an agent starts; the remote answers.",
        ),
        Err(e) => Freshness::new(
            root,
            State::FetchFailed,
            "",
            format!("Can't reach the git remote: {e}"),
        ),
    }
}

/// Whether the main folder may change now: agents that work directly in it (no worktree
/// isolation) must not have files replaced under them.
pub fn may_update(root: &str) -> bool {
    let state = crate::tasks::load(root);
    state.board.settings.isolation == "worktree"
        || !state
            .tasks
            .iter()
            .any(|t| matches!(t.agent.as_str(), "running" | "blocked"))
}

/// The last answer per project folder (`~/.tcon/host/code-status.json`).
#[derive(Clone, Debug)]
pub struct Store {
    pub path: PathBuf,
}

impl Store {
    pub fn default_for(home: &Path) -> Self {
        Self {
            path: home.join(".tcon").join("host").join("code-status.json"),
        }
    }

    pub fn load(&self) -> BTreeMap<String, Freshness> {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn change(&self, f: impl FnOnce(&mut BTreeMap<String, Freshness>)) -> Result<(), String> {
        static WRITE: Mutex<()> = Mutex::new(());
        let _g = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.load();
        f(&mut all);
        fs::create_dir_all(self.path.parent().unwrap_or(Path::new(".")))
            .map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    /// Keep `f`. `true` when it is a problem the user hasn't been told about: the same kind of
    /// problem is news only once, until the project was fine again.
    pub fn record(&self, f: &Freshness) -> bool {
        let mut news = false;
        let _ = self.change(|all| {
            let before = all.get(&f.root);
            let mut keep = f.clone();
            // "busy" only postpones: it neither ends nor repeats an earlier problem.
            if f.reason == "busy"
                && let Some(b) = before.filter(|b| b.problem())
            {
                keep = b.clone();
            }
            news = f.problem()
                && !before
                    .is_some_and(|b| b.problem() && b.state == f.state && b.reason == f.reason);
            all.insert(f.root.clone(), keep);
        });
        news
    }

    /// Forget projects that are gone.
    pub fn retain(&self, roots: &[String]) {
        if self.load().keys().any(|k| !roots.contains(k)) {
            let _ = self.change(|all| all.retain(|k, _| roots.contains(k)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    struct Env {
        base: PathBuf,
        here: PathBuf,
        other: PathBuf,
    }

    impl Drop for Env {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn commit(dir: &Path, file: &str, text: &str) {
        fs::write(dir.join(file), text).unwrap();
        sh(dir, &["add", file]);
        sh(dir, &["commit", "-q", "-m", file]);
    }

    /// `here` is the server's clone, `other` is where work gets pushed from.
    fn env() -> Env {
        let base = std::env::temp_dir().join(format!("tcon-freshen-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        sh(&base, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        sh(&base, &["clone", "-q", "origin.git", "other"]);
        let other = base.join("other");
        sh(&other, &["checkout", "-q", "-B", "main"]);
        commit(&other, "a.txt", "a");
        sh(&other, &["push", "-q", "origin", "main"]);
        sh(&base, &["clone", "-q", "origin.git", "here"]);
        let here = base.join("here");
        Env { base, here, other }
    }

    fn publish(e: &Env, file: &str, text: &str) {
        commit(&e.other, file, text);
        sh(&e.other, &["push", "-q", "origin", "main"]);
    }

    #[test]
    fn fast_forwards_a_clean_clone_and_ignores_the_board() {
        let e = env();
        assert_eq!(freshen(&e.here, true).state, State::Current);
        publish(&e, "b.txt", "b");
        fs::create_dir_all(e.here.join(".tcon")).unwrap();
        fs::write(e.here.join(".tcon/board.json"), "{}").unwrap();
        fs::write(e.here.join("notes.txt"), "untracked").unwrap();
        let f = freshen(&e.here, false);
        assert_eq!((f.reason.as_str(), f.behind), ("busy", 1));
        assert!(!f.problem() && !e.here.join("b.txt").exists());
        let f = freshen(&e.here, true);
        assert_eq!(f.state, State::Updated, "{}", f.message);
        assert!(e.here.join("b.txt").is_file() && e.here.join("notes.txt").is_file());
    }

    #[test]
    fn never_touches_uncommitted_unpushed_or_colliding_work() {
        let e = env();
        publish(&e, "b.txt", "b");
        // A tracked change.
        fs::write(e.here.join("a.txt"), "mine").unwrap();
        let f = freshen(&e.here, true);
        assert_eq!(f.reason, "dirty", "{}", f.message);
        assert_eq!(fs::read_to_string(e.here.join("a.txt")).unwrap(), "mine");
        sh(&e.here, &["checkout", "-q", "a.txt"]);
        // An untracked file the update would overwrite.
        fs::write(e.here.join("b.txt"), "mine").unwrap();
        let f = freshen(&e.here, true);
        assert_eq!(f.reason, "merge", "{}", f.message);
        assert_eq!(fs::read_to_string(e.here.join("b.txt")).unwrap(), "mine");
        fs::remove_file(e.here.join("b.txt")).unwrap();
        // A local commit.
        commit(&e.here, "c.txt", "c");
        let f = freshen(&e.here, true);
        assert_eq!((f.reason.as_str(), f.ahead, f.behind), ("diverged", 1, 1));
        assert!(!e.here.join("b.txt").exists() && e.here.join("c.txt").is_file());
        sh(&e.here, &["checkout", "-q", "-b", "local-only"]);
        assert_eq!(freshen(&e.here, true).reason, "no-upstream");
        sh(&e.here, &["checkout", "-q", "--detach"]);
        assert_eq!(freshen(&e.here, true).reason, "detached");
    }

    #[test]
    fn failures_are_reported_once_until_fixed() {
        let e = env();
        let store = Store::default_for(&e.base);
        let ok = freshen(&e.here, true);
        assert!(!store.record(&ok));
        sh(
            &e.here,
            &["remote", "set-url", "origin", "/nowhere/at/all.git"],
        );
        let f = freshen(&e.here, true);
        assert_eq!(f.state, State::FetchFailed, "{}", f.message);
        assert!(store.record(&f));
        assert!(!store.record(&f), "told already");
        assert!(!store.record(&ok));
        assert!(store.record(&f), "news again after it worked");
        assert_eq!(probe("/r", "/nowhere/at/all.git").state, State::FetchFailed);
        assert_eq!(freshen(&e.base, true).state, State::NotGit);
        store.retain(&[]);
        assert!(store.load().is_empty());
    }

    #[test]
    fn credentials_never_reach_the_message() {
        let m = reason_line("x\nfatal: Authentication failed for 'https://u:tok@h.io/a.git/'\n");
        assert!(m.contains("h.io/a.git") && !m.contains("tok"), "{m}");
    }
}
