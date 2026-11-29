//! Projects: the folders directly under the work folder that have a `.tcon` board.
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::error::ApiError;

#[derive(Serialize, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub root: String,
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
            })
        })
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

/// A client-supplied project root, checked to be a folder inside the work folder (symlinks and
/// `..` resolved). Returns the canonical path, which the board and the events use.
pub fn resolve_root(work: &Path, root: &str) -> Result<String, ApiError> {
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
    if canon == work || !canon.starts_with(work) || !canon.is_dir() {
        return Err(ApiError::forbidden(format!(
            "{root} is not a project in the work folder"
        )));
    }
    Ok(canon.to_string_lossy().into_owned())
}
