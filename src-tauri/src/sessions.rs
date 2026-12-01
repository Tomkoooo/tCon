//! Tauri commands for Claude Code session tracking; the logic is in `tcon_core::sessions`.
use std::collections::HashMap;

use tcon_core::sessions::{
    config_or_default, copy_session, forget_panes, home, read_pane_sessions, session_exists,
    session_limit_state,
};

#[tauri::command]
pub fn claude_pane_sessions(pane_ids: Vec<String>) -> Result<HashMap<String, String>, String> {
    Ok(read_pane_sessions(&home()?, &pane_ids))
}

#[tauri::command]
pub fn claude_forget_panes(pane_ids: Vec<String>) -> Result<(), String> {
    forget_panes(&home()?, &pane_ids);
    Ok(())
}

#[tauri::command]
pub fn claude_session_exists(
    config: Option<String>,
    cwd: String,
    session_id: String,
) -> Result<bool, String> {
    Ok(session_exists(
        &config_or_default(config)?,
        &cwd,
        &session_id,
    ))
}

#[tauri::command]
pub async fn claude_copy_session(
    from_config: Option<String>,
    to_config: Option<String>,
    cwd: String,
    session_id: String,
) -> Result<bool, String> {
    let from = config_or_default(from_config)?;
    let to = config_or_default(to_config)?;
    tauri::async_runtime::spawn_blocking(move || copy_session(&from, &to, &cwd, &session_id))
        .await
        .map_err(|e| e.to_string())?
}

/// Did the session stop at a usage limit? See `tcon_core::sessions::session_limit_state`.
#[tauri::command]
pub async fn claude_session_limit_state(
    config_dir: Option<String>,
    session_id: String,
) -> Result<String, String> {
    let config = config_or_default(config_dir)?;
    tauri::async_runtime::spawn_blocking(move || {
        session_limit_state(&config, &session_id).to_string()
    })
    .await
    .map_err(|e| e.to_string())
}
