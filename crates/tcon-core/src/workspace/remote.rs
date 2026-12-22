//! The host side of a workspace sync over HTTP, and the three actions the tools run.
use std::path::Path;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::scan::Scan;
use super::store::{Dir, Side};
use super::sync::{self, Base, Copied, Direction, Item};
use crate::sync::engine::{load_state, save_state};
use crate::sync::matching::{ProjectRef, local_ref};
use crate::sync::remote::{HostConfig, HttpHost, SyncLock, load_config};

/// Scanning a few hundred MB or cloning a repository takes longer than a board request.
const SLOW: Duration = Duration::from_secs(600);

struct HostDir<'a> {
    host: &'a HttpHost,
    root: String,
}

impl HostDir<'_> {
    fn call(&self, cmd: &str, mut args: Value) -> Result<Value, String> {
        args["root"] = json!(self.root);
        self.host.rpc_within(cmd, &args, SLOW)
    }
}

impl Side for HostDir<'_> {
    fn scan(&self) -> Result<Scan, String> {
        serde_json::from_value(self.call("workspace_scan", json!({}))?).map_err(|e| e.to_string())
    }
    fn read(&self, path: &str, offset: u64) -> Result<Vec<u8>, String> {
        let v = self.call("workspace_read", json!({"path": path, "offset": offset}))?;
        B64.decode(v["data"].as_str().unwrap_or(""))
            .map_err(|e| format!("bad answer: {e}"))
    }
    fn write(
        &self,
        path: &str,
        offset: u64,
        data: &[u8],
        hash: Option<&str>,
    ) -> Result<(), String> {
        self.call(
            "workspace_write",
            json!({"path": path, "offset": offset, "data": B64.encode(data), "hash": hash}),
        )
        .map(drop)
    }
    fn clone_repo(&self, path: &str, remote: &str, branch: &str) -> Result<(), String> {
        self.call(
            "workspace_clone",
            json!({"path": path, "remote": remote, "branch": branch}),
        )
        .map(drop)
    }
}

/// Files and bytes waiting in one direction.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Amount {
    pub files: usize,
    pub bytes: u64,
}

fn amount(items: &[Item]) -> Amount {
    Amount {
        files: items.len(),
        bytes: items.iter().map(|i| i.size).sum(),
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceReport {
    /// `status`, `push` or `pull`.
    pub action: String,
    /// The folder on the host; empty when the host has none yet.
    pub host_root: String,
    /// Nothing was copied: it is the first transfer, repeat with `yes`.
    pub needs_confirm: bool,
    pub to_push: Amount,
    pub to_pull: Amount,
    pub copied: Copied,
    /// Nested repositories cloned on the host by this run.
    pub cloned: Vec<String>,
    /// Nested repositories: unpushed work, new ones, ones that can't travel.
    pub notes: Vec<String>,
    pub skipped: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct State {
    host_root: String,
    /// A transfer has been confirmed once.
    started: bool,
    files: Base,
}

fn state_path(root: &Path) -> std::path::PathBuf {
    root.join(".tcon/workspace-state.json")
}

/// The host folder of this workspace: the stored match, else by name; `create` makes it.
/// The match is stored for the board sync too.
fn host_root(
    root: &Path,
    cfg: &HostConfig,
    host: &HttpHost,
    create: bool,
) -> Result<Option<String>, String> {
    let st = load_state(root);
    if !st.host_root.is_empty() && st.host_url == cfg.url {
        return Ok(Some(st.host_root));
    }
    let me: ProjectRef = local_ref(root);
    let found = host.projects_match(&me, true)?;
    let found: Vec<&ProjectRef> = found.iter().filter(|p| p.remote.is_none()).collect();
    let dir = match found.as_slice() {
        [one] => one.root.clone(),
        [] if create => host.rpc("workspace_create", &json!({"name": me.name}))?["root"]
            .as_str()
            .ok_or("the host didn't say where the workspace is")?
            .to_string(),
        [] => return Ok(None),
        many => {
            return Err(format!(
                "more than one host project is called {}: {}",
                me.name,
                many.iter()
                    .map(|p| p.root.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    };
    let _lock = SyncLock::acquire(root)?;
    let mut st = load_state(root);
    st.host_root = dir.clone();
    st.host_url = cfg.url.clone();
    save_state(root, &st)?;
    Ok(Some(dir))
}

/// `tcon sync workspace status|push|pull`. The first push or pull only reports the size unless
/// `yes`.
pub fn run(root: &Path, action: &str, yes: bool) -> Result<WorkspaceReport, String> {
    let cfg = load_config().ok_or(
        "no host configured: run `tcon sync connect <https://host>` (token via TCON_SYNC_TOKEN)",
    )?;
    run_with(root, action, yes, cfg)
}

pub fn run_with(
    root: &Path,
    action: &str,
    yes: bool,
    cfg: HostConfig,
) -> Result<WorkspaceReport, String> {
    let dir = match action {
        "status" => None,
        "push" => Some(Direction::Push),
        "pull" => Some(Direction::Pull),
        _ => return Err(format!("unknown workspace action: {action}")),
    };
    if !super::is_workspace(root) {
        return Err("this folder is a git repository: its code travels by git (`tcon sync now` syncs the board)".into());
    }
    let lock = SyncLock::named(root, "workspace.lock")?;
    let host = HttpHost::new(cfg.clone());
    let mut st: State = std::fs::read_to_string(state_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut rep = WorkspaceReport {
        action: action.to_string(),
        ..Default::default()
    };
    let local = Dir::new(root);
    let mine = local.scan()?;
    let create = dir == Some(Direction::Push) && (st.started || yes);
    let found = host_root(root, &cfg, &host, create)?;
    if found.is_none() && dir == Some(Direction::Pull) {
        return Err("the host has no copy of this workspace yet: push it first".into());
    }
    // A stored state about another folder says nothing about this one.
    if found.as_ref().is_some_and(|f| *f != st.host_root) {
        st.files.clear();
        st.started = false;
    }
    let confirm = !st.started && !yes;
    let far = HostDir {
        host: &host,
        root: found.clone().unwrap_or_default(),
    };
    let theirs = match &found {
        Some(_) => far.scan()?,
        None => Scan::default(),
    };
    rep.host_root = far.root.clone();
    st.host_root = far.root.clone();
    let push = sync::plan(root, Direction::Push, &mine, &theirs, &mut st.files);
    let pull = sync::plan(root, Direction::Pull, &mine, &theirs, &mut st.files);
    rep.to_push = amount(&push);
    rep.to_pull = amount(&pull);
    rep.skipped = mine.skipped.clone();
    rep.skipped.extend(theirs.skipped.clone());
    rep.notes = sync::repo_notes(&mine.repos, &theirs.repos);
    if let Some(dir) = dir {
        if confirm {
            rep.needs_confirm = true;
            return Ok(rep);
        }
        let items = if dir == Direction::Push { &push } else { &pull };
        rep.copied = sync::transfer(dir, items, &local, &far, &mut st.files, &|| lock.touch());
        if dir == Direction::Push {
            for r in &mine.repos {
                if r.remote.is_empty() || theirs.repos.iter().any(|h| h.path == r.path) {
                    continue;
                }
                match far.clone_repo(&r.path, &r.remote, &r.branch) {
                    Ok(()) => rep.cloned.push(r.path.clone()),
                    Err(e) => rep.skipped.push((r.path.clone(), e)),
                }
                lock.touch();
            }
        }
        st.started = true;
    }
    if found.is_some() && dir.is_some() {
        let text = serde_json::to_string(&st).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(root.join(".tcon")).map_err(|e| e.to_string())?;
        std::fs::write(state_path(root), text).map_err(|e| e.to_string())?;
    }
    Ok(rep)
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", bytes as f64 / 1_073_741_824.0),
    }
}

/// The report as the CLI prints it.
pub fn summary(r: &WorkspaceReport) -> String {
    let amount = |a: &Amount| format!("{} file(s), {}", a.files, size(a.bytes));
    let mut out = vec![match r.host_root.as_str() {
        "" => "The host has no copy of this workspace yet.".to_string(),
        h => format!("Host folder: {h}"),
    }];
    if r.needs_confirm {
        let (a, word) = if r.action == "push" {
            (&r.to_push, "upload")
        } else {
            (&r.to_pull, "download")
        };
        out.push(format!(
            "First transfer: {} to {word}. Nothing was copied; run `tcon sync workspace {} --yes`.",
            amount(a),
            r.action
        ));
    } else if r.action == "status" {
        out.push(format!("To push: {}", amount(&r.to_push)));
        out.push(format!("To pull: {}", amount(&r.to_pull)));
    } else {
        out.push(format!(
            "{} {} file(s), {}",
            if r.action == "push" {
                "Pushed"
            } else {
                "Pulled"
            },
            r.copied.paths.len(),
            size(r.copied.bytes)
        ));
    }
    for c in &r.copied.copies {
        out.push(format!("  differs, saved beside the original: {c}"));
    }
    for c in &r.cloned {
        out.push(format!("  cloned on the host: {c}"));
    }
    for n in &r.notes {
        out.push(format!("  {n}"));
    }
    for (p, why) in r.copied.failed.iter().chain(&r.skipped) {
        out.push(format!("  not copied: {p} ({why})"));
    }
    out.join("\n")
}
