//! The commands a remote client may call, and how to call them without Tauri.
//!
//! Desktop: the UI calls any command in `generate_handler!` over Tauri IPC.
//! Remote: a client sends `{cmd, args}` to a host; the host runs [`dispatch`]. Only commands in
//! [`REMOTE_COMMANDS`] exist there (an allowlist, never "everything minus a few"). Args use the
//! same camelCase JSON the frontend sends to `invoke`.
//!
//! Each command also has a minimum scope ([`scope_for`]); the host checks it before dispatching.
//! Terminal access is not a command here: it is session state, see `remote/session.rs`.
//!
//! Never add: credentials/auth, settings, updater, app icon, clipboard, dialogs, security fixes,
//! anything that reaches outside the project (`config_*`, `account_*`). Each entry needs a
//! dispatch arm below, and the tests keep both lists and `generate_handler!` in sync.

use crate::remote::auth::Scope;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

/// Commands reachable from a remote client: reads, plus creating and updating tasks.
pub const REMOTE_COMMANDS: &[&str] = &[
    "tasks_load",
    "task_create",
    "task_update",
    "fs_list_dir",
    "fs_read_text",
    "project_files",
    "project_search",
    "git_status",
    "git_log",
    "git_branches",
    "git_worktrees",
    "git_diff",
    "git_commit_details",
    "git_commit_diff",
    // Writes. Same power as a terminal (a file or a git hook can run code), so `terminal` scope only.
    "fs_write_text",
    "git_op",
];

/// Names that must never be remote, even if someone adds them to the list by mistake.
#[cfg_attr(not(test), allow(dead_code))]
const NEVER_REMOTE: &[&str] = &[
    "setting_get", "setting_set", "app_set_icon", "app_icon_preview", "clipboard_file_paths",
    "claude_auth_status", "claude_auth_logout", "account_prepare_dir", "security_audit",
    "security_fix_permissions", "security_keychain_acl", "config_init", "config_read", "config_write",
    "background_apply", "chrome_link_native_hosts", "browser_import", "browser_import_sources",
    "fs_create_project_dir",
    // Host mode itself: pairing, devices, listener settings, keep-awake. Desktop UI only.
    "remote_apply", "remote_status", "remote_pair_start", "remote_pair_cancel", "remote_pair_pending",
    "remote_pair_confirm", "remote_pair_reject", "remote_devices", "remote_revoke", "remote_disconnect_all",
    "keepawake_set",
    // Terminals go through the host's attach/control model, never as plain commands.
    "pty_spawn", "pty_kill", "task_delete", "task_bulk", "task_move", "tasks_init", "tasks_save_settings",
    "tasks_set_queue", "tasks_install_skill", "tasks_refresh_skill", "task_worktree_add", "task_worktree_remove",
    "task_worktree_merge", "task_worktree_pr", "task_integrate_prepare", "task_integrate_land",
];

/// Least scope that may call `cmd`. Reads need `view`; changing tasks needs `tasks`.
pub fn scope_for(cmd: &str) -> Option<Scope> {
    if !is_remote_command(cmd) {
        return None;
    }
    Some(match cmd {
        "task_create" | "task_update" => Scope::Tasks,
        "fs_write_text" | "git_op" => Scope::Terminal,
        _ => Scope::View,
    })
}

/// Paths a command touches (checked against the project roots by the host).
pub fn paths_of(args: &Value) -> Vec<String> {
    ["path", "root"].iter().filter_map(|k| args.get(*k).and_then(Value::as_str)).map(str::to_string).collect()
}

pub fn is_remote_command(cmd: &str) -> bool {
    REMOTE_COMMANDS.contains(&cmd)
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
struct CreateArgs {
    root: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default = "inbox")]
    status: String,
}
fn inbox() -> String {
    "inbox".into()
}
#[derive(Deserialize)]
struct UpdateArgs {
    root: String,
    id: String,
    patch: RemotePatch,
}
/// What a `tasks` device may change. Deliberately smaller than `TaskPatch`: branch, worktree, pane
/// and session decide where an agent runs and what it resumes, so only the desktop sets them.
/// `agent` is limited to queueing and unqueueing (the desktop's run queue starts the agent).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct RemotePatch {
    title: Option<String>,
    status: Option<String>,
    priority: Option<String>,
    labels: Option<Vec<String>>,
    description: Option<String>,
    agent: Option<String>,
    log: Option<String>,
}
impl RemotePatch {
    fn into_patch(self) -> Result<crate::tasks::TaskPatch, String> {
        if let Some(a) = &self.agent {
            if a != "queued" && a != "idle" {
                return Err(format!("a remote device may only set agent to queued or idle, not {a}"));
            }
        }
        Ok(crate::tasks::TaskPatch {
            title: self.title,
            status: self.status,
            priority: self.priority,
            labels: self.labels,
            description: self.description,
            agent: self.agent,
            log: self.log,
            ..Default::default()
        })
    }
}
#[derive(Deserialize)]
struct WriteArgs {
    path: String,
    content: String,
}
#[derive(Deserialize)]
struct GitOpArgs {
    path: String,
    op: crate::cli::GitOp,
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
        "tasks_load" => {
            let a: RootArg = arg(&args)?;
            check(&a.root)?;
            out(crate::tasks::tasks_load(a.root).await)
        }
        "task_create" => {
            let a: CreateArgs = arg(&args)?;
            check(&a.root)?;
            out(crate::tasks::task_create(a.root, a.title, a.description, a.status).await)
        }
        "task_update" => {
            let a: UpdateArgs = arg(&args)?;
            check(&a.root)?;
            out(crate::tasks::task_update(a.root, a.id, a.patch.into_patch()?).await)
        }
        "fs_list_dir" => {
            let a: ListArgs = arg(&args)?;
            out(fs::fs_list_dir(a.path, a.show_hidden).await)
        }
        "fs_read_text" => {
            let a: PathArg = arg(&args)?;
            out(fs::fs_read_text(a.path).await)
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
        "fs_write_text" => {
            let a: WriteArgs = arg(&args)?;
            check(&a.path)?;
            out(fs::fs_write_text(a.path, a.content).await)
        }
        "git_op" => {
            let a: GitOpArgs = arg(&args)?;
            check(&a.path)?;
            out(crate::cli::git_op(a.path, a.op).await)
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
pub(crate) mod tests {
    use super::*;

    /// Command names registered in `generate_handler!` (same parsing as build.rs).
    pub(crate) fn registered() -> Vec<String> {
        let lib = include_str!("../lib.rs");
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
        for c in REMOTE_COMMANDS {
            assert!(reg.iter().any(|r| r == c), "{c} is not in generate_handler!");
            assert!(!NEVER_REMOTE.contains(c), "{c} must never be remote");
        }
        for c in NEVER_REMOTE {
            assert!(reg.iter().any(|r| r == c), "stale NEVER_REMOTE entry {c}");
        }
        let mut sorted = REMOTE_COMMANDS.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), REMOTE_COMMANDS.len(), "duplicate in REMOTE_COMMANDS");
    }

    #[test]
    fn every_allowlisted_command_has_a_dispatch_arm() {
        for c in REMOTE_COMMANDS {
            let err = run(dispatch(c, serde_json::json!({}))).unwrap_err();
            assert!(err.starts_with("bad arguments"), "{c}: {err}");
        }
    }

    #[test]
    fn every_allowlisted_command_has_a_scope() {
        for c in REMOTE_COMMANDS {
            assert!(scope_for(c).is_some(), "{c}");
        }
        assert_eq!(scope_for("task_update"), Some(Scope::Tasks));
        assert_eq!(scope_for("git_status"), Some(Scope::View));
        assert_eq!(scope_for("fs_write_text"), Some(Scope::Terminal));
        assert_eq!(scope_for("git_op"), Some(Scope::Terminal));
        assert_eq!(scope_for("pty_write"), None);
    }

    #[test]
    fn remote_task_patch_cannot_steer_an_agent() {
        let ok: RemotePatch = serde_json::from_value(serde_json::json!({"title": "x", "agent": "queued"})).unwrap();
        assert!(ok.into_patch().is_ok());
        let bad_agent: RemotePatch = serde_json::from_value(serde_json::json!({"agent": "running"})).unwrap();
        assert!(bad_agent.into_patch().is_err());
        for field in ["worktree", "branch", "session", "paneId", "depends"] {
            let r: Result<RemotePatch, _> = serde_json::from_value(serde_json::json!({ field: "x" }));
            assert!(r.is_err(), "{field} must not be settable remotely");
        }
    }

    #[test]
    fn non_allowlisted_commands_are_refused() {
        for c in NEVER_REMOTE.iter().chain(&["pty_write", "pty_resize", "nope"]) {
            let err = run(dispatch(c, serde_json::json!({}))).unwrap_err();
            assert!(err.starts_with("unknown command"), "{c}: {err}");
        }
    }

    #[test]
    fn dispatch_runs_a_command_and_enforces_fs_policy() {
        let dir = std::env::temp_dir();
        let v = run(dispatch("fs_list_dir", serde_json::json!({"path": dir.to_string_lossy(), "showHidden": false}))).unwrap();
        assert!(v.is_array());
        let ssh = dirs::home_dir().unwrap().join(".ssh");
        let err = run(dispatch("project_files", serde_json::json!({"root": ssh.to_string_lossy()}))).unwrap_err();
        assert!(err.contains("credentials"), "{err}");
    }

    fn run(f: impl std::future::Future<Output = Result<Value, String>>) -> Result<Value, String> {
        tauri::async_runtime::block_on(f)
    }
}
