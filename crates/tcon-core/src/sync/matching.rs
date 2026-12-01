//! Match a local project and a host project by git remote, not by path (`/Users/a/x` vs
//! `/home/b/x`).
use std::path::Path;

use serde::{Deserialize, Serialize};

/// `git@github.com:Org/Repo.git`, `https://user:pw@GitHub.com/org/repo/` → `github.com/org/repo`.
/// Credentials in the URL are dropped (they must never travel).
pub fn normalize_remote(url: &str) -> String {
    let u = url.trim();
    let u = u.split_once("://").map_or(u, |(_, rest)| rest);
    // Drop `user[:password]@` (only before the first `/`).
    let head_end = u.find('/').unwrap_or(u.len());
    let u = match u[..head_end].rfind('@') {
        Some(at) => &u[at + 1..],
        None => u,
    };
    let (host, path) = split_host_path(u);
    let host = host.split(':').next().unwrap_or(host).to_lowercase();
    let path = path
        .trim_matches('/')
        .trim_end_matches(".git")
        .trim_matches('/')
        .to_lowercase();
    format!("{host}/{path}")
}

fn split_host_path(s: &str) -> (&str, &str) {
    // `host:path` (scp) or `host/path` (url, maybe with a :port).
    match (s.find('/'), s.find(':')) {
        (Some(sl), Some(c)) if c < sl && !s[c + 1..sl].chars().all(|x| x.is_ascii_digit()) => {
            (&s[..c], &s[c + 1..])
        }
        (None, Some(c)) => (&s[..c], &s[c + 1..]),
        (Some(sl), _) => (&s[..sl], &s[sl + 1..]),
        (None, None) => (s, ""),
    }
}

/// The normalized `origin` remote of a git project (else the first remote).
pub fn git_remote(root: &Path) -> Option<String> {
    let repo = git2::Repository::open(root).ok()?;
    let remotes = repo.remotes().ok()?;
    let names: Vec<String> = (0..remotes.len())
        .filter_map(|i| remotes.get(i).ok().flatten().map(|s| s.to_string()))
        .collect();
    let name = if names.iter().any(|n| n == "origin") {
        "origin".to_string()
    } else {
        names.into_iter().next()?
    };
    let r = repo.find_remote(&name).ok()?;
    let n = normalize_remote(r.url().ok()?);
    (n.len() > 1 && n.contains('/')).then_some(n)
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRef {
    pub name: String,
    pub root: String,
    pub remote: Option<String>,
}

/// This folder as a [`ProjectRef`].
pub fn local_ref(root: &Path) -> ProjectRef {
    ProjectRef {
        name: root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        root: root.to_string_lossy().into_owned(),
        remote: git_remote(root),
    }
}

/// Which of `candidates` (the other side's projects) is the same project as `me`: the same
/// normalized remote; without a remote only an explicit `by_name` falls back to the folder name.
pub fn find_match<'a>(
    me: &ProjectRef,
    candidates: &'a [ProjectRef],
    by_name: bool,
) -> Vec<&'a ProjectRef> {
    candidates
        .iter()
        .filter(|c| match (&me.remote, &c.remote) {
            (Some(a), Some(b)) => a == b,
            _ => by_name && c.name.eq_ignore_ascii_case(&me.name),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes_normalize() {
        for u in [
            "git@github.com:Tomkoooo/tCon.git",
            "https://github.com/tomkoooo/tcon",
            "https://user:secret@GitHub.com/Tomkoooo/tCon.git/",
            "ssh://git@github.com/Tomkoooo/tCon.git",
            "ssh://git@github.com:22/Tomkoooo/tCon",
        ] {
            assert_eq!(normalize_remote(u), "github.com/tomkoooo/tcon", "{u}");
        }
        assert!(!normalize_remote("https://user:secret@h.io/a/b").contains("secret"));
    }

    #[test]
    fn matches_by_remote_not_path() {
        let me = ProjectRef {
            name: "tCon".into(),
            root: "/Users/a/tCon".into(),
            remote: Some("github.com/x/tcon".into()),
        };
        let host = vec![
            ProjectRef {
                name: "tcon-old".into(),
                root: "/home/b/work/tcon-old".into(),
                remote: Some("github.com/x/other".into()),
            },
            ProjectRef {
                name: "tcon".into(),
                root: "/home/b/work/tcon".into(),
                remote: Some("github.com/x/tcon".into()),
            },
        ];
        let m = find_match(&me, &host, false);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].root, "/home/b/work/tcon");
        // No remote: only by name, and only when asked.
        let plain = ProjectRef {
            remote: None,
            name: "notes".into(),
            root: "/x/notes".into(),
        };
        let cands = vec![ProjectRef {
            name: "Notes".into(),
            root: "/h/Notes".into(),
            remote: None,
        }];
        assert!(find_match(&plain, &cands, false).is_empty());
        assert_eq!(find_match(&plain, &cands, true).len(), 1);
    }
}
