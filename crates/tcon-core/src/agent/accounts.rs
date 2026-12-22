//! Claude accounts of the host. The desktop keeps its accounts in its own store; the host reads
//! `agents.accounts` from `~/.tcon/settings.json`: a list of Claude config directories
//! (`CLAUDE_CONFIG_DIR`, `~` allowed) it may switch between when an agent hits a usage limit.
//! The default account (Claude's own `~/.claude`) is always first and has the id `""`.
//! Which account to move to is decided by [`budget::next_account`](super::budget::next_account).
//!
//! A project's board can also be **pinned** to one account: all its agents run on it, whatever
//! the active account is. Pins are per machine (`~/.tcon/queue-accounts.json`, not `board.json`,
//! which syncs between computers whose config dirs differ). The desktop app publishes its own
//! account list to `~/.tcon/desktop-accounts.json`, so the CLI can name those accounts too.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// How a pin on Claude's default account is written.
pub const DEFAULT_NAME: &str = "default";

fn pins_file(home: &Path) -> PathBuf {
    home.join(".tcon").join("queue-accounts.json")
}

fn desktop_file(home: &Path) -> PathBuf {
    home.join(".tcon").join("desktop-accounts.json")
}

fn expand(home: &Path, d: &str) -> String {
    let d = d.trim();
    let d = match d.strip_prefix("~/") {
        Some(rest) => home.join(rest).to_string_lossy().into_owned(),
        None => d.to_string(),
    };
    match d.trim_end_matches(['/', '\\']) {
        "" => d,
        t => t.to_string(),
    }
}

fn project_key(root: &str) -> String {
    std::fs::canonicalize(root)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| root.trim_end_matches('/').to_string())
}

fn read_pins(home: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(pins_file(home))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_json(path: &Path, v: &impl serde::Serialize) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().ok_or("no parent folder")?).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    crate::fsutil::write_text_sync(&path.to_string_lossy(), &(text + "\n"))
}

/// The account the project's board is pinned to (an account id: `""` = default), if any.
pub fn pin(home: &Path, root: &str) -> Option<String> {
    let v = read_pins(home).remove(&project_key(root))?;
    Some(if v == DEFAULT_NAME {
        String::new()
    } else {
        expand(home, &v)
    })
}

/// Pin the board to an account id (`""` = default), or remove the pin with `None`.
pub fn set_pin(home: &Path, root: &str, id: Option<&str>) -> Result<(), String> {
    let mut pins = read_pins(home);
    match id {
        Some("") => pins.insert(project_key(root), DEFAULT_NAME.into()),
        Some(id) => pins.insert(project_key(root), id.to_string()),
        None => pins.remove(&project_key(root)),
    };
    write_json(&pins_file(home), &pins)
}

/// The desktop app's extra accounts (config dirs), for the CLI and the host on the same machine.
pub fn publish_desktop_accounts(home: &Path, dirs: &[String]) -> Result<(), String> {
    write_json(&desktop_file(home), &dirs)
}

/// Every account id this machine knows: the default, `agents.accounts`, the desktop app's.
pub fn known_accounts(home: &Path) -> Vec<String> {
    let mut out = host_accounts(home);
    let desktop: Vec<String> = std::fs::read_to_string(desktop_file(home))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    for d in desktop.iter().map(|d| expand(home, d)) {
        if !d.is_empty() && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

fn folder(id: &str) -> &str {
    id.rsplit(['/', '\\']).next().unwrap_or(id)
}

/// An account named by a person or agent: `default`, a config dir (`~` allowed) or its folder name.
pub fn resolve_account(home: &Path, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name == DEFAULT_NAME {
        return Ok(String::new());
    }
    let known = known_accounts(home);
    let full = expand(home, name);
    if !full.is_empty() && known.contains(&full) {
        return Ok(full);
    }
    let by_folder: Vec<&String> = known
        .iter()
        .filter(|id| !id.is_empty() && folder(id) == name)
        .collect();
    match by_folder.as_slice() {
        [one] => Ok((*one).clone()),
        [] => {
            let names: Vec<&str> = known
                .iter()
                .map(|id| if id.is_empty() { DEFAULT_NAME } else { id })
                .collect();
            Err(format!(
                "unknown Claude account `{name}`; this machine has: {}",
                names.join(", ")
            ))
        }
        _ => Err(format!(
            "`{name}` matches several accounts; give the config dir"
        )),
    }
}

/// A pinned account that can't be used here (removed, or its config dir is gone).
pub fn is_missing(home: &Path, id: &str) -> bool {
    !id.is_empty() && (!known_accounts(home).iter().any(|a| a == id) || !Path::new(id).is_dir())
}

/// What `queue_account_get` answers.
pub fn describe(home: &Path, root: &str) -> Value {
    let name = |id: &str| match id {
        "" => DEFAULT_NAME.to_string(),
        d => d.to_string(),
    };
    let pinned = pin(home, root);
    json!({
        "account": pinned.as_deref().map(name),
        "missing": pinned.as_deref().is_some_and(|id| is_missing(home, id)),
        "accounts": known_accounts(home).iter().map(|id| name(id)).collect::<Vec<_>>(),
    })
}

/// Pin from a name (see [`resolve_account`]); an empty name removes the pin.
pub fn pin_by_name(home: &Path, root: &str, name: &str) -> Result<Value, String> {
    let id = match name.trim() {
        "" => None,
        n => Some(resolve_account(home, n)?),
    };
    set_pin(home, root, id.as_deref())?;
    Ok(describe(home, root))
}

/// The config dir of an account id. Unlike [`config_dir`] the default account is spelled out.
pub fn account_dir(home: &Path, id: &str) -> PathBuf {
    if id.is_empty() {
        home.join(".claude")
    } else {
        PathBuf::from(id)
    }
}

/// The config dir among `dirs` that holds the newest transcript of `session`; `prefer` wins ties.
fn newest_session(dirs: &[PathBuf], prefer: &Path, session: &str) -> Option<PathBuf> {
    let modified = |d: &Path| {
        crate::sessions::find_transcript(d, session)
            .and_then(|f| f.metadata().and_then(|m| m.modified()).ok())
    };
    let mut best = modified(prefer).map(|t| (t, prefer.to_path_buf()));
    for d in dirs {
        if let Some(t) = modified(d)
            && best.as_ref().is_none_or(|b| t > b.0)
        {
            best = Some((t, d.clone()));
        }
    }
    best.map(|b| b.1)
}

/// Which of the known accounts a session ran on last.
pub fn session_account(home: &Path, session: &str) -> Option<String> {
    let ids = known_accounts(home);
    let dirs: Vec<PathBuf> = ids.iter().map(|id| account_dir(home, id)).collect();
    let none = Path::new("");
    let found = newest_session(&dirs, none, session)?;
    ids.into_iter().find(|id| account_dir(home, id) == found)
}

/// Before `claude --resume` on the account in `to`: copy the session there from whichever
/// account has a newer transcript of it (the board's account may have changed since).
pub fn bring_session(home: &Path, to: &Path, cwd: &str, session: &str) -> Result<(), String> {
    if !crate::sessions::valid_session_id(session) {
        return Ok(());
    }
    let dirs: Vec<PathBuf> = known_accounts(home)
        .iter()
        .map(|id| account_dir(home, id))
        .collect();
    match newest_session(&dirs, to, session) {
        Some(from) if from != to => {
            crate::sessions::copy_session(&from, to, cwd, session).map(|_| ())
        }
        _ => Ok(()),
    }
}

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
        let d = expand(home, d);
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

    #[test]
    fn pins_are_stored_per_project_and_names_resolve() {
        let h = std::env::temp_dir().join(format!("tcon-pin-{}", uuid::Uuid::new_v4()));
        let second = h.join(".claude-accounts/abc123");
        std::fs::create_dir_all(&second).unwrap();
        let root = h.join("proj");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.to_string_lossy().into_owned();
        let second = second.to_string_lossy().into_owned();
        publish_desktop_accounts(&h, std::slice::from_ref(&second)).unwrap();

        assert_eq!(pin(&h, &root), None);
        for name in ["abc123", "~/.claude-accounts/abc123", &format!("{second}/")] {
            assert_eq!(resolve_account(&h, name).unwrap(), second, "{name}");
        }
        assert!(resolve_account(&h, "nope").unwrap_err().contains("abc123"));

        pin_by_name(&h, &format!("{root}/"), "abc123").unwrap();
        assert_eq!(pin(&h, &root).as_deref(), Some(second.as_str()));
        assert_eq!(describe(&h, &root)["missing"], false);
        pin_by_name(&h, &root, "default").unwrap();
        assert_eq!(pin(&h, &root).as_deref(), Some(""));
        assert_eq!(describe(&h, &root)["account"], "default");
        pin_by_name(&h, &root, "").unwrap();
        assert_eq!(pin(&h, &root), None);

        set_pin(&h, &root, Some(&second)).unwrap();
        std::fs::remove_dir_all(&second).unwrap();
        assert!(is_missing(&h, &second));
        assert_eq!(describe(&h, &root)["missing"], true);
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn a_session_is_brought_from_the_account_that_has_it() {
        let h = std::env::temp_dir().join(format!("tcon-bring-{}", uuid::Uuid::new_v4()));
        let second = h.join("acc-b");
        std::fs::create_dir_all(&second).unwrap();
        publish_desktop_accounts(&h, &[second.to_string_lossy().into_owned()]).unwrap();
        let sid = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let dir = h.join(".claude/projects/-work-p");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{sid}.jsonl")), "{}\n").unwrap();
        assert_eq!(session_account(&h, sid).as_deref(), Some(""));
        bring_session(&h, &second, "/work/p", sid).unwrap();
        assert!(
            second
                .join("projects/-work-p")
                .join(format!("{sid}.jsonl"))
                .is_file()
        );
        let _ = std::fs::remove_dir_all(&h);
    }
}
