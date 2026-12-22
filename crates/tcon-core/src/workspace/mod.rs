//! Workspace sync: a board root that is **not** a git repository (notes, reports, sources and a
//! few repositories inside) has nothing that carries its files to a host, so tCon copies them,
//! one direction at a time and without ever overwriting. See `docs/sync.md`.
//!
//! - [`scan`]: which files travel (ignore rules, deny list) and which folders are repositories.
//! - [`store`]: a folder as one side ([`store::Side`]); `tcon-host` serves it.
//! - [`sync`]: what differs, conflict copies, the chunked transfer.
//! - [`remote`]: the host over HTTP and the `status` / `push` / `pull` actions.
pub mod remote;
pub mod scan;
pub mod store;
pub mod sync;

/// A workspace is a folder that isn't itself a git repository.
pub fn is_workspace(root: &std::path::Path) -> bool {
    !root.join(".git").exists()
}

#[cfg(test)]
mod tests;
