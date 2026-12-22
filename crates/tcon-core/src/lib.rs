//! tCon's Tauri-free core: the code a headless host (container, phone bridge) needs, without
//! WebKit. The desktop app (`src-tauri`) wraps these functions in `#[tauri::command]`s.
//!
//! - [`tasks`]: the per-project task board in `.tcon/`.
//! - [`machine`]: this computer's identity, and which machine runs a card.
//! - [`agent`]: the prompts task agents start with.
//! - [`tools`]: the tool registry behind the `tcon` CLI, the MCP server and the app socket.
//! - [`sessions`]: Claude Code session ids per pane, and copying transcripts between accounts.
//! - [`jobs`]: the machine-wide slots that run heavy jobs (builds, tests) one at a time.
//! - [`agent_worktree`]: git worktrees for task agents.
//! - [`repo`], [`checkout`]: projects by git remote, and clone-on-demand checkouts a server deletes after use.
//! - [`sync`]: two-way board sync between a local tCon and a host.
//! - [`osc`], [`limits`]: parsing terminal output (program status, usage-limit messages).
//! - [`platform`]: the Unix/Windows differences (shell, startup scripts, links, the session hook).
//! - [`pty`]: the PTY session manager (ring buffers; events go to a `PtySink`, not Tauri).
//! - [`process`], [`env`], [`fsutil`], [`ansi`]: helpers the above share with the app.
pub mod agent;
pub mod agent_worktree;
pub mod ansi;
pub mod checkout;
pub mod env;
pub mod freshen;
pub mod fsutil;
pub mod graphify;
pub mod jobs;
pub mod jsonc;
pub mod limits;
pub mod machine;
pub mod notify_settings;
pub mod osc;
pub mod platform;
pub mod process;
pub mod pty;
pub mod repo;
pub mod sessions;
pub mod sync;
pub mod tasks;
pub mod tools;
pub mod workspace;
