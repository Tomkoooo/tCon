//! The agent roster: a few subagents adapted from affaan-m/ECC (MIT, see `THIRD_PARTY_NOTICES.md`),
//! installed as `agents/tcon-ecc-<name>.md` while `claude.eccAgents` is on (default **off**), and the
//! card key `role:` that names one. Install rules are those of [`super::router`]: only files
//! carrying [`MARKER`] are ever overwritten or removed.
use std::path::Path;

use super::router::{Bundle, flag, sync_bundle};
use super::*;

pub const ROSTER_SETTING: &str = "claude.eccAgents";
const MARKER: &str = "<!-- tcon-ecc: ";

/// `role:` value → the subagent it names.
pub const ROLES: &[(&str, &str)] = &[
    ("planner", "tcon-ecc-planner"),
    ("architect", "tcon-ecc-architect"),
    ("review", "tcon-ecc-code-reviewer"),
    ("security", "tcon-ecc-security-reviewer"),
    ("tdd", "tcon-ecc-tdd-guide"),
    ("build", "tcon-ecc-build-error-resolver"),
    ("e2e", "tcon-ecc-e2e-runner"),
    ("docs", "tcon-ecc-doc-updater"),
];

macro_rules! file {
    ($p:literal) => {
        (
            $p,
            include_str!(concat!("../../../../src-tauri/resources/tcon-ecc/", $p)),
        )
    };
}
const ROSTER: Bundle = Bundle {
    marker: MARKER,
    files: &[
        file!("agents/tcon-ecc-planner.md"),
        file!("agents/tcon-ecc-architect.md"),
        file!("agents/tcon-ecc-code-reviewer.md"),
        file!("agents/tcon-ecc-security-reviewer.md"),
        file!("agents/tcon-ecc-tdd-guide.md"),
        file!("agents/tcon-ecc-build-error-resolver.md"),
        file!("agents/tcon-ecc-e2e-runner.md"),
        file!("agents/tcon-ecc-doc-updater.md"),
    ],
};

/// The subagent a card's `role:` names; `None` for no or an unknown role.
pub fn role_agent(role: &str) -> Option<&'static str> {
    ROLES.iter().find(|(r, _)| *r == role).map(|(_, a)| *a)
}

/// `claude.eccAgents` from `~/.tcon/settings.json`; off unless set to `true`.
pub fn roster_enabled(home: &Path) -> bool {
    flag(home, ROSTER_SETTING).unwrap_or(false)
}

/// Like [`sync_router`]: status of the roster in every config dir; with `write`, install or update
/// it, or remove tCon's files when the setting is off.
pub fn sync_roster(home: &Path, config_dirs: &[String], write: bool) -> Vec<RouterStatus> {
    sync_bundle(&ROSTER, roster_enabled(home), home, config_dirs, write)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::router::{marked_version, render};
    use super::*;

    #[test]
    fn every_role_has_a_marked_agent_with_a_model_alias() {
        assert_eq!(ROLES.len(), ROSTER.files.len());
        for (_, agent) in ROLES {
            let name = format!("agents/{agent}.md");
            let (_, body) = ROSTER.files.iter().find(|f| f.0 == name).unwrap();
            assert!(body.starts_with(&format!("---\nname: {agent}\n")), "{name}");
            assert!(body.contains("\ndescription: '"), "{name}");
            assert!(body.contains("\ntools: "), "{name}");
            let model = body.lines().find_map(|l| l.strip_prefix("model: "));
            // Aliases only: a version id would go stale.
            assert!(matches!(model, Some("opus" | "sonnet" | "haiku")), "{name}");
            assert!(marked_version(&render(body), MARKER).is_some(), "{name}");
            assert!(body.contains("affaan-m/ECC v2.2.3, MIT"), "{name}");
        }
    }

    #[test]
    fn off_by_default_and_turning_it_off_removes_only_our_files() {
        let h = std::env::temp_dir().join(format!("tcon-roster-{}", uuid::Uuid::new_v4()));
        let agents = h.join(".claude/agents");
        fs::create_dir_all(&agents).unwrap();
        fs::create_dir_all(h.join(".tcon")).unwrap();
        fs::write(agents.join("tcon-ecc-planner.md"), "my own").unwrap();
        assert_eq!(sync_roster(&h, &[], true)[0].state, "off");
        assert_eq!(fs::read_dir(&agents).unwrap().count(), 1);

        let set = |on: bool| {
            let json = format!("{{\"{ROSTER_SETTING}\": {on}}}");
            fs::write(h.join(".tcon/settings.json"), json).unwrap();
        };
        set(true);
        let st = sync_roster(&h, &[], true);
        assert_eq!((st[0].state.as_str(), st[0].updated), ("current", true));
        assert_eq!(st[0].kept, ["agents/tcon-ecc-planner.md"]);
        assert_eq!(fs::read_dir(&agents).unwrap().count(), ROLES.len());

        set(false);
        assert!(sync_roster(&h, &[], true)[0].updated);
        assert_eq!(fs::read_dir(&agents).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(agents.join("tcon-ecc-planner.md")).unwrap(),
            "my own"
        );
        let _ = fs::remove_dir_all(h);
    }
}
