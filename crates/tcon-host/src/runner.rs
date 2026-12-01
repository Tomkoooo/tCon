//! The agent runner: one tmux session per agent (`tcon-<project>-<task id>`), so agents run
//! without a terminal window and survive the host restarting. A task started here gets
//! `pane: tmux:<session>`; the reaper only touches tasks with such a pane.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;
use tcon_core::agent::plans::{self, StreamRef};
use tcon_core::agent::prompt::{
    WorktreeInfo, build_plan_prompt, build_prompt, build_resume_prompt, build_stream_prompt,
};
use tcon_core::agent::pump::{AgentLauncher, EventSink};
use tcon_core::tasks::{self, Task, TaskPatch};

use crate::events::{self, Bus};

pub const PANE_PREFIX: &str = "tmux:";
pub const DEFAULT_TAIL: usize = 200;
pub const MAX_TAIL: usize = 2000;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AgentInfo {
    pub id: String,
    pub tmux: String,
    pub alive: bool,
    pub agent: String,
    pub session: String,
}

pub struct Runner {
    /// `tmux -L <socket>`; `None` = the default tmux server.
    pub tmux_socket: Option<String>,
    /// The Claude Code binary (tests use a stand-in script).
    pub claude: String,
    /// How long `stop` waits after Ctrl-C before killing the session.
    pub stop_grace: Duration,
    pub home: PathBuf,
    pub bus: Bus,
    /// Serializes start / stop / resume / reap so they never race on one task.
    pub(crate) lock: Mutex<()>,
    /// `CLAUDE_CONFIG_DIR` for agents started from now on (the active Claude account); `None` = Claude's default.
    config_dir: Mutex<Option<String>>,
    /// Registered projects: their clone is made on demand and leased while an agent runs.
    pub checkouts: Option<crate::projects::Checkouts>,
}

/// Single-quote for `sh`.
pub fn shq(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub(crate) fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// `tcon-<project folder>-<task id>`, restricted to characters tmux accepts in names.
pub fn session_name(root: &str, id: &str) -> String {
    let project = Path::new(root.trim_end_matches('/'))
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".into());
    format!("tcon-{}-{}", clean(&project), clean(id))
}

/// The tmux session a task's terminal is in: the one its `pane` names (a stream's later cards
/// share the first card's session), else the task's own name.
pub fn session_of(root: &str, t: &Task) -> String {
    t.pane_id
        .strip_prefix(PANE_PREFIX)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| session_name(root, &t.id))
}

pub(crate) fn find_task(root: &str, id: &str) -> Result<Task, String> {
    tasks::load(root)
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no task {id}"))
}

pub(crate) fn is_session_id(s: &str) -> bool {
    uuid::Uuid::parse_str(s.trim()).is_ok()
}

impl Runner {
    pub fn new(tmux_socket: Option<String>, claude: String, home: PathBuf, bus: Bus) -> Self {
        Self {
            tmux_socket,
            claude,
            stop_grace: Duration::from_secs(10),
            home,
            bus,
            lock: Mutex::new(()),
            config_dir: Mutex::new(None),
            checkouts: None,
        }
    }

    pub fn config_dir(&self) -> Option<String> {
        self.config_dir.lock().clone()
    }

    pub fn set_config_dir(&self, dir: Option<String>) {
        *self.config_dir.lock() = dir;
    }

    /// The `claude` command with the active account and the project's model:
    /// `[CLAUDE_CONFIG_DIR=<dir> ]'claude'[ --model <m>]`.
    fn claude_cmd(&self, root: &str) -> String {
        self.claude_cmd_with(root, None, None)
    }

    /// Like [`Self::claude_cmd`], with an explicit Claude config dir (account) and model
    /// instead of the active account and the project's model.
    pub(crate) fn claude_cmd_with(
        &self,
        root: &str,
        config_dir: Option<String>,
        model: Option<&str>,
    ) -> String {
        let env = config_dir
            .or_else(|| self.config_dir())
            .map(|d| format!("CLAUDE_CONFIG_DIR={} ", shq(&d)))
            .unwrap_or_default();
        let model = model
            .map(str::to_string)
            .or_else(|| tcon_core::agent::model::project_model(&self.home, root));
        format!(
            "{env}{}{}",
            shq(&self.claude),
            tcon_core::agent::model::model_flag(model.as_deref())
        )
    }

    /// Kill an agent's tmux session now (used when it moves to another account).
    pub fn kill(&self, name: &str) {
        let _ = self.tmux(&["kill-session", "-t", &format!("={name}")]);
    }

    pub(crate) fn tmux(&self, args: &[&str]) -> Result<Output, String> {
        let mut cmd = Command::new("tmux");
        if let Some(s) = &self.tmux_socket {
            cmd.args(["-L", s]);
        }
        cmd.args(args).stdin(Stdio::null());
        // Agents never inherit secrets or tCon's own build variables (SECURITY.md).
        for (k, _) in std::env::vars_os() {
            if let Some(k) = k.to_str()
                && (tcon_core::env::is_secret_env_name(k)
                    || tcon_core::env::is_build_env_name(k)
                    || k == "CLAUDECODE")
            {
                cmd.env_remove(k);
            }
        }
        cmd.output().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "tmux is not installed".to_string()
            } else {
                format!("tmux: {e}")
            }
        })
    }

    pub(crate) fn tmux_ok(&self, args: &[&str]) -> Result<String, String> {
        let out = self.tmux(args)?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(format!(
                "tmux {}: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    /// Names of the running tmux sessions (empty when tmux or its server isn't running).
    pub fn live_sessions(&self) -> HashSet<String> {
        self.tmux_ok(&["list-sessions", "-F", "#{session_name}"])
            .map(|s| s.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }

    pub fn alive(&self, name: &str) -> bool {
        self.tmux(&["has-session", "-t", &format!("={name}")])
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    pub(crate) fn emit(&self, root: &str, id: &str, state: &str) {
        let _ = self.bus.send(events::agent(root, id, state));
    }

    /// `agent.started` / `agent.exited`: a terminal opened or closed (see docs/architecture/agents.md).
    fn emit_terminal(&self, name: &'static str, root: &str, id: &str) {
        let _ = self.bus.send(events::HostEvent {
            name,
            data: serde_json::json!({ "root": root, "id": id }),
        });
    }

    fn spawn(&self, name: &str, cwd: &str, command: &str) -> Result<(), String> {
        self.tmux_ok(&[
            "new-session",
            "-d",
            "-s",
            name,
            "-x",
            "200",
            "-y",
            "50",
            "-c",
            cwd,
            command,
        ])
        .map(|_| ())
    }

    /// A registered project has no clone until an agent needs one: make it (or update it) and
    /// lease it for `key` (the task id of the agent) so the reaper doesn't delete it under it.
    fn hold(&self, root: &str, key: &str) -> Result<(), String> {
        let Some(c) = &self.checkouts else {
            return Ok(());
        };
        let Some(repo) = c.repo_of(root) else {
            return Ok(());
        };
        tcon_core::checkout::ensure(&c.layout, &repo)?;
        tcon_core::checkout::lease(&c.layout, &repo.id, key)
    }

    fn unhold(&self, root: &str, key: &str) {
        if let Some(c) = &self.checkouts
            && let Some(repo) = c.repo_of(root)
        {
            tcon_core::checkout::release(&c.layout, &repo.id, key);
        }
    }

    fn held<T>(
        &self,
        root: &str,
        key: &str,
        f: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        self.hold(root, key)?;
        let r = f();
        if r.is_err() {
            self.unhold(root, key);
        }
        r
    }

    /// Start a work agent (`mode` "work") or a planner ("plan") for task `id`.
    pub fn start(&self, root: &str, id: &str, mode: &str) -> Result<AgentInfo, String> {
        self.held(root, id, || self.start_inner(root, id, mode))
    }

    fn start_inner(&self, root: &str, id: &str, mode: &str) -> Result<AgentInfo, String> {
        let _g = self.lock.lock();
        if mode != "work" && mode != "plan" {
            return Err(format!("unknown mode: {mode}"));
        }
        // Makes sure .tcon/PROTOCOL.md exists: the prompt points at it.
        let state = tasks::init(root)?;
        let task = state
            .tasks
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| format!("no task {id}"))?;
        let name = session_name(root, id);
        if self.alive(&name) {
            return Err(format!(
                "{id} already has a running agent (tmux session {name})"
            ));
        }
        let settings = &state.board.settings;
        let mut wt: Option<tcon_core::agent_worktree::AgentWorktree> = None;
        if mode == "work" && settings.isolation == "worktree" {
            let deps: Vec<String> = task.depends.iter().map(|d| format!("tcon/{d}")).collect();
            match tcon_core::agent_worktree::add(&self.home, root, id, &deps) {
                Ok(w) => wt = Some(w),
                Err(e) => {
                    let _ = tasks::update(
                        root,
                        id,
                        TaskPatch {
                            agent: Some("failed".into()),
                            log: Some(format!("Couldn't create a git worktree: {e}")),
                            ..Default::default()
                        },
                    );
                    self.emit(root, id, "failed");
                    return Err(format!("couldn't create a worktree: {e}"));
                }
            }
        }
        let cwd = wt
            .as_ref()
            .map(|w| w.path.clone())
            .unwrap_or_else(|| root.to_string());
        let mut prep = vec![format!("cd {}", shq(&cwd))];
        if wt.is_some() && settings.link_node_modules {
            let nm = format!("{}/node_modules", root.trim_end_matches('/'));
            prep.push(format!(
                "{{ [ -d {nm} ] && [ ! -e node_modules ] && ln -s {nm} node_modules; true; }}",
                nm = shq(&nm)
            ));
        }
        if wt.is_some() && !settings.worktree_setup.trim().is_empty() {
            prep.push(format!("{{ {} ; }}", settings.worktree_setup.trim()));
        }
        let session = if mode == "work" {
            uuid::Uuid::new_v4().to_string()
        } else {
            String::new()
        };
        let prompt = if mode == "plan" {
            build_plan_prompt(std::slice::from_ref(&task), root)
        } else {
            let info = wt.as_ref().map(|w| WorktreeInfo {
                path: w.path.clone(),
                branch: w.branch.clone(),
                base: w.base.clone(),
            });
            build_prompt(&task, root, info.as_ref())
        };
        let session_flag = if session.is_empty() {
            String::new()
        } else {
            format!(" --session-id {session}")
        };
        let command = format!(
            "{} && {}{} {}",
            prep.join(" && "),
            self.claude_cmd(root),
            session_flag,
            shq(&prompt)
        );
        self.spawn(&name, &cwd, &command)?;

        let pane = format!("{PANE_PREFIX}{name}");
        let patch = if mode == "plan" {
            TaskPatch {
                agent: Some("planning".into()),
                pane_id: Some(pane),
                log: Some("Claude planner started by tcon-host".into()),
                ..Default::default()
            }
        } else {
            let log = match &wt {
                Some(w) if !w.from.is_empty() => format!(
                    "Claude agent started by tcon-host (worktree {}, based on {})",
                    w.branch,
                    w.from.join(" + ")
                ),
                Some(w) => format!("Claude agent started by tcon-host (worktree {})", w.branch),
                None => "Claude agent started by tcon-host".into(),
            };
            TaskPatch {
                agent: Some("running".into()),
                status: (task.status == "inbox" || task.status == "todo")
                    .then(|| "in-progress".into()),
                pane_id: Some(pane),
                session: Some(session.clone()),
                worktree: wt.as_ref().map(|w| w.path.clone()),
                branch: wt.as_ref().map(|w| w.branch.clone()),
                log: Some(log),
                ..Default::default()
            }
        };
        let t = tasks::update(root, id, patch)?;
        self.emit(root, id, &t.agent);
        self.emit_terminal("agent.started", root, id);
        Ok(AgentInfo {
            id: id.into(),
            tmux: name,
            alive: true,
            agent: t.agent,
            session,
        })
    }

    /// Start the agent of a plan stream: one worktree on `tcon/<plan>-<stream>`, one Claude
    /// session in tmux (named after the first open task) that works the stream's tasks in order.
    pub fn start_stream(&self, root: &str, stream: &StreamRef) -> Result<AgentInfo, String> {
        // The session is named after the stream's first open task; that id is the lease key.
        let state = tasks::load(root);
        let key = stream
            .tasks
            .iter()
            .find(|id| {
                state
                    .tasks
                    .iter()
                    .any(|t| &t.id == *id && !matches!(t.status.as_str(), "review" | "done"))
            })
            .cloned()
            .unwrap_or_else(|| stream.key.clone());
        self.held(root, &key, || self.start_stream_inner(root, stream))
    }

    fn start_stream_inner(&self, root: &str, stream: &StreamRef) -> Result<AgentInfo, String> {
        let _g = self.lock.lock();
        let state = tasks::init(root)?;
        let open: Vec<&Task> = stream
            .tasks
            .iter()
            .filter_map(|id| state.tasks.iter().find(|t| &t.id == id))
            .filter(|t| !matches!(t.status.as_str(), "review" | "done"))
            .collect();
        let Some(first) = open.first().copied() else {
            return Err(format!("stream {} has no open tasks", stream.key));
        };
        let name = session_name(root, &first.id);
        if self.alive(&name) {
            return Err(format!("stream {} already has a running agent", stream.key));
        }
        let all = plans::approved_streams(root);
        let deps = plans::start_branches(&all, stream, &open);
        let wt = tcon_core::agent_worktree::add(&self.home, root, &stream.key, &deps)
            .map_err(|e| format!("couldn't create a worktree for stream {}: {e}", stream.key))?;
        let settings = &state.board.settings;
        let mut prep = vec![format!("cd {}", shq(&wt.path))];
        if settings.link_node_modules {
            let nm = format!("{}/node_modules", root.trim_end_matches('/'));
            prep.push(format!(
                "{{ [ -d {nm} ] && [ ! -e node_modules ] && ln -s {nm} node_modules; true; }}",
                nm = shq(&nm)
            ));
        }
        if !settings.worktree_setup.trim().is_empty() {
            prep.push(format!("{{ {} ; }}", settings.worktree_setup.trim()));
        }
        let session = uuid::Uuid::new_v4().to_string();
        let info = WorktreeInfo {
            path: wt.path.clone(),
            branch: wt.branch.clone(),
            base: wt.base.clone(),
        };
        let prompt = build_stream_prompt(stream, &open, root, &info, &wt.from);
        let command = format!(
            "{} && {} --session-id {session} {}",
            prep.join(" && "),
            self.claude_cmd(root),
            shq(&prompt)
        );
        self.spawn(&name, &wt.path, &command)?;
        // Every card of the stream shows its branch; the first owns the terminal and session.
        for t in open.iter().skip(1) {
            let _ = tasks::update(
                root,
                &t.id,
                TaskPatch {
                    worktree: Some(wt.path.clone()),
                    branch: Some(wt.branch.clone()),
                    ..Default::default()
                },
            );
        }
        let from = if wt.from.is_empty() {
            String::new()
        } else {
            format!(", based on {}", wt.from.join(" + "))
        };
        let t = tasks::update(
            root,
            &first.id,
            TaskPatch {
                agent: Some("running".into()),
                status: matches!(first.status.as_str(), "inbox" | "todo")
                    .then(|| "in-progress".into()),
                pane_id: Some(format!("{PANE_PREFIX}{name}")),
                session: Some(session.clone()),
                worktree: Some(wt.path.clone()),
                branch: Some(wt.branch.clone()),
                log: Some(format!(
                    "Claude stream agent started by tcon-host (stream {}, {}{from}; {} task{} in this session)",
                    stream.key,
                    wt.branch,
                    open.len(),
                    if open.len() == 1 { "" } else { "s" }
                )),
                ..Default::default()
            },
        )?;
        self.emit(root, &first.id, &t.agent);
        self.emit_terminal("agent.started", root, &first.id);
        Ok(AgentInfo {
            id: first.id.clone(),
            tmux: name,
            alive: true,
            agent: t.agent,
            session,
        })
    }

    /// Start a fresh Claude agent for an existing card in `cwd` with a custom prompt (the review
    /// agent): the card becomes `running` with its own session id and terminal.
    pub fn start_custom(
        &self,
        root: &str,
        id: &str,
        cwd: &str,
        prompt: &str,
        log: &str,
    ) -> Result<AgentInfo, String> {
        self.held(root, id, || {
            self.start_custom_inner(root, id, cwd, prompt, log)
        })
    }

    fn start_custom_inner(
        &self,
        root: &str,
        id: &str,
        cwd: &str,
        prompt: &str,
        log: &str,
    ) -> Result<AgentInfo, String> {
        let _g = self.lock.lock();
        find_task(root, id)?;
        let name = session_name(root, id);
        if self.alive(&name) {
            return Err(format!("{id} already has a running agent"));
        }
        let session = uuid::Uuid::new_v4().to_string();
        let command = format!(
            "cd {} && {} --session-id {session} {}",
            shq(cwd),
            self.claude_cmd(root),
            shq(prompt)
        );
        self.spawn(&name, cwd, &command)?;
        let t = tasks::update(
            root,
            id,
            TaskPatch {
                agent: Some("running".into()),
                pane_id: Some(format!("{PANE_PREFIX}{name}")),
                session: Some(session.clone()),
                log: Some(log.into()),
                ..Default::default()
            },
        )?;
        self.emit(root, id, &t.agent);
        self.emit_terminal("agent.started", root, id);
        Ok(AgentInfo {
            id: id.into(),
            tmux: name,
            alive: true,
            agent: t.agent,
            session,
        })
    }

    /// Ctrl-C twice now, kill the session after `stop_grace` (in the background); the task
    /// becomes `idle` and leaves the run queue.
    pub fn stop(&self, root: &str, id: &str) -> Result<Task, String> {
        let r = self.stop_inner(root, id);
        if r.is_ok() {
            self.unhold(root, id);
        }
        r
    }

    fn stop_inner(&self, root: &str, id: &str) -> Result<Task, String> {
        let _g = self.lock.lock();
        let task = find_task(root, id)?;
        let name = session_of(root, &task);
        if self.alive(&name) {
            let target = format!("={name}:");
            let _ = self.tmux(&["send-keys", "-t", &target, "C-c"]);
            std::thread::sleep(Duration::from_millis(300));
            let _ = self.tmux(&["send-keys", "-t", &target, "C-c"]);
            let (socket, grace) = (self.tmux_socket.clone(), self.stop_grace);
            let killer = Runner::new(socket, String::new(), PathBuf::new(), self.bus.clone());
            std::thread::spawn(move || {
                let until = Instant::now() + grace;
                while Instant::now() < until && killer.alive(&name) {
                    std::thread::sleep(Duration::from_millis(250));
                }
                if killer.alive(&name) {
                    let _ = killer.tmux(&["kill-session", "-t", &format!("={name}")]);
                }
            });
        }
        let log = if task.agent == "queued" {
            "Removed from the agent queue (tcon-host)"
        } else {
            "Agent stopped by user (tcon-host)"
        };
        let t = tasks::update(
            root,
            id,
            TaskPatch {
                agent: Some("idle".into()),
                pane_id: Some(String::new()),
                log: Some(log.into()),
                ..Default::default()
            },
        )?;
        let board = tasks::load(root).board;
        if board.run_queue.iter().any(|x| x == id) {
            tasks::set_queue(
                root,
                board.run_queue.into_iter().filter(|x| x != id).collect(),
                None,
            )?;
        }
        self.emit(root, id, "idle");
        Ok(t)
    }

    /// Continue the task's own Claude session (`claude --resume <session>`) in a new tmux session.
    pub fn resume(
        &self,
        root: &str,
        id: &str,
        prompt: Option<String>,
    ) -> Result<AgentInfo, String> {
        self.held(root, id, || self.resume_inner(root, id, prompt))
    }

    fn resume_inner(
        &self,
        root: &str,
        id: &str,
        prompt: Option<String>,
    ) -> Result<AgentInfo, String> {
        let _g = self.lock.lock();
        let task = find_task(root, id)?;
        let name = session_name(root, id);
        if self.alive(&name) {
            return Err(format!(
                "{id} already has a running agent (tmux session {name})"
            ));
        }
        if !is_session_id(&task.session) {
            let _ = tasks::update(
                root,
                id,
                TaskPatch {
                    agent: Some("idle".into()),
                    pane_id: Some(String::new()),
                    log: Some("Resumed — no session to resume, start it again".into()),
                    ..Default::default()
                },
            );
            self.emit(root, id, "idle");
            return Err(format!(
                "{id} has no Claude session to resume; start it instead"
            ));
        }
        let cwd = if !task.worktree.is_empty() && Path::new(&task.worktree).is_dir() {
            task.worktree.clone()
        } else {
            root.to_string()
        };
        let prompt = prompt
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| build_resume_prompt(id, root.trim_end_matches('/')));
        let session = task.session.trim().to_string();
        let command = format!(
            "cd {} && {} --resume {} {}",
            shq(&cwd),
            self.claude_cmd(root),
            session,
            shq(&prompt)
        );
        self.spawn(&name, &cwd, &command)?;
        let t = tasks::update(
            root,
            id,
            TaskPatch {
                agent: Some("running".into()),
                pane_id: Some(format!("{PANE_PREFIX}{name}")),
                log: Some("Resumed — Claude session resumed (tcon-host)".into()),
                ..Default::default()
            },
        )?;
        self.emit(root, id, &t.agent);
        self.emit_terminal("agent.started", root, id);
        Ok(AgentInfo {
            id: id.into(),
            tmux: name,
            alive: true,
            agent: t.agent,
            session,
        })
    }

    /// Tasks that have a host agent or a live tmux session.
    pub fn status(&self, root: &str) -> Vec<AgentInfo> {
        let live = self.live_sessions();
        tasks::load(root)
            .tasks
            .into_iter()
            .filter_map(|t| {
                let name = session_name(root, &t.id);
                let alive = live.contains(&name);
                (alive || t.pane_id.starts_with(PANE_PREFIX)).then_some(AgentInfo {
                    id: t.id,
                    tmux: name,
                    alive,
                    agent: t.agent,
                    session: t.session,
                })
            })
            .collect()
    }

    /// The last `lines` lines of the agent's terminal, as plain text.
    pub fn tail(&self, root: &str, id: &str, lines: usize) -> Result<String, String> {
        let name = session_of(root, &find_task(root, id)?);
        if !self.alive(&name) {
            return Err(format!("{id} has no running tmux session"));
        }
        let start = format!("-{}", lines.clamp(1, MAX_TAIL));
        let text = self.tmux_ok(&[
            "capture-pane",
            "-p",
            "-J",
            "-t",
            &format!("={name}:"),
            "-S",
            &start,
        ])?;
        Ok(text.trim_end().to_string())
    }

    /// Type `text` and Enter into the agent's terminal.
    pub fn nudge(&self, root: &str, id: &str, text: &str) -> Result<(), String> {
        let name = session_of(root, &find_task(root, id)?);
        if !self.alive(&name) {
            return Err(format!("{id} has no running tmux session"));
        }
        let target = format!("={name}:");
        self.tmux_ok(&["send-keys", "-t", &target, "-l", text])?;
        self.tmux_ok(&["send-keys", "-t", &target, "Enter"])
            .map(|_| ())
    }

    /// Host agents whose tmux session is gone: planners become `idle`, agents with a Claude
    /// session `interrupted` (resumable), others `idle`. Returns the ids it changed.
    pub fn reap(&self, root: &str) -> Vec<String> {
        let _g = self.lock.lock();
        let live = self.live_sessions();
        let mut changed = vec![];
        for t in tasks::load(root).tasks {
            let Some(name) = t.pane_id.strip_prefix(PANE_PREFIX) else {
                continue;
            };
            if live.contains(name)
                || !matches!(t.agent.as_str(), "running" | "blocked" | "planning")
            {
                continue;
            }
            let (agent, log) = if t.agent == "planning" {
                (
                    "idle",
                    "Planner's tmux session ended before the plan was finished",
                )
            } else if !is_session_id(&t.session) {
                ("idle", "Agent's tmux session ended")
            } else {
                (
                    "interrupted",
                    "Interrupted — the agent's tmux session is gone; its session can be resumed",
                )
            };
            let patch = TaskPatch {
                agent: Some(agent.into()),
                pane_id: Some(String::new()),
                log: Some(log.into()),
                ..Default::default()
            };
            if tasks::update(root, &t.id, patch).is_ok() {
                self.emit(root, &t.id, agent);
                self.emit_terminal("agent.exited", root, &t.id);
                changed.push(t.id);
            }
        }
        for id in &changed {
            self.unhold(root, id);
        }
        changed
    }

    /// On startup: take over agent sessions that are still running (the host restarted while
    /// they worked), so their tasks point at them again.
    pub fn adopt(&self, root: &str) -> Vec<String> {
        let _g = self.lock.lock();
        let live = self.live_sessions();
        let mut changed = vec![];
        for t in tasks::load(root).tasks {
            let name = session_name(root, &t.id);
            if !live.contains(&name) {
                continue;
            }
            let pane = format!("{PANE_PREFIX}{name}");
            let revive = t.agent == "interrupted";
            if t.pane_id == pane && !revive {
                continue;
            }
            let patch = TaskPatch {
                pane_id: Some(pane),
                agent: revive.then(|| "running".into()),
                log: Some("tcon-host adopted the agent's running tmux session".into()),
                ..Default::default()
            };
            if let Ok(u) = tasks::update(root, &t.id, patch) {
                self.emit(root, &t.id, &u.agent);
                changed.push(t.id);
            }
        }
        changed
    }
}

impl AgentLauncher for Runner {
    fn live(&self, root: &str) -> HashSet<String> {
        let live = self.live_sessions();
        tasks::load(root)
            .tasks
            .into_iter()
            .filter(|t| {
                live.contains(&session_name(root, &t.id)) || live.contains(&session_of(root, t))
            })
            .map(|t| t.id)
            .collect()
    }

    fn start(&self, root: &str, id: &str) -> Result<(), String> {
        Runner::start(self, root, id, "work").map(|_| ())
    }

    fn start_stream(&self, root: &str, stream: &StreamRef) -> Result<(), String> {
        Runner::start_stream(self, root, stream).map(|_| ())
    }
}

/// The review agent's git and terminal work, on the tmux runner.
pub struct HostReview<'a>(pub &'a Runner);

impl tcon_core::agent::review::ReviewOps for HostReview<'_> {
    fn prepare(
        &self,
        root: &str,
        branches: &[String],
        stamp: &str,
    ) -> Result<tcon_core::agent_worktree::Integration, String> {
        tcon_core::agent_worktree::integrate_prepare(&self.0.home, root, branches, stamp)
    }
    fn start_custom(
        &self,
        root: &str,
        id: &str,
        cwd: &str,
        prompt: &str,
        log: &str,
    ) -> Result<(), String> {
        self.0.start_custom(root, id, cwd, prompt, log).map(|_| ())
    }
    fn resume(&self, root: &str, id: &str, prompt: &str) -> Result<(), String> {
        self.0
            .resume(root, id, Some(prompt.to_string()))
            .map(|_| ())
    }
    fn land(&self, root: &str, branch: &str, target: &str, title: &str) -> Result<String, String> {
        tcon_core::agent_worktree::integrate_land(root, branch, target, title)
    }
    fn remove_worktree(&self, root: &str, path: &str, branch: &str) -> Result<(), String> {
        tcon_core::agent_worktree::remove(root, path, branch, false, false, None).map(|_| ())
    }
    fn live(&self, root: &str) -> HashSet<String> {
        AgentLauncher::live(self.0, root)
    }
}

/// Publishes engine events on the host's event bus.
pub struct BusSink(pub Bus);

impl EventSink for BusSink {
    fn emit(&self, name: &'static str, data: serde_json::Value) {
        let _ = self.0.send(events::HostEvent { name, data });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_quoting() {
        assert_eq!(
            session_name("/work/my proj.x/", "T-12"),
            "tcon-my_proj_x-T-12"
        );
        assert_eq!(shq("it's"), r"'it'\''s'");
    }
}
