//! The `tcon-tasks` Claude Code skill (the task protocol).
use std::collections::HashSet;
use std::fs;
use std::path::Path;

use super::*;

/// The task protocol, installed as a Claude Code skill and copied to `.tcon/PROTOCOL.md`.
pub const SKILL_MD: &str = include_str!("../../../../src-tauri/resources/tcon-tasks/SKILL.md");
/// Every file of the skill folder (the core `SKILL.md` plus the on-demand files agents read per job).
pub const SKILL_FILES: &[(&str, &str)] = &[
    ("SKILL.md", SKILL_MD),
    (
        "work.md",
        include_str!("../../../../src-tauri/resources/tcon-tasks/work.md"),
    ),
    (
        "triage.md",
        include_str!("../../../../src-tauri/resources/tcon-tasks/triage.md"),
    ),
    (
        "ship-agent.md",
        include_str!("../../../../src-tauri/resources/tcon-tasks/ship-agent.md"),
    ),
    (
        "review-agent.md",
        include_str!("../../../../src-tauri/resources/tcon-tasks/review-agent.md"),
    ),
    (
        "create-tasks.md",
        include_str!("../../../../src-tauri/resources/tcon-tasks/create-tasks.md"),
    ),
    (
        "manage-queue.md",
        include_str!("../../../../src-tauri/resources/tcon-tasks/manage-queue.md"),
    ),
];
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
        let dir = Path::new(d).join("skills").join(SKILL_NAME);
        for (name, body) in SKILL_FILES {
            let p = dir.join(name);
            write_atomic(&p, body)?;
            if *name == "SKILL.md" {
                written.push(p.to_string_lossy().into_owned());
            }
        }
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
        let dir = Path::new(d).join("skills").join(SKILL_NAME);
        // Only touch folders where the skill is installed (SKILL.md exists).
        if !dir.join("SKILL.md").exists() {
            continue;
        }
        let mut changed = false;
        for (name, body) in SKILL_FILES {
            let p = dir.join(name);
            if fs::read_to_string(&p).ok().as_deref() != Some(*body) {
                write_atomic(&p, body)?;
                changed = true;
            }
        }
        if changed {
            written.push(dir.join("SKILL.md").to_string_lossy().into_owned());
        }
    }
    Ok(written)
}
