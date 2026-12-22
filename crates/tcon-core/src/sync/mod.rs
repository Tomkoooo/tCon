//! Two-way sync of task boards between a local tCon and a host (`tcon-host`). See `docs/sync.md`.
//!
//! - [`paths`]: the allowlist every synced file must pass (never `.env`, credentials, Claude
//!   sessions, build output).
//! - [`merge`]: three-way merge of one task card; both texts survive a conflict.
//! - [`engine`]: the sync round (compare, merge, renumber ids, push), the host-side file
//!   store ([`engine::DirRemote`]) and the status the UI and the tools show.
//! - [`matching`]: pair a local and a host project by git remote, not by path.
//! - [`remote`]: the HTTP client for the host's `sync_*` commands.
//! - [`handoff`]: move queued or stopped cards to the host, their branches as a git bundle.
pub mod engine;
pub mod handoff;
pub mod matching;
pub mod merge;
pub mod paths;
pub mod remote;

pub use paths::is_syncable_path;
