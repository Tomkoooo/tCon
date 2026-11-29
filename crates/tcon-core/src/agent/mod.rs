//! Agent helpers shared by the desktop app and the headless host.
//!
//! - [`prompt`]: the prompts a task agent / planner / resumed agent starts with.
//! - [`budget`]: usage reserve and account rotation (pure).
//! - [`limit_machine`]: what happens to agents and the queue on a usage limit.
//! - [`restore`]: which interrupted agents resume after a restart.
//! - [`pump`]: starts what the scheduler allows, through a launcher (tmux on the host).
//! - [`schedule`]: which queued tasks start now (run modes, dependencies, file conflicts, streams).
pub mod budget;
pub mod limit_machine;
pub mod prompt;
pub mod pump;
pub mod restore;
pub mod schedule;
