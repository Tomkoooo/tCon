//! Projects: the folders directly under the work folder that have a `.tcon` board.
use std::fs;
use std::path::Path;

use serde::Serialize;
use tcon_core::checkout::{Layout, Registry};

use crate::error::ApiError;

#[derive(Serialize, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub root: String,
    /// Registered projects only: the normalized git remote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// Registered projects only: `none` (no clone now), `present` or `busy`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout: Option<String>,
    /// Headless host: how the last code update went (`tcon_core::freshen`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<tcon_core::freshen::Freshness>,
}

/// Where registered (by remote) projects live: their board folders and on-demand clones.
#[derive(Clone, Debug)]
pub struct Checkouts {
    pub layout: Layout,
    pub registry: Registry,
    /// Accept local paths as remotes (tests, a single machine); off by default.
    pub allow_local: bool,
}

impl Checkouts {
    pub fn repo_of(&self, root: &str) -> Option<tcon_core::repo::RepoRef> {
        self.registry.by_root(&self.layout, Path::new(root))
    }
}

/// `work` must be canonical (the host canonicalizes it at startup).
pub fn list(work: &Path) -> Vec<Project> {
    let Ok(rd) = fs::read_dir(work) else {
        return vec![];
    };
    let mut out: Vec<Project> = rd
        .flatten()
        .filter(|e| e.path().join(".tcon").is_dir())
        .filter_map(|e| {
            let root = e.path().canonicalize().ok()?;
            root.starts_with(work).then(|| Project {
                name: e.file_name().to_string_lossy().into_owned(),
                root: root.to_string_lossy().into_owned(),
                remote: None,
                checkout: None,
                code: None,
            })
        })
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

/// The work folder's projects plus the registered ones.
pub fn list_all(work: &Path, co: &Checkouts) -> Vec<Project> {
    let mut out = list(work);
    for r in co.registry.load() {
        let state = tcon_core::checkout::state(&co.layout, &r.id);
        out.push(Project {
            name: r.name,
            root: co.layout.dir_of(&r.id).to_string_lossy().into_owned(),
            remote: Some(r.id),
            checkout: Some(
                match state {
                    tcon_core::checkout::State::None => "none",
                    tcon_core::checkout::State::Present => "present",
                    tcon_core::checkout::State::Busy => "busy",
                }
                .into(),
            ),
            code: None,
        });
    }
    out
}

/// A client-supplied project root: a folder inside the work folder, or the folder of a registered
/// project (symlinks and `..` resolved). Returns the canonical path, which the board and the
/// events use.
pub fn resolve_root(work: &Path, co: &Checkouts, root: &str) -> Result<String, ApiError> {
    if root.trim().is_empty() {
        return Err(ApiError::bad("missing root"));
    }
    let p = Path::new(root);
    if !p.is_absolute() {
        return Err(ApiError::bad("root must be an absolute path"));
    }
    let canon = p
        .canonicalize()
        .map_err(|_| ApiError::bad(format!("no such folder: {root}")))?;
    if canon.is_dir() && co.repo_of(&canon.to_string_lossy()).is_some() {
        return Ok(canon.to_string_lossy().into_owned());
    }
    if canon == work || !canon.starts_with(work) || !canon.is_dir() {
        return Err(ApiError::forbidden(format!(
            "{root} is not a project in the work folder"
        )));
    }
    Ok(canon.to_string_lossy().into_owned())
}

fn name_of(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.to_string_lossy().into_owned())
}

/// The desktop's open projects that have a board, canonical and without duplicates.
pub fn from_list(roots: &[String]) -> Vec<Project> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Project> = roots
        .iter()
        .filter_map(|r| Path::new(r).canonicalize().ok())
        .filter(|p| p.join(".tcon").is_dir() && seen.insert(p.clone()))
        .map(|p| Project {
            name: name_of(&p),
            root: p.to_string_lossy().into_owned(),
            remote: None,
            checkout: None,
            code: None,
        })
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

/// A client-supplied path, checked to be one of `roots` or inside one (symlinks and `..`
/// resolved). Returns the canonical path.
pub fn resolve_in_list(roots: &[String], root: &str) -> Result<String, ApiError> {
    if root.trim().is_empty() {
        return Err(ApiError::bad("missing root"));
    }
    let p = Path::new(root);
    if !p.is_absolute() {
        return Err(ApiError::bad("root must be an absolute path"));
    }
    let canon = p
        .canonicalize()
        .map_err(|_| ApiError::bad(format!("no such file or folder: {root}")))?;
    let inside = roots
        .iter()
        .filter_map(|r| Path::new(r).canonicalize().ok())
        .any(|r| canon.starts_with(&r));
    if !inside {
        return Err(ApiError::forbidden(format!(
            "{root} is not inside a project open in tCon"
        )));
    }
    Ok(canon.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_list_confines_paths_to_open_projects() {
        let base = std::env::temp_dir().join(format!("tcon-projects-{}", uuid::Uuid::new_v4()));
        let a = base.join("a");
        let b = base.join("b");
        std::fs::create_dir_all(a.join(".tcon")).unwrap();
        std::fs::create_dir_all(a.join("src")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let roots = vec![
            a.to_string_lossy().into_owned(),
            b.to_string_lossy().into_owned(),
        ];
        let listed = from_list(&roots);
        assert_eq!(listed.len(), 1, "only projects with a board are listed");
        assert!(resolve_in_list(&roots, &a.join("src").to_string_lossy()).is_ok());
        assert!(resolve_in_list(&roots, &b.to_string_lossy()).is_ok());
        let escape = a.join("..").join("..");
        assert!(resolve_in_list(&roots, &escape.to_string_lossy()).is_err());
        assert!(resolve_in_list(&roots, "relative").is_err());
        #[cfg(unix)]
        {
            let link = a.join("out");
            std::os::unix::fs::symlink(std::env::temp_dir(), &link).unwrap();
            assert!(
                resolve_in_list(&roots, &link.to_string_lossy()).is_err(),
                "a symlink out of the project is refused"
            );
        }
        let _ = std::fs::remove_dir_all(base);
    }
}
