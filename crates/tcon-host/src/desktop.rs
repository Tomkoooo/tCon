//! Host mode inside the desktop app: the same server, with the desktop supplying projects,
//! agents and terminals instead of a work folder and tmux.
//!
//! The desktop runs agents in its own terminal panes (tcon-core's PTY manager) with its own run
//! queue, so the host must never start tmux agents there: every agent action goes to
//! [`Desktop::agent`], and the board's file watcher reports what happened.
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use tcon_core::pty::PtyManager;

use crate::devices::Scope;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// An agent action handed to the desktop.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AgentAction {
    Start { mode: String },
    Stop,
    Resume { prompt: Option<String> },
    Pump { one_shot: bool },
}

pub trait Desktop: Send + Sync + 'static {
    /// Folders of the projects open in the desktop (any form; the host canonicalizes them).
    fn projects(&self) -> Vec<String>;
    /// Start, stop or resume an agent, or run the queue, with the desktop's own runner.
    fn agent(&self, root: &str, id: &str, action: AgentAction) -> Result<(), String>;
    /// The desktop's terminals (agents and shells).
    fn pty(&self) -> &PtyManager;
    /// Extra read commands the desktop offers (`fs_*`, `git_*`, …) and the scope each needs.
    /// `None`: not a command.
    fn extra_scope(&self, cmd: &str) -> Option<Scope>;
    /// Run an extra command. Paths in `path` / `root` are checked to be inside a project first.
    fn call(&self, cmd: &str, args: Value) -> BoxFuture<Result<Value, String>>;
}

pub type DesktopRef = Arc<dyn Desktop>;

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape src/remote/bridge.ts (`RemoteAgentAction`) reads.
    #[test]
    fn agent_actions_serialize_for_the_desktop_bridge() {
        let j = |a: AgentAction| serde_json::to_value(a).unwrap();
        assert_eq!(
            j(AgentAction::Start {
                mode: "plan".into()
            }),
            serde_json::json!({"action": "start", "mode": "plan"})
        );
        assert_eq!(j(AgentAction::Stop), serde_json::json!({"action": "stop"}));
        assert_eq!(
            j(AgentAction::Pump { one_shot: true }),
            serde_json::json!({"action": "pump", "oneShot": true})
        );
        assert_eq!(
            j(AgentAction::Resume { prompt: None }),
            serde_json::json!({"action": "resume", "prompt": null})
        );
    }
}
