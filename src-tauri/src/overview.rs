//! Cross-project task overview (the dashboard). Read-only: reads `.tcon/` of every project it
//! is given, open or closed, and returns slim tasks plus their parsed progress log. It never
//! creates `.tcon/` and never registers a root for the quit hook (unlike `tasks::load`).

use serde::Serialize;

use crate::tasks::{read_board, read_tasks, tcon_dir};

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// Local time as written in the log: `YYYY-MM-DD HH:MM`.
    pub at: String,
    pub msg: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverviewTask {
    pub id: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub labels: Vec<String>,
    pub created: String,
    pub updated: String,
    pub agent: String,
    pub depends: Vec<String>,
    pub log: Vec<LogEntry>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectOverview {
    pub root: String,
    /// `.tcon/` exists; projects without it have no tasks and are left out of the dashboard.
    pub initialized: bool,
    pub tasks: Vec<OverviewTask>,
    pub max_agents: u32,
    pub paused: bool,
    pub queued: usize,
    /// column id → title, in board order
    pub columns: Vec<(String, String)>,
}

fn is_stamp(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 16
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b' ',
            13 => *c == b':',
            _ => c.is_ascii_digit(),
        })
}

/// Lines of `## Progress log`: `- YYYY-MM-DD HH:MM — message`. Other lines are ignored.
pub fn parse_log(sections: &str) -> Vec<LogEntry> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in sections.lines() {
        let t = line.trim();
        if let Some(h) = t.strip_prefix("## ") {
            inside = h.trim().eq_ignore_ascii_case("progress log");
            continue;
        }
        if !inside {
            continue;
        }
        let Some(rest) = t.strip_prefix("- ") else {
            continue;
        };
        let Some(stamp) = rest.get(..16) else {
            continue;
        };
        if !is_stamp(stamp) {
            continue;
        }
        let msg = rest[16..]
            .trim_start()
            .trim_start_matches(['—', '–', '-'])
            .trim();
        out.push(LogEntry {
            at: stamp.to_string(),
            msg: msg.to_string(),
        });
    }
    out
}

pub fn overview_of(root: &str) -> ProjectOverview {
    let initialized = tcon_dir(root).is_dir();
    if !initialized {
        return ProjectOverview {
            root: root.to_string(),
            initialized,
            tasks: vec![],
            max_agents: 1,
            paused: false,
            queued: 0,
            columns: vec![],
        };
    }
    let board = read_board(root);
    let (tasks, _) = read_tasks(root);
    let tasks = tasks
        .into_iter()
        .map(|t| OverviewTask {
            log: parse_log(&t.sections),
            id: t.id,
            title: t.title,
            status: t.status,
            priority: t.priority,
            labels: t.labels,
            created: t.created,
            updated: t.updated,
            agent: t.agent,
            depends: t.depends,
        })
        .collect();
    ProjectOverview {
        root: root.to_string(),
        initialized,
        tasks,
        max_agents: board.settings.max_agents.max(1),
        paused: board.settings.paused,
        queued: board.run_queue.len(),
        columns: board
            .columns
            .iter()
            .map(|c| (c.id.clone(), c.title.clone()))
            .collect(),
    }
}

#[tauri::command]
pub async fn tasks_overview(roots: Vec<String>) -> Result<Vec<ProjectOverview>, String> {
    tauri::async_runtime::spawn_blocking(move || roots.iter().map(|r| overview_of(r)).collect())
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tcon-overview-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn task(id: &str, status: &str, agent: &str, log: &str) -> String {
        format!(
            "---\nid: {id}\ntitle: \"Task {id}\"\nstatus: {status}\npriority: high\nlabels: [a]\ncreated: 2026-11-01T10:00:00Z\nupdated: 2026-11-02T10:00:00Z\nagent: {agent}\nbranch:\ncommits: []\n---\n\nBody\n\n## Plan\n\n## Progress log\n{log}\n## Verification\n"
        )
    }

    #[test]
    fn log_lines_are_parsed() {
        let s = "## Plan\n- 2026-01-01 00:00 — not in the log\n\n## Progress log\n- 2026-11-27 10:00 — Created\n- 2026-11-28 09:30 - Blocked — which db?\nfree text\n- bad line\n\n## Verification\n";
        let l = parse_log(s);
        assert_eq!(l.len(), 2);
        assert_eq!(
            l[0],
            LogEntry {
                at: "2026-11-27 10:00".into(),
                msg: "Created".into()
            }
        );
        assert_eq!(l[1].at, "2026-11-28 09:30");
        assert_eq!(l[1].msg, "Blocked — which db?");
    }

    #[test]
    fn reads_projects_without_creating_anything() {
        let root = tmp();
        let r = root.to_string_lossy().into_owned();
        let none = overview_of(&r);
        assert!(!none.initialized && none.tasks.is_empty());
        assert!(!root.join(".tcon").exists(), "must stay read-only");

        let dir = root.join(".tcon/tasks");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("T-1.md"),
            task(
                "T-1",
                "in-progress",
                "blocked",
                "- 2026-11-02 10:00 — Started\n- 2026-11-03 11:00 — Blocked — question\n",
            ),
        )
        .unwrap();
        fs::write(
            dir.join("T-2.md"),
            task("T-2", "inbox", "idle", "- 2026-11-01 10:00 — Created\n"),
        )
        .unwrap();
        fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let o = overview_of(&r);
        assert!(o.initialized);
        assert_eq!(o.tasks.len(), 2);
        let t1 = o.tasks.iter().find(|t| t.id == "T-1").unwrap();
        assert_eq!(
            (t1.status.as_str(), t1.agent.as_str()),
            ("in-progress", "blocked")
        );
        assert_eq!(t1.log.len(), 2);
        assert_eq!(t1.log[1].msg, "Blocked — question");
        assert!(o.columns.iter().any(|(id, _)| id == "review"));
        assert!(
            !root.join(".tcon/board.json").exists(),
            "must not write the board"
        );
        let _ = fs::remove_dir_all(root);
    }
}
