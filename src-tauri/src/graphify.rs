//! Commands for the per-project code graph (tcon_core::graphify).
use std::path::{Path, PathBuf};

use tcon_core::graphify::{self, Status};

async fn with_home<T: Send + 'static>(
    f: impl FnOnce(PathBuf) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let home = dirs::home_dir().ok_or("no home directory")?;
    tauri::async_runtime::spawn_blocking(move || f(home))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn graphify_status(root: String) -> Result<Status, String> {
    with_home(move |home| Ok(graphify::status(&home, Path::new(&root)))).await
}

#[tauri::command]
pub async fn graphify_set(root: String, enabled: bool) -> Result<Status, String> {
    with_home(move |home| {
        graphify::set_enabled(&home, Path::new(&root), enabled)?;
        Ok(graphify::status(&home, Path::new(&root)))
    })
    .await
}

#[tauri::command]
pub async fn graphify_build(root: String) -> Result<Status, String> {
    with_home(move |home| {
        graphify::build(&home, Path::new(&root))?;
        Ok(graphify::status(&home, Path::new(&root)))
    })
    .await
}

/// Downloads and installs the pinned graphify release; only the Install button calls this.
#[tauri::command]
pub async fn graphify_install(root: String) -> Result<Status, String> {
    with_home(move |home| {
        graphify::install(&home)?;
        Ok(graphify::status(&home, Path::new(&root)))
    })
    .await
}
