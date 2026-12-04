//! The commands a remote client may call, and how to call them without Tauri.
//!
//! Desktop: the UI calls any command in `generate_handler!` over Tauri IPC.
//! Remote: a client sends `{cmd, args}` to a host; the host runs [`dispatch`]. Only commands in
//! [`REMOTE_COMMANDS`] exist there (an allowlist, never "everything minus a few"). Args use the
//! same camelCase JSON the frontend sends to `invoke`.
//!
//! Never add: credentials/auth, settings, updater, app icon, clipboard, dialogs, security fixes,
//! anything that reaches outside the project (`config_*`, `account_*`). Each entry needs a
//! dispatch arm below, and the tests keep both lists and `generate_handler!` in sync.
//!
//! Host mode (T-42, [`host`]) offers these to paired devices next to tcon-host's board commands,
//! with the `view` scope and every path confined to a project open in the window.

// Pairing, device keys, scopes, replay protection and the audit log (T-41) live in
// `tcon_host::devices`, shared with the headless host. See `docs/remote-security.md`.
// The other side, opening a project that lives on another tCon (T-44), is `client`.
pub mod client;
pub mod host;
pub mod keepawake;

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

/// Commands reachable from a remote client. Read-only to start; writes join with the host (T-42).
pub const REMOTE_COMMANDS: &[&str] = &[
    "fs_list_dir",
    "fs_read_text",
    "fs_read_bytes",
    "project_files",
    "project_search",
    "git_status",
    "git_log",
    "git_branches",
    "git_worktrees",
    "git_diff",
    "git_commit_details",
    "git_commit_diff",
];

/// Writes a paired device may run with the `terminal` scope (it can type into terminals anyway),
/// so a remote workspace (T-44) can save files. Same path confinement as the reads.
pub const REMOTE_WRITE_COMMANDS: &[&str] = &["fs_write_text"];

/// Names that must never be remote, even if someone adds them to the list by mistake (tests).
#[cfg(test)]
const NEVER_REMOTE: &[&str] = &[
    "setting_get",
    "setting_set",
    "app_set_icon",
    "app_icon_preview",
    "clipboard_file_paths",
    "claude_auth_status",
    "claude_auth_logout",
    "account_prepare_dir",
    "security_audit",
    "security_fix_permissions",
    "security_keychain_acl",
    "config_init",
    "config_read",
    "config_write",
    "background_apply",
    "chrome_link_native_hosts",
    "browser_import",
    "browser_import_sources",
    "git_op",
    "fs_create_project_dir",
    // Host mode itself: listener, pairing, devices, token, keep-awake. Desktop UI only.
    "remote_apply",
    "remote_status",
    "remote_set_projects",
    "remote_token",
    "remote_pair_start",
    "remote_pair_cancel",
    "remote_pair_confirm",
    "remote_pair_reject",
    "remote_revoke",
    "remote_forget",
    "remote_disconnect_all",
    "keepawake_set",
];

pub fn is_remote_command(cmd: &str) -> bool {
    REMOTE_COMMANDS.contains(&cmd) || REMOTE_WRITE_COMMANDS.contains(&cmd)
}

/// Scope a paired device needs for an allowlisted command.
pub fn remote_scope(cmd: &str) -> Option<tcon_host::devices::Scope> {
    use tcon_host::devices::Scope;
    if REMOTE_WRITE_COMMANDS.contains(&cmd) {
        Some(Scope::Terminal)
    } else {
        REMOTE_COMMANDS.contains(&cmd).then_some(Scope::View)
    }
}

fn arg<T: DeserializeOwned>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|e| format!("bad arguments: {e}"))
}

fn out<T: serde::Serialize>(r: Result<T, String>) -> Result<Value, String> {
    r.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
}

#[derive(Deserialize)]
struct PathArg {
    path: String,
}
#[derive(Deserialize)]
struct WriteArgs {
    path: String,
    content: String,
}
#[derive(Deserialize)]
struct RootArg {
    root: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListArgs {
    path: String,
    show_hidden: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogArgs {
    path: String,
    limit: usize,
    current_only: Option<bool>,
}
#[derive(Deserialize)]
struct DiffArgs {
    path: String,
    file: Option<String>,
    staged: bool,
}
#[derive(Deserialize)]
struct CommitArgs {
    root: String,
    id: String,
}
#[derive(Deserialize)]
struct SearchArgs {
    root: String,
    query: String,
    opts: crate::search::SearchOpts,
}

/// Same filesystem policy as the desktop commands, applied to every path a remote client names.
fn check(path: &str) -> Result<(), String> {
    crate::security::check_fs_access(path)
}

/// Run an allowlisted command. Unknown or non-allowlisted names fail the same way.
pub async fn dispatch(cmd: &str, args: Value) -> Result<Value, String> {
    use crate::{fs, git, search};
    if !is_remote_command(cmd) {
        return Err(format!("unknown command: {cmd}"));
    }
    match cmd {
        "fs_list_dir" => {
            let a: ListArgs = arg(&args)?;
            out(fs::fs_list_dir(a.path, a.show_hidden).await)
        }
        "fs_read_text" => {
            let a: PathArg = arg(&args)?;
            out(fs::fs_read_text(a.path).await)
        }
        "fs_read_bytes" => {
            let a: PathArg = arg(&args)?;
            out(crate::fs_media::fs_read_bytes(a.path).await)
        }
        "fs_write_text" => {
            let a: WriteArgs = arg(&args)?;
            out(fs::fs_write_text(a.path, a.content).await)
        }
        "project_files" => {
            let a: RootArg = arg(&args)?;
            check(&a.root)?;
            out(search::project_files(a.root).await)
        }
        "project_search" => {
            let a: SearchArgs = arg(&args)?;
            check(&a.root)?;
            out(search::project_search(a.root, a.query, a.opts).await)
        }
        "git_status" => {
            let a: PathArg = arg(&args)?;
            check(&a.path)?;
            out(git::git_status(a.path).await)
        }
        "git_log" => {
            let a: LogArgs = arg(&args)?;
            check(&a.path)?;
            out(git::git_log(a.path, a.limit, a.current_only).await)
        }
        "git_branches" => {
            let a: PathArg = arg(&args)?;
            check(&a.path)?;
            out(git::git_branches(a.path).await)
        }
        "git_worktrees" => {
            let a: PathArg = arg(&args)?;
            check(&a.path)?;
            out(git::git_worktrees(a.path).await)
        }
        "git_diff" => {
            let a: DiffArgs = arg(&args)?;
            check(&a.path)?;
            out(git::git_diff(a.path, a.file, a.staged).await)
        }
        "git_commit_details" => {
            let a: CommitArgs = arg(&args)?;
            check(&a.root)?;
            out(git::git_commit_details(a.root, a.id).await)
        }
        "git_commit_diff" => {
            let a: CommitArgs = arg(&args)?;
            check(&a.root)?;
            out(git::git_commit_diff(a.root, a.id).await)
        }
        other => Err(format!("no dispatch arm for allowlisted command: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Command names registered in `generate_handler!` (same parsing as build.rs).
    fn registered() -> Vec<String> {
        let lib = include_str!("lib.rs");
        let start = lib.find("generate_handler![").expect("generate_handler!");
        let body = &lib[start + "generate_handler![".len()..];
        let body = &body[..body.find(']').unwrap()];
        body.lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .flat_map(|l| l.split(','))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.rsplit("::").next().unwrap().to_string())
            .collect()
    }

    #[test]
    fn allowlist_is_registered_and_safe() {
        let reg = registered();
        for c in REMOTE_COMMANDS.iter().chain(REMOTE_WRITE_COMMANDS) {
            assert!(
                reg.iter().any(|r| r == c),
                "{c} is not in generate_handler!"
            );
            assert!(!NEVER_REMOTE.contains(c), "{c} must never be remote");
        }
        for c in NEVER_REMOTE {
            assert!(reg.iter().any(|r| r == c), "stale NEVER_REMOTE entry {c}");
        }
        let mut sorted = REMOTE_COMMANDS.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            REMOTE_COMMANDS.len(),
            "duplicate in REMOTE_COMMANDS"
        );
    }

    #[test]
    fn every_allowlisted_command_has_a_dispatch_arm() {
        for c in REMOTE_COMMANDS.iter().chain(REMOTE_WRITE_COMMANDS) {
            let err = run(dispatch(c, serde_json::json!({}))).unwrap_err();
            assert!(err.starts_with("bad arguments"), "{c}: {err}");
        }
    }

    #[test]
    fn non_allowlisted_commands_are_refused() {
        for c in NEVER_REMOTE.iter().chain(&["pty_write", "nope"]) {
            let err = run(dispatch(c, serde_json::json!({}))).unwrap_err();
            assert!(err.starts_with("unknown command"), "{c}: {err}");
        }
    }

    #[test]
    fn dispatch_runs_a_command_and_enforces_fs_policy() {
        let dir = std::env::temp_dir();
        let v = run(dispatch(
            "fs_list_dir",
            serde_json::json!({"path": dir.to_string_lossy(), "showHidden": false}),
        ))
        .unwrap();
        assert!(v.is_array());
        let ssh = dirs::home_dir().unwrap().join(".ssh");
        let err = run(dispatch(
            "project_files",
            serde_json::json!({"root": ssh.to_string_lossy()}),
        ))
        .unwrap_err();
        assert!(err.contains("credentials"), "{err}");
    }

    fn run(f: impl std::future::Future<Output = Result<Value, String>>) -> Result<Value, String> {
        tauri::async_runtime::block_on(f)
    }
}
