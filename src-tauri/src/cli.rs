//! Git operations and Claude account commands for the UI. External CLIs run through
//! `tcon_core::process` (login-shell PATH).
use std::collections::HashMap;
use std::path::Path;

fn e2s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(e2s)?
}

pub(crate) use tcon_core::process::{git, run};

fn with_files<'a>(base: &[&'a str], files: &'a [String]) -> Vec<&'a str> {
    let mut v: Vec<&str> = base.to_vec();
    v.push("--");
    v.extend(files.iter().map(|s| s.as_str()));
    v
}

// ---------------- git operations ----------------

/// The single entry point for write-side git operations from the UI.
#[derive(serde::Deserialize, Debug)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum GitOp {
    Stage {
        files: Vec<String>,
    },
    StageAll,
    Unstage {
        files: Vec<String>,
    },
    UnstageAll,
    /// Discard working-tree changes (tracked files restored from the index, untracked deleted).
    Discard {
        tracked: Vec<String>,
        untracked: Vec<String>,
    },
    Commit {
        message: String,
        amend: bool,
    },
    Push,
    Pull,
    Fetch,
    Checkout {
        branch: String,
    },
    /// `from`: start point (a commit id); None = HEAD.
    CreateBranch {
        name: String,
        #[serde(default)]
        from: Option<String>,
    },
    /// Check out a commit (detached HEAD).
    CheckoutDetached {
        commit: String,
    },
    Stash,
    StashPop,
}

fn current_branch(cwd: &str) -> Result<String, String> {
    git(cwd, &["symbolic-ref", "--short", "HEAD"])
}

fn has_upstream(cwd: &str) -> bool {
    git(
        cwd,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )
    .is_ok()
}

/// A hex commit id (so user input can't be read as an option or revspec).
fn commit_id(rev: &str) -> Result<&str, String> {
    let r = rev.trim();
    if (4..=40).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(r)
    } else {
        Err(format!("Not a commit id: {rev}"))
    }
}

fn git_op_sync(cwd: &str, op: GitOp) -> Result<String, String> {
    match op {
        GitOp::Stage { files } => git(cwd, &with_files(&["add", "-A"], &files)),
        GitOp::StageAll => git(cwd, &["add", "-A"]),
        GitOp::Unstage { files } => {
            if git(cwd, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok() {
                git(cwd, &with_files(&["reset", "-q", "HEAD"], &files))
            } else {
                git(cwd, &with_files(&["rm", "-r", "-q", "--cached"], &files)) // no commits yet
            }
        }
        GitOp::UnstageAll => {
            if git(cwd, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok() {
                git(cwd, &["reset", "-q"])
            } else {
                git(cwd, &["rm", "-r", "-q", "--cached", "."])
            }
        }
        GitOp::Discard { tracked, untracked } => {
            let mut out = String::new();
            if !tracked.is_empty() {
                out += &git(cwd, &with_files(&["checkout"], &tracked))?;
            }
            if !untracked.is_empty() {
                out += &git(cwd, &with_files(&["clean", "-f", "-d", "-q"], &untracked))?;
            }
            Ok(out)
        }
        GitOp::Commit { message, amend } => {
            if message.trim().is_empty() && !amend {
                return Err("Commit message is empty".into());
            }
            let mut args = vec!["commit", "-m", message.as_str()];
            if amend {
                args = if message.trim().is_empty() {
                    vec!["commit", "--amend", "--no-edit"]
                } else {
                    vec!["commit", "--amend", "-m", message.as_str()]
                };
            }
            git(cwd, &args)
        }
        GitOp::Push => {
            if has_upstream(cwd) {
                git(cwd, &["push"])
            } else {
                let branch = current_branch(cwd)?;
                let remotes = git(cwd, &["remote"])?;
                let remote = if remotes.lines().any(|r| r == "origin") {
                    "origin".to_string()
                } else {
                    remotes
                        .lines()
                        .next()
                        .map(|s| s.to_string())
                        .ok_or("This repository has no remote to push to")?
                };
                git(cwd, &["push", "-u", &remote, &branch])
            }
        }
        GitOp::Pull => git(cwd, &["pull"]),
        GitOp::Fetch => git(cwd, &["fetch", "--all", "--prune"]),
        GitOp::Checkout { branch } => {
            // "origin/feature" → create/switch to a local tracking branch "feature".
            let remotes = git(cwd, &["remote"]).unwrap_or_default();
            if let Some((remote, name)) = branch
                .split_once('/')
                .filter(|(r, _)| remotes.lines().any(|x| x == *r))
            {
                if git(
                    cwd,
                    &["rev-parse", "--verify", "-q", &format!("refs/heads/{name}")],
                )
                .is_ok()
                {
                    return git(cwd, &["switch", name]);
                }
                return git(cwd, &["switch", "--track", &format!("{remote}/{name}")]);
            }
            git(cwd, &["switch", &branch])
        }
        GitOp::CreateBranch { name, from } => {
            let name = name.trim();
            if name.is_empty() || name.starts_with('-') {
                return Err(format!("Invalid branch name: {name}"));
            }
            match from {
                Some(rev) => git(cwd, &["switch", "-c", name, commit_id(&rev)?]),
                None => git(cwd, &["switch", "-c", name]),
            }
        }
        GitOp::CheckoutDetached { commit } => {
            git(cwd, &["switch", "--detach", commit_id(&commit)?])
        }
        GitOp::Stash => git(cwd, &["stash", "push", "-u"]),
        GitOp::StashPop => git(cwd, &["stash", "pop"]),
    }
}

#[tauri::command]
pub async fn git_op(path: String, op: GitOp) -> Result<String, String> {
    blocking(move || git_op_sync(&path, op)).await
}

// ---------------- Claude accounts ----------------

fn account_env(config_dir: &Option<String>) -> HashMap<String, String> {
    let mut env = HashMap::new();
    if let Some(d) = config_dir.as_ref().filter(|d| !d.is_empty()) {
        env.insert("CLAUDE_CONFIG_DIR".to_string(), d.clone());
    }
    env
}

/// `claude auth status --json` for one config dir (None = default ~/.claude).
#[tauri::command]
pub async fn claude_auth_status(config_dir: Option<String>) -> Result<serde_json::Value, String> {
    blocking(move || {
        let out = run(
            "claude",
            &["auth".into(), "status".into(), "--json".into()],
            None,
            &account_env(&config_dir),
        )?;
        serde_json::from_str(out.stdout.trim()).map_err(|_| {
            let msg = if out.stderr.trim().is_empty() {
                out.stdout
            } else {
                out.stderr
            };
            format!("claude auth status failed: {}", msg.trim())
        })
    })
    .await
}

#[tauri::command]
pub async fn claude_auth_logout(config_dir: Option<String>) -> Result<(), String> {
    blocking(move || {
        let out = run(
            "claude",
            &["auth".into(), "logout".into()],
            None,
            &account_env(&config_dir),
        )?;
        if out.ok {
            Ok(())
        } else {
            Err(format!("{}{}", out.stdout, out.stderr).trim().to_string())
        }
    })
    .await
}

/// Items of ~/.claude that every account shares (history, settings, memory, commands…),
/// so switching accounts keeps `--continue`, CLAUDE.md, plugins etc.
/// Never add a credential file or `.claude.json` here: each account keeps its own login.
const SHARED: &[&str] = &[
    "projects",
    "settings.json",
    "CLAUDE.md",
    "commands",
    "agents",
    "skills",
    "plugins",
    "todos",
];

/// Create a private directory (0700 on Unix) and any missing parents with the same mode.
fn create_private_dir(dir: &Path) -> Result<(), String> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir).map_err(e2s)
}

/// Create an extra account's config dir, symlinking the shared items from ~/.claude.
#[tauri::command]
pub fn account_prepare_dir(dir: String) -> Result<(), String> {
    let home = dirs::home_dir().ok_or("no home dir")?;
    prepare_account_dir_in(&home, Path::new(&dir))
}

fn prepare_account_dir_in(home: &Path, dir: &Path) -> Result<(), String> {
    let base = home.join(".claude");
    let accounts = home.join(".claude-accounts");
    // Only ~/.claude-accounts/<name>: the renderer can't make tCon create or link elsewhere.
    check_account_dir(home, dir)?;
    create_private_dir(&accounts)?;
    create_private_dir(dir)?;
    #[cfg(unix)]
    for d in [&accounts, &dir.to_path_buf()] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).map_err(e2s)?;
    }
    create_private_dir(&base.join("projects"))?;
    // Always share a skills folder, so skills installed later (tcon-tasks) reach every account.
    create_private_dir(&base.join("skills"))?;
    for item in SHARED {
        if crate::security::is_credential_file(item) || *item == ".claude.json" {
            continue; // defensive: a login must never be shared between accounts
        }
        let src = base.join(item);
        let dst = dir.join(item);
        if src.exists() && std::fs::symlink_metadata(&dst).is_err() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&src, &dst).map_err(e2s)?;
            // Windows: a directory junction (no admin rights needed); plain files can't be
            // linked without developer mode, so they are copied (edits don't propagate).
            #[cfg(windows)]
            {
                if src.is_dir() {
                    tcon_core::platform::link_dir(&src, &dst)
                } else {
                    std::fs::copy(&src, &dst).map(|_| ())
                }
                .map_err(e2s)?;
            }
        }
    }
    Ok(())
}

/// `~/.claude-accounts/<name>` only (no nesting, no hidden names).
fn check_account_dir(home: &Path, dir: &Path) -> Result<(), String> {
    let accounts = home.join(".claude-accounts");
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if dir.parent() != Some(accounts.as_path()) || name.is_empty() || name.starts_with('.') {
        return Err(format!("account dirs must live in {}", accounts.display()));
    }
    Ok(())
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkIssue {
    pub item: String,
    /// `missing` (no link) | `notLinked` (a real file/folder) | `wrongTarget` (links elsewhere)
    pub problem: String,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AccountLinks {
    pub dir: String,
    pub issues: Vec<LinkIssue>,
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Shared items of an account dir that aren't links to `~/.claude/<item>`.
fn link_issues_in(home: &Path, dir: &Path) -> Vec<LinkIssue> {
    let base = home.join(".claude");
    let mut out = Vec::new();
    for item in SHARED {
        let src = base.join(item);
        let dst = dir.join(item);
        // skills is created by the repair, so it counts even when ~/.claude has none yet.
        let src_ok = src.exists() || *item == "skills";
        let problem = match std::fs::symlink_metadata(&dst) {
            Err(_) if src_ok => "missing",
            Err(_) => continue,
            Ok(m) if m.file_type().is_symlink() => {
                if !src.exists() || same_file(&dst, &src) {
                    continue;
                } else {
                    "wrongTarget"
                }
            }
            Ok(_) if src_ok => "notLinked",
            Ok(_) => continue,
        };
        out.push(LinkIssue {
            item: item.to_string(),
            problem: problem.into(),
        });
    }
    out
}

/// Link problems of each account dir (only dirs under ~/.claude-accounts are checked).
#[tauri::command]
pub fn account_check_links(dirs: Vec<String>) -> Result<Vec<AccountLinks>, String> {
    let home = dirs::home_dir().ok_or("no home dir")?;
    Ok(dirs
        .into_iter()
        .filter(|d| check_account_dir(&home, Path::new(d)).is_ok() && Path::new(d).is_dir())
        .map(|d| AccountLinks {
            issues: link_issues_in(&home, Path::new(&d)),
            dir: d,
        })
        .collect())
}

/// Re-link an account's shared items. Real files/folders in the way are moved aside to
/// `<item>.tcon-backup-<timestamp>` (never deleted); wrong links are replaced.
/// Returns the backup paths.
#[tauri::command]
pub fn account_repair_links(dir: String) -> Result<Vec<String>, String> {
    let home = dirs::home_dir().ok_or("no home dir")?;
    repair_links_in(&home, Path::new(&dir))
}

fn repair_links_in(home: &Path, dir: &Path) -> Result<Vec<String>, String> {
    check_account_dir(home, dir)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut backups = Vec::new();
    for issue in link_issues_in(home, dir) {
        let dst = dir.join(&issue.item);
        match issue.problem.as_str() {
            "notLinked" => {
                let bak = dir.join(format!("{}.tcon-backup-{stamp}", issue.item));
                std::fs::rename(&dst, &bak).map_err(e2s)?;
                backups.push(bak.to_string_lossy().into_owned());
            }
            // Only the link itself is removed, never what it points to.
            "wrongTarget" => std::fs::remove_file(&dst).map_err(e2s)?,
            _ => {}
        }
    }
    prepare_account_dir_in(home, dir)?;
    Ok(backups)
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OrphanDir {
    pub dir: String,
    /// Holds a credential file: tCon won't remove it.
    pub has_credentials: bool,
}

fn is_known(dir: &Path, known: &[String]) -> bool {
    known
        .iter()
        .any(|k| Path::new(k.trim_end_matches('/')) == dir || same_file(Path::new(k), dir))
}

fn has_credentials(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .any(|e| crate::security::is_credential_file(&e.file_name().to_string_lossy()))
        })
        .unwrap_or(false)
}

fn orphans_in(home: &Path, known: &[String]) -> Vec<OrphanDir> {
    let Ok(rd) = std::fs::read_dir(home.join(".claude-accounts")) else {
        return Vec::new();
    };
    let mut out: Vec<OrphanDir> = rd
        .flatten()
        .filter(|e| {
            e.file_type().map(|t| t.is_dir()).unwrap_or(false)
                && !e.file_name().to_string_lossy().starts_with('.')
        })
        .map(|e| e.path())
        .filter(|p| !is_known(p, known))
        .map(|p| OrphanDir {
            has_credentials: has_credentials(&p),
            dir: p.to_string_lossy().into_owned(),
        })
        .collect();
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

/// Account dirs in ~/.claude-accounts that tCon no longer knows (`known` = configured accounts).
#[tauri::command]
pub fn account_orphans(known: Vec<String>) -> Result<Vec<OrphanDir>, String> {
    let home = dirs::home_dir().ok_or("no home dir")?;
    Ok(orphans_in(&home, &known))
}

/// Delete an orphan account dir. Refuses configured accounts and dirs with a credential file.
/// Symlinks inside (to ~/.claude) are removed as links; their targets are untouched.
#[tauri::command]
pub fn account_remove_orphan(dir: String, known: Vec<String>) -> Result<(), String> {
    let home = dirs::home_dir().ok_or("no home dir")?;
    remove_orphan_in(&home, Path::new(&dir), &known)
}

fn remove_orphan_in(home: &Path, dir: &Path, known: &[String]) -> Result<(), String> {
    check_account_dir(home, dir)?;
    let meta = std::fs::symlink_metadata(dir).map_err(e2s)?;
    if !meta.is_dir() {
        return Err("not an account folder".into());
    }
    if is_known(dir, known) {
        return Err("this folder belongs to a configured account".into());
    }
    if has_credentials(dir) {
        return Err("this folder still holds a saved login; log it out first".into());
    }
    std::fs::remove_dir_all(dir).map_err(e2s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(dir: &str, o: GitOp) -> Result<String, String> {
        git_op_sync(dir, o)
    }

    #[cfg(unix)]
    #[test]
    fn account_dir_is_private_and_never_shares_credentials() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("tcon-acct-{}", uuid::Uuid::new_v4()));
        let base = home.join(".claude");
        std::fs::create_dir_all(&base).unwrap();
        for f in [
            "settings.json",
            "CLAUDE.md",
            ".credentials.json",
            ".claude.json",
        ] {
            std::fs::write(base.join(f), "{}").unwrap();
        }
        std::fs::create_dir_all(base.join("skills")).unwrap();
        assert!(
            SHARED
                .iter()
                .all(|s| !crate::security::is_credential_file(s) && *s != ".claude.json")
        );

        let dir = home.join(".claude-accounts/a1");
        prepare_account_dir_in(&home, &dir).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&home.join(".claude-accounts")), 0o700);
        assert!(
            std::fs::symlink_metadata(dir.join("settings.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            std::fs::symlink_metadata(dir.join("skills"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(std::fs::symlink_metadata(dir.join(".credentials.json")).is_err());
        assert!(std::fs::symlink_metadata(dir.join(".claude.json")).is_err());
        // idempotent
        prepare_account_dir_in(&home, &dir).unwrap();

        // Anything outside ~/.claude-accounts/<name> is refused.
        for bad in [
            home.join("elsewhere"),
            home.join(".claude-accounts"),
            home.join(".claude-accounts/a1/nested"),
            home.join(".claude-accounts/.hidden"),
            home.join(".claude"),
        ] {
            assert!(
                prepare_account_dir_in(&home, &bad).is_err(),
                "{}",
                bad.display()
            );
        }
        assert!(!home.join("elsewhere").exists());
        std::fs::remove_dir_all(&home).ok();
    }

    #[cfg(unix)]
    #[test]
    fn account_links_are_checked_and_repaired() {
        let home = std::env::temp_dir().join(format!("tcon-links-{}", uuid::Uuid::new_v4()));
        let base = home.join(".claude");
        std::fs::create_dir_all(base.join("commands")).unwrap();
        std::fs::write(base.join("CLAUDE.md"), "shared").unwrap();
        std::fs::write(base.join("settings.json"), "{}").unwrap();
        let dir = home.join(".claude-accounts/a1");
        std::fs::create_dir_all(&dir).unwrap();
        // A real skills folder (account created before ~/.claude/skills existed), a real CLAUDE.md,
        // a link to the wrong place, settings.json missing.
        std::fs::create_dir_all(dir.join("skills/mine")).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "own").unwrap();
        std::fs::create_dir_all(home.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(home.join("elsewhere"), dir.join("commands")).unwrap();

        let issues = link_issues_in(&home, &dir);
        let find = |i: &str| {
            issues
                .iter()
                .find(|x| x.item == i)
                .map(|x| x.problem.as_str())
        };
        assert_eq!(find("skills"), Some("notLinked"));
        assert_eq!(find("CLAUDE.md"), Some("notLinked"));
        assert_eq!(find("commands"), Some("wrongTarget"));
        assert_eq!(find("settings.json"), Some("missing"));
        assert_eq!(find("agents"), None); // nothing to share

        let backups = repair_links_in(&home, &dir).unwrap();
        assert_eq!(backups.len(), 2);
        assert!(link_issues_in(&home, &dir).is_empty());
        assert!(base.join("skills").is_dir());
        assert!(
            std::fs::symlink_metadata(dir.join("skills"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("CLAUDE.md")).unwrap(),
            "shared"
        );
        assert!(home.join("elsewhere").is_dir()); // the wrong target itself is untouched
        let bak = backups
            .iter()
            .find(|b| b.contains("skills.tcon-backup-"))
            .unwrap();
        assert!(Path::new(bak).join("mine").is_dir());
        assert!(repair_links_in(&home, &home.join("elsewhere")).is_err());
        std::fs::remove_dir_all(&home).ok();
    }

    #[cfg(unix)]
    #[test]
    fn orphans_skip_known_and_logged_in_dirs() {
        let home = std::env::temp_dir().join(format!("tcon-orphans-{}", uuid::Uuid::new_v4()));
        let base = home.join(".claude");
        std::fs::create_dir_all(base.join("projects/p")).unwrap();
        let acc = home.join(".claude-accounts");
        for n in ["known", "gone", "creds", ".hidden"] {
            std::fs::create_dir_all(acc.join(n)).unwrap();
        }
        std::fs::write(acc.join("creds/.credentials.json"), "{}").unwrap();
        std::os::unix::fs::symlink(base.join("projects"), acc.join("gone/projects")).unwrap();
        let known = vec![acc.join("known").to_string_lossy().into_owned()];

        let o = orphans_in(&home, &known);
        let names: Vec<(String, bool)> = o
            .iter()
            .map(|x| {
                (
                    Path::new(&x.dir)
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    x.has_credentials,
                )
            })
            .collect();
        assert_eq!(names, vec![("creds".into(), true), ("gone".into(), false)]);

        assert!(remove_orphan_in(&home, &acc.join("known"), &known).is_err());
        assert!(remove_orphan_in(&home, &acc.join("creds"), &known).is_err());
        assert!(remove_orphan_in(&home, &base, &known).is_err());
        remove_orphan_in(&home, &acc.join("gone"), &known).unwrap();
        assert!(!acc.join("gone").exists());
        assert!(base.join("projects/p").is_dir()); // the shared folder behind the link survives
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn git_ops_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("tcon-git-{}", uuid::Uuid::new_v4()));
        let remote = tmp.join("remote.git");
        let work = tmp.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let w = work.to_str().unwrap();
        git(
            tmp.to_str().unwrap(),
            &["init", "-q", "--bare", remote.to_str().unwrap()],
        )
        .unwrap();
        git(w, &["init", "-q", "-b", "main"]).unwrap();
        git(w, &["config", "user.email", "t@example.com"]).unwrap();
        git(w, &["config", "user.name", "t"]).unwrap();
        git(w, &["config", "commit.gpgsign", "false"]).unwrap();
        git(w, &["remote", "add", "origin", remote.to_str().unwrap()]).unwrap();

        // unstage before the first commit (no HEAD) must work
        std::fs::write(work.join("a.txt"), "1").unwrap();
        op(w, GitOp::StageAll).unwrap();
        op(
            w,
            GitOp::Unstage {
                files: vec!["a.txt".into()],
            },
        )
        .unwrap();
        op(
            w,
            GitOp::Stage {
                files: vec!["a.txt".into()],
            },
        )
        .unwrap();
        assert!(
            op(
                w,
                GitOp::Commit {
                    message: " ".into(),
                    amend: false
                }
            )
            .is_err()
        );
        op(
            w,
            GitOp::Commit {
                message: "first".into(),
                amend: false,
            },
        )
        .unwrap();

        // publish (no upstream yet) then normal push
        op(w, GitOp::Push).unwrap();
        assert!(has_upstream(w));

        // discard tracked + untracked
        std::fs::write(work.join("a.txt"), "changed").unwrap();
        std::fs::write(work.join("new.txt"), "x").unwrap();
        op(
            w,
            GitOp::Discard {
                tracked: vec!["a.txt".into()],
                untracked: vec!["new.txt".into()],
            },
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(work.join("a.txt")).unwrap(), "1");
        assert!(!work.join("new.txt").exists());

        // branches + stash
        op(
            w,
            GitOp::CreateBranch {
                name: "feat".into(),
                from: None,
            },
        )
        .unwrap();
        assert_eq!(current_branch(w).unwrap(), "feat");
        std::fs::write(work.join("a.txt"), "wip").unwrap();
        op(w, GitOp::Stash).unwrap();
        op(
            w,
            GitOp::Checkout {
                branch: "main".into(),
            },
        )
        .unwrap();
        op(w, GitOp::StashPop).unwrap();
        assert_eq!(std::fs::read_to_string(work.join("a.txt")).unwrap(), "wip");
        op(w, GitOp::StageAll).unwrap();
        op(
            w,
            GitOp::Commit {
                message: "second".into(),
                amend: false,
            },
        )
        .unwrap();
        op(
            w,
            GitOp::Commit {
                message: "second (amended)".into(),
                amend: true,
            },
        )
        .unwrap();
        op(w, GitOp::Push).unwrap();
        op(w, GitOp::Fetch).unwrap();
        op(w, GitOp::Pull).unwrap();

        // remote branch checkout creates a tracking branch
        op(
            w,
            GitOp::CreateBranch {
                name: "other".into(),
                from: None,
            },
        )
        .unwrap();
        op(w, GitOp::Push).unwrap();
        op(
            w,
            GitOp::Checkout {
                branch: "main".into(),
            },
        )
        .unwrap();
        git(w, &["branch", "-D", "other"]).unwrap();
        op(
            w,
            GitOp::Checkout {
                branch: "origin/other".into(),
            },
        )
        .unwrap();
        assert_eq!(current_branch(w).unwrap(), "other");

        // branch at a commit, detached checkout; option-like input is refused
        let first = git(w, &["rev-list", "--max-parents=0", "HEAD"])
            .unwrap()
            .trim()
            .to_string();
        op(
            w,
            GitOp::CreateBranch {
                name: "at-first".into(),
                from: Some(first[..8].into()),
            },
        )
        .unwrap();
        assert_eq!(git(w, &["rev-parse", "HEAD"]).unwrap().trim(), first);
        op(
            w,
            GitOp::CheckoutDetached {
                commit: first.clone(),
            },
        )
        .unwrap();
        assert!(current_branch(w).is_err());
        assert!(
            op(
                w,
                GitOp::CheckoutDetached {
                    commit: "--orphan".into()
                }
            )
            .is_err()
        );
        assert!(
            op(
                w,
                GitOp::CreateBranch {
                    name: "-x".into(),
                    from: None
                }
            )
            .is_err()
        );

        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn log_marks_sync_state() {
        let tmp = std::env::temp_dir().join(format!("tcon-sync-{}", uuid::Uuid::new_v4()));
        let remote = tmp.join("remote.git");
        let (a, b) = (tmp.join("a"), tmp.join("b"));
        std::fs::create_dir_all(&tmp).unwrap();
        let t = tmp.to_str().unwrap();
        git(
            t,
            &[
                "init",
                "-q",
                "--bare",
                "-b",
                "main",
                remote.to_str().unwrap(),
            ],
        )
        .unwrap();
        let setup = |dir: &std::path::Path| {
            let d = dir.to_str().unwrap();
            git(d, &["config", "user.email", "t@example.com"]).unwrap();
            git(d, &["config", "user.name", "t"]).unwrap();
            git(d, &["config", "commit.gpgsign", "false"]).unwrap();
        };
        git(
            t,
            &["clone", "-q", remote.to_str().unwrap(), a.to_str().unwrap()],
        )
        .unwrap();
        setup(&a);
        let ad = a.to_str().unwrap();
        git(ad, &["switch", "-q", "-c", "main"]).ok();
        git(ad, &["commit", "-q", "--allow-empty", "-m", "base"]).unwrap();
        git(ad, &["push", "-q", "-u", "origin", "main"]).unwrap();

        git(
            t,
            &["clone", "-q", remote.to_str().unwrap(), b.to_str().unwrap()],
        )
        .unwrap();
        setup(&b);
        let bd = b.to_str().unwrap();
        git(bd, &["commit", "-q", "--allow-empty", "-m", "theirs"]).unwrap();
        git(bd, &["push", "-q"]).unwrap();

        git(ad, &["commit", "-q", "--allow-empty", "-m", "mine"]).unwrap();
        git(ad, &["fetch", "-q"]).unwrap();
        git(ad, &["switch", "-q", "-c", "side"]).unwrap();
        git(ad, &["commit", "-q", "--allow-empty", "-m", "side-only"]).unwrap();
        git(ad, &["switch", "-q", "main"]).unwrap();

        let log = crate::git::log_sync(ad, 50).unwrap();
        let state = |msg: &str| {
            log.iter()
                .find(|c| c.summary == msg)
                .map(|c| c.sync.clone())
                .expect(msg)
        };
        assert_eq!(state("mine"), Some("outgoing".into()));
        assert_eq!(state("theirs"), Some("incoming".into()));
        assert_eq!(state("side-only"), Some("local".into()));
        assert_eq!(state("base"), None);
        std::fs::remove_dir_all(&tmp).ok();
    }
}
