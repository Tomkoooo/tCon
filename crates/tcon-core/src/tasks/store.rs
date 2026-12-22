//! Reading and writing task files, the git exclude entry and the board operations.
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::*;

pub(crate) const EXCLUDE_LINE: &str = ".tcon/";
pub(crate) const EXCLUDE_COMMENT: &str = "# tCon task board (local only)";

pub(crate) fn id_num(id: &str) -> u32 {
    id.rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

pub fn read_tasks(root: &str) -> (Vec<Task>, Vec<(String, String)>) {
    let mut tasks = Vec::new();
    let mut errors = Vec::new();
    let Ok(rd) = fs::read_dir(tasks_dir(root)) else {
        return (tasks, errors);
    };
    let mut seen = HashSet::new();
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".md") || name.starts_with('.') {
            continue;
        }
        let stem = name.trim_end_matches(".md").to_string();
        match fs::read_to_string(&p) {
            Ok(text) => {
                let mut t = parse_task(&text, &stem);
                // The file name is the source of truth for the id (it's how we address the file).
                if t.id != stem {
                    t.id = stem;
                }
                if seen.insert(t.id.clone()) {
                    tasks.push(t);
                }
            }
            Err(e) => errors.push((p.to_string_lossy().into_owned(), e.to_string())),
        }
    }
    (tasks, errors)
}

pub(crate) fn read_task(root: &str, id: &str) -> Result<Task, String> {
    let p = task_path(root, id)?;
    let text = fs::read_to_string(&p).map_err(|e| format!("task {id}: {e}"))?;
    let mut t = parse_task(&text, id);
    t.id = id.to_string();
    Ok(t)
}

pub(crate) fn write_task(root: &str, t: &Task) -> Result<(), String> {
    write_atomic(&task_path(root, &t.id)?, &serialize_task(t))
}

// ---------------- git exclude ----------------

pub(crate) fn exclude_file(root: &str) -> Option<PathBuf> {
    let repo = git2::Repository::discover(root).ok()?;
    Some(repo.commondir().join("info").join("exclude"))
}

/// Add (`exclude = true`) or remove the `.tcon/` line in `.git/info/exclude`.
pub fn set_exclude_in(path: &Path, exclude: bool) -> Result<(), String> {
    let cur = fs::read_to_string(path).unwrap_or_default();
    let has = cur
        .lines()
        .any(|l| l.trim() == EXCLUDE_LINE || l.trim() == "/.tcon/" || l.trim() == ".tcon");
    let next = if exclude {
        if has {
            return Ok(());
        }
        let mut s = cur.clone();
        if !s.is_empty() && !s.ends_with('\n') {
            s.push('\n');
        }
        s.push_str(EXCLUDE_COMMENT);
        s.push('\n');
        s.push_str(EXCLUDE_LINE);
        s.push('\n');
        s
    } else {
        if !has {
            return Ok(());
        }
        let kept: Vec<&str> = cur
            .lines()
            .filter(|l| {
                !matches!(
                    l.trim(),
                    EXCLUDE_LINE | "/.tcon/" | ".tcon" | EXCLUDE_COMMENT
                )
            })
            .collect();
        let mut s = kept.join("\n");
        if !s.is_empty() {
            s.push('\n');
        }
        s
    };
    write_atomic(path, &next)
}

pub(crate) fn apply_exclude(root: &str, shared: bool) -> Result<(), String> {
    match exclude_file(root) {
        Some(p) => set_exclude_in(&p, !shared),
        None => Ok(()), // not a git repo: nothing to exclude
    }
}

/// Create `.tcon/tasks`, the protocol file and (unless shared) the git exclude entry.
pub(crate) fn ensure_init(root: &str) -> Result<Board, String> {
    let dir = tasks_dir(root);
    let fresh = !tcon_dir(root).exists();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let board = read_board(root);
    let protocol = tcon_dir(root).join("PROTOCOL.md");
    if fs::read_to_string(&protocol).ok().as_deref() != Some(SKILL_MD) {
        write_atomic(&protocol, SKILL_MD)?;
    }
    // The on-demand protocol files: prompts point agents at these (absolute root path, so
    // agents in worktrees find them).
    for (name, body) in SKILL_FILES {
        let p = tcon_dir(root).join("protocol").join(name);
        if fs::read_to_string(&p).ok().as_deref() != Some(*body) {
            write_atomic(&p, body)?;
        }
    }
    if fresh || !board_path(root).exists() {
        apply_exclude(root, board.settings.shared)?;
        write_board(root, &board)?;
    }
    Ok(board)
}

// ---------------- operations ----------------

/// Initialize the board (folders, protocol file, git exclude) and load it.
pub fn init(root: &str) -> Result<BoardState, String> {
    {
        let _g = LOCK.lock();
        ensure_init(root)?;
    }
    Ok(load(root))
}

pub fn load(root: &str) -> BoardState {
    {
        let mut roots = ROOTS.lock();
        if !roots.iter().any(|r| r == root) {
            roots.push(root.to_string());
        }
    }
    let initialized = tcon_dir(root).is_dir();
    let board = read_board(root);
    let (tasks, errors) = read_tasks(root);
    let columns = reconcile(&board, &tasks);
    BoardState {
        board,
        tasks,
        columns,
        initialized,
        errors,
    }
}

/// The app is quitting: agents that were running or blocked (and have a Claude session to
/// resume) become `interrupted` with a log line, so the next start continues them even if
/// the terminal snapshot was never saved. Returns the ids it changed.
pub fn mark_closing_in(root: &str) -> Vec<String> {
    let _g = LOCK.lock();
    let mut changed = Vec::new();
    let (tasks, _) = read_tasks(root);
    for t in tasks {
        if !(t.agent == "running" || t.agent == "blocked") || t.session.trim().is_empty() {
            continue;
        }
        let patch = TaskPatch {
            agent: Some("interrupted".into()),
            pane_id: Some(String::new()),
            log: Some("App closed — will resume".into()),
            ..Default::default()
        };
        if update_locked(root, &t.id, patch).is_ok() {
            changed.push(t.id);
        }
    }
    changed
}

/// `mark_closing_in` for every board loaded in this run.
pub fn mark_closing() {
    let roots: Vec<String> = ROOTS.lock().clone();
    for r in roots {
        mark_closing_in(&r);
    }
}

pub fn create(root: &str, title: &str, description: &str, status: &str) -> Result<Task, String> {
    let _g = LOCK.lock();
    let mut board = ensure_init(root)?;
    let (tasks, _) = read_tasks(root);
    let mut n = board
        .next_id
        .max(tasks.iter().map(|t| id_num(&t.id)).max().unwrap_or(0) + 1);
    let mut id = format!("T-{n}");
    while task_path(root, &id)?.exists() {
        n += 1;
        id = format!("T-{n}");
    }
    let now = now_iso();
    let status = normalize_status(status);
    let t = Task {
        id: id.clone(),
        title: title.trim().to_string(),
        status: column_of(&board, &status),
        priority: "none".into(),
        created: now.clone(),
        updated: now,
        agent: "idle".into(),
        description: description.trim().to_string(),
        sections: default_sections("Created"),
        ..Default::default()
    };
    write_task(root, &t)?;
    board.next_id = n + 1;
    write_board(root, &board)?;
    Ok(t)
}

pub fn update(root: &str, id: &str, patch: TaskPatch) -> Result<Task, String> {
    let _g = LOCK.lock();
    update_locked(root, id, patch)
}

/// A card taken back out of Review hasn't landed any more.
fn forget_landing(t: &mut Task) {
    if !matches!(t.status.as_str(), "review" | "done") {
        t.extra.retain(|(k, _)| k != "landed");
    }
}

pub(crate) fn update_locked(root: &str, id: &str, patch: TaskPatch) -> Result<Task, String> {
    let mut t = read_task(root, id)?;
    if let Some(v) = patch.title {
        t.title = v.trim().to_string();
    }
    if let Some(v) = patch.status {
        let s = normalize_status(&v);
        if s != t.status {
            t.status = s;
        }
    }
    if let Some(v) = patch.priority {
        t.priority = v;
    }
    if let Some(v) = patch.labels {
        t.labels = v
            .into_iter()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
    }
    let mut schedule = patch.schedule;
    if let Some(v) = patch.agent {
        if v == "queued" && t.agent != "queued" && schedule.is_none() {
            schedule = Some(String::new());
        }
        t.agent = v;
    }
    if let Some(v) = schedule {
        t.extra.retain(|(k, _)| k != "schedule");
        if !v.trim().is_empty() {
            t.extra.push(("schedule".into(), quote(v.trim())));
        }
    }
    if let Some(v) = patch.runner {
        t.extra.retain(|(k, _)| k != "runner");
        if !v.trim().is_empty() {
            t.extra.push(("runner".into(), quote(v.trim())));
        }
    }
    if let Some(v) = patch.role {
        t.extra.retain(|(k, _)| k != "role");
        if !v.trim().is_empty() {
            t.extra.push(("role".into(), quote(v.trim())));
        }
    }
    if let Some(v) = patch.branch {
        t.branch = v;
    }
    if let Some(v) = patch.pane_id {
        t.pane_id = v;
    }
    if let Some(v) = patch.session {
        t.session = v;
    }
    if let Some(v) = patch.worktree {
        t.worktree = v;
    }
    if let Some(v) = patch.depends {
        t.depends = v
            .into_iter()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect();
    }
    if let Some(v) = patch.description {
        t.description = v.trim().to_string();
    }
    if let Some(v) = patch.pr {
        t.extra.retain(|(k, _)| k != "pr");
        if !v.trim().is_empty() {
            t.extra.push(("pr".into(), quote(v.trim())));
        }
    }
    if let Some(v) = patch.landed {
        t.extra.retain(|(k, _)| k != "landed");
        if !v.trim().is_empty() {
            t.extra.push(("landed".into(), quote(v.trim())));
        }
    }
    forget_landing(&mut t);
    if let Some(keys) = patch.plan_keys {
        for (k, v) in keys
            .into_iter()
            .filter(|(k, _)| matches!(k.as_str(), "plan" | "phase" | "stream"))
        {
            t.extra.retain(|(ek, _)| *ek != k);
            if !v.trim().is_empty() {
                t.extra.push((k, quote(v.trim())));
            }
        }
    }
    if let Some(msg) = patch.log.filter(|m| !m.trim().is_empty()) {
        t.sections = append_log(&t.sections, &log_line(&msg));
    }
    t.updated = now_iso();
    write_task(root, &t)?;
    Ok(t)
}

pub fn move_task(root: &str, id: &str, to_col: &str, index: usize) -> Result<BoardState, String> {
    {
        let _g = LOCK.lock();
        let mut board = read_board(root);
        if !board.columns.iter().any(|c| c.id == to_col) {
            return Err(format!("unknown column: {to_col}"));
        }
        let mut t = read_task(root, id)?;
        if column_of(&board, &t.status) != to_col || t.status != to_col {
            let title = board
                .columns
                .iter()
                .find(|c| c.id == to_col)
                .map(|c| c.title.clone())
                .unwrap_or_default();
            t.status = to_col.to_string();
            forget_landing(&mut t);
            t.updated = now_iso();
            t.sections = append_log(&t.sections, &log_line(&format!("Moved to {title}")));
            write_task(root, &t)?;
        }
        let (tasks, _) = read_tasks(root);
        let mut order = reconcile(&board, &tasks);
        move_in_order(&mut order, id, to_col, index);
        board.order = order;
        write_board(root, &board)?;
    }
    Ok(load(root))
}

pub fn delete(root: &str, id: &str) -> Result<(), String> {
    let _g = LOCK.lock();
    let p = task_path(root, id)?;
    if p.exists() {
        fs::remove_file(&p).map_err(|e| e.to_string())?;
    }
    let mut board = read_board(root);
    let mut changed = false;
    for v in board
        .order
        .values_mut()
        .chain([&mut board.run_queue, &mut board.batch])
    {
        let before = v.len();
        v.retain(|x| x != id);
        changed |= v.len() != before;
    }
    if changed {
        write_board(root, &board)?;
    }
    Ok(())
}

pub fn save_settings(root: &str, settings: BoardSettings) -> Result<Board, String> {
    let _g = LOCK.lock();
    let mut board = ensure_init(root)?;
    let shared_changed = board.settings.shared != settings.shared;
    board.settings = settings.normalize();
    write_board(root, &board)?;
    if shared_changed {
        apply_exclude(root, board.settings.shared)?;
    }
    Ok(board)
}

/// One operation of [`bulk`]: patch a task, move it to the end of a column, or delete it.
#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BulkOp {
    pub id: String,
    pub patch: Option<TaskPatch>,
    pub column: Option<String>,
    pub delete: bool,
}

/// Apply several task operations under one lock (multi-select on the board). Returns the
/// board afterwards and the errors of the operations that failed (id, message).
pub fn bulk(root: &str, ops: Vec<BulkOp>) -> Result<(BoardState, Vec<(String, String)>), String> {
    let mut failed = Vec::new();
    {
        let _g = LOCK.lock();
        let mut board = read_board(root);
        let mut order_dirty = false;
        let (tasks, _) = read_tasks(root);
        let mut order = reconcile(&board, &tasks);
        for op in ops {
            let res: Result<(), String> = (|| {
                if op.delete {
                    let p = task_path(root, &op.id)?;
                    if p.exists() {
                        fs::remove_file(&p).map_err(|e| e.to_string())?;
                    }
                    for v in order
                        .values_mut()
                        .chain([&mut board.run_queue, &mut board.batch])
                    {
                        v.retain(|x| x != &op.id);
                    }
                    order_dirty = true;
                    return Ok(());
                }
                if let Some(patch) = op.patch {
                    update_locked(root, &op.id, patch)?;
                }
                if let Some(col) = op.column {
                    let Some(title) = board
                        .columns
                        .iter()
                        .find(|c| c.id == col)
                        .map(|c| c.title.clone())
                    else {
                        return Err(format!("unknown column: {col}"));
                    };
                    let mut t = read_task(root, &op.id)?;
                    if t.status != col {
                        t.status = col.clone();
                        t.updated = now_iso();
                        t.sections =
                            append_log(&t.sections, &log_line(&format!("Moved to {title}")));
                        write_task(root, &t)?;
                    }
                    let len = order.get(&col).map(|v| v.len()).unwrap_or(0);
                    move_in_order(&mut order, &op.id, &col, len);
                    order_dirty = true;
                }
                Ok(())
            })();
            if let Err(e) = res {
                failed.push((op.id, e));
            }
        }
        if order_dirty {
            board.order = order;
            write_board(root, &board)?;
        }
    }
    Ok((load(root), failed))
}

/// Replace the run queue (and the current batch). Unknown ids are dropped.
pub fn set_queue(
    root: &str,
    queue: Vec<String>,
    batch: Option<Vec<String>>,
) -> Result<Board, String> {
    let _g = LOCK.lock();
    let mut board = ensure_init(root)?;
    let (tasks, _) = read_tasks(root);
    let known: HashSet<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    let mut seen = HashSet::new();
    board.run_queue = queue
        .into_iter()
        .filter(|id| known.contains(id.as_str()) && seen.insert(id.clone()))
        .collect();
    if let Some(b) = batch {
        board.batch = b
            .into_iter()
            .filter(|id| known.contains(id.as_str()))
            .collect();
    }
    write_board(root, &board)?;
    Ok(board)
}

/// Result of [`bulk`]: the board after the batch, and the ops that failed (`(id, error)`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkResult {
    pub state: BoardState,
    pub failed: Vec<(String, String)>,
}
