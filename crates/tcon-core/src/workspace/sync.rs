//! Compare two sides of a workspace and copy one way. Nothing is ever overwritten or deleted: a
//! file that differs arrives next to the other one as `name.sync-conflict-<from>-<hash>.ext`.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::scan::{self, COPY_MARK, RepoInfo, Scan};
use super::store::{CHUNK, Side};

/// The hashes each side had when a file was last in step (or copied from that side). Lives in
/// `.tcon/workspace-state.json` here, never synced.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Seen {
    pub local: String,
    pub host: String,
}

pub type Base = BTreeMap<String, Seen>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Direction {
    Push,
    Pull,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub path: String,
    /// Where it goes: `path`, or the name of a conflict copy.
    pub dest: String,
    pub hash: String,
    pub size: u64,
}

/// `a/b.md` → `a/b.sync-conflict-host-1a2b3c4d.md`.
pub fn copy_name(path: &str, from: &str, hash: &str) -> String {
    let short = &hash[..hash.len().min(8)];
    let name_at = path.rfind('/').map_or(0, |i| i + 1);
    let cut = match path[name_at..].rfind('.') {
        Some(i) if i > 0 => name_at + i,
        _ => path.len(),
    };
    let (stem, ext) = path.split_at(cut);
    format!("{stem}{COPY_MARK}{from}-{short}{ext}")
}

/// Inside a nested repository of either side?
fn in_repo(path: &str, repos: &BTreeSet<&str>) -> bool {
    path.match_indices('/')
        .any(|(i, _)| repos.contains(&path[..i]))
}

/// What `dir` would copy. `base` learns about files that are identical on both sides.
pub fn plan(root: &Path, dir: Direction, local: &Scan, host: &Scan, base: &mut Base) -> Vec<Item> {
    let repos: BTreeSet<&str> = local
        .repos
        .iter()
        .chain(&host.repos)
        .map(|r| r.path.as_str())
        .collect();
    let ignore = scan::sync_ignore(root);
    let (from, to, who) = match dir {
        Direction::Push => (local, host, "local"),
        Direction::Pull => (host, local, "host"),
    };
    let mut out = Vec::new();
    for (path, f) in &from.files {
        if !scan::allowed(path)
            || in_repo(path, &repos)
            || (dir == Direction::Pull
                && ignore.matched_path_or_any_parents(path, false).is_ignore())
        {
            continue;
        }
        let seen = base.get(path);
        let sent = seen.map(|s| match dir {
            Direction::Push => &s.local,
            Direction::Pull => &s.host,
        });
        let dest = match to.files.get(path) {
            Some(t) if t.hash == f.hash => {
                base.insert(
                    path.clone(),
                    Seen {
                        local: f.hash.clone(),
                        host: f.hash.clone(),
                    },
                );
                continue;
            }
            // Unchanged here since it was last in step: the other side's edit or delete stands.
            _ if sent == Some(&f.hash) => continue,
            Some(_) => copy_name(path, who, &f.hash),
            None => path.clone(),
        };
        out.push(Item {
            path: path.clone(),
            dest,
            hash: f.hash.clone(),
            size: f.size,
        });
    }
    out
}

fn mark(base: &mut Base, dir: Direction, item: &Item) {
    let s = base.entry(item.path.clone()).or_default();
    if item.dest == item.path {
        s.local = item.hash.clone();
        s.host = item.hash.clone();
    } else if dir == Direction::Push {
        s.local = item.hash.clone();
    } else {
        s.host = item.hash.clone();
    }
}

/// Copy one file between two sides, chunk by chunk.
fn copy(from: &dyn Side, to: &dyn Side, item: &Item, tick: &dyn Fn()) -> Result<(), String> {
    let mut offset = 0;
    loop {
        let data = from.read(&item.path, offset)?;
        let next = offset + data.len() as u64;
        let last = data.len() < CHUNK || next >= item.size;
        to.write(
            &item.dest,
            offset,
            &data,
            last.then_some(item.hash.as_str()),
        )?;
        tick();
        if last {
            return Ok(());
        }
        offset = next;
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Copied {
    pub paths: Vec<String>,
    /// Among them, the conflict copies.
    pub copies: Vec<String>,
    pub bytes: u64,
    pub failed: Vec<(String, String)>,
}

/// Copy what [`plan`] listed. A file that fails is reported and tried again next time.
pub fn transfer(
    dir: Direction,
    items: &[Item],
    local: &dyn Side,
    host: &dyn Side,
    base: &mut Base,
    tick: &dyn Fn(),
) -> Copied {
    let (from, to) = match dir {
        Direction::Push => (local, host),
        Direction::Pull => (host, local),
    };
    let mut out = Copied::default();
    for item in items {
        match copy(from, to, item, tick) {
            Ok(()) => {
                mark(base, dir, item);
                out.bytes += item.size;
                if item.dest != item.path {
                    out.copies.push(item.dest.clone());
                }
                out.paths.push(item.dest.clone());
            }
            // The host is gone: don't try the other thousands.
            Err(e) if e.contains("unreachable") => {
                out.failed.push((item.path.clone(), e));
                break;
            }
            Err(e) => out.failed.push((item.path.clone(), e)),
        }
    }
    out
}

fn work(r: &RepoInfo) -> Option<String> {
    let mut parts = vec![];
    if r.unpushed > 0 {
        parts.push(format!("{} unpushed commit(s)", r.unpushed));
    }
    if r.dirty {
        parts.push("uncommitted changes".into());
    }
    (!parts.is_empty()).then(|| parts.join(" and "))
}

/// What the user should know about the nested repositories on both sides.
pub fn repo_notes(local: &[RepoInfo], host: &[RepoInfo]) -> Vec<String> {
    let mut out = vec![];
    for r in local {
        let there = host.iter().any(|h| h.path == r.path);
        if let Some(w) = work(r) {
            out.push(format!("{}: {w} here; the host won't see them", r.path));
        }
        if !there && r.remote.is_empty() {
            out.push(format!(
                "{}: no usable git remote, so it is not copied to the host",
                r.path
            ));
        }
    }
    for r in host {
        if let Some(w) = work(r) {
            out.push(format!("{}: {w} on the host; push them there", r.path));
        }
        if !local.iter().any(|l| l.path == r.path) {
            out.push(if r.remote.is_empty() {
                format!("{}: new repository on the host, without a remote", r.path)
            } else {
                format!(
                    "{}: new on the host; get it with `git clone {} {}`",
                    r.path, r.remote, r.path
                )
            });
        }
    }
    out
}
