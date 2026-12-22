mod agent_engine;
mod agent_worktree;
mod appicon;
mod background;
mod board_sync;
mod browser;
mod cli;
mod clipboard;
mod db;
mod events;
mod fs;
mod fs_manage;
mod fs_media;
mod fs_ops;
mod fs_paths;
mod git;
mod graphify;
mod net;
mod overview;
mod plans;
mod queue_account;
mod quit;
mod remote;
mod search;
mod security;
mod sessions;
mod skill;
mod sync;
mod tasks;
mod themes;
mod tool_bridge;
mod workspace_sync;

// Tauri-free core (crates/tcon-core): re-exported under the old module paths.
pub use tcon_core::osc;

use db::{Db, Profile, RecentPath};
use std::sync::Arc;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{Manager, State};
use tcon_core::pty::{PtyManager, PtySink, SpawnOptions};

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

// ---------- PTY ----------

#[tauri::command]
fn pty_spawn(
    app: tauri::AppHandle,
    state: State<'_, PtyManager>,
    mut opts: SpawnOptions,
    on_data: Channel,
) -> Result<(), String> {
    opts.version = env!("CARGO_PKG_VERSION").into();
    let out = Box::new(move |d: Vec<u8>| on_data.send(InvokeResponseBody::Raw(d)).is_ok());
    state
        .spawn(
            Arc::new(SinkAdapter(events::TauriSink::new(app))),
            opts,
            out,
        )
        .map_err(e)
}

/// The PTY manager's events go out as Tauri events.
struct SinkAdapter(events::Sink);

impl PtySink for SinkAdapter {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        self.0.emit(event, payload);
    }
    fn emit_to_main(&self, event: &str, payload: serde_json::Value) {
        self.0.emit_to_main(event, payload);
    }
}

#[tauri::command]
fn pty_write(state: State<'_, PtyManager>, pane_id: String, data: String) -> Result<(), String> {
    state.write(&pane_id, data.as_bytes()).map_err(e)
}

#[tauri::command]
fn pty_resize(
    state: State<'_, PtyManager>,
    pane_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    state.resize(&pane_id, cols, rows).map_err(e)
}

#[tauri::command]
fn pty_kill(state: State<'_, PtyManager>, pane_id: String) {
    state.kill(&pane_id)
}

#[tauri::command]
fn pty_foreground(state: State<'_, PtyManager>, pane_id: String) -> Option<String> {
    state.foreground_process(&pane_id)
}

// ---------- Persistence ----------

#[tauri::command]
fn recent_list(db: State<'_, Db>, limit: u32) -> Result<Vec<RecentPath>, String> {
    db.recent(limit).map_err(e)
}
#[tauri::command]
fn recent_touch(db: State<'_, Db>, path: String) -> Result<(), String> {
    db.touch_recent(&path).map_err(e)
}
#[tauri::command]
fn recent_pin(db: State<'_, Db>, path: String, pinned: bool) -> Result<(), String> {
    db.set_pinned(&path, pinned).map_err(e)
}
#[tauri::command]
fn recent_remove(db: State<'_, Db>, path: String) -> Result<(), String> {
    db.remove_recent(&path).map_err(e)
}
#[tauri::command]
fn profiles_list(db: State<'_, Db>) -> Result<Vec<Profile>, String> {
    db.profiles().map_err(e)
}
#[tauri::command]
fn profile_save(db: State<'_, Db>, profile: Profile) -> Result<(), String> {
    db.save_profile(&profile).map_err(e)
}
#[tauri::command]
fn profile_delete(db: State<'_, Db>, id: String) -> Result<(), String> {
    db.delete_profile(&id).map_err(e)
}
#[tauri::command]
fn setting_get(db: State<'_, Db>, key: String) -> Result<Option<String>, String> {
    db.get_setting(&key).map_err(e)
}
#[tauri::command]
fn setting_set(db: State<'_, Db>, key: String, value: String) -> Result<(), String> {
    db.set_setting(&key, &value).map_err(e)
}
#[tauri::command]
fn home_dir() -> String {
    dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".into())
}

/// Custom menu: like the default, but without "Close Window" (⌘W closes panes here).
fn build_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, PredefinedMenuItem as P, Submenu};
    let app_menu = Submenu::with_items(
        app,
        "tCon",
        true,
        &[
            &P::about(app, None, None)?,
            &tauri::menu::MenuItem::with_id(
                app,
                "tcon.checkForUpdates",
                "Check for Updates…",
                true,
                None::<&str>,
            )?,
            &P::separator(app)?,
            &P::hide(app, None)?,
            &P::hide_others(app, None)?,
            &P::show_all(app, None)?,
            &P::separator(app)?,
            // Our own item, not P::quit: that one quits without asking about unsaved files.
            &tauri::menu::MenuItem::with_id(
                app,
                "tcon.quit",
                "Quit tCon",
                true,
                cfg!(target_os = "macos").then_some("CmdOrCtrl+Q"),
            )?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &P::undo(app, None)?,
            &P::redo(app, None)?,
            &P::separator(app)?,
            &P::cut(app, None)?,
            &P::copy(app, None)?,
            &P::paste(app, None)?,
            &P::select_all(app, None)?,
        ],
    )?;
    let view = Submenu::with_items(app, "View", true, &[&P::fullscreen(app, None)?])?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[&P::minimize(app, None)?, &P::maximize(app, None)?],
    )?;
    // Custom items carry a frontend command id; on_menu_event forwards it as "menu-command".
    let help_item =
        tauri::menu::MenuItem::with_id(app, "tcon.help", "tCon Help", true, None::<&str>)?;
    let help = Submenu::with_items(app, "Help", true, &[&help_item])?;
    Menu::with_items(app, &[&app_menu, &edit, &view, &window, &help])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// The app binary doubles as the `tcon` command line (see `tcon_core::tools::cli`).
pub fn cli_requested(args: &[String]) -> bool {
    use std::io::IsTerminal;
    let arg0 = std::env::args().next().unwrap_or_default();
    tcon_core::tools::cli::is_cli(args)
        || tcon_core::tools::cli::is_bare_command(args, &arg0, std::io::stdout().is_terminal())
}

pub fn run_cli(args: &[String]) -> i32 {
    let cwd = std::env::current_dir().unwrap_or_default();
    tcon_core::tools::cli::run(args, &cwd, &mut std::io::stdout(), &mut std::io::stderr())
}

pub fn run() {
    let mut context = tauri::generate_context!();
    // The `devtools` feature (for the browser's Web Inspector) would also enable it in the
    // main UI webview: keep it off there in release builds.
    if !cfg!(debug_assertions) {
        for w in &mut context.config_mut().app.windows {
            w.devtools = Some(false);
        }
    }
    // Started by the login item: only the tray icon shows (src/background.rs).
    if background::started_hidden() {
        for w in &mut context.config_mut().app.windows {
            w.visible = false;
        }
    }
    let mut builder = tauri::Builder::default();
    // One app per user (T-134): a second launch shows the running window. Must be the first
    // plugin. Release only, so `tauri dev` still runs next to the installed app.
    if !cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !background::is_hidden_launch(&args) {
                background::show_main(app);
            }
        }));
    }
    builder
        // Background mode (src/background.rs): global shortcut → quick panel, launch at login.
        .plugin(background::shortcut_plugin())
        .plugin(background::autostart_plugin())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // Auto-updates (src/updater.ts): the check, download and signature verification run here in Rust.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(PtyManager::default())
        .manage(remote::host::RemoteState::default())
        .manage(fs::Watchers::default())
        .manage(browser::ChromeState::default())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            app.manage(Db::open(&dir)?);
            // Remote workspace client (T-44): projects that live on another tCon.
            app.manage(remote::client::ClientState::new(app.handle().clone()));
            app.set_menu(build_menu(app.handle())?)?;
            background::setup(app.handle())?;
            // Live board sync with a tcon-host (T-104).
            app.manage(board_sync::BoardSync::start(app.handle().clone()));
            // `tcon` CLI / MCP socket (kept for the app's lifetime).
            app.manage(tool_bridge::start(app.handle().clone()));
            // Custom menu items (tCon Help, Check for Updates…) are forwarded to the frontend as "menu-command".
            app.on_menu_event(|app, ev| {
                let id = ev.id().as_ref();
                if id == "tcon.quit" {
                    quit::request_quit(app);
                }
                if id == "tcon.help" || id == "tcon.checkForUpdates" {
                    let _ = tauri::Emitter::emit(app, "menu-command", id);
                }
            });
            Ok(())
        })
        // Closing the main window hides it while background mode is on.
        .on_window_event(|w, ev| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = ev
                && w.label() == background::MAIN_LABEL
            {
                background::on_main_close(w, api);
            }
        })
        // browser::guard_invoke: pages in the integrated browser (`browser-*` webviews) never reach commands.
        // background::guard_invoke: the quick panel only reaches its own few commands.
        .invoke_handler(background::guard_invoke(browser::guard_invoke(
            tauri::generate_handler![
                appicon::app_set_icon,
                quit::app_set_unsaved,
                tool_bridge::tool_reply,
                tool_bridge::integration_cli_status,
                tool_bridge::integration_install_cli,
                tool_bridge::integration_install_mcp,
                tool_bridge::integration_socket_status,
                tool_bridge::integration_restart_socket,
                appicon::app_icon_preview,
                clipboard::clipboard_file_paths,
                search::project_files,
                search::project_search,
                fs_paths::fs_resolve_paths,
                fs_media::fs_read_bytes,
                fs_manage::fs_create,
                fs_manage::fs_rename,
                fs_manage::fs_trash,
                board_sync::board_sync_set,
                board_sync::board_sync_status,
                board_sync::board_sync_now,
                board_sync::board_sync_start,
                board_sync::board_sync_handoff,
                board_sync::board_sync_connect,
                board_sync::board_sync_disconnect,
                workspace_sync::workspace_sync,
                sync::sync_export,
                sync::sync_clone_project,
                sync::sync_import,
                sessions::claude_pane_sessions,
                sessions::claude_forget_panes,
                sessions::claude_copy_session,
                sessions::claude_session_exists,
                sessions::claude_session_limit_state,
                agent_engine::agent_machine,
                agent_engine::agent_take_over,
                agent_engine::agent_schedule,
                agent_engine::agent_queue_preview,
                agent_engine::agent_schedule_streams,
                agent_engine::agent_plan_meta,
                agent_engine::agent_insert_queue,
                agent_engine::agent_window,
                agent_engine::agent_window_steps,
                agent_engine::agent_window_park,
                agent_worktree::task_worktree_add,
                agent_worktree::task_worktree_remove,
                agent_worktree::task_worktree_list,
                agent_worktree::task_worktree_clean,
                agent_worktree::task_worktree_remove_leftover,
                agent_worktree::task_sync_base,
                agent_worktree::task_pr_state,
                agent_worktree::task_ci_warning,
                agent_worktree::task_worktree_merge,
                agent_worktree::task_worktree_pr,
                agent_worktree::task_integrate_prepare,
                agent_worktree::task_integrate_land,
                agent_worktree::task_integrate_pr_state,
                pty_spawn,
                pty_write,
                pty_resize,
                pty_kill,
                pty_foreground,
                recent_list,
                recent_touch,
                recent_pin,
                recent_remove,
                profiles_list,
                profile_save,
                profile_delete,
                setting_get,
                setting_set,
                home_dir,
                git::git_status,
                git::git_log,
                git::git_branches,
                git::git_worktrees,
                git::git_diff,
                git::git_commit_details,
                git::git_commit_diff,
                cli::git_op,
                cli::claude_auth_status,
                cli::claude_auth_logout,
                cli::account_prepare_dir,
                cli::account_check_links,
                cli::account_repair_links,
                cli::account_orphans,
                cli::account_remove_orphan,
                security::security_audit,
                security::security_fix_permissions,
                security::security_keychain_acl,
                themes::themes_scan,
                themes::theme_load,
                themes::icon_theme_load,
                themes::theme_asset,
                themes::config_init,
                themes::config_read,
                themes::config_write,
                fs::fs_list_dir,
                fs::fs_read_text,
                fs::fs_write_text,
                fs::fs_create_project_dir,
                fs::fs_watch,
                fs::fs_unwatch,
                fs_ops::fs_move,
                fs_ops::fs_copy,
                fs_ops::fs_import,
                fs_ops::fs_undo_move,
                fs_ops::fs_drag_out,
                net::net_check,
                plans::plans_load,
                plans::plan_save,
                plans::plan_delete,
                tasks::tasks_load,
                tasks::tasks_reconcile,
                tasks::tasks_init,
                tasks::task_create,
                tasks::task_update,
                tasks::task_move,
                tasks::task_delete,
                tasks::tasks_save_settings,
                skill::skill_status,
                skill::skill_sync,
                graphify::graphify_status,
                graphify::graphify_set,
                graphify::graphify_build,
                graphify::graphify_install,
                skill::skill_install_repo,
                tasks::tasks_set_queue,
                tasks::task_bulk,
                overview::tasks_dashboard,
                queue_account::queue_account_get,
                queue_account::queue_account_set,
                queue_account::queue_account_bring,
                queue_account::queue_account_publish,
                background::background_apply,
                background::background_status,
                background::background_check_shortcut,
                background::quick_toggle,
                background::tray_refresh,
                background::quick_projects,
                background::quick_hide,
                background::quick_open,
                background::quick_start_drag,
                background::quick_reset_position,
                browser::builtin::browser_info,
                browser::builtin::browser_create,
                browser::builtin::browser_set_bounds,
                browser::builtin::browser_navigate,
                browser::builtin::browser_action,
                browser::builtin::browser_url,
                browser::builtin::browser_close,
                browser::builtin::browser_clear_data,
                browser::chrome::chrome_status,
                browser::chrome::chrome_launch,
                browser::chrome::chrome_tabs,
                browser::chrome::chrome_open,
                browser::chrome::chrome_activate,
                browser::chrome::chrome_close,
                browser::chrome::chrome_link_native_hosts,
                browser::import::browser_import_sources,
                browser::import::browser_import,
                remote::host::remote_apply,
                remote::host::remote_status,
                remote::host::remote_set_projects,
                remote::host::remote_token,
                remote::host::remote_pair_start,
                remote::host::remote_pair_cancel,
                remote::host::remote_pair_confirm,
                remote::host::remote_pair_reject,
                remote::host::remote_revoke,
                remote::host::remote_forget,
                remote::host::remote_disconnect_all,
                remote::host::keepawake_set,
                remote::client::remote_call,
                remote::client::remote_hosts,
                remote::client::remote_host_pair,
                remote::client::remote_host_connect,
                remote::client::remote_host_disconnect,
                remote::client::remote_host_forget,
                remote::client::remote_host_projects,
            ],
        )))
        .build(context)
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                tasks::mark_closing();
                remote::host::shutdown(app);
                if let Some(c) = app.try_state::<remote::client::ClientState>() {
                    c.0.shutdown();
                }
                app.state::<PtyManager>().kill_all();
            }
            // Dock icon clicked while the main window is hidden.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } = &event
            {
                background::show_main(app);
            }
        });
}
