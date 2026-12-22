//! The tool registry: every board, queue, plan and agent operation an agent may run, described
//! once (name, description, JSON schema, scope) and shared by the `tcon` CLI, the MCP server
//! (`tcon mcp`) and the desktop app's socket. See `docs/agent-interface.md`.
//!
//! - [`Mode::File`] tools work straight on the `.tcon/` files, so they also run when the app
//!   is closed. The app's file watcher shows their effect on the board at once.
//! - [`Mode::Live`] tools need the running app (it owns the run queue and the agent terminals).
//!   Without the app they fail with [`ToolError::NeedsApp`].
//!
//! Nothing here reads credentials, settings files outside the board, or runs shell commands.
use std::path::Path;

use serde_json::{Map, Value, json};

mod audit;
pub mod cli;
pub mod doctor;
mod file;
#[cfg(unix)]
pub mod ipc;
pub mod mcp;
mod schema;

pub use audit::audit;
pub use schema::validate;

/// What a tool may do; shown in the docs and used by hosts that want to hide some scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Read,
    Write,
    Agents,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Read => "read",
            Scope::Write => "write",
            Scope::Agents => "agents",
        }
    }
}

/// Where a tool runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// On the board files (works without the app).
    File,
    /// In the running desktop app.
    Live,
}

#[derive(Debug)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub scope: Scope,
    pub mode: Mode,
    /// Needs `confirm` set to the value named by [`Tool::confirm_with`].
    pub destructive: bool,
    pub schema: Value,
}

impl Tool {
    /// The value `confirm` must have: the task id for task deletion, else the tool's own word.
    pub fn confirm_with(&self, args: &Value) -> String {
        match self.name {
            "tasks_delete" => args["id"].as_str().unwrap_or("").to_string(),
            "worktrees_clean" => "clean".into(),
            _ => self.name.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolError {
    Unknown(String),
    Invalid(String),
    /// A live tool without the app running.
    NeedsApp(String),
    Failed(String),
}

impl ToolError {
    pub fn kind(&self) -> &'static str {
        match self {
            ToolError::Unknown(_) => "unknown",
            ToolError::Invalid(_) => "invalid",
            ToolError::NeedsApp(_) => "needs-app",
            ToolError::Failed(_) => "failed",
        }
    }
    pub fn message(&self) -> &str {
        match self {
            ToolError::Unknown(m)
            | ToolError::Invalid(m)
            | ToolError::NeedsApp(m)
            | ToolError::Failed(m) => m,
        }
    }
    pub fn from_kind(kind: &str, message: String) -> Self {
        match kind {
            "unknown" => ToolError::Unknown(message),
            "invalid" => ToolError::Invalid(message),
            "needs-app" => ToolError::NeedsApp(message),
            _ => ToolError::Failed(message),
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

fn s() -> Value {
    json!({"type": "string"})
}
fn strs() -> Value {
    json!({"type": "array", "items": {"type": "string"}})
}
fn with(desc: &str, mut v: Value) -> Value {
    v["description"] = json!(desc);
    v
}
fn schema(props: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let mut p = Map::new();
    p.insert(
        "root".into(),
        with(
            "Project folder (default: the project of the current directory)",
            s(),
        ),
    );
    for (k, v) in props {
        p.insert(k.into(), v);
    }
    json!({"type": "object", "properties": p, "required": required, "additionalProperties": false})
}
fn runner_prop() -> (&'static str, Value) {
    (
        "runner",
        with(
            "Machine that runs it: `this` (default), `host` (the connected tcon-host), or a machine id",
            s(),
        ),
    )
}

fn confirm_prop() -> (&'static str, Value) {
    (
        "confirm",
        with(
            "Destructive: repeat the target to confirm (task id, or `clean`)",
            s(),
        ),
    )
}

fn tool(
    name: &'static str,
    description: &'static str,
    scope: Scope,
    mode: Mode,
    schema: Value,
) -> Tool {
    Tool {
        name,
        description,
        scope,
        mode,
        destructive: false,
        schema,
    }
}

/// Every tool, in the order docs and `tools/list` show them.
pub fn registry() -> Vec<Tool> {
    use Mode::{File, Live};
    use Scope::{Agents, Read, Write};
    let id = ("id", with("Task id, e.g. T-12", s()));
    let yes = (
        "yes",
        with(
            "Go ahead with a first transfer after seeing its size",
            json!({"type": "boolean"}),
        ),
    );
    let role = || {
        let mut all: Vec<&str> = crate::tasks::ROLES.iter().map(|r| r.0).collect();
        all.push("");
        json!({"type": "string", "enum": all, "description": "Roster agent that does the work (\"\" clears it)"})
    };
    let ids = ("ids", with("Task ids, e.g. [\"T-12\", \"T-13\"]", strs()));
    let patch_props = vec![
        ("title", s()),
        (
            "status",
            json!({"type": "string", "enum": ["inbox", "todo", "in-progress", "review", "done"]}),
        ),
        (
            "priority",
            json!({"type": "string", "enum": ["none", "low", "medium", "high", "urgent"]}),
        ),
        ("labels", strs()),
        ("depends", with("Task ids that must finish first", strs())),
        (
            "agent",
            with(
                "idle | queued | planning | running | blocked | interrupted | limited | done | failed",
                s(),
            ),
        ),
        ("branch", s()),
        ("role", role()),
        (
            "description",
            with("Replaces the description (text above ## Plan)", s()),
        ),
        ("log", with("A line to append to the progress log", s())),
    ];
    let mut update_props = vec![id.clone()];
    update_props.extend(patch_props);
    let mut delete = tool(
        "tasks_delete",
        "Delete a task file. Needs confirm = the task id.",
        Write,
        File,
        schema(vec![id.clone(), confirm_prop()], &["id", "confirm"]),
    );
    delete.destructive = true;
    let mut clean = tool(
        "worktrees_clean",
        "Remove merged, clean tCon worktrees and branches (local and origin). Never touches unmerged or dirty work. Needs confirm = `clean`.",
        Agents,
        File,
        schema(vec![confirm_prop()], &["confirm"]),
    );
    clean.destructive = true;
    vec![
        tool(
            "tasks_list",
            "List the tasks of a project (id, title, status, priority, agent, labels, depends).",
            Read,
            File,
            schema(
                vec![
                    ("status", s()),
                    ("agent", s()),
                    ("label", s()),
                    (
                        "open",
                        with("Only tasks that are not done", json!({"type": "boolean"})),
                    ),
                ],
                &[],
            ),
        ),
        tool(
            "tasks_get",
            "Read one task: frontmatter, description, plan, progress log and verification.",
            Read,
            File,
            schema(vec![id.clone()], &["id"]),
        ),
        tool(
            "tasks_create",
            "Create a task (next free id). Default status is inbox.",
            Write,
            File,
            schema(
                vec![
                    ("title", s()),
                    ("description", s()),
                    ("status", s()),
                    ("priority", s()),
                    ("labels", strs()),
                    ("role", role()),
                ],
                &["title"],
            ),
        ),
        tool(
            "tasks_update",
            "Change fields of a task and optionally append a progress log line.",
            Write,
            File,
            schema(update_props, &["id"]),
        ),
        tool(
            "tasks_move",
            "Move a task to a column (its status) at a position.",
            Write,
            File,
            schema(
                vec![
                    id.clone(),
                    (
                        "column",
                        with("inbox | todo | in-progress | review | done", s()),
                    ),
                    ("index", json!({"type": "integer"})),
                ],
                &["id", "column"],
            ),
        ),
        tool(
            "tasks_comment",
            "Append a line to a task's progress log.",
            Write,
            File,
            schema(vec![id.clone(), ("text", s())], &["id", "text"]),
        ),
        delete,
        tool(
            "dashboard_get",
            "The cross-project dashboard: per-project counts by column, what needs the user (blocked agents, cards in Review), running agents, attention list, usage-limit/paused state, throughput and recent activity. Same numbers as the app's Dashboard and the web app's home screen.",
            Read,
            File,
            schema(
                vec![(
                    "roots",
                    with("Project folders to include (default: only `root`)", strs()),
                )],
                &[],
            ),
        ),
        tool(
            "queue_get",
            "The run queue: waiting ids in start order, whether it is paused, and the agents running now.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "queue_add",
            "Queue tasks for Claude agents and start them as slots free up. position: end | front | priority (default: the board's pickup position). scheduled: only run them inside the board's time window (settings scheduleStart, scheduleEnd, scheduleDays, scheduleGraceMin); agents are told to save and stopped when it closes, and continue next time.",
            Agents,
            Live,
            schema(
                vec![
                    ids.clone(),
                    (
                        "position",
                        json!({"type": "string", "enum": ["end", "front", "priority"]}),
                    ),
                    ("scheduled", json!({"type": "boolean"})),
                    runner_prop(),
                ],
                &["ids"],
            ),
        ),
        tool(
            "queue_remove",
            "Take queued tasks out of the run queue (they go back to idle).",
            Agents,
            Live,
            schema(vec![ids.clone()], &["ids"]),
        ),
        tool(
            "queue_reorder",
            "Set the order of the run queue. Ids not listed keep their place after the listed ones.",
            Agents,
            Live,
            schema(vec![ids.clone()], &["ids"]),
        ),
        tool(
            "queue_pause",
            "Stop the queue: running agents finish, no new ones start. Same as queue_stop_after_current.",
            Agents,
            Live,
            schema(vec![], &[]),
        ),
        tool(
            "queue_stop_after_current",
            "Let running agents finish, then start nothing new.",
            Agents,
            Live,
            schema(vec![], &[]),
        ),
        tool(
            "queue_resume",
            "Resume a paused queue and start waiting tasks.",
            Agents,
            Live,
            schema(vec![], &[]),
        ),
        tool(
            "queue_account_get",
            "The Claude account this project's agents are pinned to on this machine (null = they follow the active account), and the accounts it knows.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "queue_account_set",
            "Pin this project's queue and agents to one Claude account on this machine: `default`, a config dir or its folder name. Empty = follow the active account again.",
            Agents,
            File,
            schema(vec![("account", s())], &["account"]),
        ),
        tool(
            "plan_create",
            "Start the planner agent on tasks: it writes their plans and groups them into phases and streams.",
            Agents,
            Live,
            schema(vec![ids.clone()], &["ids"]),
        ),
        tool(
            "plan_get",
            "List the plans of a project, or read one (phases, streams, status draft | approved).",
            Read,
            File,
            schema(vec![("id", with("Plan id (omit to list)", s()))], &[]),
        ),
        tool(
            "plan_approve",
            "Approve a draft plan: its tasks move to Todo and its streams join the queue.",
            Agents,
            Live,
            schema(vec![id.clone()], &["id"]),
        ),
        tool(
            "agent_start",
            "Start (or resume, or queue when all slots are busy) a Claude agent on a task. Refused for a card another machine is working (its `runner`), unless takeOver.",
            Agents,
            Live,
            schema(
                vec![
                    id.clone(),
                    runner_prop(),
                    (
                        "takeOver",
                        with(
                            "Take the card from a machine that can't finish it (a dead host); ask the user first",
                            json!({"type": "boolean"}),
                        ),
                    ),
                ],
                &["id"],
            ),
        ),
        tool(
            "agent_handoff",
            "Send cards from this computer to the host: task branches go as a git bundle, then they are queued there (a plan stream moves as a whole). A running agent is first asked to commit and stop. The Claude transcript stays here; the host continues from the progress log.",
            Agents,
            Live,
            schema(vec![ids.clone()], &["ids"]),
        ),
        tool(
            "agent_stop",
            "Stop the agent of a task (or take it out of the queue).",
            Agents,
            Live,
            schema(vec![id.clone()], &["id"]),
        ),
        tool(
            "agent_resume",
            "Resume an interrupted or usage-limited agent, optionally with a prompt.",
            Agents,
            Live,
            schema(vec![id.clone(), ("prompt", s())], &["id"]),
        ),
        tool(
            "agent_status",
            "Tasks with an active agent (queued, planning, running, blocked, interrupted, limited, failed).",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "board_settings_get",
            "The board settings (run mode, max agents, isolation, review mode…).",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "board_settings_set",
            "Change board settings. Pass only the keys to change, same names as board_settings_get.",
            Write,
            File,
            schema(
                vec![(
                    "settings",
                    with("Object of settings to change", json!({"type": "object"})),
                )],
                &["settings"],
            ),
        ),
        tool(
            "review_status",
            "Where the review process stands: one line for the board and one per card in review (waiting for merge, waiting for fixes, held by another review card, what the final review waits for).",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "review_start",
            "Start a review run: the review agent takes every Review card, sends failures back to Todo and keeps going until each is Done. stop=true ends the run.",
            Agents,
            File,
            schema(vec![("stop", json!({"type": "boolean"}))], &[]),
        ),
        tool(
            "ship_start",
            "Request the ship agent: once no card is in progress or in review it checks everything together and follows it on GitHub. stop=true withdraws the request.",
            Agents,
            File,
            schema(vec![("stop", json!({"type": "boolean"}))], &[]),
        ),
        tool(
            "worktrees_list",
            "tCon worktrees and tcon/* branches of a project with merged state and size.",
            Read,
            File,
            schema(vec![("sizes", json!({"type": "boolean"}))], &[]),
        ),
        clean,
        tool(
            "jobs_status",
            "Heavy jobs (builds, tests, installs run with `tcon job --`): who holds a slot on this machine and who waits.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "notify_settings_get",
            "Which notifications this host sends (kinds, defaults, quiet hours) and which devices (phone, web, desktop) get them. Host-wide; a device's own switches are set on the device or with the host API.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "notify_settings_set",
            "Change the host-wide notification defaults: `kinds` (object kind -> true/false, e.g. {\"queueDrained\": false}) and `quiet` (object start/end in minutes since midnight plus tz in minutes east of UTC, or null to clear). Devices without their own setting follow these.",
            Write,
            File,
            schema(
                vec![
                    (
                        "kinds",
                        with("Kinds to turn on or off", json!({"type": "object"})),
                    ),
                    (
                        "quiet",
                        with(
                            "Quiet hours {start, end, tz}, or null to clear",
                            json!({"type": ["object", "null"]}),
                        ),
                    ),
                ],
                &[],
            ),
        ),
        tool(
            "notify_test",
            "Send a test notification to the open tCon app (and, on a host, to every subscribed phone and browser) to check that notifications arrive.",
            Agents,
            Live,
            schema(vec![], &[]),
        ),
        tool(
            "graphify_status",
            "The project's code graph: on or off, whether graphify is installed and built, and average token use per Claude session with and without it.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "graphify_set",
            "Switch the code graph on or off for this project (off by default). Installing graphify is the user's job (Project Settings).",
            Write,
            File,
            schema(vec![("enabled", json!({"type": "boolean"}))], &["enabled"]),
        ),
        tool(
            "graphify_build",
            "Build or refresh the code graph now (local parsing, no LLM). `built` is false when another build is running or the repository tracks its own graph.",
            Write,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "skill_status",
            "State of the tcon-tasks skill and of model routing (Haiku / Opus agents) in every Claude account.",
            Read,
            Live,
            schema(vec![], &[]),
        ),
        tool(
            "skill_update",
            "Install or update the tcon-tasks skill and model routing in every Claude account.",
            Write,
            Live,
            schema(vec![], &[]),
        ),
        tool(
            "sync_status",
            "Board sync with the host: not-connected | in-sync | pending | conflicts | offline, last sync, files waiting to go out and cards with conflict markers. No network.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "sync_now",
            "Sync this project's board (tasks, plans, reviews, board.json) with the host now: pull, three-way merge, renumber ids created offline, push. Needs the host set up with `tcon sync connect`. Never sends .env, credentials or Claude sessions.",
            Write,
            File,
            schema(
                vec![(
                    "byName",
                    with(
                        "Match the host project by folder name when the project has no git remote",
                        json!({"type": "boolean"}),
                    ),
                )],
                &[],
            ),
        ),
        tool(
            "sync_start",
            "Start a card's agent on the host instead of this machine: syncs the board, then starts it there. The answer's `warning` says what the host can't see (unpushed commits, uncommitted changes).",
            Agents,
            File,
            schema(
                vec![id.clone(), ("mode", with("work (default) or plan", s()))],
                &["id"],
            ),
        ),
        tool(
            "sync_resolve",
            "Resolve the sync conflict on a card: keep `mine`, `theirs` or `both` (mine first). Run sync_now afterwards to send the result.",
            Write,
            File,
            schema(
                vec![
                    id.clone(),
                    (
                        "keep",
                        json!({"type": "string", "enum": ["mine", "theirs", "both"]}),
                    ),
                ],
                &["id", "keep"],
            ),
        ),
        tool(
            "sync_workspace_status",
            "Workspace sync for a project that is not a git repository (reports, sources, nested repos): how many files and bytes would go to the host and come back, and what nested repos need. Copies nothing.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "sync_workspace_push",
            "Copy this non-git workspace to the host (new and changed files, never overwriting: a differing file arrives as a .sync-conflict- copy); nested repos are cloned there from their remote. The first transfer only reports its size unless `yes`. Skips .gitignore'd files, .tcon/sync-ignore, node_modules, target, .env* and keys.",
            Write,
            File,
            schema(vec![yes.clone()], &[]),
        ),
        tool(
            "sync_workspace_pull",
            "Copy what the host created in this non-git workspace back here (never overwriting: a differing file arrives as a .sync-conflict- copy) and report nested repos with unpushed commits or new clones. The first transfer only reports its size unless `yes`.",
            Write,
            File,
            schema(vec![yes.clone()], &[]),
        ),
        tool(
            "projects_list",
            "Projects served by git remote on this machine (a tcon-host registry): id (normalized remote), name, remote, and whether a clone exists (none | present | busy).",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "project_register",
            "Serve a project by its git remote: no clone is made now, the host clones it when an agent starts and deletes the clone afterwards. https/ssh remotes only, no credentials in the URL.",
            Write,
            File,
            schema(
                vec![
                    (
                        "remote",
                        with(
                            "Clone URL, e.g. https://github.com/org/repo or git@github.com:org/repo",
                            s(),
                        ),
                    ),
                    ("name", s()),
                ],
                &["remote"],
            ),
        ),
        tool(
            "project_unregister",
            "Stop serving a registered project. Refuses while an agent uses its clone or the clone holds unpushed work. The board stays unless deleteBoard.",
            Write,
            File,
            schema(
                vec![
                    ("id", with("Project id from projects_list", s())),
                    ("deleteBoard", json!({"type": "boolean"})),
                ],
                &["id"],
            ),
        ),
        tool(
            "checkouts_list",
            "Clones of registered projects: state, agent leases, why a clone can't be deleted yet (uncommitted, unpushed or stashed work), seconds idle.",
            Read,
            File,
            schema(vec![("id", with("Only this project", s()))], &[]),
        ),
        tool(
            "checkouts_dispose",
            "Delete a registered project's clone now (the board stays). Never deletes uncommitted, unpushed or stashed work, or a clone an agent is using; it answers with the reasons instead.",
            Agents,
            File,
            schema(
                vec![("id", with("Project id from projects_list", s()))],
                &["id"],
            ),
        ),
        tool(
            "code_status",
            "Is the code on this machine current? Per project folder, from the host's last check: current | updated | skipped (with the reason: uncommitted or unpushed work) | fetch-failed | not-git | no-remote | on-demand.",
            Read,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "code_update",
            "Fetch this project and fast-forward its checked-out branch now. Never merges, resets or overwrites: with uncommitted or unpushed work it changes nothing and says why.",
            Write,
            File,
            schema(vec![], &[]),
        ),
        tool(
            "projects_match",
            "Find this project on the host by git remote (not by path). Returns the host's matching projects: folder, name, normalized remote.",
            Read,
            File,
            schema(
                vec![(
                    "byName",
                    with(
                        "Match by folder name when the project has no git remote",
                        json!({"type": "boolean"}),
                    ),
                )],
                &[],
            ),
        ),
    ]
}

/// Tools about the machine's registered projects and clones, not about one project's board:
/// they need no `root`.
pub fn is_host_tool(name: &str) -> bool {
    matches!(
        name,
        "projects_list"
            | "project_register"
            | "project_unregister"
            | "checkouts_list"
            | "checkouts_dispose"
            | "code_status"
    )
}

pub fn find(name: &str) -> Option<Tool> {
    registry().into_iter().find(|t| t.name == name)
}

/// The project folder of a call (`root`), canonicalized.
pub fn root_of(args: &Value) -> Result<String, ToolError> {
    let r = args["root"]
        .as_str()
        .filter(|r| !r.is_empty())
        .ok_or_else(|| ToolError::Invalid("`root` (the project folder) is missing".into()))?;
    let p = Path::new(r);
    if !p.is_dir() {
        return Err(ToolError::Invalid(format!("not a folder: {r}")));
    }
    Ok(p.canonicalize()
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_else(|_| r.to_string()))
}

/// Walk up from `cwd` to the folder that holds `.tcon/` (or else the git top level).
pub fn project_root(cwd: &Path) -> Option<String> {
    let mut git = None;
    for d in cwd.ancestors() {
        if d.join(".tcon").is_dir() {
            return Some(d.to_string_lossy().into_owned());
        }
        if git.is_none() && d.join(".git").exists() {
            git = Some(d.to_string_lossy().into_owned());
        }
    }
    git
}

/// Check the call (allowlisted tool, schema, `confirm` for destructive tools).
pub fn check_call(name: &str, args: &Value) -> Result<Tool, ToolError> {
    let tool = find(name).ok_or_else(|| ToolError::Unknown(format!("unknown tool: {name}")))?;
    validate(&tool.schema, args).map_err(ToolError::Invalid)?;
    if tool.destructive {
        let want = tool.confirm_with(args);
        if want.is_empty() || args["confirm"].as_str() != Some(want.as_str()) {
            return Err(ToolError::Invalid(format!(
                "{} is destructive: pass confirm = \"{}\"",
                tool.name, want
            )));
        }
    }
    Ok(tool)
}

/// Run a call on this machine's files. Live tools fail with [`ToolError::NeedsApp`].
/// `source` is written to the audit log ("cli", "mcp", "app").
pub fn execute_file(name: &str, args: &Value, source: &str) -> Result<Value, ToolError> {
    let result = check_call(name, args).and_then(|tool| {
        if tool.mode == Mode::Live {
            return Err(ToolError::NeedsApp(format!(
                "{name} needs the tCon app or tcon-host: start one of them"
            )));
        }
        file::run(name, args)
    });
    audit(source, name, args, result.as_ref().err());
    result
}

#[cfg(test)]
mod tests;

/// Run a call the way the CLI and MCP server do: in the running app when there is one (it owns
/// the queue and the agents), else on the files. Live tools without the app say so.
pub fn invoke(name: &str, args: &Value, source: &str) -> Result<Value, ToolError> {
    let tool = check_call(name, args)?;
    // A workspace transfer outlasts the app socket's timeout and needs nothing from the app.
    #[cfg(unix)]
    if let Some(dir) = ipc::run_dir().filter(|_| !name.starts_with("sync_workspace_")) {
        match ipc::call(&dir, name, args) {
            Ok(v) => return Ok(v),
            Err(ipc::CallError::Tool(e)) => return Err(e),
            Err(ipc::CallError::Unavailable) => {}
        }
    }
    if tool.mode == Mode::Live {
        let e = ToolError::NeedsApp(format!(
            "{name} needs the tCon app or tcon-host: start one of them"
        ));
        audit(source, name, args, Some(&e));
        return Err(e);
    }
    execute_file(name, args, source)
}
