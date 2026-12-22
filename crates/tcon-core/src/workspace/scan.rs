//! What a plain workspace holds: its files (hashed) and its nested git repositories. Both sides
//! of a workspace sync scan with these rules, and every received path is checked against them.
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The user's own exclusions, in gitignore syntax. It travels with the workspace, so the host
/// applies it too.
pub const IGNORE_FILE: &str = ".tcon/sync-ignore";
/// Marks the copies made instead of overwriting; they never travel again.
pub const COPY_MARK: &str = ".sync-conflict-";
/// One file above this is reported instead of copied.
pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FileInfo {
    pub hash: String,
    pub size: u64,
}

/// A git repository inside the workspace. Its `.git` and files are never copied.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RepoInfo {
    pub path: String,
    /// Clone URL of `origin`; empty when there is none or it holds credentials.
    pub remote: String,
    pub branch: String,
    /// Commits on no remote-tracking branch.
    pub unpushed: u64,
    pub dirty: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Scan {
    pub files: BTreeMap<String, FileInfo>,
    pub repos: Vec<RepoInfo>,
    /// `(path, why)`.
    pub skipped: Vec<(String, String)>,
}

/// Names that never travel, whatever the ignore files say (compared lowercased).
fn denied_component(c: &str) -> bool {
    matches!(
        c,
        ".git" | "node_modules" | ".next" | "target" | ".claude" | ".ssh" | ".gnupg" | ".aws"
    ) || (c.starts_with(".env") && !c.ends_with(".example"))
}

/// Is `rel` (`/`-separated, relative to the workspace) a path a workspace sync may carry?
pub fn allowed(rel: &str) -> bool {
    // The exclusions themselves, and the copy made when both sides changed them.
    if rel
        .strip_prefix(IGNORE_FILE)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(COPY_MARK) && !rest.contains('/'))
    {
        return true;
    }
    if rel.is_empty() || rel.contains('\\') || rel.contains('\0') || rel.len() > 1000 {
        return false;
    }
    let lower = rel.to_lowercase();
    let parts: Vec<&str> = lower.split('/').collect();
    if parts
        .iter()
        .any(|c| matches!(*c, "" | "." | "..") || c.contains(':') && c.len() == 2)
    {
        return false;
    }
    // The board has its own sync.
    if parts[0] == ".tcon" || parts.iter().any(|c| denied_component(c)) {
        return false;
    }
    let name = parts.last().copied().unwrap_or("");
    !(matches!(name, ".netrc" | ".npmrc" | ".ds_store" | ".claude.json")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || name.ends_with(".sync-tmp"))
}

/// The `.tcon/sync-ignore` matcher.
pub fn sync_ignore(root: &Path) -> Gitignore {
    let mut b = GitignoreBuilder::new(root);
    let _ = b.add(root.join(IGNORE_FILE));
    b.build().unwrap_or_else(|_| Gitignore::empty())
}

pub fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// What git knows about a nested repository.
pub fn repo_info(dir: &Path, rel: &str) -> RepoInfo {
    let d = dir.to_string_lossy();
    let git = |args: &[&str]| crate::process::git(&d, args).ok();
    RepoInfo {
        path: rel.to_string(),
        remote: git(&["remote", "get-url", "origin"])
            .filter(|u| crate::repo::parse_remote(u, true).is_ok())
            .unwrap_or_default(),
        branch: git(&["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default(),
        unpushed: git(&[
            "rev-list",
            "--count",
            "HEAD",
            "--branches",
            "--not",
            "--remotes",
        ])
        .and_then(|n| n.parse().ok())
        .unwrap_or(0),
        dirty: git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty()),
    }
}

fn relative(root: &Path, p: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = p
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect();
    Some(parts?.join("/"))
}

/// Scan a workspace: `.gitignore` files (no repository needed), `.tcon/sync-ignore` and the deny
/// list apply; symlinks are not followed; a folder with `.git` is recorded, not entered.
pub fn scan(root: &Path) -> Scan {
    let mut out = Scan::default();
    let repos: Arc<Mutex<Vec<(PathBuf, String)>>> = Arc::default();
    let (found, base, extra) = (repos.clone(), root.to_path_buf(), sync_ignore(root));
    let walk = ignore::WalkBuilder::new(root)
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_global(false)
        .git_exclude(false)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |e| {
            if e.depth() == 0 {
                return true;
            }
            let Some(rel) = relative(&base, e.path()) else {
                return false;
            };
            let dir = e.file_type().is_some_and(|t| t.is_dir());
            if extra.matched(&rel, dir).is_ignore() {
                return false;
            }
            if dir {
                if denied_component(&e.file_name().to_string_lossy().to_lowercase()) {
                    return false;
                }
                if e.path().join(".git").exists() {
                    found
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .push((e.path().to_path_buf(), rel));
                    return false;
                }
            }
            true
        })
        .build();
    for entry in walk {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                out.skipped.push((String::new(), e.to_string()));
                continue;
            }
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Some(rel) = relative(root, entry.path()) else {
            out.skipped.push((
                entry.path().to_string_lossy().into_owned(),
                "the name is not valid UTF-8".into(),
            ));
            continue;
        };
        if allowed(&rel) && rel != IGNORE_FILE && !rel.contains(COPY_MARK) {
            add(&mut out, entry.path(), rel);
        }
    }
    let ignore_file = root.join(IGNORE_FILE);
    if fs::symlink_metadata(&ignore_file).is_ok_and(|m| m.is_file()) {
        add(&mut out, &ignore_file, IGNORE_FILE.into());
    }
    let mut repos = std::mem::take(&mut *repos.lock().unwrap_or_else(|p| p.into_inner()));
    repos.sort_by(|a, b| a.1.cmp(&b.1));
    out.repos = repos.iter().map(|(p, rel)| repo_info(p, rel)).collect();
    out
}

fn add(out: &mut Scan, path: &Path, rel: String) {
    let read = || -> std::io::Result<Option<FileInfo>> {
        let size = fs::metadata(path)?.len();
        if size > MAX_FILE_BYTES {
            return Ok(None);
        }
        Ok(Some(FileInfo {
            hash: hash_file(path)?,
            size,
        }))
    };
    match read() {
        Ok(Some(i)) => {
            out.files.insert(rel, i);
        }
        Ok(None) => out.skipped.push((rel, "larger than 512 MB".into())),
        Err(e) => out.skipped.push((rel, e.to_string())),
    }
}
