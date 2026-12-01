//! Tauri commands for task agent worktrees; the logic is in `tcon_core::agent_worktree`.
use tcon_core::agent_worktree::{
    AgentWorktree, CleanReport, Integration, PrState, WorktreeEntry, add, branch_pr_state,
    ci_warning, clean_merged, integrate_land, integrate_prepare, list, merge, open_pr, pr_state,
    remove, remove_leftover, sync_base,
};

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn task_worktree_add(
    root: String,
    task_id: String,
    deps: Option<Vec<String>>,
) -> Result<AgentWorktree, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || add(&home, &root, &task_id, &deps.unwrap_or_default())).await
}

#[tauri::command]
pub async fn task_worktree_remove(
    root: String,
    path: String,
    branch: String,
    force: bool,
    merged_pr: Option<bool>,
    via: Option<String>,
) -> Result<String, String> {
    blocking(move || {
        remove(
            &root,
            &path,
            &branch,
            force,
            merged_pr.unwrap_or(false),
            via.as_deref().filter(|v| !v.is_empty()),
        )
    })
    .await
}

#[tauri::command]
pub async fn task_worktree_list(
    root: String,
    sizes: Option<bool>,
) -> Result<Vec<WorktreeEntry>, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || list(&home, &root, sizes.unwrap_or(true))).await
}

#[tauri::command]
pub async fn task_worktree_clean(
    root: String,
    keep: Option<Vec<String>>,
) -> Result<CleanReport, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || clean_merged(&home, &root, &keep.unwrap_or_default())).await
}

#[tauri::command]
pub async fn task_worktree_remove_leftover(root: String, path: String) -> Result<String, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || remove_leftover(&home, &root, &path)).await
}

#[tauri::command]
pub async fn task_sync_base(root: String) -> Result<String, String> {
    blocking(move || sync_base(&root)).await
}

#[tauri::command]
pub async fn task_pr_state(root: String, url: String) -> Result<PrState, String> {
    blocking(move || pr_state(&root, &url)).await
}

#[tauri::command]
pub async fn task_ci_warning(root: String) -> Result<Option<String>, String> {
    blocking(move || ci_warning(&root)).await
}

#[tauri::command]
pub async fn task_worktree_merge(
    root: String,
    branch: String,
    requires: Option<Vec<String>>,
) -> Result<String, String> {
    blocking(move || merge(&root, &branch, &requires.unwrap_or_default())).await
}

#[tauri::command]
pub async fn task_worktree_pr(
    root: String,
    branch: String,
    title: String,
) -> Result<String, String> {
    blocking(move || open_pr(&root, &branch, &title)).await
}

#[tauri::command]
pub async fn task_integrate_prepare(
    root: String,
    branches: Vec<String>,
    stamp: String,
) -> Result<Integration, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    blocking(move || integrate_prepare(&home, &root, &branches, &stamp)).await
}

#[tauri::command]
pub async fn task_integrate_land(
    root: String,
    branch: String,
    target: String,
    title: String,
) -> Result<String, String> {
    blocking(move || integrate_land(&root, &branch, &target, &title)).await
}

#[tauri::command]
pub async fn task_integrate_pr_state(root: String, branch: String) -> Result<String, String> {
    blocking(move || branch_pr_state(&root, &branch)).await
}
