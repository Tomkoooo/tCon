//! The `tcon-tasks` Claude Code skill (the task protocol).
use std::collections::HashSet;
use std::fs;
use std::path::Path;

use super::*;

/// The task protocol, installed as a Claude Code skill and copied to `.tcon/PROTOCOL.md`.
pub const SKILL_MD: &str = include_str!("../../../../src-tauri/resources/tcon-tasks/SKILL.md");
pub(crate) const SKILL_NAME: &str = "tcon-tasks";


/// Write the skill into `<config_dir>/skills/tcon-tasks/SKILL.md` for each config dir.
pub fn install_skill(config_dirs: &[String]) -> Result<Vec<String>, String> {
    let mut written = Vec::new();
    let mut seen = HashSet::new();
    for d in config_dirs {
        let d = d.trim_end_matches('/');
        if d.is_empty() || !seen.insert(d.to_string()) {
            continue;
        }
        let p = Path::new(d).join("skills").join(SKILL_NAME).join("SKILL.md");
        write_atomic(&p, SKILL_MD)?;
        written.push(p.to_string_lossy().into_owned());
    }
    Ok(written)
}

/// Rewrite copies of the skill that are already installed but outdated (after a tCon update).
/// Config dirs without the skill are left alone. Returns the paths that were updated.
pub fn refresh_skill(config_dirs: &[String]) -> Result<Vec<String>, String> {
    let mut written = Vec::new();
    let mut seen = HashSet::new();
    for d in config_dirs {
        let d = d.trim_end_matches('/');
        if d.is_empty() || !seen.insert(d.to_string()) {
            continue;
        }
        let p = Path::new(d).join("skills").join(SKILL_NAME).join("SKILL.md");
        match fs::read_to_string(&p) {
            Ok(cur) if cur != SKILL_MD => {
                write_atomic(&p, SKILL_MD)?;
                written.push(p.to_string_lossy().into_owned());
            }
            _ => {}
        }
    }
    Ok(written)
}
