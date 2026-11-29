//! `board.json`: columns, settings and the effective card order.
use std::collections::{BTreeMap, HashSet};
use std::fs;

use super::*;

// ---------------- board ----------------

pub fn read_board(root: &str) -> Board {
    fs::read_to_string(board_path(root))
        .ok()
        .and_then(|s| serde_json::from_str::<Board>(&s).ok())
        .map(|mut b| {
            if b.columns.is_empty() {
                b.columns = Board::default().columns;
            }
            b.next_id = b.next_id.max(1);
            b.settings = b.settings.normalize();
            b
        })
        .unwrap_or_default()
}

pub(crate) fn write_board(root: &str, b: &Board) -> Result<(), String> {
    let json = serde_json::to_string_pretty(b).map_err(|e| e.to_string())?;
    write_atomic(&board_path(root), &(json + "\n"))
}

/// Column a task is shown in: its status if that's a column, else the first column.
pub(crate) fn column_of(board: &Board, status: &str) -> String {
    if board.columns.iter().any(|c| c.id == status) {
        status.to_string()
    } else {
        board
            .columns
            .first()
            .map(|c| c.id.clone())
            .unwrap_or_default()
    }
}

/// Effective order: stored order filtered to tasks really in that column, then the remaining
/// tasks of each column by creation time.
pub fn reconcile(board: &Board, tasks: &[Task]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = board
        .columns
        .iter()
        .map(|c| (c.id.clone(), Vec::new()))
        .collect();
    let col_of: BTreeMap<&str, String> = tasks
        .iter()
        .map(|t| (t.id.as_str(), column_of(board, &t.status)))
        .collect();
    let mut placed: HashSet<&str> = HashSet::new();
    for c in &board.columns {
        if let Some(ids) = board.order.get(&c.id) {
            for id in ids {
                if col_of.get(id.as_str()) == Some(&c.id) && placed.insert(id.as_str()) {
                    out.get_mut(&c.id).unwrap().push(id.clone());
                }
            }
        }
    }
    let mut rest: Vec<&Task> = tasks
        .iter()
        .filter(|t| !placed.contains(t.id.as_str()))
        .collect();
    rest.sort_by(|a, b| {
        a.created
            .cmp(&b.created)
            .then_with(|| id_num(&a.id).cmp(&id_num(&b.id)))
            .then_with(|| a.id.cmp(&b.id))
    });
    for t in rest {
        if let Some(v) = out.get_mut(&col_of[t.id.as_str()]) {
            v.push(t.id.clone());
        }
    }
    out
}

/// Move `id` to `to_col` at `index` in an effective order map.
pub fn move_in_order(
    order: &mut BTreeMap<String, Vec<String>>,
    id: &str,
    to_col: &str,
    index: usize,
) {
    for v in order.values_mut() {
        v.retain(|x| x != id);
    }
    let v = order.entry(to_col.to_string()).or_default();
    let i = index.min(v.len());
    v.insert(i, id.to_string());
}
