//! The `tcon` socket on a headless host (see `tcon_core::tools::ipc`), so `tcon agent resume`
//! and the MCP tools work where no desktop app runs. File tools run as usual; agent and queue
//! tools run on the tmux runner; the rest needs the desktop app.
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use tcon_core::agent::schedule::insert_into_queue;
use tcon_core::agent::{plans, window};
use tcon_core::machine;
use tcon_core::tasks::{self, TaskPatch};
use tcon_core::tools::ipc::{self, Handler, Owner};
use tcon_core::tools::{self, Mode, ToolError};

use crate::AppState;

impl AppState {
    /// Serve the socket in `dir` whenever no desktop app does.
    pub fn serve_tools(self: &Arc<Self>, dir: &Path) {
        let st = Arc::downgrade(self);
        let handler: Handler = Arc::new(move |name, args| {
            let st = st
                .upgrade()
                .ok_or_else(|| ToolError::Failed("tcon-host is shutting down".into()))?;
            st.tool_call(name, &args)
        });
        match ipc::serve_as(dir, Owner::Host, handler) {
            Ok(server) => drop(self.socket.set(server)),
            Err(e) => eprintln!("tcon socket: {e}"),
        }
    }

    /// One `tcon` tool call.
    pub fn tool_call(&self, name: &str, args: &Value) -> Result<Value, ToolError> {
        let tool = tools::check_call(name, args)?;
        if tool.mode == Mode::File {
            return tools::execute_file(name, args, "socket");
        }
        let res = self.live_call(name, args);
        tools::audit("socket", name, args, res.as_ref().err());
        res
    }

    fn live_call(&self, name: &str, args: &Value) -> Result<Value, ToolError> {
        let root = self.root(&tools::root_of(args)?).map_err(|_| {
            ToolError::Invalid("the project is outside tcon-host's work folder".into())
        })?;
        let id = args["id"].as_str().unwrap_or("");
        let ids: Vec<String> = args["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let state = tasks::load(&root);
        let mut named = ids
            .iter()
            .map(String::as_str)
            .chain((!id.is_empty()).then_some(id));
        if let Some(x) = named.find(|x| !state.tasks.iter().any(|t| t.id == *x)) {
            return Err(ToolError::Invalid(format!("no such task: {x}")));
        }
        self.watchers.ensure(&root);
        let me = self.machine();
        if matches!(name, "agent_start" | "agent_resume" | "agent_stop")
            && let Some(t) = state.tasks.iter().find(|t| t.id == id)
        {
            if args["takeOver"].as_bool() == Some(true) {
                machine::take_over(&root, id, &me).map_err(ToolError::Failed)?;
            } else if let Some(why) = machine::refuse_elsewhere(t, &me)
                // Taking a card out of the shared queue is not touching another machine's agent.
                && !(name == "agent_stop" && t.agent == "queued")
            {
                return Err(ToolError::Invalid(why));
            }
        }
        match name {
            "agent_start" => {
                let target = machine::resolve(args["runner"].as_str().unwrap_or(""), &me);
                if target != me {
                    return Err(ToolError::Invalid(format!(
                        "this tcon can't start a terminal on {}: queue the task for it instead (queue_add with runner)",
                        machine::describe(&target)
                    )));
                }
                self.runner
                    .start(&root, id, "work")
                    .map_err(ToolError::Failed)?;
            }
            "agent_resume" => {
                let prompt = args["prompt"].as_str().map(str::to_string);
                self.runner
                    .resume(&root, id, prompt)
                    .map_err(ToolError::Failed)?;
            }
            "agent_stop" => {
                self.runner.stop(&root, id).map_err(ToolError::Failed)?;
                self.pump(&root, false);
            }
            "queue_add" => {
                let fresh: Vec<String> = ids
                    .into_iter()
                    .filter(|i| {
                        state.tasks.iter().any(|t| {
                            &t.id == i
                                && t.status != "done"
                                && !matches!(t.agent.as_str(), "running" | "blocked" | "planning")
                                // Plan streams can't be scheduled (as on the desktop).
                                && !(args["scheduled"].as_bool() == Some(true)
                                    && t.extra.iter().any(|(k, _)| k == "stream"))
                        })
                    })
                    .collect();
                let scheduled = args["scheduled"].as_bool() == Some(true);
                let asked = args["runner"].as_str().unwrap_or("").trim();
                let target = machine::resolve(asked, &me);
                // Without `runner`, a card queued for another machine stays theirs.
                let fresh: Vec<String> = fresh
                    .into_iter()
                    .filter(|i| {
                        !asked.is_empty()
                            || !state
                                .tasks
                                .iter()
                                .any(|t| &t.id == i && machine::active_elsewhere(t, &me))
                    })
                    .collect();
                for i in &fresh {
                    if let Some(t) = state.tasks.iter().find(|t| &t.id == i)
                        && t.agent != "queued"
                        && let Some(why) = machine::refuse_elsewhere(t, &me)
                    {
                        return Err(ToolError::Invalid(why));
                    }
                }
                for i in &fresh {
                    let patch = TaskPatch {
                        runner: Some(target.clone()),
                        agent: Some("queued".into()),
                        // As on the desktop: queueing without it takes a card off the schedule.
                        schedule: Some(if scheduled { window::WINDOW } else { "" }.into()),
                        log: Some("Queued for a Claude agent".into()),
                        ..Default::default()
                    };
                    tasks::update(&root, i, patch).map_err(ToolError::Failed)?;
                    plans::set_stream_runner(&root, i, &target);
                }
                let rest: Vec<String> = state
                    .board
                    .run_queue
                    .iter()
                    .filter(|q| !fresh.contains(q))
                    .cloned()
                    .collect();
                let position = args["position"]
                    .as_str()
                    .unwrap_or(&state.board.settings.pickup_position);
                let order = insert_into_queue(&rest, &fresh, position, |i| {
                    state
                        .tasks
                        .iter()
                        .find(|t| t.id == i)
                        .map_or_else(|| "none".into(), |t| t.priority.clone())
                });
                tasks::set_queue(&root, order, None).map_err(ToolError::Failed)?;
                self.pump(&root, false);
            }
            "queue_remove" => {
                for i in &ids {
                    let queued = state.board.run_queue.contains(i)
                        || state
                            .tasks
                            .iter()
                            .any(|t| &t.id == i && t.agent == "queued");
                    if !queued {
                        return Err(ToolError::Invalid(format!("not in the queue: {i}")));
                    }
                }
                for i in &ids {
                    self.runner.stop(&root, i).map_err(ToolError::Failed)?;
                }
            }
            "queue_reorder" => {
                let mut order = ids.clone();
                order.extend(
                    state
                        .board
                        .run_queue
                        .iter()
                        .filter(|q| !ids.contains(q))
                        .cloned(),
                );
                tasks::set_queue(&root, order, None).map_err(ToolError::Failed)?;
                self.pump(&root, false);
            }
            "queue_pause" | "queue_stop_after_current" | "queue_resume" => {
                let mut settings = state.board.settings.clone();
                settings.paused = name != "queue_resume";
                if settings.paused {
                    tcon_core::agent::goal::end_goal(&mut settings);
                }
                tasks::save_settings(&root, settings).map_err(ToolError::Failed)?;
                self.pump(&root, false);
            }
            _ => {
                return Err(ToolError::NeedsApp(format!(
                    "{name} needs the tCon desktop app; tcon-host runs agent and queue tools only"
                )));
            }
        }
        let now = tasks::load(&root);
        if name.starts_with("queue_") {
            return Ok(
                json!({ "queue": now.board.run_queue, "paused": now.board.settings.paused }),
            );
        }
        let t = now.tasks.iter().find(|t| t.id == id);
        Ok(t.map_or(Value::Null, |t| {
            json!({ "id": t.id, "title": t.title, "status": t.status, "agent": t.agent, "branch": t.branch, "runner": t.runner() })
        }))
    }
}
