//! Tauri commands for the task board; the logic is in `tcon_core::tasks`.
use tcon_core::tasks::{
    Board, BoardSettings, BoardState, BulkOp, BulkResult, Task, TaskPatch, bulk, create, delete,
    init, load, move_task, save_settings, set_queue, update,
};

pub use tcon_core::tasks::mark_closing;

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_load(root: String) -> Result<BoardState, String> {
    blocking(move || Ok(load(&root))).await
}

#[tauri::command]
pub async fn tasks_init(root: String) -> Result<BoardState, String> {
    blocking(move || init(&root)).await
}

#[tauri::command]
pub async fn task_create(
    root: String,
    title: String,
    description: String,
    status: String,
) -> Result<Task, String> {
    blocking(move || create(&root, &title, &description, &status)).await
}

#[tauri::command]
pub async fn task_update(root: String, id: String, patch: TaskPatch) -> Result<Task, String> {
    blocking(move || update(&root, &id, patch)).await
}

#[tauri::command]
pub async fn task_move(
    root: String,
    id: String,
    column: String,
    index: usize,
) -> Result<BoardState, String> {
    blocking(move || move_task(&root, &id, &column, index)).await
}

#[tauri::command]
pub async fn task_delete(root: String, id: String) -> Result<(), String> {
    blocking(move || delete(&root, &id)).await
}

#[tauri::command]
pub async fn tasks_save_settings(root: String, settings: BoardSettings) -> Result<Board, String> {
    blocking(move || {
        let old = tcon_core::tasks::load(&root).board.settings;
        let me = tcon_core::machine::me();
        save_settings(
            &root,
            tcon_core::machine::claim_automation(&old, settings, &me),
        )
    })
    .await
}

#[tauri::command]
pub async fn task_bulk(root: String, ops: Vec<BulkOp>) -> Result<BulkResult, String> {
    blocking(move || bulk(&root, ops).map(|(state, failed)| BulkResult { state, failed })).await
}

#[tauri::command]
pub async fn tasks_set_queue(
    root: String,
    queue: Vec<String>,
    batch: Option<Vec<String>>,
) -> Result<Board, String> {
    blocking(move || set_queue(&root, queue, batch)).await
}

/// Mark agents that no process runs any more `interrupted`; `live` are the ids whose pane is open.
#[tauri::command]
pub async fn tasks_reconcile(root: String, live: Vec<String>) -> Result<Vec<String>, String> {
    blocking(move || {
        let home = dirs::home_dir().ok_or("no home directory")?;
        let live = live.into_iter().collect();
        Ok(tcon_core::agent::reconcile::reconcile(
            &root,
            &home,
            &live,
            &tcon_core::machine::me(),
        ))
    })
    .await
}
