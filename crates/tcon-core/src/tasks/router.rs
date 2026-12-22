//! Model routing to save tokens: the `tcon-router` skill and its subagents (Haiku for search and
//! mechanical edits, Opus for heavy work), installed into every Claude config dir while the
//! `claude.modelRouter` setting is on (default). Only files carrying [`MARKER`] are ever
//! overwritten or removed, so a user's own `Explore.md` stays theirs.
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::*;

pub const ROUTER_SETTING: &str = "claude.modelRouter";
const MARKER: &str = "<!-- tcon-router: ";
/// The line that starts a hand-added block in `CLAUDE.md` which already imports the rules.
const MANUAL_BLOCK: &str = "<!-- tcon-router:begin";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const RULES: &str = include_str!("../../../../src-tauri/resources/tcon-router/rules.md");

macro_rules! file {
    ($p:literal) => {
        (
            $p,
            include_str!(concat!("../../../../src-tauri/resources/tcon-router/", $p)),
        )
    };
}
/// Paths inside a config dir are `agents/<name>` and `skills/tcon-router/<name>`.
const FILES: &[(&str, &str)] = &[
    file!("agents/tcon-scout.md"),
    file!("agents/tcon-clerk.md"),
    file!("agents/tcon-heavy.md"),
    file!("agents/Explore.md"),
    file!("SKILL.md"),
    file!("rules.md"),
];

/// A set of files tCon keeps in every Claude config dir; [`super::roster`] is the other one.
pub(crate) struct Bundle {
    pub marker: &'static str,
    /// `agents/<name>` goes to the config dir's agents, anything else to the `tcon-router` skill.
    pub files: &'static [(&'static str, &'static str)],
}

const ROUTER: Bundle = Bundle {
    marker: MARKER,
    files: FILES,
};

fn target(config: &Path, name: &str) -> PathBuf {
    if name.starts_with("agents/") {
        config.join(name)
    } else {
        config.join("skills/tcon-router").join(name)
    }
}

pub(crate) fn render(body: &str) -> String {
    body.replace("{{version}}", VERSION)
}

/// Version in a managed file's marker line; `None` = not ours (the user's own file).
pub(crate) fn marked_version<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let rest = text.lines().find_map(|l| l.strip_prefix(marker))?;
    rest.split_whitespace().next()
}

/// `claude.modelRouter` from `~/.tcon/settings.json`; on unless set to `false`.
pub fn router_enabled(home: &Path) -> bool {
    flag(home, ROUTER_SETTING).unwrap_or(true)
}

/// A boolean from `~/.tcon/settings.json`; `None` when it isn't set.
pub(crate) fn flag(home: &Path, key: &str) -> Option<bool> {
    fs::read_to_string(home.join(".tcon/settings.json"))
        .ok()
        .and_then(|t| {
            let t = crate::jsonc::strip_jsonc(t.trim_start_matches('\u{feff}'));
            serde_json::from_str::<serde_json::Value>(&t).ok()
        })
        .and_then(|v| v.get(key).and_then(|x| x.as_bool()))
}

/// What the SessionStart hook adds to a session's context: the routing rules, when the setting is
/// on and the session's `CLAUDE.md` doesn't import them already.
pub fn router_context(home: &Path, config_dir: Option<&Path>) -> Option<String> {
    if !router_enabled(home) {
        return None;
    }
    let config = config_dir.map_or_else(|| home.join(".claude"), Path::to_path_buf);
    let imported =
        fs::read_to_string(config.join("CLAUDE.md")).is_ok_and(|t| t.contains(MANUAL_BLOCK));
    (!imported).then(|| render(RULES))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RouterStatus {
    pub config_dir: String,
    /// `current` | `outdated` | `missing` | `off` (setting off and nothing installed)
    pub state: String,
    /// Files of the user's own with the same name, left untouched.
    pub kept: Vec<String>,
    /// Written or removed by this call.
    pub updated: bool,
    pub error: Option<String>,
}

/// Status of model routing in every config dir; with `write`, install / update it (or remove it
/// when the setting is off). Extra accounts without an `agents` folder get a link to
/// `~/.claude/agents`, so they share the default account's copy.
pub fn sync_router(home: &Path, config_dirs: &[String], write: bool) -> Vec<RouterStatus> {
    sync_bundle(&ROUTER, router_enabled(home), home, config_dirs, write)
}

pub(crate) fn sync_bundle(
    bundle: &Bundle,
    enabled: bool,
    home: &Path,
    config_dirs: &[String],
    write: bool,
) -> Vec<RouterStatus> {
    let base = home.join(".claude");
    let mut dirs: Vec<PathBuf> = vec![base.clone()];
    for d in config_dirs {
        let d = d.trim_end_matches('/');
        if !d.is_empty() && !dirs.iter().any(|x| x == Path::new(d)) {
            dirs.push(PathBuf::from(d));
        }
    }
    dirs.into_iter()
        .map(|dir| {
            let mut error = None;
            let agents = dir.join("agents");
            if write && enabled && dir != base && dir.is_dir() {
                let shared = base.join("agents");
                if fs::symlink_metadata(&agents).is_err() {
                    let linked = fs::create_dir_all(&shared)
                        .and_then(|_| crate::platform::link_dir(&shared, &agents));
                    error = linked.err().map(|e| e.to_string());
                }
            }
            sync_one(bundle, &dir, enabled, write, error)
        })
        .collect()
}

fn sync_one(
    bundle: &Bundle,
    dir: &Path,
    enabled: bool,
    write: bool,
    mut error: Option<String>,
) -> RouterStatus {
    let (mut kept, mut missing, mut outdated, mut ours) = (Vec::new(), 0, 0, 0);
    let mut updated = false;
    for (name, body) in bundle.files {
        let path = target(dir, name);
        let want = render(body);
        let current = match fs::read_to_string(&path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Unreadable or not text: not ours to replace.
            Err(_) => {
                kept.push(name.to_string());
                continue;
            }
        };
        let version = current.as_deref().map(|t| marked_version(t, bundle.marker));
        if version == Some(None) {
            kept.push(name.to_string());
            continue;
        }
        if !enabled {
            if current.is_some() {
                ours += 1;
                if write {
                    match fs::remove_file(&path) {
                        Ok(()) => (updated, ours) = (true, ours - 1),
                        Err(e) => error = Some(e.to_string()),
                    }
                }
            }
            continue;
        }
        let newer = version
            .flatten()
            .is_some_and(|v| compare_versions(v, VERSION) == Ordering::Greater);
        if newer || current.as_deref() == Some(want.as_str()) {
            continue;
        }
        if write {
            let res = fs::create_dir_all(path.parent().unwrap_or(dir))
                .map_err(|e| e.to_string())
                .and_then(|_| write_atomic(&path, &want));
            match res {
                Ok(()) => updated = true,
                Err(e) => error = Some(e),
            }
        }
        if !write || error.is_some() {
            if current.is_some() {
                outdated += 1;
            } else {
                missing += 1;
            }
        }
    }
    if !enabled && write {
        let _ = fs::remove_dir(dir.join("skills/tcon-router")); // only when empty
    }
    let state = match (enabled, ours, missing, outdated) {
        (false, 0, ..) => "off",
        (false, ..) => "outdated",
        (true, _, 0, 0) => "current",
        (true, _, _, 0) => "missing",
        _ => "outdated",
    };
    RouterStatus {
        config_dir: dir.to_string_lossy().into(),
        state: state.into(),
        kept,
        updated,
        error,
    }
}

/// SemVer precedence (`1.2.3-alpha.10` > `1.2.3-alpha.9`, a release > its prereleases).
/// Build metadata is ignored; unparsable parts compare as text.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    fn split(v: &str) -> (Vec<u64>, Option<&str>) {
        let v = v.trim().trim_start_matches('v');
        let v = v.split('+').next().unwrap_or(v);
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (v, None),
        };
        (
            core.split('.').map(|n| n.parse().unwrap_or(0)).collect(),
            pre,
        )
    }
    let (ca, pa) = split(a);
    let (cb, pb) = split(b);
    for i in 0..ca.len().max(cb.len()) {
        let o = ca.get(i).unwrap_or(&0).cmp(cb.get(i).unwrap_or(&0));
        if o != Ordering::Equal {
            return o;
        }
    }
    match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let (xs, ys): (Vec<&str>, Vec<&str>) = (x.split('.').collect(), y.split('.').collect());
            for (p, q) in xs.iter().zip(ys.iter()) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            xs.len().cmp(&ys.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tcon-router-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(d.join(".claude")).unwrap();
        fs::create_dir_all(d.join(".tcon")).unwrap();
        d
    }
    fn set(home: &Path, on: bool) {
        let json = format!("{{\"{ROUTER_SETTING}\": {on}}}");
        fs::write(home.join(".tcon/settings.json"), json).unwrap();
    }

    #[test]
    fn resources_are_marked_and_agents_name_a_model() {
        for (name, body) in FILES {
            assert_eq!(
                marked_version(&render(body), MARKER),
                Some(VERSION),
                "{name}"
            );
            if let Some(agent) = name.strip_prefix("agents/") {
                let agent = agent.trim_end_matches(".md");
                assert!(body.starts_with(&format!("---\nname: {agent}\n")), "{name}");
                assert!(body.contains("\ndescription: '"), "{name}");
                assert!(body.contains("\nmodel: "), "{name}");
                if agent == "tcon-heavy" {
                    // The alias follows new releases; without `effort:` it gets the model's default.
                    assert!(body.contains("\nmodel: opus\n"), "{name}");
                    assert!(body.contains("\neffort: "), "{name}");
                }
            }
        }
        assert!(
            RULES.len() < 2500,
            "the rules are in every session's context"
        );
    }

    #[test]
    fn installs_updates_and_keeps_user_files() {
        let h = home("install");
        let base = h.join(".claude");
        let mine = base.join("agents/Explore.md");
        fs::create_dir_all(mine.parent().unwrap()).unwrap();
        fs::write(&mine, "my own").unwrap();
        assert_eq!(sync_router(&h, &[], false)[0].state, "missing");
        assert!(
            !base.join("skills").exists(),
            "a status read writes nothing"
        );

        let st = sync_router(&h, &[], true);
        assert_eq!((st[0].state.as_str(), st[0].updated), ("current", true));
        assert_eq!(st[0].kept, ["agents/Explore.md"]);
        assert_eq!(fs::read_to_string(&mine).unwrap(), "my own");
        assert!(!sync_router(&h, &[], true)[0].updated);

        let scout = base.join("agents/tcon-scout.md");
        fs::write(&scout, format!("{MARKER}0.0.1 -->\nold")).unwrap();
        assert_eq!(sync_router(&h, &[], false)[0].state, "outdated");
        assert!(sync_router(&h, &[], true)[0].updated);
        assert!(fs::read_to_string(&scout).unwrap().contains("model: haiku"));

        let newer = format!("{MARKER}99.0.0 -->\nnewer");
        fs::write(&scout, &newer).unwrap();
        assert!(!sync_router(&h, &[], true)[0].updated);
        assert_eq!(fs::read_to_string(&scout).unwrap(), newer);
        let _ = fs::remove_dir_all(h);
    }

    #[test]
    fn turning_it_off_removes_only_our_files() {
        let h = home("off");
        let base = h.join(".claude");
        sync_router(&h, &[], true);
        fs::write(base.join("agents/Explore.md"), "my own").unwrap();
        assert!(router_context(&h, None).is_some());
        set(&h, false);
        assert_eq!(router_context(&h, None), None);
        let st = sync_router(&h, &[], true);
        assert_eq!((st[0].state.as_str(), st[0].updated), ("off", true));
        assert!(base.join("agents/Explore.md").exists());
        assert!(!base.join("agents/tcon-scout.md").exists());
        assert!(!base.join("skills/tcon-router").exists());
        let _ = fs::remove_dir_all(h);
    }

    #[test]
    fn the_setting_is_read_from_jsonc() {
        let h = home("jsonc");
        let json = format!("// mine\n{{\"{ROUTER_SETTING}\": false,\n}}");
        fs::write(h.join(".tcon/settings.json"), json).unwrap();
        assert!(!router_enabled(&h));
        let _ = fs::remove_dir_all(h);
    }

    #[test]
    fn a_claude_md_import_replaces_the_hook_output() {
        let h = home("block");
        assert!(router_context(&h, None).unwrap().contains("tcon-scout"));
        fs::write(
            h.join(".claude/CLAUDE.md"),
            format!("x\n{MANUAL_BLOCK} -->\n"),
        )
        .unwrap();
        assert_eq!(router_context(&h, None), None);
        let _ = fs::remove_dir_all(h);
    }

    #[cfg(unix)]
    #[test]
    fn accounts_get_a_link_and_real_folders_stay() {
        let h = home("accounts");
        let linked = h.join(".claude-accounts/a");
        let own = h.join(".claude-accounts/b");
        fs::create_dir_all(&linked).unwrap();
        fs::create_dir_all(own.join("agents")).unwrap();
        fs::write(own.join("agents/mine.md"), "x").unwrap();
        let dirs = [&linked, &own].map(|d| d.to_string_lossy().into_owned());
        let st = sync_router(&h, &dirs, true);
        assert!(st.iter().all(|s| s.state == "current" && s.error.is_none()));
        let meta = fs::symlink_metadata(linked.join("agents")).unwrap();
        assert!(meta.file_type().is_symlink());
        assert!(own.join("agents/mine.md").exists());
        assert!(own.join("agents/tcon-scout.md").exists());
        let _ = fs::remove_dir_all(h);
    }
}
