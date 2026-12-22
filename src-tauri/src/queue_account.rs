//! The Claude account a project's board is pinned to (`tcon_core::agent::accounts`).
use std::path::PathBuf;

use serde_json::Value;
use tcon_core::agent::accounts;

fn home() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "no home directory".into())
}

#[tauri::command]
pub async fn queue_account_get(root: String) -> Result<Value, String> {
    Ok(accounts::describe(&home()?, &root))
}

/// `account`: `default`, a config dir or its folder name; empty removes the pin.
#[tauri::command]
pub async fn queue_account_set(root: String, account: String) -> Result<Value, String> {
    accounts::pin_by_name(&home()?, &root, &account)
}

/// Before the desktop resumes a session on `config_dir` (`None` = default account).
#[tauri::command]
pub async fn queue_account_bring(
    config_dir: Option<String>,
    cwd: String,
    session: String,
) -> Result<(), String> {
    let home = home()?;
    let to = accounts::account_dir(&home, config_dir.as_deref().unwrap_or(""));
    accounts::bring_session(&home, &to, &cwd, &session)
}

/// The app's extra account config dirs, so `tcon queue account` can name them.
#[tauri::command]
pub async fn queue_account_publish(dirs: Vec<String>) -> Result<(), String> {
    accounts::publish_desktop_accounts(&home()?, &dirs)
}
