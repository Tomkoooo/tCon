//! Workspace sync, host side (docs/sync.md): a folder in the work folder that isn't a git
//! repository gets its files from a desktop and gives new ones back. Nothing is overwritten.
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Deserialize;
use serde_json::{Value, json};
use tcon_core::workspace::{self, store};

use crate::AppState;
use crate::error::ApiError;
use crate::rpc::{parse, to_json};

#[derive(Deserialize)]
struct CreateArgs {
    name: String,
}

/// `<work>/<name>` with an empty board, for a workspace the host can't clone.
pub fn create(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: CreateArgs = parse(v)?;
    if st.desktop.is_some() {
        return Err(ApiError::forbidden(
            "this host serves the desktop's open projects: open the folder there",
        ));
    }
    let name = a.name.trim();
    if name.is_empty()
        || name.starts_with(['.', '-'])
        || name.contains(['/', '\\', '\0'])
        || name.len() > 200
    {
        return Err(ApiError::bad("not a folder name"));
    }
    let dir = st.work.join(name);
    if dir.is_symlink() || !workspace::is_workspace(&dir) {
        return Err(ApiError::conflict(format!(
            "{name} on the host is a link or a git repository"
        )));
    }
    std::fs::create_dir_all(dir.join(".tcon")).map_err(|e| ApiError::bad(e.to_string()))?;
    let root = st.root(&dir.to_string_lossy())?;
    st.watchers.ensure(&root);
    // Open apps reload their project list.
    st.bus.send(crate::events::resync());
    Ok(json!({ "root": root }))
}

fn side(st: &AppState, root: &str) -> Result<store::Dir, ApiError> {
    let root = st.root(root)?;
    if st.checkouts.repo_of(&root).is_some() || !workspace::is_workspace(Path::new(&root)) {
        return Err(ApiError::conflict(
            "workspace sync is only for folders that aren't git repositories",
        ));
    }
    let mut dir = store::Dir::new(root);
    dir.allow_local = st.checkouts.allow_local;
    Ok(dir)
}

#[derive(Deserialize)]
struct RootArgs {
    root: String,
}

pub fn scan(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: RootArgs = parse(v)?;
    to_json(store::Side::scan(&side(st, &a.root)?).map_err(ApiError::bad)?)
}

#[derive(Deserialize)]
struct FileArgs {
    root: String,
    path: String,
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    data: String,
    #[serde(default)]
    hash: Option<String>,
}

pub fn read(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: FileArgs = parse(v)?;
    let data = store::Side::read(&side(st, &a.root)?, &a.path, a.offset).map_err(ApiError::bad)?;
    Ok(json!({ "data": B64.encode(data) }))
}

pub fn write(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: FileArgs = parse(v)?;
    let data = B64
        .decode(&a.data)
        .map_err(|e| ApiError::bad(format!("bad data: {e}")))?;
    store::Side::write(
        &side(st, &a.root)?,
        &a.path,
        a.offset,
        &data,
        a.hash.as_deref(),
    )
    .map_err(ApiError::bad)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
struct CloneArgs {
    root: String,
    path: String,
    remote: String,
    #[serde(default)]
    branch: String,
}

/// Clone a nested repository into the workspace with the host's own git login.
pub fn clone(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: CloneArgs = parse(v)?;
    store::Side::clone_repo(&side(st, &a.root)?, &a.path, &a.remote, &a.branch)
        .map_err(ApiError::bad)?;
    Ok(Value::Null)
}
