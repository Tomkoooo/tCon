//! Git worktrees for task agents (board setting `isolation: worktree`): each agent works on
//! its own branch `tcon/<task id>` in `~/.tcon/worktrees/<project>-<hash>/<task id>`, outside
//! the repository so it never shows up in `git status`. Uses the git CLI (`process.rs`).
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::process::{git, run};

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AgentWorktree {
    pub path: String,
    pub branch: String,
    /// The branch the worktree was created from (the main checkout's branch).
    pub base: String,
    /// Dependency branches the worktree was started from (unmerged `tcon/T-n` branches).
    #[serde(default)]
    pub from: Vec<String>,
}

fn valid_task_id(id: &str) -> Result<&str, String> {
    if !id.is_empty()
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Ok(id)
    } else {
        Err(format!("invalid task id: {id}"))
    }
}

/// Only branches this module creates may be merged / deleted through it.
fn valid_branch(b: &str) -> Result<&str, String> {
    match b.strip_prefix("tcon/") {
        Some(id) if valid_task_id(id).is_ok() => Ok(b),
        _ => Err(format!("not a tCon task branch: {b}")),
    }
}

/// FNV-1a, so the folder name is stable across runs and platforms.
fn fnv(s: &str) -> u32 {
    s.bytes().fold(0x811c9dc5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x01000193)
    })
}

pub fn worktree_dir(home: &Path, root: &str, task_id: &str) -> PathBuf {
    let root = root.trim_end_matches('/');
    let name: String = Path::new(root)
        .file_name()
        .map(|s| {
            s.to_string_lossy()
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        })
        .unwrap_or_else(|| "project".into());
    home.join(".tcon")
        .join("worktrees")
        .join(format!("{name}-{:08x}", fnv(root)))
        .join(task_id)
}

fn top_level(root: &str) -> Result<String, String> {
    git(root, &["rev-parse", "--show-toplevel"])
}

/// Dependency branches that exist and aren't merged into the main checkout yet.
fn unmerged_deps(top: &str, deps: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for d in deps {
        if valid_branch(d).is_err() || out.contains(d) {
            continue;
        }
        let exists = git(
            top,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{d}"),
            ],
        )
        .is_ok();
        if exists && !merged_into_head(top, d) {
            out.push(d.clone());
        }
    }
    out
}

/// Create (or reuse) the worktree of a task. A new worktree starts from the main checkout's
/// HEAD, or, when the task depends on tasks whose `tcon/T-n` branches aren't merged yet, from
/// the first of those branches with the others merged in, so the dependency code is there.
pub fn add(
    home: &Path,
    root: &str,
    task_id: &str,
    deps: &[String],
) -> Result<AgentWorktree, String> {
    let id = valid_task_id(task_id)?;
    let top = top_level(root).map_err(|_| {
        "This project isn't a git repository, so agents can't get their own worktree.".to_string()
    })?;
    let base = git(&top, &["symbolic-ref", "--short", "HEAD"]).unwrap_or_else(|_| "HEAD".into());
    let branch = format!("tcon/{id}");
    let dir = worktree_dir(home, &top, id);
    let path = dir.to_string_lossy().into_owned();
    if dir.join(".git").exists() {
        return Ok(AgentWorktree {
            path,
            branch,
            base,
            from: vec![],
        });
    }
    std::fs::create_dir_all(dir.parent().unwrap_or(&dir)).map_err(|e| e.to_string())?;
    let _ = git(&top, &["worktree", "prune"]);
    let exists = git(
        &top,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok();
    if exists {
        git(&top, &["worktree", "add", &path, &branch])?;
        return Ok(AgentWorktree {
            path,
            branch,
            base,
            from: vec![],
        });
    }
    let from = unmerged_deps(&top, deps);
    let start = from.first().map(String::as_str).unwrap_or("HEAD");
    git(&top, &["worktree", "add", "-b", &branch, &path, start])?;
    for dep in from.iter().skip(1) {
        if let Err(e) = git(&path, &["merge", "--no-ff", "--no-edit", dep]) {
            let _ = git(&path, &["merge", "--abort"]);
            let _ = git(&top, &["worktree", "remove", "--force", &path]);
            let _ = git(&top, &["branch", "-D", &branch]);
            let _ = git(&top, &["worktree", "prune"]);
            return Err(format!(
                "The dependencies {} and {dep} conflict with each other, so {id} can't start from them: {e}",
                from[0]
            ));
        }
    }
    Ok(AgentWorktree {
        path,
        branch,
        base,
        from,
    })
}

fn is_clean(path: &str) -> Result<bool, String> {
    Ok(git(path, &["status", "--porcelain"])?.trim().is_empty())
}

fn merged_into_head(top: &str, branch: &str) -> bool {
    git(top, &["merge-base", "--is-ancestor", branch, "HEAD"]).is_ok()
}

fn ref_exists(top: &str, r: &str) -> bool {
    git(top, &["rev-parse", "--verify", "--quiet", r]).is_ok()
}

fn has_origin(top: &str) -> bool {
    git(top, &["remote", "get-url", "origin"]).is_ok()
}

/// Best effort `git fetch --prune origin`, so merge checks see what landed on GitHub (and
/// remote branches GitHub deleted after the merge disappear). Offline it just does nothing.
fn fetch(top: &str) {
    if has_origin(top) {
        let _ = git(top, &["fetch", "--prune", "--quiet", "origin"]);
    }
}

/// Where a task branch can have landed: the main checkout's HEAD, the local and remote default
/// branches. The local base may be far behind `origin/<base>` (nobody pulled), so both count.
pub(crate) fn merge_targets(top: &str) -> Vec<String> {
    let mut out = vec!["HEAD".to_string()];
    let mut push = |r: String| {
        if !out.contains(&r) && ref_exists(top, &r) {
            out.push(r);
        }
    };
    if let Ok(cur) = git(top, &["symbolic-ref", "--short", "HEAD"]) {
        push(format!("refs/remotes/origin/{cur}"));
    }
    if let Ok(def) = git(
        top,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    ) {
        push(def);
    }
    for b in ["main", "master"] {
        push(format!("refs/heads/{b}"));
        push(format!("refs/remotes/origin/{b}"));
    }
    out
}

fn short_ref(r: &str) -> &str {
    r.strip_prefix("refs/heads/")
        .or_else(|| r.strip_prefix("refs/remotes/"))
        .unwrap_or(r)
}

/// Is `rev` merged into one of `targets`? Returns where: a plain merge / fast-forward
/// (ancestor), or a squash merge (the branch's whole diff already is one commit there: a
/// virtual squash commit on the merge base is checked with `git cherry`).
pub(crate) fn merged_where(top: &str, rev: &str, targets: &[String]) -> Option<String> {
    for t in targets {
        if git(top, &["merge-base", "--is-ancestor", rev, t]).is_ok() {
            return Some(short_ref(t).to_string());
        }
    }
    let tree = git(top, &["rev-parse", &format!("{rev}^{{tree}}")]).ok()?;
    for t in targets {
        let Ok(mb) = git(top, &["merge-base", t, rev]) else {
            continue;
        };
        if git(top, &["rev-parse", &format!("{mb}^{{tree}}")])
            .ok()
            .as_deref()
            == Some(tree.as_str())
        {
            continue; // no changes at all: covered by the ancestor check
        }
        let Ok(squash) = git(
            top,
            &[
                "-c",
                "user.name=tcon",
                "-c",
                "user.email=tcon@localhost",
                "commit-tree",
                &tree,
                "-p",
                &mb,
                "-m",
                "tcon squash check",
            ],
        ) else {
            continue;
        };
        if git(top, &["cherry", t, &squash])
            .map(|o| o.trim().starts_with('-'))
            .unwrap_or(false)
        {
            return Some(format!("{} (squash)", short_ref(t)));
        }
    }
    None
}

/// Delete `origin/<branch>` when it exists and its tip is merged (or the PR said merged).
fn delete_remote_if_merged(top: &str, branch: &str, targets: &[String], merged_pr: bool) -> bool {
    let rref = format!("refs/remotes/origin/{branch}");
    if !ref_exists(top, &rref) || !(merged_pr || merged_where(top, &rref, targets).is_some()) {
        return false;
    }
    git(top, &["push", "--quiet", "origin", "--delete", branch]).is_ok() || !ref_exists(top, &rref)
}

/// Remove a task worktree and its branch. Without `force` it refuses when the worktree has
/// uncommitted changes or the branch isn't merged (into HEAD, the local or the remote default
/// branch, squash merges included; `merged_pr` = GitHub says its pull request was merged).
/// With `via` (the merged pull request's head, e.g. an integration branch), `merged_pr` only
/// counts when the branch is contained in `via`. A merged branch is also deleted on origin.
/// `force` never deletes the remote branch.
pub fn remove(
    root: &str,
    path: &str,
    branch: &str,
    force: bool,
    merged_pr: bool,
    via: Option<&str>,
) -> Result<String, String> {
    let branch = valid_branch(branch)?;
    let top = top_level(root)?;
    fetch(&top);
    let merged_pr = merged_pr
        && match via {
            None => true,
            Some(v) => {
                valid_branch(v).is_ok()
                    && [
                        format!("refs/heads/{v}"),
                        format!("refs/remotes/origin/{v}"),
                    ]
                    .iter()
                    .any(|r| {
                        ref_exists(&top, r)
                            && git(&top, &["merge-base", "--is-ancestor", branch, r]).is_ok()
                    })
            }
        };
    remove_fetched(&top, path, branch, force, merged_pr)
}

fn remove_fetched(
    top: &str,
    path: &str,
    branch: &str,
    force: bool,
    merged_pr: bool,
) -> Result<String, String> {
    let wt_exists = !path.is_empty() && Path::new(path).join(".git").exists();
    let targets = merge_targets(top);
    let local = ref_exists(top, &format!("refs/heads/{branch}"));
    let merged = if local {
        merged_where(top, branch, &targets)
    } else {
        Some("nothing to check".into())
    };
    if !force {
        if wt_exists && !is_clean(path)? {
            return Err("The worktree has uncommitted changes.".into());
        }
        if merged.is_none() && !merged_pr {
            return Err(format!(
                "{branch} isn't merged into {} yet.",
                targets
                    .iter()
                    .map(|t| short_ref(t))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    if wt_exists {
        if force {
            git(top, &["worktree", "remove", "--force", path])?;
        } else {
            git(top, &["worktree", "remove", path])?;
        }
    }
    // Verified above (or forced): -D also covers squash merges and merges only on origin.
    let _ = git(top, &["branch", "-D", branch]);
    let _ = git(top, &["worktree", "prune"]);
    let remote = (merged.is_some() || merged_pr)
        && delete_remote_if_merged(top, branch, &targets, merged_pr);
    Ok(format!(
        "Removed the worktree and {branch}{}.",
        if remote { " (also on origin)" } else { "" }
    ))
}

#[derive(Serialize, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeEntry {
    pub branch: String,
    /// Worktree folder ("" = branch without a worktree).
    pub path: String,
    /// Registered with `git worktree` (false + path = a leftover folder).
    pub registered: bool,
    pub local: bool,
    /// `origin/<branch>` exists.
    pub remote: bool,
    /// Where it is merged ("main", "origin/main (squash)"), None = not merged.
    pub merged: Option<String>,
    pub dirty: bool,
    pub size_kb: u64,
    /// Committer date of the branch tip (ISO 8601).
    pub last_commit: String,
    /// Checked out in the main checkout: never removed.
    pub current: bool,
}

/// Same file system path, symlinks resolved (`/var` vs `/private/var` on macOS).
fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

fn dir_size_kb(path: &str) -> u64 {
    // `du` doesn't follow symlinks (a shared node_modules isn't counted).
    std::process::Command::new("du")
        .args(["-sk", path])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok())
        })
        .unwrap_or(0)
}

/// Every tCon worktree and `tcon/*` branch of a project (local and on origin), with size and
/// merged state. Fetches first.
pub fn list(home: &Path, root: &str, sizes: bool) -> Result<Vec<WorktreeEntry>, String> {
    let top = top_level(root)?;
    fetch(&top);
    let _ = git(&top, &["worktree", "prune"]);
    let targets = merge_targets(&top);
    let current = git(&top, &["symbolic-ref", "--short", "HEAD"]).unwrap_or_default();
    let mut out: Vec<WorktreeEntry> = vec![];
    // Registered worktrees on tcon/* branches.
    let porcelain = git(&top, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    let mut wt_path = String::new();
    for line in porcelain.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            wt_path = p.to_string();
        } else if let Some(b) = line
            .strip_prefix("branch refs/heads/")
            .filter(|b| valid_branch(b).is_ok() && !same_path(Path::new(&wt_path), Path::new(&top)))
        {
            out.push(WorktreeEntry {
                branch: b.into(),
                path: wt_path.clone(),
                registered: true,
                ..Default::default()
            });
        }
    }
    // Leftover folders in ~/.tcon/worktrees/<project>-<hash>/.
    let proj_dir = worktree_dir(home, &top, "x")
        .parent()
        .map(Path::to_path_buf);
    if let Some(Ok(rd)) = proj_dir.as_ref().map(std::fs::read_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let ps = p.to_string_lossy().to_string();
            if out.iter().any(|w| same_path(Path::new(&w.path), &p)) {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            out.push(WorktreeEntry {
                branch: format!("tcon/{name}"),
                path: ps,
                registered: false,
                ..Default::default()
            });
        }
    }
    // Branches without a worktree, local and remote.
    let locals = git(
        &top,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/tcon/",
        ],
    )
    .unwrap_or_default();
    for b in locals
        .lines()
        .map(str::trim)
        .filter(|b| valid_branch(b).is_ok())
    {
        if !out.iter().any(|w| w.branch == b && w.registered) {
            out.push(WorktreeEntry {
                branch: b.into(),
                ..Default::default()
            });
        }
    }
    let remotes = git(
        &top,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/remotes/origin/tcon/",
        ],
    )
    .unwrap_or_default();
    for b in remotes
        .lines()
        .filter_map(|l| l.trim().strip_prefix("origin/"))
        .filter(|b| valid_branch(b).is_ok())
    {
        if !out.iter().any(|w| w.branch == b) {
            out.push(WorktreeEntry {
                branch: b.into(),
                ..Default::default()
            });
        }
    }
    for w in out.iter_mut() {
        w.local = ref_exists(&top, &format!("refs/heads/{}", w.branch));
        w.remote = ref_exists(&top, &format!("refs/remotes/origin/{}", w.branch));
        w.current = w.local && w.branch == current;
        let rev = if w.local {
            format!("refs/heads/{}", w.branch)
        } else {
            format!("refs/remotes/origin/{}", w.branch)
        };
        if w.local || w.remote {
            w.merged = merged_where(&top, &rev, &targets);
            w.last_commit = git(&top, &["log", "-1", "--format=%cI", &rev]).unwrap_or_default();
        }
        if w.registered && Path::new(&w.path).join(".git").exists() {
            w.dirty = !is_clean(&w.path).unwrap_or(false);
        }
        if sizes && !w.path.is_empty() {
            w.size_kb = dir_size_kb(&w.path);
        }
    }
    out.sort_by(|a, b| a.branch.cmp(&b.branch));
    Ok(out)
}

#[derive(Serialize, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanReport {
    pub removed: Vec<String>,
    /// (branch, reason) for merged entries that were left alone.
    pub skipped: Vec<(String, String)>,
    pub freed_kb: u64,
}

/// Remove every merged, clean tCon worktree and branch (locally and on origin). Never touches
/// unmerged or dirty work, the main checkout's branch, leftover folders or `keep` (branches a
/// live agent uses).
pub fn clean_merged(home: &Path, root: &str, keep: &[String]) -> Result<CleanReport, String> {
    let top = top_level(root)?;
    let entries = list(home, &top, true)?;
    let mut rep = CleanReport::default();
    for w in entries {
        if w.merged.is_none() {
            continue;
        }
        if !w.registered && !w.path.is_empty() {
            continue; // a leftover folder: only removed by hand
        }
        if w.current || keep.contains(&w.branch) {
            rep.skipped.push((w.branch, "in use".into()));
            continue;
        }
        if w.dirty {
            rep.skipped.push((w.branch, "uncommitted changes".into()));
            continue;
        }
        match remove_fetched(&top, &w.path, &w.branch, false, false) {
            Ok(_) => {
                rep.freed_kb += w.size_kb;
                rep.removed.push(w.branch);
            }
            Err(e) => rep.skipped.push((w.branch, e)),
        }
    }
    Ok(rep)
}

/// Delete a leftover folder in the project's `~/.tcon/worktrees/<project>-<hash>/` that git no
/// longer knows as a worktree. Refuses anything else.
pub fn remove_leftover(home: &Path, root: &str, path: &str) -> Result<String, String> {
    let top = top_level(root)?;
    let proj = worktree_dir(home, &top, "x")
        .parent()
        .map(Path::to_path_buf)
        .ok_or("no worktree folder")?;
    let p = Path::new(path);
    let canon = |x: &Path| x.canonicalize().map_err(|e| e.to_string());
    if canon(p.parent().ok_or("bad path")?)? != canon(&proj)? || p.file_name().is_none() {
        return Err("Not a tCon worktree folder of this project.".into());
    }
    let _ = git(&top, &["worktree", "prune"]);
    let registered = git(&top, &["worktree", "list", "--porcelain"])
        .unwrap_or_default()
        .lines()
        .any(|l| {
            l.strip_prefix("worktree ")
                .is_some_and(|w| same_path(Path::new(w), p))
        });
    if registered {
        return Err(
            "This folder is a live git worktree; remove it with its branch instead.".into(),
        );
    }
    std::fs::remove_dir_all(p).map_err(|e| e.to_string())?;
    Ok(format!("Deleted {path}."))
}

/// Fetch and fast-forward the main checkout's branch to `origin/<branch>` when it is clean
/// (after a pull request merged). Never merges or forces anything.
pub fn sync_base(root: &str) -> Result<String, String> {
    let top = top_level(root)?;
    if !has_origin(&top) {
        return Ok("No origin remote.".into());
    }
    fetch(&top);
    let base = git(&top, &["symbolic-ref", "--short", "HEAD"])
        .map_err(|_| "The main checkout isn't on a branch.".to_string())?;
    let up = format!("refs/remotes/origin/{base}");
    if !ref_exists(&top, &up) {
        return Ok(format!("origin/{base} doesn't exist."));
    }
    if git(&top, &["merge-base", "--is-ancestor", &up, "HEAD"]).is_ok() {
        return Ok(format!("{base} is up to date."));
    }
    if !is_clean(&top)? {
        return Ok(format!(
            "{base} is behind origin/{base} but has uncommitted changes: pull when ready."
        ));
    }
    match git(&top, &["merge", "--ff-only", "--quiet", &up]) {
        Ok(_) => Ok(format!("Fast-forwarded {base} to origin/{base}.")),
        Err(_) => Ok(format!(
            "{base} diverged from origin/{base}: pull when ready."
        )),
    }
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PrState {
    /// OPEN | MERGED | CLOSED
    pub state: String,
    pub head: String,
}

/// State of a pull request (GitHub CLI).
pub fn pr_state(root: &str, url: &str) -> Result<PrState, String> {
    if !url.starts_with("https://") || url.chars().any(char::is_whitespace) {
        return Err(format!("not a pull request URL: {url}"));
    }
    let top = top_level(root)?;
    let args: Vec<String> = ["pr", "view", url, "--json", "state,headRefName"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let out = run("gh", &args, Some(&top), &Default::default())?;
    if !out.ok {
        return Err(format!("{}{}", out.stdout, out.stderr).trim().to_string());
    }
    let v: serde_json::Value = serde_json::from_str(&out.stdout).map_err(|e| e.to_string())?;
    Ok(PrState {
        state: v["state"].as_str().unwrap_or("").to_ascii_uppercase(),
        head: v["headRefName"].as_str().unwrap_or("").to_string(),
    })
}

/// Does this GitHub workflow run on a push to every branch (so each pushed task branch runs CI)?
pub fn push_runs_on_all_branches(yaml: &str) -> bool {
    let lines: Vec<&str> = yaml
        .lines()
        .map(|l| l.split(" #").next().unwrap_or(l))
        .collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let Some(on_i) = lines.iter().position(|l| {
        indent(l) == 0
            && (l.starts_with("on:") || l.starts_with("\"on\":") || l.starts_with("'on':"))
    }) else {
        return false;
    };
    let inline = lines[on_i]
        .split_once(':')
        .map(|x| x.1.trim())
        .unwrap_or("");
    if !inline.is_empty() {
        // `on: push` / `on: [push, pull_request]`
        return inline
            .trim_matches(|c| c == '[' || c == ']')
            .split(',')
            .any(|e| e.trim().trim_matches(|c| c == '"' || c == '\'') == "push");
    }
    let block: Vec<&str> = lines[on_i + 1..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent(l) > 0)
        .copied()
        .collect();
    let Some(pi) = block
        .iter()
        .position(|l| l.trim_start().starts_with("push:"))
    else {
        return false;
    };
    let p_ind = indent(block[pi]);
    let rest = block[pi].trim_start()["push:".len()..].trim();
    if !rest.is_empty() && rest != "{}" && rest != "null" && rest != "~" {
        return false;
    }
    let body: Vec<&str> = block[pi + 1..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent(l) > p_ind)
        .copied()
        .filter(|l| !l.trim().is_empty())
        .collect();
    let has = |k: &str| body.iter().any(|l| l.trim_start().starts_with(k));
    if has("branches-ignore:") {
        return true;
    }
    if !has("branches:") {
        // Only tags or paths? Tags alone never match a branch push.
        return !has("tags:");
    }
    body.iter().any(|l| {
        let t = l
            .trim_start()
            .trim_start_matches("branches:")
            .trim()
            .trim_start_matches('-')
            .trim();
        t.contains("\"**\"")
            || t.contains("'**'")
            || t == "**"
            || t.contains("\"*\"")
            || t.contains("'*'")
            || t == "*"
            || t == "[\"**\"]"
            || t == "['**']"
    })
}

/// A warning when a workflow in `.github/workflows` runs CI on pushes to every branch.
pub fn ci_warning(root: &str) -> Result<Option<String>, String> {
    let top = top_level(root)?;
    let dir = Path::new(&top).join(".github").join("workflows");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Ok(None);
    };
    let mut hits: Vec<String> = rd
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x == "yml" || x == "yaml")
        })
        .filter(|e| {
            std::fs::read_to_string(e.path())
                .map(|t| push_runs_on_all_branches(&t))
                .unwrap_or(false)
        })
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    hits.sort();
    Ok((!hits.is_empty()).then(|| format!(
        "{} run{} CI on a push to every branch, so each pushed task branch runs CI (twice with a pull request). Limit `on: push` to the default branch and keep `pull_request`.",
        hits.join(", "),
        if hits.len() == 1 { "s" } else { "" }
    )))
}

/// Merge a task branch into the main checkout's current branch (no fast-forward, so the
/// task stays one unit in history). Aborts and reports on conflicts.
pub fn merge(root: &str, branch: &str, requires: &[String]) -> Result<String, String> {
    let branch = valid_branch(branch)?;
    let top = top_level(root)?;
    let pending = unmerged_deps(&top, requires);
    if !pending.is_empty() {
        return Err(format!(
            "{branch} builds on {}, which isn't merged yet. Merge that first (otherwise its commits land twice), then this one.",
            pending.join(", ")
        ));
    }
    if !is_clean(&top)? {
        return Err("Commit or stash the changes in the main checkout first.".into());
    }
    match git(&top, &["merge", "--no-ff", "--no-edit", branch]) {
        Ok(out) => Ok(out),
        Err(e) => {
            let _ = git(&top, &["merge", "--abort"]);
            Err(format!("Merge failed and was aborted: {e}"))
        }
    }
}

/// Push the task branch and open a pull request with the GitHub CLI. Returns its URL.
pub fn open_pr(root: &str, branch: &str, title: &str) -> Result<String, String> {
    let branch = valid_branch(branch)?;
    let top = top_level(root)?;
    git(&top, &["push", "-u", "origin", branch])?;
    let args: Vec<String> = ["pr", "create", "--head", branch, "--title", title, "--fill"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let out = run("gh", &args, Some(&top), &Default::default())?;
    let text = format!("{}{}", out.stdout, out.stderr);
    if !out.ok && !text.contains("already exists") {
        return Err(text.trim().to_string());
    }
    Ok(text
        .split_whitespace()
        .find(|w| w.starts_with("https://"))
        .unwrap_or("")
        .to_string())
}

/// State of the pull request whose head is `branch` (`OPEN`, `MERGED` or `CLOSED`), via `gh`.
pub fn branch_pr_state(root: &str, branch: &str) -> Result<String, String> {
    let branch = valid_branch(branch)?;
    let top = top_level(root)?;
    let args: Vec<String> = ["pr", "view", branch, "--json", "state", "-q", ".state"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let out = run("gh", &args, Some(&top), &Default::default())?;
    if !out.ok {
        return Err(format!("{}{}", out.stdout, out.stderr).trim().to_string());
    }
    Ok(out.stdout.trim().to_string())
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Integration {
    pub path: String,
    pub branch: String,
    pub base: String,
    /// Task branches merged into the integration branch.
    pub merged: Vec<String>,
    /// Task branches that conflicted (left out), with git's message.
    pub conflicts: Vec<(String, String)>,
}

/// Review agent: a fresh worktree `tcon/integration-<stamp>` from the main checkout's branch
/// with the given task branches merged in order (`--no-ff`). A branch that conflicts is aborted
/// and reported, so the review agent (or a fix task) deals with it.
pub fn integrate_prepare(
    home: &Path,
    root: &str,
    branches: &[String],
    stamp: &str,
) -> Result<Integration, String> {
    if branches.is_empty() {
        return Err("Nothing to integrate.".into());
    }
    for b in branches {
        valid_branch(b)?;
    }
    let top = top_level(root).map_err(|_| "This project isn't a git repository.".to_string())?;
    let name = format!("integration-{}", valid_task_id(stamp)?);
    let wt = add(home, &top, &name, &[])?;
    let mut merged = vec![];
    let mut conflicts = vec![];
    for b in branches {
        match git(&wt.path, &["merge", "--no-ff", "--no-edit", b]) {
            Ok(_) => merged.push(b.clone()),
            Err(e) => {
                let _ = git(&wt.path, &["merge", "--abort"]);
                conflicts.push((b.clone(), e));
            }
        }
    }
    Ok(Integration {
        path: wt.path,
        branch: wt.branch,
        base: wt.base,
        merged,
        conflicts,
    })
}

/// Land a verified integration branch. `push-main`: a plain (never forced) push of the
/// branch to `origin/<base>`, then the main checkout's `<base>` is fast-forwarded when it is
/// clean. `branch`: push the branch and open a pull request. Returns a message (or the PR URL).
pub fn integrate_land(
    root: &str,
    branch: &str,
    target: &str,
    title: &str,
) -> Result<String, String> {
    let branch = valid_branch(branch)?;
    let top = top_level(root)?;
    match target {
        "push-main" => {
            let base = git(&top, &["symbolic-ref", "--short", "HEAD"])
                .map_err(|_| "The main checkout isn't on a branch.".to_string())?;
            git(&top, &["merge-base", "--is-ancestor", &base, branch]).map_err(|_| {
                format!("{branch} doesn't contain {base} (it moved on); integrate again.")
            })?;
            git(&top, &["push", "origin", &format!("{branch}:{base}")])?;
            if is_clean(&top)? && git(&top, &["merge", "--ff-only", branch]).is_ok() {
                Ok(format!(
                    "Pushed {branch} to origin/{base} and fast-forwarded {base}."
                ))
            } else {
                Ok(format!(
                    "Pushed {branch} to origin/{base}. The local {base} wasn't updated (uncommitted changes or diverged): pull when ready."
                ))
            }
        }
        "branch" => open_pr(root, branch, title),
        other => Err(format!("unknown review target: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn add_merge_remove_in_temp_repo() {
        let base = std::env::temp_dir().join(format!("tcon-wt-{}", uuid::Uuid::new_v4()));
        let repo = base.join("repo");
        let home = base.join("home");
        std::fs::create_dir_all(&repo).unwrap();
        sh(&repo, &["init", "-q", "-b", "main"]);
        sh(
            &repo,
            &[
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
        );
        let root = repo.to_string_lossy().to_string();

        let wt = add(&home, &root, "T-7", &[]).unwrap();
        assert_eq!(wt.branch, "tcon/T-7");
        assert_eq!(wt.base, "main");
        assert!(Path::new(&wt.path).join(".git").exists());
        assert!(wt.path.starts_with(&*home.to_string_lossy()));
        // Idempotent.
        assert_eq!(add(&home, &root, "T-7", &[]).unwrap().path, wt.path);

        let wtp = Path::new(&wt.path);
        std::fs::write(wtp.join("a.txt"), "x").unwrap();
        // Dirty + unmerged: refused.
        assert!(remove(&root, &wt.path, &wt.branch, false, false, None).is_err());
        sh(wtp, &["add", "a.txt"]);
        sh(
            wtp,
            &[
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "-m",
                "T-7: a",
            ],
        );
        assert!(
            remove(&root, &wt.path, &wt.branch, false, false, None)
                .unwrap_err()
                .contains("isn't merged")
        );

        // The merge commit needs an identity (CI has none).
        sh(&repo, &["config", "user.email", "t@t"]);
        sh(&repo, &["config", "user.name", "t"]);
        merge(&root, &wt.branch, &[]).unwrap();
        assert!(repo.join("a.txt").exists());
        remove(&root, &wt.path, &wt.branch, false, false, None).unwrap();
        assert!(!wtp.exists());
        assert!(merge(&root, "main", &[]).is_err());
        assert!(add(&home, &root, "../x", &[]).is_err());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn integrate_prepare_and_land_in_temp_repo() {
        let base = std::env::temp_dir().join(format!("tcon-int-{}", uuid::Uuid::new_v4()));
        let repo = base.join("repo");
        let origin = base.join("origin.git");
        let home = base.join("home");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&origin).unwrap();
        sh(&origin, &["init", "-q", "--bare", "-b", "main"]);
        sh(&repo, &["init", "-q", "-b", "main"]);
        sh(&repo, &["config", "user.email", "t@t"]);
        sh(&repo, &["config", "user.name", "t"]);
        std::fs::write(repo.join("shared.txt"), "base\n").unwrap();
        sh(&repo, &["add", "."]);
        sh(&repo, &["commit", "-q", "-m", "init"]);
        sh(
            &repo,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        sh(&repo, &["push", "-q", "-u", "origin", "main"]);
        let root = repo.to_string_lossy().to_string();

        let mut branches = vec![];
        for (id, file, text) in [
            ("T-1", "a.txt", "a\n"),
            ("T-2", "b.txt", "b\n"),
            ("T-3", "shared.txt", "three\n"),
            ("T-4", "shared.txt", "four\n"),
        ] {
            let wt = add(&home, &root, id, &[]).unwrap();
            let p = Path::new(&wt.path);
            std::fs::write(p.join(file), text).unwrap();
            sh(p, &["add", "."]);
            sh(
                p,
                &[
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "user.name=t",
                    "commit",
                    "-q",
                    "-m",
                    id,
                ],
            );
            branches.push(wt.branch);
        }
        assert!(integrate_prepare(&home, &root, &[], "x").is_err());
        assert!(integrate_prepare(&home, &root, &["main".into()], "x").is_err());
        let info = integrate_prepare(&home, &root, &branches, "20261128").unwrap();
        assert_eq!(info.branch, "tcon/integration-20261128");
        assert_eq!(info.merged, vec!["tcon/T-1", "tcon/T-2", "tcon/T-3"]);
        assert_eq!(info.conflicts.len(), 1);
        assert_eq!(info.conflicts[0].0, "tcon/T-4");
        let wp = Path::new(&info.path);
        assert!(wp.join("a.txt").exists() && wp.join("b.txt").exists());
        assert!(
            git(&info.path, &["status", "--porcelain"])
                .unwrap()
                .is_empty(),
            "conflict was aborted"
        );

        assert!(integrate_land(&root, &info.branch, "nope", "t").is_err());
        let msg = integrate_land(&root, &info.branch, "push-main", "t").unwrap();
        assert!(msg.contains("fast-forwarded"), "{msg}");
        assert!(repo.join("a.txt").exists());
        let remote = git(&origin.to_string_lossy(), &["rev-parse", "main"]).unwrap();
        assert_eq!(remote, git(&root, &["rev-parse", "main"]).unwrap());
        // A second push of a stale branch (main moved on) is refused, never forced.
        std::fs::write(repo.join("c.txt"), "c").unwrap();
        sh(&repo, &["add", "."]);
        sh(&repo, &["commit", "-q", "-m", "more"]);
        assert!(
            integrate_land(&root, &info.branch, "push-main", "t")
                .unwrap_err()
                .contains("integrate again")
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn dependent_worktree_starts_from_unmerged_dependency() {
        let base = std::env::temp_dir().join(format!("tcon-dep-{}", uuid::Uuid::new_v4()));
        let repo = base.join("repo");
        let home = base.join("home");
        std::fs::create_dir_all(&repo).unwrap();
        sh(&repo, &["init", "-q", "-b", "main"]);
        sh(&repo, &["config", "user.email", "t@t"]);
        sh(&repo, &["config", "user.name", "t"]);
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
        let root = repo.to_string_lossy().to_string();
        let mut branches = vec![];
        for (id, file) in [("T-1", "one.txt"), ("T-2", "two.txt")] {
            let wt = add(&home, &root, id, &[]).unwrap();
            let p = Path::new(&wt.path);
            std::fs::write(p.join(file), id).unwrap();
            sh(p, &["add", "."]);
            sh(p, &["commit", "-q", "-m", id]);
            branches.push(wt.branch);
        }
        // A task without dependencies doesn't see their files; one with them does.
        let plain = add(&home, &root, "T-3", &[]).unwrap();
        assert!(!Path::new(&plain.path).join("one.txt").exists());
        let one = add(&home, &root, "T-4", &branches[..1]).unwrap();
        assert_eq!(one.from, vec!["tcon/T-1"]);
        assert!(
            Path::new(&one.path).join("one.txt").exists()
                && !Path::new(&one.path).join("two.txt").exists()
        );
        let both = add(
            &home,
            &root,
            "T-5",
            &[
                "tcon/T-1".into(),
                "tcon/T-2".into(),
                "tcon/T-404".into(),
                "main".into(),
            ],
        )
        .unwrap();
        assert_eq!(both.from, branches);
        assert!(
            Path::new(&both.path).join("one.txt").exists()
                && Path::new(&both.path).join("two.txt").exists()
        );

        // Merge order: the dependent can't land before its dependency.
        assert!(
            merge(&root, "tcon/T-4", &["tcon/T-1".into()])
                .unwrap_err()
                .contains("tcon/T-1")
        );
        merge(&root, "tcon/T-1", &[]).unwrap();
        merge(&root, "tcon/T-4", &["tcon/T-1".into()]).unwrap();
        let _ = std::fs::remove_dir_all(base);
    }

    /// repo (main checkout) + bare origin + a second clone that plays "GitHub merges the PR".
    fn remote_setup(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf, String) {
        let base = std::env::temp_dir().join(format!("tcon-{tag}-{}", uuid::Uuid::new_v4()));
        let (repo, origin, other, home) = (
            base.join("repo"),
            base.join("origin.git"),
            base.join("other"),
            base.join("home"),
        );
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&origin).unwrap();
        sh(&origin, &["init", "-q", "--bare", "-b", "main"]);
        sh(&repo, &["init", "-q", "-b", "main"]);
        sh(&repo, &["config", "user.email", "t@t"]);
        sh(&repo, &["config", "user.name", "t"]);
        std::fs::write(repo.join("base.txt"), "base\n").unwrap();
        sh(&repo, &["add", "."]);
        sh(&repo, &["commit", "-q", "-m", "init"]);
        sh(
            &repo,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        sh(&repo, &["push", "-q", "-u", "origin", "main"]);
        sh(&base, &["clone", "-q", &origin.to_string_lossy(), "other"]);
        sh(&other, &["config", "user.email", "g@h"]);
        sh(&other, &["config", "user.name", "gh"]);
        let root = repo.to_string_lossy().to_string();
        (base, home, other, origin, root)
    }

    fn task_commit(home: &Path, root: &str, id: &str, files: &[&str]) -> AgentWorktree {
        let wt = add(home, root, id, &[]).unwrap();
        let p = Path::new(&wt.path);
        for f in files {
            std::fs::write(p.join(f), format!("{id} {f}\n")).unwrap();
            sh(p, &["add", "."]);
            sh(
                p,
                &[
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "user.name=t",
                    "commit",
                    "-q",
                    "-m",
                    &format!("{id}: {f}"),
                ],
            );
        }
        wt
    }

    #[test]
    fn remove_after_merge_on_origin_while_local_main_is_behind() {
        let (base, home, other, origin, root) = remote_setup("behind");
        let wt = task_commit(&home, &root, "T-1", &["a.txt"]);
        sh(Path::new(&root), &["push", "-q", "origin", "tcon/T-1"]);
        // Local main can't see the merge yet: refused without a fetch, and it never was merged locally.
        assert!(!merged_into_head(&root, "tcon/T-1"));
        sh(&other, &["fetch", "-q"]);
        sh(
            &other,
            &["merge", "-q", "--no-ff", "--no-edit", "origin/tcon/T-1"],
        );
        sh(&other, &["push", "-q", "origin", "main"]);
        let msg = remove(&root, &wt.path, "tcon/T-1", false, false, None).unwrap();
        assert!(msg.contains("also on origin"), "{msg}");
        assert!(!Path::new(&wt.path).exists());
        assert!(
            git(
                &root,
                &["rev-parse", "--verify", "--quiet", "refs/heads/tcon/T-1"]
            )
            .is_err()
        );
        assert!(
            git(
                &origin.to_string_lossy(),
                &["rev-parse", "--verify", "--quiet", "refs/heads/tcon/T-1"]
            )
            .is_err(),
            "remote branch deleted"
        );
        // Then main fast-forwards to origin/main.
        assert!(sync_base(&root).unwrap().contains("Fast-forwarded"));
        assert!(Path::new(&root).join("a.txt").exists());
        assert!(sync_base(&root).unwrap().contains("up to date"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn squash_merge_counts_as_merged() {
        let (base, home, other, _origin, root) = remote_setup("squash");
        let wt = task_commit(&home, &root, "T-2", &["a.txt", "b.txt"]);
        let unmerged = task_commit(&home, &root, "T-3", &["c.txt"]);
        sh(Path::new(&root), &["push", "-q", "origin", "tcon/T-2"]);
        sh(&other, &["fetch", "-q"]);
        // Someone else lands unrelated work first, then the squash merge.
        std::fs::write(other.join("z.txt"), "z").unwrap();
        sh(&other, &["add", "."]);
        sh(&other, &["commit", "-q", "-m", "other"]);
        sh(&other, &["merge", "-q", "--squash", "origin/tcon/T-2"]);
        sh(&other, &["commit", "-q", "-m", "T-2 (#1)"]);
        sh(&other, &["push", "-q", "origin", "main"]);
        let entries = list(&home, &root, false).unwrap();
        let e2 = entries.iter().find(|e| e.branch == "tcon/T-2").unwrap();
        assert!(
            e2.merged.as_deref().unwrap_or("").contains("squash"),
            "{e2:?}"
        );
        assert!(e2.registered && e2.local && e2.remote && !e2.dirty);
        let e3 = entries.iter().find(|e| e.branch == "tcon/T-3").unwrap();
        assert_eq!(e3.merged, None);
        assert!(
            remove(&root, &unmerged.path, "tcon/T-3", false, false, None)
                .unwrap_err()
                .contains("isn't merged")
        );
        // "The PR of tcon/T-2 merged" doesn't vouch for T-3, which isn't in T-2.
        assert!(
            remove(
                &root,
                &unmerged.path,
                "tcon/T-3",
                false,
                true,
                Some("tcon/T-2")
            )
            .unwrap_err()
            .contains("isn't merged")
        );
        remove(&root, &wt.path, "tcon/T-2", false, false, None).unwrap();
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn task_branches_land_with_their_squash_merged_integration_pr() {
        let (base, home, other, _origin, root) = remote_setup("via");
        let t1 = task_commit(&home, &root, "T-1", &["a.txt"]);
        let t2 = task_commit(&home, &root, "T-2", &["b.txt"]);
        let int =
            integrate_prepare(&home, &root, &[t1.branch.clone(), t2.branch.clone()], "1").unwrap();
        sh(Path::new(&root), &["push", "-q", "origin", &int.branch]);
        sh(&other, &["fetch", "-q"]);
        sh(
            &other,
            &["merge", "-q", "--squash", &format!("origin/{}", int.branch)],
        );
        sh(&other, &["commit", "-q", "-m", "Review (#2)"]);
        sh(&other, &["push", "-q", "origin", "main"]);
        // One squash commit for two tasks: git alone can't tell T-1 landed; the merged PR can.
        assert!(remove(&root, &t1.path, &t1.branch, false, false, None).is_err());
        remove(&root, &t1.path, &t1.branch, false, true, Some(&int.branch)).unwrap();
        remove(&root, &t2.path, &t2.branch, false, true, Some(&int.branch)).unwrap();
        remove(&root, &int.path, &int.branch, false, true, None).unwrap();
        assert!(!Path::new(&t1.path).exists() && !Path::new(&int.path).exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn clean_merged_never_touches_unmerged_dirty_or_busy_work() {
        let (base, home, _other, origin, root) = remote_setup("clean");
        let merged = task_commit(&home, &root, "T-3", &["a.txt"]);
        let open = task_commit(&home, &root, "T-4", &["b.txt"]);
        let dirty = task_commit(&home, &root, "T-5", &["c.txt"]);
        let busy = task_commit(&home, &root, "T-6", &["d.txt"]);
        for b in ["tcon/T-3", "tcon/T-5", "tcon/T-6"] {
            merge(&root, b, &[]).unwrap();
        }
        sh(
            Path::new(&root),
            &["push", "-q", "origin", "main", "tcon/T-3", "tcon/T-4"],
        );
        std::fs::write(Path::new(&dirty.path).join("wip.txt"), "wip").unwrap();
        // A leftover folder (worktree gone from git) is listed but never removed automatically.
        let leftover = worktree_dir(&home, &top_level(&root).unwrap(), "T-9");
        std::fs::create_dir_all(&leftover).unwrap();
        let rep = clean_merged(&home, &root, &["tcon/T-6".into()]).unwrap();
        assert_eq!(rep.removed, vec!["tcon/T-3"]);
        let skipped: Vec<&str> = rep.skipped.iter().map(|(b, _)| b.as_str()).collect();
        assert_eq!(skipped, vec!["tcon/T-5", "tcon/T-6"]);
        assert!(!Path::new(&merged.path).exists());
        assert!(
            Path::new(&open.path).exists()
                && Path::new(&dirty.path).join("wip.txt").exists()
                && Path::new(&busy.path).exists()
        );
        let o = origin.to_string_lossy().to_string();
        assert!(
            git(
                &o,
                &["rev-parse", "--verify", "--quiet", "refs/heads/tcon/T-3"]
            )
            .is_err()
        );
        assert!(
            git(
                &o,
                &["rev-parse", "--verify", "--quiet", "refs/heads/tcon/T-4"]
            )
            .is_ok(),
            "unmerged remote branch kept"
        );
        assert!(leftover.exists());
        let entries = list(&home, &root, true).unwrap();
        let lo = entries.iter().find(|e| e.branch == "tcon/T-9").unwrap();
        assert!(!lo.registered && !lo.local);
        assert!(
            entries
                .iter()
                .find(|e| e.branch == "tcon/T-4")
                .unwrap()
                .size_kb
                > 0
        );
        // remove_leftover: only folders in this project's worktree folder that git doesn't know.
        assert!(remove_leftover(&home, &root, &open.path).is_err());
        assert!(remove_leftover(&home, &root, &base.to_string_lossy()).is_err());
        remove_leftover(&home, &root, &leftover.to_string_lossy()).unwrap();
        assert!(!leftover.exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn detects_ci_that_runs_on_every_branch_push() {
        let all = [
            "on:\n  push:\n    branches: [\"**\"]\n  pull_request:\n",
            "on: [push, pull_request]\n",
            "on: push\n",
            "on:\n  push:\n  pull_request:\n",
            "on:\n  push:\n    branches-ignore: [gh-pages]\n",
            "on:\n  push:\n    branches:\n      - '**'\n",
        ];
        for y in all {
            assert!(push_runs_on_all_branches(y), "{y}");
        }
        let fine = [
            "on:\n  push:\n    branches: [main]\n  pull_request:\n",
            "on: [pull_request]\n",
            "on:\n  push:\n    tags: ['v*']\n",
            "on:\n  pull_request:\n  workflow_dispatch:\njobs:\n  push:\n",
            "name: x\njobs: {}\n",
        ];
        for y in fine {
            assert!(!push_runs_on_all_branches(y), "{y}");
        }
        let ours = include_str!("../../../.github/workflows/ci.yml");
        assert!(
            !push_runs_on_all_branches(ours),
            "tCon's own CI runs once per pull request"
        );
    }
}
