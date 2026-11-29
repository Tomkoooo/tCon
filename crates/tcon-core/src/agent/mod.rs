//! Agent helpers shared by the desktop app and the headless host.
//!
//! - [`prompt`]: the prompts a task agent / planner / resumed agent starts with.
//! - [`pump`]: starts what the scheduler allows, through a launcher (tmux on the host).
//! - [`schedule`]: which queued tasks start now (run modes, dependencies, file conflicts, streams).
pub mod prompt;
pub mod pump;
pub mod schedule;
