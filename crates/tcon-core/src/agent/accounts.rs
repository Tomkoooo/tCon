//! Claude accounts of the host. The desktop keeps its accounts in its own store; the host reads
//! `agents.accounts` from `~/.tcon/settings.json`: a list of Claude config directories
//! (`CLAUDE_CONFIG_DIR`, `~` allowed) it may switch between when an agent hits a usage limit.
//! The default account (Claude's own `~/.claude`) is always first and has the id `""`.
//! Which account to move to is decided by [`budget::next_account`](super::budget::next_account).
use std::path::Path;

/// Account ids in rotation order: `""` (default), then each configured config dir, expanded.
pub fn host_accounts(home: &Path) -> Vec<String> {
    let mut out = vec![String::new()];
    let list = std::fs::read_to_string(home.join(".tcon").join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("agents.accounts").cloned());
    for d in list
        .as_ref()
        .and_then(|l| l.as_array())
        .into_iter()
        .flatten()
    {
        let Some(d) = d.as_str().map(str::trim).filter(|d| !d.is_empty()) else {
            continue;
        };
        let d = match d.strip_prefix("~/") {
            Some(rest) => home.join(rest).to_string_lossy().into_owned(),
            None => d.to_string(),
        };
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// `CLAUDE_CONFIG_DIR` of an account id (`None` for the default account).
pub fn config_dir(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_account_comes_first_and_dirs_are_expanded() {
        let h = std::env::temp_dir().join(format!("tcon-acc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(h.join(".tcon")).unwrap();
        std::fs::write(
            h.join(".tcon/settings.json"),
            r#"{"agents.accounts":["~/.claude-b","/x/c","", "/x/c"]}"#,
        )
        .unwrap();
        let a = host_accounts(&h);
        assert_eq!(a[0], "");
        assert_eq!(a[1], h.join(".claude-b").to_string_lossy());
        assert_eq!(a.len(), 3);
        assert_eq!(config_dir(""), None);
        assert_eq!(
            host_accounts(Path::new("/nonexistent")),
            vec![String::new()]
        );
        let _ = std::fs::remove_dir_all(&h);
    }
}
