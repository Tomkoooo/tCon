//! The dashboard command: a thin wrapper over `tcon_core::tasks::dashboard` (the host and the
//! `dashboard_get` tool return the same JSON).
use tcon_core::tasks::dashboard::{self, DashProject, Overview, Thresholds};

#[tauri::command]
pub async fn tasks_dashboard(
    projects: Vec<DashProject>,
    thresholds: Thresholds,
) -> Result<Overview, String> {
    tauri::async_runtime::spawn_blocking(move || dashboard::dashboard(&projects, &thresholds))
        .await
        .map_err(|e| e.to_string())
}
