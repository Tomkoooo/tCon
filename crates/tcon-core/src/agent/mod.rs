//! Agent helpers shared by the desktop app and the headless host.
//!
//! - [`prompt`]: the prompts a task agent / planner / resumed agent starts with.
//! - [`accounts`]: the host's Claude accounts (`agents.accounts`).
//! - [`budget`]: usage reserve and account rotation (pure).
//! - [`goal`]: a queue run with end criteria ("Done when…") and what the ship agent may do.
//! - [`limit_machine`]: what happens to agents and the queue on a usage limit.
//! - [`reconcile`]: marks agents no process runs any more `interrupted`.
//! - [`restore`]: which interrupted agents resume after a restart.
//! - [`model`]: the Claude model setting for host agents.
//! - [`review`]: the review agent (integrate, verify, land).
//! - [`ship`]: review runs, the round limit and the ship agent.
//! - [`plans`]: the streams of approved plans.
//! - [`pump`]: starts what the scheduler allows, through a launcher (tmux on the host).
//! - [`memory`]: the memory guard that keeps small hosts from starting agents into swap.
//! - [`usage`]: holds the queue while the usage reserve is exceeded.
//! - [`schedule`]: which queued tasks start now (run modes, dependencies, file conflicts, streams).
//! - [`window`]: scheduled cards, the board's time window and what happens when it closes.
pub mod accounts;
pub mod budget;
pub mod goal;
pub mod limit_machine;
pub mod memory;
pub mod model;
pub mod plans;
pub mod prompt;
pub mod pump;
pub mod reconcile;
pub mod restore;
pub mod review;
pub mod review_stage;
pub mod schedule;
pub mod ship;
pub mod usage;
pub mod window;
