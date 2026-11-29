//! Agent helpers shared by the desktop app and the headless host.
//!
//! - [`prompt`]: the prompts a task agent / planner / resumed agent starts with.
//! - [`schedule`]: which queued tasks start now (run modes, dependencies, file conflicts, streams).
pub mod prompt;
pub mod schedule;
