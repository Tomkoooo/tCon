//! The allowlist every file that enters a sync must pass. Anything that isn't clearly board data
//! is refused, on the sending side and again on the receiving side.

/// Largest file a sync will carry (task files are a few KB; this stops abuse).
pub const MAX_FILE_BYTES: usize = 1024 * 1024;

/// Paths (relative to a project or a home directory, `/`-separated or not) that must never
/// enter any sync.
pub fn is_syncable_path(rel: &str) -> bool {
    let norm = rel.replace('\\', "/");
    if norm.starts_with('/') || norm.contains("..") {
        return false;
    }
    let lower = norm.to_lowercase();
    let comps: Vec<&str> = lower
        .split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .collect();
    const DENY_COMPONENT: &[&str] = &[
        ".claude",
        ".claude.json",
        ".ssh",
        ".gnupg",
        ".aws",
        ".config",
        "keychains",
        "library",
        "sessions",
        "projects",
        "pty",
        "terminals",
        ".env",
        ".git",
        "node_modules",
        "target",
        "dist",
    ];
    if comps.iter().any(|c| {
        DENY_COMPONENT.contains(c) || c.starts_with(".env") || c.contains("claude_config_dir")
    }) {
        return false;
    }
    let name = comps.last().copied().unwrap_or("");
    if name.contains("credential")
        || name.contains("secret")
        || name.contains("token")
        || name.ends_with(".key")
        || name.ends_with(".pem")
    {
        return false;
    }
    // Positive list: the board and its notes, plus the two config files.
    matches!(comps.as_slice(), [".tcon", "tasks" | "plans" | "reviews", f] if f.ends_with(".md"))
        || matches!(comps.as_slice(), [".tcon", "board.json"])
        || matches!(comps.as_slice(), ["settings.json"] | ["keybindings.json"])
}

/// `.tcon/tasks/T-12.md` → `Some(12)`.
pub fn task_number(rel: &str) -> Option<u64> {
    let f = rel.strip_prefix(".tcon/tasks/")?.strip_suffix(".md")?;
    f.strip_prefix("T-")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_accepts_only_sync_data() {
        for ok in [
            ".tcon/tasks/T-1.md",
            ".tcon/board.json",
            ".tcon/plans/2026-12-01-x.md",
            ".tcon/reviews/T-74.md",
            "settings.json",
            "keybindings.json",
        ] {
            assert!(is_syncable_path(ok), "{ok}");
        }
        for bad in [
            ".claude/settings.json",
            ".claude.json",
            ".claude/projects/x/abc.jsonl",
            "../x",
            "/etc/passwd",
            ".ssh/id_ed25519",
            ".env",
            ".env.local",
            "Library/Keychains/login.keychain-db",
            ".tcon/tasks/../../.ssh/id_rsa",
            ".tcon/tasks/secrets.md",
            ".tcon/tasks/T-1.json",
            ".tcon/plans/token.md",
            ".tcon/plans/sub/x.md",
            "src/main.rs",
            ".tcon/sessions/s.json",
            ".tcon/sync-state.json",
            ".git/config",
            "CLAUDE_CONFIG_DIR/.credentials.json",
            ".tcon\\tasks\\..\\..\\.claude\\x.md",
            ".tcon/tasks/T-1.md.key",
            "node_modules/x/.tcon/tasks/T-1.md",
        ] {
            assert!(!is_syncable_path(bad), "{bad}");
        }
    }

    #[test]
    fn task_numbers() {
        assert_eq!(task_number(".tcon/tasks/T-12.md"), Some(12));
        assert_eq!(task_number(".tcon/tasks/x.md"), None);
        assert_eq!(task_number(".tcon/plans/T-12.md"), None);
    }
}
