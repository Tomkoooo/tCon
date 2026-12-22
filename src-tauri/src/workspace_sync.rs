//! Workspace sync buttons (docs/sync.md): a project that isn't a git repository has its files
//! copied to and from the host. The work is in `tcon_core::workspace`.
use std::path::Path;

use tcon_core::workspace::remote::{self, WorkspaceReport};

/// `action`: `status`, `push` or `pull`; a first transfer needs `yes`.
#[tauri::command]
pub async fn workspace_sync(
    root: String,
    action: String,
    yes: bool,
) -> Result<WorkspaceReport, String> {
    tauri::async_runtime::spawn_blocking(move || remote::run(Path::new(&root), &action, yes))
        .await
        .map_err(|e| e.to_string())?
}
