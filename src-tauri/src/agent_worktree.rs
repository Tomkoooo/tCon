//! Git worktrees for task agents (board setting `isolation: worktree`): each agent works on
//! its own branch `tcon/<task id>` in `~/.tcon/worktrees/<project>-<hash>/<task id>`, outside
//! the repository so it never shows up in `git status`. Uses the git CLI (cli.rs).
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::cli::{git, run};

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

/// Remove a task worktree and its branch. Without `force` it refuses when the worktree has
/// uncommitted changes or the branch isn't merged into the main checkout's HEAD.
pub fn remove(root: &str, path: &str, branch: &str, force: bool) -> Result<String, String> {
    let branch = valid_branch(branch)?;
    let top = top_level(root)?;
    let wt_exists = Path::new(path).join(".git").exists();
    if !force {
        if wt_exists && !is_clean(path)? {
            return Err("The worktree has uncommitted changes.".into());
        }
        if !merged_into_head(&top, branch) {
            return Err(format!(
                "{branch} isn't merged into the current branch yet."
            ));
        }
    }
    if wt_exists {
        if force {
            git(&top, &["worktree", "remove", "--force", path])?;
        } else {
            git(&top, &["worktree", "remove", path])?;
        }
    }
    let _ = git(&top, &["branch", if force { "-D" } else { "-d" }, branch]);
    let _ = git(&top, &["worktree", "prune"]);
    Ok(format!("Removed the worktree and {branch}."))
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

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn task_worktree_add(
    root: String,
    task_id: String,
    deps: Option<Vec<String>>,
) -> Result<AgentWorktree, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || add(&home, &root, &task_id, &deps.unwrap_or_default())).await
}

#[tauri::command]
pub async fn task_worktree_remove(
    root: String,
    path: String,
    branch: String,
    force: bool,
) -> Result<String, String> {
    blocking(move || remove(&root, &path, &branch, force)).await
}

#[tauri::command]
pub async fn task_worktree_merge(
    root: String,
    branch: String,
    requires: Option<Vec<String>>,
) -> Result<String, String> {
    blocking(move || merge(&root, &branch, &requires.unwrap_or_default())).await
}

#[tauri::command]
pub async fn task_worktree_pr(
    root: String,
    branch: String,
    title: String,
) -> Result<String, String> {
    blocking(move || open_pr(&root, &branch, &title)).await
}

#[tauri::command]
pub async fn task_integrate_prepare(
    root: String,
    branches: Vec<String>,
    stamp: String,
) -> Result<Integration, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || integrate_prepare(&home, &root, &branches, &stamp)).await
}

#[tauri::command]
pub async fn task_integrate_land(
    root: String,
    branch: String,
    target: String,
    title: String,
) -> Result<String, String> {
    blocking(move || integrate_land(&root, &branch, &target, &title)).await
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
        assert!(remove(&root, &wt.path, &wt.branch, false).is_err());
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
            remove(&root, &wt.path, &wt.branch, false)
                .unwrap_err()
                .contains("isn't merged")
        );

        // The merge commit needs an identity (CI has none).
        sh(&repo, &["config", "user.email", "t@t"]);
        sh(&repo, &["config", "user.name", "t"]);
        merge(&root, &wt.branch, &[]).unwrap();
        assert!(repo.join("a.txt").exists());
        remove(&root, &wt.path, &wt.branch, false).unwrap();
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
}
