//! Project identity by git remote. A project in an account / sync is "the repository at this
//! remote", not a folder on one machine, so a server can clone it when an agent needs it
//! (`checkout.rs`). The id is the normalized remote (`github.com/org/repo`), the same one board
//! sync matches on (`sync::matching`).
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::process::git;
use crate::sync::matching::normalize_remote;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RepoRef {
    /// Normalized remote: `github.com/org/repo`.
    pub id: String,
    pub name: String,
    /// Clone URL without credentials.
    pub remote: String,
    pub default_branch: String,
}

/// FNV-1a, for the id of a local remote (tests, self-hosted folders).
fn fnv(s: &str) -> u32 {
    s.bytes().fold(0x811c9dc5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x01000193)
    })
}

/// Check a clone URL and give back its project id. Refuses what must never travel or run:
/// credentials in the URL, `file://` and local paths (unless `allow_local`, for tests and
/// single-machine setups), and helper-style remotes such as `ext::…`.
pub fn parse_remote(url: &str, allow_local: bool) -> Result<(String, String), String> {
    let url = url.trim();
    if url.is_empty() || url.len() > 500 || url.chars().any(|c| c.is_control() || c == ' ') {
        return Err("Not a git remote URL.".into());
    }
    if url.starts_with('-') || url.contains("::") {
        return Err("Not a git remote URL.".into());
    }
    let local = url.starts_with('/') || url.starts_with("file://");
    if local {
        if !allow_local {
            return Err(
                "Local paths and file:// remotes aren't allowed; use an https or ssh remote."
                    .into(),
            );
        }
        let path = url.trim_start_matches("file://").trim_end_matches('/');
        let base = Path::new(path)
            .file_name()
            .map(|s| s.to_string_lossy().trim_end_matches(".git").to_string())
            .unwrap_or_else(|| "repo".into());
        let base: String = base
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        return Ok((format!("local/{base}-{:08x}", fnv(path)), path.to_string()));
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        if !["https", "http", "ssh", "git"].contains(&scheme.to_lowercase().as_str()) {
            return Err(format!("Unsupported remote scheme: {scheme}"));
        }
        let head = rest.split('/').next().unwrap_or("");
        if let Some((userinfo, _)) = head.rsplit_once('@') {
            // `ssh://git@host/…` is just the account name; anything with a secret is refused.
            if userinfo.contains(':') || scheme.to_lowercase() != "ssh" {
                return Err("Remote URLs must not contain credentials; log in with the git credential helper on the server instead.".into());
            }
        }
    } else if url.contains('@') {
        // scp style `git@host:org/repo`: only the plain user, no password.
        let user = url.split('@').next().unwrap_or("");
        if user.contains(':') || user.contains('/') || !url.contains(':') {
            return Err("Not a git remote URL.".into());
        }
    } else {
        return Err(
            "Not a git remote URL (use https://host/org/repo or git@host:org/repo).".into(),
        );
    }
    let id = normalize_remote(url);
    let ok = id.contains('/')
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
    if !ok || id.starts_with('/') || id.ends_with('/') {
        return Err("Not a git remote URL.".into());
    }
    Ok((id, url.to_string()))
}

/// Build the [`RepoRef`] for a clone URL.
pub fn from_remote(url: &str, name: Option<&str>, allow_local: bool) -> Result<RepoRef, String> {
    let (id, remote) = parse_remote(url, allow_local)?;
    let name = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| id.rsplit('/').next().unwrap_or(&id).to_string());
    Ok(RepoRef {
        id,
        name,
        remote,
        default_branch: "main".into(),
    })
}

/// The repository in `root`: its `origin` (credentials in the URL are an error, not stripped,
/// so they never get stored) and its default branch (`origin/HEAD`, else `main`).
pub fn detect(root: &Path, allow_local: bool) -> Option<RepoRef> {
    let dir = root.to_string_lossy();
    let url = git(&dir, &["remote", "get-url", "origin"]).ok()?;
    let mut r = from_remote(&url, root.file_name().and_then(|n| n.to_str()), allow_local).ok()?;
    if let Ok(head) = git(
        &dir,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    ) && let Some(b) = head.strip_prefix("origin/")
    {
        r.default_branch = b.to_string();
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_repo_same_id() {
        let a = parse_remote("git@github.com:Org/Repo.git", false)
            .unwrap()
            .0;
        let b = parse_remote("https://github.com/org/repo", false)
            .unwrap()
            .0;
        let c = parse_remote("ssh://git@github.com/org/repo.git", false)
            .unwrap()
            .0;
        assert_eq!(a, "github.com/org/repo");
        assert_eq!(a, b);
        assert_eq!(a, c);
    }

    #[test]
    fn refuses_credentials_and_local() {
        for bad in [
            "https://user:token@github.com/o/r",
            "https://token@github.com/o/r",
            "ssh://git:pw@host/o/r",
            "file:///srv/repo.git",
            "/srv/repo.git",
            "ext::sh -c evil",
            "--upload-pack=x",
            "github.com/o/r",
            "ftp://host/o/r",
            "",
        ] {
            assert!(parse_remote(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn local_only_when_allowed() {
        let (id, url) = parse_remote("/tmp/x/origin.git", true).unwrap();
        assert!(id.starts_with("local/origin-"));
        assert_eq!(url, "/tmp/x/origin.git");
    }

    #[test]
    fn name_defaults_to_repo() {
        let r = from_remote("https://github.com/o/my-repo.git", None, false).unwrap();
        assert_eq!(r.name, "my-repo");
        assert_eq!(r.default_branch, "main");
    }
}
