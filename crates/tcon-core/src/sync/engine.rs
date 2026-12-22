//! The sync loop: compare this project's board files with a [`Remote`] (the host), merge what
//! both sides changed, renumber task ids created while apart, and push the result.
//!
//! The client drives everything; the remote is a dumb file store with a stale-write check, so
//! the same code runs against the real host (HTTP) and against a folder in tests.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::merge::{self, canonical, hash, merge_text, replace_id, with_local_keys_of};
use super::paths::{MAX_FILE_BYTES, is_syncable_path, task_number};

pub type Manifest = BTreeMap<String, String>;

/// One file to push. `base_hash` is the remote's hash this edit builds on (`None`: new file).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PushFile {
    pub path: String,
    pub text: String,
    #[serde(default)]
    pub base_hash: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PushResult {
    pub path: String,
    /// `ok`, `stale` (the remote changed meanwhile) or `refused: <why>`.
    pub status: String,
}

pub trait Remote {
    fn manifest(&self) -> Result<Manifest, String>;
    fn pull(&self, paths: &[String]) -> Result<BTreeMap<String, String>, String>;
    fn push(&self, files: &[PushFile]) -> Result<Vec<PushResult>, String>;
}

/// Board files of a project, with their hashes.
pub fn local_manifest(root: &Path) -> Manifest {
    let mut m = Manifest::new();
    let mut add = |rel: String| {
        if !is_syncable_path(&rel) {
            return;
        }
        let p = root.join(&rel);
        let Ok(meta) = fs::symlink_metadata(&p) else {
            return;
        };
        if !meta.is_file() || meta.len() as usize > MAX_FILE_BYTES {
            return;
        }
        if let Ok(text) = fs::read_to_string(&p) {
            m.insert(rel, hash(&text));
        }
    };
    add(".tcon/board.json".into());
    for dir in ["tasks", "plans", "reviews"] {
        if let Ok(rd) = fs::read_dir(root.join(".tcon").join(dir)) {
            for e in rd.flatten() {
                add(format!(".tcon/{dir}/{}", e.file_name().to_string_lossy()));
            }
        }
    }
    m
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("sync-tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The host side: serves a project folder. Used by `tcon-host` and by tests.
pub struct DirRemote {
    pub root: PathBuf,
}

impl Remote for DirRemote {
    fn manifest(&self) -> Result<Manifest, String> {
        Ok(local_manifest(&self.root))
    }

    fn pull(&self, paths: &[String]) -> Result<BTreeMap<String, String>, String> {
        let mut out = BTreeMap::new();
        for p in paths {
            if !is_syncable_path(p) {
                return Err(format!("refused path: {p}"));
            }
            if let Ok(t) = fs::read_to_string(self.root.join(p)) {
                out.insert(p.clone(), t);
            }
        }
        Ok(out)
    }

    fn push(&self, files: &[PushFile]) -> Result<Vec<PushResult>, String> {
        let mut res = Vec::new();
        for f in files {
            let status = self.push_one(f);
            res.push(PushResult {
                path: f.path.clone(),
                status,
            });
        }
        Ok(res)
    }
}

impl DirRemote {
    fn push_one(&self, f: &PushFile) -> String {
        if !is_syncable_path(&f.path) {
            return "refused: path is not syncable".into();
        }
        if f.text.len() > MAX_FILE_BYTES {
            return "refused: file too large".into();
        }
        let target = self.root.join(&f.path);
        let existing = fs::read_to_string(&target).ok();
        match (&existing, &f.base_hash) {
            (Some(e), Some(h)) if hash(e) == *h => {}
            (None, None) => {}
            (Some(e), None) if hash(e) == hash(&f.text) => return "ok".into(),
            _ => return "stale".into(),
        }
        let text = if f.path.starts_with(".tcon/tasks/") {
            with_local_keys_of(&f.text, existing.as_deref())
        } else {
            f.text.clone()
        };
        match write_atomic(&target, &text) {
            Ok(()) => "ok".into(),
            Err(e) => format!("refused: {e}"),
        }
    }
}

/// Everything remembered between two syncs of a project; lives in `.tcon/sync-state.json`
/// (never synced).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncState {
    pub host_url: String,
    /// The project's folder on the host.
    pub host_root: String,
    pub last_sync: String,
    /// Set while the host is unreachable; cleared by the next good sync.
    pub offline_since: String,
    pub last_error: String,
    /// Canonical text of each file at the last sync (the common ancestor for the next merge).
    pub base: BTreeMap<String, String>,
    /// This machine's runner id; set by the caller so queued cards get a `runner:` (see
    /// [`stamp_queued`]). Never saved.
    #[serde(skip)]
    pub machine: String,
}

pub fn state_path(root: &Path) -> PathBuf {
    root.join(".tcon").join("sync-state.json")
}

pub fn load_state(root: &Path) -> SyncState {
    fs::read_to_string(state_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_state(root: &Path, st: &SyncState) -> Result<(), String> {
    let t = serde_json::to_string_pretty(st).map_err(|e| e.to_string())?;
    write_atomic(&state_path(root), &t)
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub pulled: Vec<String>,
    pub pushed: Vec<String>,
    pub merged: Vec<String>,
    /// Files that now carry conflict markers.
    pub conflicts: Vec<String>,
    /// `(old id, new id)` for tasks created offline whose id the host had already used.
    pub renumbered: Vec<(String, String)>,
    /// `(path, why)`: not synced this round.
    pub skipped: Vec<(String, String)>,
    /// Files the host changed while we pushed; the next sync picks them up.
    pub stale: Vec<String>,
}

fn id_of(rel: &str) -> String {
    format!("T-{}", task_number(rel).unwrap_or(0))
}

fn field(text: &str, key: &str) -> String {
    for l in text.lines().skip(1) {
        if l.trim_end() == "---" {
            break;
        }
        if let Some(v) = l.strip_prefix(&format!("{key}:")) {
            return v.trim().trim_matches('"').trim_matches('\'').to_string();
        }
    }
    String::new()
}

fn has_branch_or_commits(text: &str) -> bool {
    !field(text, "branch").is_empty() || {
        let c = field(text, "commits");
        !c.is_empty() && c != "[]"
    }
}

fn read(root: &Path, rel: &str) -> Option<String> {
    fs::read_to_string(root.join(rel)).ok()
}

/// Run one sync round. Safe to repeat; a failed round leaves local files merged but un-pushed
/// files simply differ from the base and go out next time (that is the offline queue).
pub fn sync_project(
    root: &Path,
    remote: &dyn Remote,
    st: &mut SyncState,
) -> Result<Report, String> {
    let mut rep = Report::default();
    stamp_origin(root, st);
    let mut local = local_manifest(root);
    let rmt: Manifest = remote
        .manifest()?
        .into_iter()
        .filter(|(p, _)| {
            let ok = is_syncable_path(p);
            if !ok {
                rep.skipped.push((p.clone(), "not a syncable path".into()));
            }
            ok
        })
        .collect();

    // 1. Ids created on both sides while apart: the host keeps its id, ours is renumbered.
    let mut taken: BTreeSet<u64> = local
        .keys()
        .chain(rmt.keys())
        .chain(st.base.keys())
        .filter_map(|p| task_number(p))
        .collect();
    let collisions: Vec<String> = local
        .iter()
        .filter(|(p, h)| {
            task_number(p).is_some()
                && !st.base.contains_key(*p)
                && rmt.get(*p).is_some_and(|r| r != *h)
        })
        .map(|(p, _)| p.clone())
        .collect();
    let mut blocked: BTreeSet<String> = BTreeSet::new();
    let mut renames: Vec<(String, String)> = Vec::new();
    for p in collisions {
        let text = read(root, &p).unwrap_or_default();
        if has_branch_or_commits(&text) {
            let flagged = merge_flag(&text, "id-collision");
            let _ = write_atomic(&root.join(&p), &flagged);
            rep.skipped.push((
                p.clone(),
                "id already used on the host and this task has a branch: renumber it by hand"
                    .into(),
            ));
            blocked.insert(p);
            continue;
        }
        let new = taken.iter().max().copied().unwrap_or(0) + 1;
        taken.insert(new);
        renames.push((id_of(&p), format!("T-{new}")));
    }
    if !renames.is_empty() {
        renumber_local(root, st, &renames, &local)?;
        for (o, n) in &renames {
            rep.renumbered.push((o.clone(), n.clone()));
        }
        local = local_manifest(root);
    }

    // 2. Decide per file.
    let all: BTreeSet<&String> = local.keys().chain(rmt.keys()).collect();
    let need_pull: Vec<String> = all
        .iter()
        .filter(|p| rmt.contains_key(**p) && local.get(**p) != rmt.get(**p))
        .map(|p| (*p).clone())
        .filter(|p| !blocked.contains(p))
        .collect();
    let remote_text = if need_pull.is_empty() {
        BTreeMap::new()
    } else {
        remote.pull(&need_pull)?
    };
    let mut outgoing: Vec<PushFile> = Vec::new();
    let mut out_text: BTreeMap<String, String> = BTreeMap::new();
    for p in all.iter().map(|p| (*p).clone()) {
        if blocked.contains(&p) {
            continue;
        }
        let l = local.get(&p);
        let r = rmt.get(&p);
        match (l, r) {
            (Some(lh), Some(rh)) if lh == rh => {
                if let Some(t) = read(root, &p) {
                    st.base.insert(p.clone(), canonical(&t));
                }
            }
            (None, Some(_)) => {
                let Some(t) = remote_text.get(&p) else {
                    continue;
                };
                let text = merge::with_local_keys_of(t, None);
                write_atomic(&root.join(&p), &stamp_from_host(st, &p, text))?;
                st.base.insert(p.clone(), canonical(t));
                rep.pulled.push(p);
            }
            (Some(_), None) => {
                let t = read(root, &p).unwrap_or_default();
                outgoing.push(PushFile {
                    path: p.clone(),
                    text: canonical(&t),
                    base_hash: None,
                });
                out_text.insert(p, canonical(&t));
            }
            (Some(_), Some(rh)) => {
                let Some(rt) = remote_text.get(&p) else {
                    continue;
                };
                let lt = read(root, &p).unwrap_or_default();
                let base = st.base.get(&p).map(String::as_str);
                let merged_text = if p == ".tcon/board.json" {
                    board_merge(root, base, &lt, rt, &mut rep)
                } else {
                    let m = merge_text(base, &lt, rt);
                    if m.conflict {
                        rep.conflicts.push(p.clone());
                    }
                    stamp_from_host(st, &p, m.text)
                };
                if merged_text != lt {
                    write_atomic(&root.join(&p), &merged_text)?;
                    rep.merged.push(p.clone());
                }
                if hash(&merged_text) != *rh {
                    outgoing.push(PushFile {
                        path: p.clone(),
                        text: canonical(&merged_text),
                        base_hash: Some(rh.clone()),
                    });
                    out_text.insert(p, canonical(&merged_text));
                } else {
                    st.base.insert(p, canonical(&merged_text));
                }
            }
            (None, None) => {}
        }
    }

    // 3. Push.
    if !outgoing.is_empty() {
        for r in remote.push(&outgoing)? {
            match r.status.as_str() {
                "ok" => {
                    if let Some(t) = out_text.get(&r.path) {
                        st.base.insert(r.path.clone(), t.clone());
                    }
                    rep.pushed.push(r.path);
                }
                "stale" => rep.stale.push(r.path),
                other => rep.skipped.push((r.path, other.to_string())),
            }
        }
    }
    // Count files that still carry markers (from earlier rounds too).
    for p in local_manifest(root).keys() {
        if read(root, p).is_some_and(|t| merge::has_conflict_markers(&t))
            && !rep.conflicts.contains(p)
        {
            rep.conflicts.push(p.clone());
        }
    }
    st.last_sync = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    st.offline_since.clear();
    st.last_error.clear();
    Ok(rep)
}

/// The text with `runner: <id>` added, when it is a queued or worked-on card that names none.
fn stamp_queued(text: &str, runner: &str) -> Option<String> {
    let agent = field(text, "agent");
    if !crate::machine::ACTIVE.contains(&agent.as_str()) || !field(text, "runner").is_empty() {
        return None;
    }
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let close = format!("{eol}---{eol}");
    text.contains(&close)
        .then(|| text.replacen(&close, &format!("{eol}runner: {runner}{close}"), 1))
}

/// Before a sync: give the active cards that name no machine one, so only that machine's queue
/// starts them. A card that became active here is ours; one both sides already knew as active is
/// the host's.
fn stamp_origin(root: &Path, st: &SyncState) {
    if st.machine.is_empty() {
        return;
    }
    for p in local_manifest(root).keys() {
        if !p.starts_with(".tcon/tasks/") {
            continue;
        }
        let Some(text) = read(root, p) else {
            continue;
        };
        let known = st
            .base
            .get(p)
            .is_some_and(|b| field(b, "agent") == field(&text, "agent"));
        // Pane and session never travel: a card with one here was worked here.
        let worked_here = !field(&text, "pane").is_empty() || !field(&text, "session").is_empty();
        let runner = if known && !worked_here {
            crate::machine::HOST
        } else {
            &st.machine
        };
        if let Some(out) = stamp_queued(&text, runner) {
            let _ = write_atomic(&root.join(p), &out);
        }
    }
}

/// A card that arrived from the host queued or running, without a `runner:`, is the host's.
fn stamp_from_host(st: &SyncState, path: &str, text: String) -> String {
    if st.machine.is_empty() || !path.starts_with(".tcon/tasks/") {
        return text;
    }
    stamp_queued(&text, crate::machine::HOST).unwrap_or(text)
}

fn merge_flag(text: &str, value: &str) -> String {
    if text.contains("\nsync:") {
        return text.to_string();
    }
    text.replacen("\n---\n", &format!("\nsync: {value}\n---\n"), 1)
}

/// The board layout: the host's version wins, ours is kept next to it for reference.
fn board_merge(
    root: &Path,
    base: Option<&str>,
    mine: &str,
    theirs: &str,
    rep: &mut Report,
) -> String {
    let b = base.map(|b| b.replace("\r\n", "\n"));
    if b.as_deref() == Some(&mine.replace("\r\n", "\n")) {
        return theirs.to_string();
    }
    if b.as_deref() == Some(&theirs.replace("\r\n", "\n")) {
        return mine.to_string();
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let keep = root.join(format!(".tcon/sync-conflicts/board-{stamp}.json"));
    let _ = write_atomic(&keep, mine);
    rep.skipped.push((
        ".tcon/board.json".into(),
        format!(
            "both sides changed the column order; the host's was kept, yours is in {}",
            keep.display()
        ),
    ));
    theirs.to_string()
}

/// Renumber local tasks and update what refers to them: the file and its `id`, `depends` of
/// tasks changed locally since the last sync, new/changed plan and review files, and the
/// column order in `board.json` when it changed locally.
fn renumber_local(
    root: &Path,
    st: &SyncState,
    renames: &[(String, String)],
    local: &Manifest,
) -> Result<usize, String> {
    let mut touched = 0;
    // 1. The renumbered files themselves.
    for (old, new) in renames {
        let from = format!(".tcon/tasks/{old}.md");
        let to = format!(".tcon/tasks/{new}.md");
        let text = read(root, &from).unwrap_or_default();
        let text = text.replacen(&format!("id: {old}"), &format!("id: {new}"), 1);
        write_atomic(&root.join(&to), &text)?;
        fs::remove_file(root.join(&from)).map_err(|e| e.to_string())?;
        touched += 1;
    }
    // 2. References in files that are new or changed here since the last sync.
    for (rel, h) in local {
        let changed_here = st.base.get(rel).is_none_or(|b| hash(b) != *h);
        if !changed_here {
            continue;
        }
        let renamed_own =
            task_number(rel).is_some_and(|n| renames.iter().any(|(o, _)| *o == format!("T-{n}")));
        let path = if renamed_own {
            let n = id_of(rel);
            let new = &renames.iter().find(|(o, _)| *o == n).unwrap().1;
            format!(".tcon/tasks/{new}.md")
        } else {
            rel.clone()
        };
        let Some(text) = read(root, &path) else {
            continue;
        };
        let mut out = text.clone();
        if rel == ".tcon/board.json" {
            for (o, n) in renames {
                out = out.replace(&format!("\"{o}\""), &format!("\"{n}\""));
            }
        } else if rel.starts_with(".tcon/tasks/") {
            out = replace_in_depends(&text, renames);
        } else {
            for (o, n) in renames {
                out = replace_id(&out, o, n);
            }
        }
        if out != text {
            write_atomic(&root.join(&path), &out)?;
            touched += 1;
        }
    }
    Ok(touched)
}

fn replace_in_depends(text: &str, renames: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut in_fm = false;
    let mut seen_open = false;
    for l in text.split_inclusive('\n') {
        if l.trim_end() == "---" {
            if !seen_open {
                seen_open = true;
                in_fm = true;
            } else {
                in_fm = false;
            }
        }
        if in_fm && (l.starts_with("depends:") || l.starts_with("dependsOn:")) {
            let mut s = l.to_string();
            for (o, n) in renames {
                s = replace_id(&s, o, n);
            }
            out.push_str(&s);
        } else {
            out.push_str(l);
        }
    }
    out
}

/// Sync status without touching the network.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `not-connected`, `in-sync`, `pending`, `conflicts`, `offline`.
    pub state: String,
    pub host_url: String,
    pub host_root: String,
    pub last_sync: String,
    pub offline_since: String,
    pub last_error: String,
    /// Files that differ from the last sync (waiting to go out).
    pub pending: Vec<String>,
    pub conflicts: Vec<String>,
}

pub fn status(root: &Path) -> Status {
    let st = load_state(root);
    let local = local_manifest(root);
    let pending: Vec<String> = local
        .iter()
        .filter(|(p, h)| st.base.get(*p).is_none_or(|b| hash(b) != **h))
        .map(|(p, _)| p.clone())
        .collect();
    let conflicts: Vec<String> = local
        .keys()
        .filter(|p| read(root, p).is_some_and(|t| merge::has_conflict_markers(&t)))
        .cloned()
        .collect();
    let state = if st.host_url.is_empty() {
        "not-connected"
    } else if !st.offline_since.is_empty() {
        "offline"
    } else if !conflicts.is_empty() {
        "conflicts"
    } else if !pending.is_empty() {
        "pending"
    } else {
        "in-sync"
    };
    Status {
        state: state.into(),
        host_url: st.host_url,
        host_root: st.host_root,
        last_sync: st.last_sync,
        offline_since: st.offline_since,
        last_error: st.last_error,
        pending,
        conflicts,
    }
}

/// Resolve the conflict markers in one card (`mine` | `theirs` | `both`).
pub fn resolve_conflict(root: &Path, id: &str, choice: merge::Choice) -> Result<(), String> {
    let rel = format!(".tcon/tasks/{id}.md");
    if !is_syncable_path(&rel) {
        return Err(format!("bad task id: {id}"));
    }
    let text = read(root, &rel).ok_or_else(|| format!("no task {id}"))?;
    if !merge::has_conflict_markers(&text) && !text.contains("\nsync:") {
        return Err(format!("{id} has no sync conflict"));
    }
    write_atomic(&root.join(&rel), &merge::resolve(&text, choice))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tcon-sync-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(d.join(".tcon/tasks")).unwrap();
        d
    }

    fn card(id: &str, title: &str, extra: &str, desc: &str) -> String {
        format!(
            "---\nid: {id}\ntitle: {title}\nstatus: todo\npriority: none\nlabels: []\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-01T00:00:00Z\nagent: idle\nbranch:\ncommits: []\npane:\n{extra}---\n\n{desc}\n\n## Plan\n\n## Progress log\n- 2026-01-01 10:00 — Created\n\n## Verification\n"
        )
    }

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn get(root: &Path, rel: &str) -> String {
        fs::read_to_string(root.join(rel)).unwrap()
    }

    fn round(local: &Path, host: &Path) -> Report {
        let mut st = load_state(local);
        let r = sync_project(local, &DirRemote { root: host.into() }, &mut st).unwrap();
        save_state(local, &st).unwrap();
        r
    }

    #[test]
    fn offline_tasks_on_both_sides_get_distinct_ids_and_references_follow() {
        let (l, h) = (tmp("l"), tmp("h"));
        put(&l, ".tcon/tasks/T-1.md", &card("T-1", "shared", "", "d"));
        put(&h, ".tcon/tasks/T-1.md", &card("T-1", "shared", "", "d"));
        round(&l, &h);
        // Apart: both create T-2; the local T-3 depends on the local T-2.
        put(
            &l,
            ".tcon/tasks/T-2.md",
            &card("T-2", "local two", "", "mine"),
        );
        put(
            &l,
            ".tcon/tasks/T-3.md",
            &card("T-3", "local three", "depends: [T-2]\n", "x"),
        );
        put(
            &h,
            ".tcon/tasks/T-2.md",
            &card("T-2", "host two", "", "theirs"),
        );
        let r = round(&l, &h);
        assert_eq!(r.renumbered, vec![("T-2".to_string(), "T-4".to_string())]);
        // Host keeps its T-2; the local one is T-4 now; nothing was lost on either side.
        for root in [&l, &h] {
            assert!(get(root, ".tcon/tasks/T-2.md").contains("host two"));
            let t4 = get(root, ".tcon/tasks/T-4.md");
            assert!(t4.contains("id: T-4") && t4.contains("local two"));
            assert!(get(root, ".tcon/tasks/T-3.md").contains("depends: [T-4]"));
        }
        assert!(!has_marker(&l) && !has_marker(&h));
        // Stable afterwards.
        let again = round(&l, &h);
        assert!(again.pushed.is_empty() && again.pulled.is_empty() && again.renumbered.is_empty());
        assert_eq!(status(&l).pending, Vec::<String>::new());
    }

    fn has_marker(root: &Path) -> bool {
        local_manifest(root)
            .keys()
            .any(|p| merge::has_conflict_markers(&get(root, p)))
    }

    #[test]
    fn same_card_edited_on_both_sides() {
        let (l, h) = (tmp("l"), tmp("h"));
        let base = card("T-1", "card", "", "base text");
        put(&l, ".tcon/tasks/T-1.md", &base);
        put(&h, ".tcon/tasks/T-1.md", &base);
        round(&l, &h);
        // Different keys: merged on both sides.
        put(
            &l,
            ".tcon/tasks/T-1.md",
            &base.replace("status: todo", "status: review"),
        );
        put(
            &h,
            ".tcon/tasks/T-1.md",
            &base.replace("priority: none", "priority: high"),
        );
        round(&l, &h);
        for root in [&l, &h] {
            let t = get(root, ".tcon/tasks/T-1.md");
            assert!(
                t.contains("status: review") && t.contains("priority: high"),
                "{t}"
            );
        }
        // Same description edited: conflict, both texts on both sides.
        let cur = get(&l, ".tcon/tasks/T-1.md");
        put(
            &l,
            ".tcon/tasks/T-1.md",
            &cur.replace("base text", "local words"),
        );
        let hc = get(&h, ".tcon/tasks/T-1.md");
        put(
            &h,
            ".tcon/tasks/T-1.md",
            &hc.replace("base text", "host words"),
        );
        let r = round(&l, &h);
        assert_eq!(r.conflicts, vec![".tcon/tasks/T-1.md".to_string()]);
        for root in [&l, &h] {
            let t = get(root, ".tcon/tasks/T-1.md");
            assert!(t.contains("local words") && t.contains("host words"));
            assert!(t.contains("sync: conflict"));
        }
        assert_eq!(status(&l).conflicts.len(), 1);
        // Resolve on the laptop, the host follows.
        resolve_conflict(&l, "T-1", merge::Choice::Both).unwrap();
        round(&l, &h);
        let t = get(&h, ".tcon/tasks/T-1.md");
        assert!(!t.contains("<<<<") && !t.contains("sync:"));
        assert!(t.contains("local words") && t.contains("host words"));
    }

    #[test]
    fn machine_local_keys_never_cross() {
        let (l, h) = (tmp("l"), tmp("h"));
        put(
            &l,
            ".tcon/tasks/T-1.md",
            &card("T-1", "c", "worktree: /Users/a/wt\nsession: abc\n", "d"),
        );
        round(&l, &h);
        let on_host = get(&h, ".tcon/tasks/T-1.md");
        assert!(!on_host.contains("/Users/a/wt") && !on_host.contains("session: abc"));
    }

    #[test]
    fn secrets_and_other_files_are_never_sent() {
        let (l, h) = (tmp("l"), tmp("h"));
        put(&l, ".tcon/tasks/T-1.md", &card("T-1", "c", "", "d"));
        put(&l, ".env", "KEY=secret");
        put(&l, ".env.local", "KEY=secret");
        put(&l, ".claude/projects/x/s.jsonl", "{}");
        put(&l, ".tcon/tasks/credentials.md", "x");
        put(&l, ".tcon/tasks/T-9.json", "{}");
        put(&l, ".tcon/sync-state.json", "{}");
        put(&l, "src/main.rs", "fn main(){}");
        put(&l, "node_modules/a/b.md", "x");
        round(&l, &h);
        let sent = local_manifest(&h);
        assert_eq!(sent.keys().collect::<Vec<_>>(), vec![".tcon/tasks/T-1.md"]);
        assert!(!h.join(".env").exists() && !h.join(".claude").exists());
        // A host (or an attacker) pushing or listing other paths is refused on both ends.
        let r = DirRemote { root: h.clone() };
        let res = r
            .push(&[PushFile {
                path: ".env".into(),
                text: "x".into(),
                base_hash: None,
            }])
            .unwrap();
        assert!(res[0].status.starts_with("refused"));
        assert!(r.pull(&["../../etc/passwd".into()]).is_err());
        struct Evil;
        impl Remote for Evil {
            fn manifest(&self) -> Result<Manifest, String> {
                Ok([(".env".to_string(), "1".to_string())].into())
            }
            fn pull(&self, _: &[String]) -> Result<BTreeMap<String, String>, String> {
                Ok([(".env".to_string(), "boom".to_string())].into())
            }
            fn push(&self, _: &[PushFile]) -> Result<Vec<PushResult>, String> {
                Ok(vec![])
            }
        }
        let l2 = tmp("l2");
        let mut st = SyncState::default();
        let rep = sync_project(&l2, &Evil, &mut st).unwrap();
        assert!(!l2.join(".env").exists());
        assert_eq!(rep.skipped.len(), 1);
    }

    #[test]
    fn a_task_with_a_branch_is_flagged_not_renumbered() {
        let (l, h) = (tmp("l"), tmp("h"));
        put(&h, ".tcon/tasks/T-2.md", &card("T-2", "host", "", "h"));
        put(
            &l,
            ".tcon/tasks/T-2.md",
            &card("T-2", "local", "", "l").replace("branch:\n", "branch: tcon/T-2\n"),
        );
        let r = round(&l, &h);
        assert!(r.renumbered.is_empty());
        assert_eq!(r.skipped.len(), 1);
        assert!(get(&l, ".tcon/tasks/T-2.md").contains("sync: id-collision"));
        assert!(get(&h, ".tcon/tasks/T-2.md").contains("host"));
    }

    #[test]
    fn stale_push_is_retried_next_round() {
        let (l, h) = (tmp("l"), tmp("h"));
        let base = card("T-1", "c", "", "d");
        put(&l, ".tcon/tasks/T-1.md", &base);
        put(&h, ".tcon/tasks/T-1.md", &base);
        round(&l, &h);
        put(
            &l,
            ".tcon/tasks/T-1.md",
            &base.replace("status: todo", "status: done"),
        );
        let r = DirRemote { root: h.clone() };
        // The host changes after the client's manifest read: the push is refused as stale.
        let res = r
            .push(&[PushFile {
                path: ".tcon/tasks/T-1.md".into(),
                text: "x".into(),
                base_hash: Some("0000000000000000".into()),
            }])
            .unwrap();
        assert_eq!(res[0].status, "stale");
        round(&l, &h);
        assert!(get(&h, ".tcon/tasks/T-1.md").contains("status: done"));
    }
}
