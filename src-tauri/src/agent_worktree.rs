//! Tauri commands for task agent worktrees; the logic is in `tcon_core::agent_worktree`.
use tcon_core::agent_worktree::{add, integrate_land, integrate_prepare, merge, open_pr, pr_state, remove, AgentWorktree, Integration};

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn task_worktree_add(root: String, task_id: String, deps: Option<Vec<String>>) -> Result<AgentWorktree, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || add(&home, &root, &task_id, &deps.unwrap_or_default())).await
}

#[tauri::command]
pub async fn task_worktree_remove(root: String, path: String, branch: String, force: bool) -> Result<String, String> {
    blocking(move || remove(&root, &path, &branch, force)).await
}

#[tauri::command]
pub async fn task_worktree_merge(root: String, branch: String, requires: Option<Vec<String>>) -> Result<String, String> {
    blocking(move || merge(&root, &branch, &requires.unwrap_or_default())).await
}

#[tauri::command]
pub async fn task_worktree_pr(root: String, branch: String, title: String) -> Result<String, String> {
    blocking(move || open_pr(&root, &branch, &title)).await
}

#[tauri::command]
pub async fn task_integrate_prepare(root: String, branches: Vec<String>, stamp: String) -> Result<Integration, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || integrate_prepare(&home, &root, &branches, &stamp)).await
}

#[tauri::command]
pub async fn task_integrate_land(root: String, branch: String, target: String, title: String) -> Result<String, String> {
    blocking(move || integrate_land(&root, &branch, &target, &title)).await
}

#[tauri::command]
pub async fn task_integrate_pr_state(root: String, branch: String) -> Result<String, String> {
    blocking(move || pr_state(&root, &branch)).await
}
