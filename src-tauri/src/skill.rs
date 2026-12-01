//! The `tcon-tasks` Claude Code skill: a versioned copy of the task protocol installed into
//! `<config dir>/skills/tcon-tasks/SKILL.md` for the default account and every extra account.
//!
//! The installed text is the bundled protocol plus `metadata: { version, hash }` in its
//! frontmatter, so tCon can tell an older copy (replace it) from a newer one written by a
//! dev build (leave it alone). Accounts whose `skills` folder is a link to the same place
//! share one copy, which is written once and reported as `linkedTo`.
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::fs::write_text_sync;
use tcon_core::tasks::{SKILL_FILES, SKILL_MD};

pub const SKILL_NAME: &str = "tcon-tasks";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// First 16 hex chars of the sha256 of the bundled protocol files (changes whenever any text does).
pub fn skill_hash() -> String {
    let mut h = Sha256::new();
    for (name, body) in SKILL_FILES {
        h.update(name.as_bytes());
        h.update(body.as_bytes());
    }
    h.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The on-demand files next to SKILL.md (work.md, triage.md, …) that agents read per job.
fn extra_files() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    SKILL_FILES.iter().filter(|(name, _)| *name != "SKILL.md")
}

fn extras_current(dir: &Path) -> bool {
    extra_files()
        .all(|(name, body)| fs::read_to_string(dir.join(name)).ok().as_deref() == Some(*body))
}

fn write_extras(dir: &Path) -> Result<(), String> {
    for (name, body) in extra_files() {
        write_text_sync(&dir.join(name).to_string_lossy(), body)?;
    }
    Ok(())
}

/// The text tCon installs: the bundled SKILL.md with version metadata in its frontmatter.
pub fn skill_text() -> String {
    skill_text_for(APP_VERSION, &skill_hash())
}

fn skill_text_for(version: &str, hash: &str) -> String {
    let meta = format!("metadata:\n  version: \"{version}\"\n  hash: \"{hash}\"\n");
    // Insert before the closing `---` of the frontmatter.
    match SKILL_MD
        .strip_prefix("---\n")
        .and_then(|rest| rest.find("\n---\n"))
    {
        Some(i) => {
            let at = 4 + i + 1;
            format!("{}{}{}", &SKILL_MD[..at], meta, &SKILL_MD[at..])
        }
        None => SKILL_MD.to_string(),
    }
}

/// `version` from a skill's frontmatter (top level or under `metadata:`).
pub fn installed_version(text: &str) -> Option<String> {
    let fm = text.strip_prefix("---\n")?;
    let end = fm.find("\n---").unwrap_or(fm.len());
    fm[..end].lines().find_map(|l| {
        let v = l
            .trim()
            .strip_prefix("version:")?
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        (!v.is_empty()).then(|| v.to_string())
    })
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

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SkillStatus {
    pub config_dir: String,
    pub path: String,
    /// `current` | `outdated` | `newer` | `missing`
    pub state: String,
    /// Version of the installed copy (None = missing, or installed before versions existed).
    pub version: Option<String>,
    /// Another config dir whose `skills` folder this one shares (a symlink).
    pub linked_to: Option<String>,
    /// Written by this call.
    pub updated: bool,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SkillReport {
    pub app_version: String,
    pub statuses: Vec<SkillStatus>,
}

fn state_of(current: Option<&str>, want: &str) -> (&'static str, Option<String>) {
    match current {
        None => ("missing", None),
        Some(text) if text == want => ("current", installed_version(text)),
        Some(text) => {
            let v = installed_version(text);
            let newer = v
                .as_deref()
                .is_some_and(|v| compare_versions(v, APP_VERSION) == Ordering::Greater);
            (if newer { "newer" } else { "outdated" }, v)
        }
    }
}

/// Status of every config dir, and (when `write`) bring them up to date: outdated copies are
/// replaced, newer ones kept, missing ones installed only when `install_missing`.
pub fn sync(config_dirs: &[String], write: bool, install_missing: bool) -> Vec<SkillStatus> {
    let want = skill_text();
    let mut out: Vec<SkillStatus> = Vec::new();
    // canonical skills folder → index in `out` of the dir that owns it
    let mut owners: HashMap<PathBuf, usize> = HashMap::new();
    for d in config_dirs {
        let d = d.trim_end_matches('/');
        if d.is_empty() || out.iter().any(|s| s.config_dir == d) {
            continue;
        }
        let skills = Path::new(d).join("skills");
        let key = fs::canonicalize(&skills).unwrap_or_else(|_| skills.clone());
        let path = skills.join(SKILL_NAME).join("SKILL.md");
        if let Some(&i) = owners.get(&key) {
            let o = out[i].clone();
            out.push(SkillStatus {
                config_dir: d.into(),
                path: path.to_string_lossy().into(),
                linked_to: Some(o.config_dir.clone()),
                updated: false,
                ..o
            });
            continue;
        }
        let cur = fs::read_to_string(&path).ok();
        let (mut state, mut version) = state_of(cur.as_deref(), &want);
        // SKILL.md can be current while the on-demand files next to it are missing or old.
        let dir = path.parent().unwrap_or(&skills).to_path_buf();
        if state == "current" && !extras_current(&dir) {
            state = "outdated";
        }
        let mut updated = false;
        let mut error = None;
        if write && (state == "outdated" || (state == "missing" && install_missing)) {
            let res = fs::create_dir_all(path.parent().unwrap_or(&skills))
                .map_err(|e| e.to_string())
                .and_then(|_| write_text_sync(&path.to_string_lossy(), &want))
                .and_then(|_| write_extras(&dir));
            match res {
                Ok(()) => {
                    state = "current";
                    version = Some(APP_VERSION.to_string());
                    updated = true;
                }
                Err(e) => error = Some(e),
            }
        }
        owners.insert(fs::canonicalize(&skills).unwrap_or(key), out.len());
        out.push(SkillStatus {
            config_dir: d.into(),
            path: path.to_string_lossy().into(),
            state: state.into(),
            version,
            linked_to: None,
            updated,
            error,
        });
    }
    out
}

/// Copy the skill into `<root>/.claude/skills/tcon-tasks/SKILL.md` (for cloud sessions on that repo).
pub fn install_into_repo(root: &str) -> Result<String, String> {
    let root = Path::new(root);
    if !root.is_dir() {
        return Err(format!("not a folder: {}", root.display()));
    }
    let p = root
        .join(".claude")
        .join("skills")
        .join(SKILL_NAME)
        .join("SKILL.md");
    fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    write_text_sync(&p.to_string_lossy(), &skill_text())?;
    write_extras(p.parent().unwrap())?;
    Ok(p.to_string_lossy().into_owned())
}

// ---------------- tauri commands ----------------

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// Read-only status of the skill in each config dir.
#[tauri::command]
pub async fn skill_status(config_dirs: Vec<String>) -> Result<SkillReport, String> {
    blocking(move || {
        Ok(SkillReport {
            app_version: APP_VERSION.into(),
            statuses: sync(&config_dirs, false, false),
        })
    })
    .await
}

/// Update outdated copies (and install missing ones when `install_missing`).
#[tauri::command]
pub async fn skill_sync(
    config_dirs: Vec<String>,
    install_missing: bool,
) -> Result<SkillReport, String> {
    blocking(move || {
        Ok(SkillReport {
            app_version: APP_VERSION.into(),
            statuses: sync(&config_dirs, true, install_missing),
        })
    })
    .await
}

#[tauri::command]
pub async fn skill_install_repo(root: String) -> Result<String, String> {
    blocking(move || install_into_repo(&root)).await
}

// ---------------- tests ----------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tcon-skill-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn skill_text_is_versioned() {
        assert!(SKILL_MD.starts_with("---\nname: tcon-tasks\ndescription: "));
        let t = skill_text();
        assert!(t.starts_with("---\nname: tcon-tasks\ndescription: "));
        assert_eq!(installed_version(&t).as_deref(), Some(APP_VERSION));
        assert!(t.contains(&format!("  hash: \"{}\"\n---\n", skill_hash())));
        assert!(t.ends_with(SKILL_MD.split_once("\n---\n").unwrap().1));
        assert_eq!(installed_version(SKILL_MD), None);
        assert_eq!(
            installed_version("---\nname: x\nversion: 1.2.3\n---\nbody version: 9"),
            Some("1.2.3".into())
        );
    }

    #[test]
    fn version_order() {
        use Ordering::*;
        assert_eq!(compare_versions("0.3.0-alpha.10", "0.3.0-alpha.9"), Greater);
        assert_eq!(compare_versions("0.3.0", "0.3.0-rc.1"), Greater);
        assert_eq!(compare_versions("0.3.0-beta.1", "0.3.0-alpha.5"), Greater);
        assert_eq!(compare_versions("0.2.9", "0.3.0-alpha.1"), Less);
        assert_eq!(compare_versions("1.0.0", "1.0.0+build"), Equal);
        assert_eq!(compare_versions("0.3.0-alpha", "0.3.0-alpha.1"), Less);
        assert_eq!(compare_versions("0.10.0", "0.9.0"), Greater);
    }

    #[test]
    fn sync_replaces_old_keeps_newer_installs_missing_when_enabled() {
        let root = tmp("sync");
        let (old, newer, missing, legacy) = (
            root.join("old"),
            root.join("newer"),
            root.join("missing"),
            root.join("legacy"),
        );
        let at = |d: &Path| d.join("skills/tcon-tasks/SKILL.md");
        for d in [&old, &newer, &legacy] {
            fs::create_dir_all(at(d).parent().unwrap()).unwrap();
        }
        fs::write(at(&old), skill_text_for("0.0.1", "x")).unwrap();
        let newer_text = skill_text_for("99.0.0", "y");
        fs::write(at(&newer), &newer_text).unwrap();
        fs::write(at(&legacy), SKILL_MD).unwrap(); // installed before versions existed
        let dirs: Vec<String> = [&old, &newer, &missing, &legacy]
            .iter()
            .map(|d| s(d))
            .collect();

        let st = sync(&dirs, false, false);
        let states: Vec<&str> = st.iter().map(|x| x.state.as_str()).collect();
        assert_eq!(states, ["outdated", "newer", "missing", "outdated"]);
        assert_eq!(st[0].version.as_deref(), Some("0.0.1"));
        assert!(!st.iter().any(|x| x.updated));
        assert_eq!(
            fs::read_to_string(at(&old)).unwrap(),
            skill_text_for("0.0.1", "x")
        );

        // Installing missing copies is opt-in.
        let st = sync(&dirs, true, false);
        let states: Vec<&str> = st.iter().map(|x| x.state.as_str()).collect();
        assert_eq!(states, ["current", "newer", "missing", "current"]);
        assert_eq!(fs::read_to_string(at(&old)).unwrap(), skill_text());
        assert_eq!(fs::read_to_string(at(&newer)).unwrap(), newer_text);
        assert!(!missing.join("skills").exists());

        let st = sync(&dirs, true, true);
        assert_eq!(st[2].state, "current");
        assert!(st[2].updated && !st[0].updated);
        assert_eq!(fs::read_to_string(at(&missing)).unwrap(), skill_text());
        assert!(sync(&dirs, true, true).iter().all(|x| !x.updated));
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn linked_skills_folders_are_written_once() {
        let root = tmp("link");
        let base = root.join("base");
        let acct = root.join("acct");
        fs::create_dir_all(base.join("skills")).unwrap();
        fs::create_dir_all(&acct).unwrap();
        std::os::unix::fs::symlink(base.join("skills"), acct.join("skills")).unwrap();
        let st = sync(&[s(&base), s(&acct)], true, true);
        assert_eq!(st.len(), 2);
        assert!(st[0].updated && !st[1].updated);
        assert_eq!(st[1].linked_to.as_deref(), Some(s(&base).as_str()));
        assert_eq!(st[1].state, "current");
        assert!(
            fs::symlink_metadata(acct.join("skills"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn repo_install_writes_into_dot_claude() {
        let root = tmp("repo");
        let p = install_into_repo(&s(&root)).unwrap();
        assert!(p.ends_with(".claude/skills/tcon-tasks/SKILL.md"));
        assert_eq!(fs::read_to_string(p).unwrap(), skill_text());
        assert!(install_into_repo(&s(&root.join("nope"))).is_err());
        let _ = fs::remove_dir_all(root);
    }
}
