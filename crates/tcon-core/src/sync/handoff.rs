//! "Send to host": move cards this machine holds to the host, their work included. The task
//! branches travel as a git bundle over the authenticated host API (never a push to the remote),
//! then the cards are queued for the host. A failure at any step leaves them here.
//!
//! [`send`] runs on this machine, [`probe`] and [`receive`] on the host. A card with a live
//! agent is refused: the app asks it to save and stops it first (`src/tasks/handoff.ts`).
//! The Claude transcript stays here; the host's agent continues from the card's progress log.
use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::remote::{HttpHost, load_config, sync_now, unpushed_warning};
use crate::agent::plans::task_stream_key;
use crate::machine;
use crate::process::git;
use crate::tasks::{self, Task, TaskPatch};

/// Largest bundle a handoff carries; more means the host is far behind the git remote.
pub const MAX_BUNDLE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    pub sha: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Sent {
    /// Cards now queued for the host (a whole plan stream travels together).
    pub ids: Vec<String>,
    pub branches: Vec<String>,
    /// What the host can't see (it clones from the git remote).
    pub warning: Option<String>,
}

/// A branch a handoff may write: `tcon/<id>`, the only kind tCon creates.
fn task_branch(name: &str) -> Result<&str, String> {
    match name.strip_prefix("tcon/") {
        Some(id)
            if !id.is_empty()
                && id.len() <= 64
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
        {
            Ok(name)
        }
        _ => Err(format!("not a tCon task branch: {name}")),
    }
}

fn commit_of(root: &str, rev: &str) -> Option<String> {
    let spec = format!("{rev}^{{commit}}");
    git(root, &["rev-parse", "--verify", "--quiet", &spec]).ok()
}

fn is_ancestor(root: &str, old: &str, new: &str) -> bool {
    git(root, &["merge-base", "--is-ancestor", old, new]).is_ok()
}

/// The folder a branch is checked out in (a task worktree, or the main checkout).
fn checked_out_in(root: &str, branch: &str) -> Option<String> {
    let out = git(root, &["worktree", "list", "--porcelain"]).ok()?;
    let want = format!("branch refs/heads/{branch}");
    let mut dir = None;
    for line in out.lines() {
        if let Some(d) = line.strip_prefix("worktree ") {
            dir = Some(d.to_string());
        } else if line == want {
            return dir.filter(|d| Path::new(d).exists());
        }
    }
    None
}

/// Uncommitted changes, the board itself not counted.
fn dirty(dir: &str) -> Result<bool, String> {
    let out = git(
        dir,
        &["status", "--porcelain", "--", ".", ":(exclude).tcon"],
    )?;
    Ok(!out.trim().is_empty())
}

/// The cards that must travel with `ids`: the open cards of their plan streams.
fn group<'a>(all: &'a [Task], ids: &[String]) -> Result<Vec<&'a Task>, String> {
    let mut out: Vec<&Task> = vec![];
    for id in ids {
        let t = all
            .iter()
            .find(|t| &t.id == id)
            .ok_or_else(|| format!("no task {id}"))?;
        if t.status == "done" {
            return Err(format!("{id} is done"));
        }
        // Queueing a finished card would have an agent work it again.
        if t.status == "review" && matches!(t.agent.as_str(), "" | "idle" | "done") {
            return Err(format!("{id} is waiting for review"));
        }
        let key = task_stream_key(t);
        let mates = all.iter().filter(|x| {
            x.id == t.id
                || (!key.is_empty()
                    && task_stream_key(x) == key
                    && !matches!(x.status.as_str(), "review" | "done"))
        });
        for m in mates {
            if !out.iter().any(|x| x.id == m.id) {
                out.push(m);
            }
        }
    }
    Ok(out)
}

/// Why a card can't leave this machine now.
fn refuse(t: &Task, me: &str) -> Result<(), String> {
    // Already waiting for the host is where it is going anyway.
    let there = t.agent == "queued" && t.runner() == machine::HOST;
    if !there && let Some(why) = machine::refuse_elsewhere(t, me) {
        return Err(why);
    }
    if matches!(
        t.agent.as_str(),
        "running" | "blocked" | "planning" | "limited"
    ) && machine::runs_here(t.runner(), me)
    {
        return Err(format!(
            "{} has an agent on this machine ({}): it has to save and stop first (send it from the app)",
            t.id, t.agent
        ));
    }
    Ok(())
}

/// The local branches the host needs for these cards, clean checkouts required.
fn branches(root: &str, all: &[Task], cards: &[&Task]) -> Result<Vec<Branch>, String> {
    let mut out: Vec<Branch> = vec![];
    let is_repo = git(root, &["rev-parse", "--git-dir"]).is_ok();
    if !is_repo {
        return Ok(out);
    }
    let own = |t: &Task| {
        let key = task_stream_key(t);
        let id = if key.is_empty() { &t.id } else { &key };
        let mut names = vec![format!("tcon/{id}")];
        if t.branch.starts_with("tcon/") && !names.contains(&t.branch) {
            names.push(t.branch.clone());
        }
        names
    };
    for t in cards {
        let mut names = own(t);
        let has_own = names.iter().any(|n| commit_of(root, n).is_some());
        // Started without a branch of its own: its work may sit in the shared checkout.
        let started = t.status == "in-progress" || t.agent == "interrupted";
        if started && !has_own && dirty(root)? {
            return Err(format!(
                "{} works in the shared checkout, which has uncommitted changes: they can't be sent. Commit them and push first",
                t.id
            ));
        }
        // Dependencies the host can't get from the git remote.
        for d in &t.depends {
            if let Some(dep) = all.iter().find(|x| &x.id == d) {
                names.extend(own(dep).into_iter().filter(|n| {
                    commit_of(root, n).is_some_and(|sha| !is_ancestor(root, &sha, "HEAD"))
                }));
            }
        }
        for name in names {
            if out.iter().any(|b| b.name == name) || task_branch(&name).is_err() {
                continue;
            }
            let Some(sha) = commit_of(root, &name) else {
                continue;
            };
            if let Some(dir) = checked_out_in(root, &name)
                && dirty(&dir)?
            {
                return Err(format!(
                    "{dir} has uncommitted changes: commit them before sending {}",
                    t.id
                ));
            }
            out.push(Branch { name, sha });
        }
    }
    Ok(out)
}

/// A bundle file that is removed again.
struct TempFile(PathBuf);

impl TempFile {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        Self(std::env::temp_dir().join(format!("tcon-{tag}-{}-{nanos}.bundle", std::process::id())))
    }
    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The commits of `branches` the host doesn't have (`have`: tips it does), as a bundle; `None`
/// when it has them all.
pub fn bundle(root: &str, branches: &[Branch], have: &[String]) -> Result<Option<Vec<u8>>, String> {
    let known: Vec<String> = have
        .iter()
        .filter(|h| h.chars().all(|c| c.is_ascii_hexdigit()) && commit_of(root, h).is_some())
        .map(|h| format!("^{h}"))
        .collect();
    let mut new = vec![];
    for b in branches {
        let mut args = vec!["rev-list", "--count", &b.sha];
        args.extend(known.iter().map(String::as_str));
        if git(root, &args)? != "0" {
            new.push(format!("refs/heads/{}", task_branch(&b.name)?));
        }
    }
    if new.is_empty() {
        return Ok(None);
    }
    let file = TempFile::new("send");
    let path = file.path();
    let mut args = vec!["bundle", "create", &path];
    args.extend(new.iter().map(String::as_str));
    args.extend(known.iter().map(String::as_str));
    git(root, &args)?;
    let bytes = std::fs::read(&file.0).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err(format!(
            "the work to send is {} MB, over the {} MB limit: push the base branch and let the host update first",
            bytes.len() / (1024 * 1024),
            MAX_BUNDLE_BYTES / (1024 * 1024)
        ));
    }
    Ok(Some(bytes))
}

/// Host side: commits this checkout already has, so the sender can leave them out.
pub fn probe(root: &str) -> Vec<String> {
    let mut have: Vec<String> = commit_of(root, "HEAD").into_iter().collect();
    if let Ok(out) = git(
        root,
        &[
            "for-each-ref",
            "--count=100",
            "--sort=-committerdate",
            "--format=%(objectname)",
            "refs/heads",
            "refs/remotes",
        ],
    ) {
        have.extend(out.lines().map(str::to_string));
    }
    have.sort();
    have.dedup();
    have
}

/// Host side: take the branches in. Fast-forward only, and either every branch moves or none:
/// a diverged branch, a missing base or a dirty worktree is an error.
pub fn receive(root: &str, branches: &[Branch], bundle: Option<&[u8]>) -> Result<(), String> {
    for b in branches {
        task_branch(&b.name)?;
        if b.sha.len() < 40 || !b.sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("bad commit id for {}", b.name));
        }
    }
    let staged = |name: &str| format!("refs/tcon/handoff/{name}");
    if let Some(bytes) = bundle {
        if bytes.len() > MAX_BUNDLE_BYTES {
            return Err("the bundle is too large".into());
        }
        let file = TempFile::new("receive");
        std::fs::write(&file.0, bytes).map_err(|e| e.to_string())?;
        let path = file.path();
        git(root, &["bundle", "verify", &path]).map_err(|e| {
            format!("the host lacks a commit the work is based on: push it, then try again ({e})")
        })?;
        let heads = git(root, &["bundle", "list-heads", &path])?;
        for b in branches {
            let full = format!("refs/heads/{}", b.name);
            if heads.lines().any(|l| l.ends_with(&format!(" {full}"))) {
                let spec = format!("+{full}:{}", staged(&b.name));
                git(root, &["fetch", "--quiet", "--no-tags", &path, &spec])?;
            }
        }
    }
    let outcome = apply(root, branches);
    for b in branches {
        let _ = git(root, &["update-ref", "-d", &staged(&b.name)]);
    }
    outcome
}

fn apply(root: &str, branches: &[Branch]) -> Result<(), String> {
    // Check everything first: (branch, old tip, the folder to fast-forward).
    let mut moves: Vec<(&Branch, Option<String>, Option<String>)> = vec![];
    for b in branches {
        if commit_of(root, &b.sha).is_none() {
            return Err(format!("the host did not get the commits of {}", b.name));
        }
        let old = commit_of(root, &format!("refs/heads/{}", b.name));
        let dir = match &old {
            // Already there, or the host is further along.
            Some(old) if old == &b.sha || is_ancestor(root, &b.sha, old) => continue,
            Some(old) if !is_ancestor(root, old, &b.sha) => {
                return Err(format!(
                    "{} has diverged on the host: merge or delete one side first",
                    b.name
                ));
            }
            Some(_) => checked_out_in(root, &b.name),
            None => None,
        };
        if let Some(d) = &dir
            && dirty(d)?
        {
            return Err(format!("the host's {d} has uncommitted changes"));
        }
        moves.push((b, old, dir));
    }
    for (b, old, dir) in moves {
        match dir {
            Some(d) => git(&d, &["merge", "--quiet", "--ff-only", &b.sha])?,
            None => git(
                root,
                &[
                    "update-ref",
                    &format!("refs/heads/{}", b.name),
                    &b.sha,
                    // The expected old value: nothing may have moved it in between.
                    old.as_deref()
                        .unwrap_or("0000000000000000000000000000000000000000"),
                ],
            )?,
        };
    }
    Ok(())
}

/// Stamp the cards for the host; returns what to put back if the sync fails.
fn queue_for_host(
    root: &str,
    cards: &[&Task],
    log: &str,
) -> Result<Vec<(String, TaskPatch)>, String> {
    let mut undo = vec![];
    for t in cards {
        undo.push((
            t.id.clone(),
            TaskPatch {
                agent: Some(t.agent.clone()),
                runner: Some(t.runner().to_string()),
                log: Some("Sending to the host failed: the card stays here".into()),
                ..TaskPatch::default()
            },
        ));
        // A card cut off by the time window resumes a session the host doesn't have.
        let schedule = (t.schedule() == "paused").then(|| "window".to_string());
        tasks::update(
            root,
            &t.id,
            TaskPatch {
                agent: Some("queued".into()),
                runner: Some(machine::HOST.into()),
                pane_id: Some(String::new()),
                schedule,
                log: Some(log.to_string()),
                ..TaskPatch::default()
            },
        )?;
    }
    let board = tasks::load(root).board;
    let mut queue = board.run_queue.clone();
    for t in cards {
        if !queue.contains(&t.id) {
            queue.push(t.id.clone());
        }
    }
    if queue != board.run_queue {
        tasks::set_queue(root, queue, None)?;
    }
    Ok(undo)
}

/// Move `ids` (and the rest of their streams) to the configured host.
pub fn send(root: &Path, ids: &[String]) -> Result<Sent, String> {
    let dir = root.to_string_lossy().into_owned();
    let me = machine::me();
    if me == machine::HOST {
        return Err("this already is the host".into());
    }
    let cfg = load_config().ok_or("no host configured")?;
    // First sync: the host knows the cards, and ids are final.
    let report = sync_now(root, false)?;
    let ids: Vec<String> = ids
        .iter()
        .map(|id| {
            report
                .renumbered
                .iter()
                .find(|(old, _)| old == id)
                .map_or(id, |(_, new)| new)
                .clone()
        })
        .collect();
    let (all, _) = tasks::read_tasks(&dir);
    let cards = group(&all, &ids)?;
    for t in &cards {
        refuse(t, &me)?;
        let rel = format!(".tcon/tasks/{}.md", t.id);
        if report.conflicts.contains(&rel) || report.skipped.iter().any(|(p, _)| *p == rel) {
            return Err(format!("{} did not sync cleanly; resolve that first", t.id));
        }
    }
    let branches = branches(&dir, &all, &cards)?;
    let host_root = super::engine::load_state(root).host_root;
    if !branches.is_empty() {
        let host = HttpHost::new(cfg);
        let wait = std::time::Duration::from_secs(180);
        let probed = host.rpc("handoff_probe", &json!({"root": host_root}))?;
        let have: Vec<String> =
            serde_json::from_value(probed["have"].clone()).map_err(|e| e.to_string())?;
        let packed = bundle(&dir, &branches, &have)?.map(|b| STANDARD.encode(b));
        host.rpc_within(
            "handoff_receive",
            &json!({"root": host_root, "branches": branches, "bundle": packed}),
            wait,
        )?;
    }
    let names: Vec<String> = branches.iter().map(|b| b.name.clone()).collect();
    let carried = if names.is_empty() {
        "no branch to carry".to_string()
    } else {
        format!("{} carries the work so far", names.join(", "))
    };
    let log = format!(
        "Sent to the host from {}: {carried}; continue from this log",
        machine::describe(&me)
    );
    let undo = queue_for_host(&dir, &cards, &log)?;
    if let Err(e) = sync_now(root, false) {
        for (id, patch) in undo {
            let _ = tasks::update(&dir, &id, patch);
        }
        return Err(e);
    }
    Ok(Sent {
        ids: cards.iter().map(|t| t.id.clone()).collect(),
        branches: names,
        warning: unpushed_warning(root),
    })
}

#[cfg(test)]
mod tests;
