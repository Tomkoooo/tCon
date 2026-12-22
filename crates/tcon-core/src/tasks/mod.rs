//! Per-workspace task board, stored as Claude-friendly files under `<root>/.tcon/`:
//!
//! - `.tcon/tasks/<id>.md`: one Markdown file per task with YAML-style frontmatter.
//! - `.tcon/board.json`: columns, card order and board settings.
//! - `.tcon/PROTOCOL.md`: the agent protocol (same text as the `tcon-tasks` Claude Code skill).
//!
//! Claude edits task files concurrently with the app, so every mutation here is a fresh
//! read-modify-write of one file followed by an atomic replace (temp file + rename).
//!
//! Split into [`model`] (types, task file format), [`board`] (board.json, card order),
//! [`store`] (files on disk and the board operations), [`skill`] (the protocol skill) and [`router`]
//! (model routing);
//! everything is re-exported here.
use std::fs;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;

use crate::fsutil::write_text_sync;

pub mod board;
pub mod dashboard;
pub mod model;
pub mod roster;
pub mod router;
pub mod skill;
pub mod store;

pub use board::*;
pub use model::*;
pub use roster::*;
pub use router::*;
pub use skill::*;
pub use store::*;

/// Serializes the app's own read-modify-write cycles (Claude's edits can still interleave).
pub(crate) static LOCK: Mutex<()> = Mutex::new(());

/// Boards loaded during this run (so quitting can mark their running agents).
pub(crate) static ROOTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

// ---------------- paths / time ----------------

pub fn tcon_dir(root: &str) -> PathBuf {
    Path::new(root).join(".tcon")
}
pub(crate) fn tasks_dir(root: &str) -> PathBuf {
    tcon_dir(root).join("tasks")
}
pub(crate) fn board_path(root: &str) -> PathBuf {
    tcon_dir(root).join("board.json")
}
pub(crate) fn task_path(root: &str, id: &str) -> Result<PathBuf, String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("invalid task id: {id}"));
    }
    Ok(tasks_dir(root).join(format!("{id}.md")))
}

pub(crate) fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
pub(crate) fn log_line(msg: &str) -> String {
    format!(
        "- {} — {}",
        chrono::Local::now().format("%Y-%m-%d %H:%M"),
        msg.trim()
    )
}

pub(crate) fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    write_text_sync(&path.to_string_lossy(), content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tcon-tasks-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample() -> Task {
        Task {
            id: "T-3".into(),
            title: "Fix: login # redirect \"loop\"".into(),
            status: "in-progress".into(),
            priority: "high".into(),
            labels: vec!["bug".into(), "auth, sso".into()],
            created: "2026-11-27T10:00:00Z".into(),
            updated: "2026-11-27T11:00:00Z".into(),
            agent: "running".into(),
            branch: "feat/x".into(),
            commits: vec!["abc1234".into()],
            pane_id: "p1".into(),
            depends: vec!["T-1".into()],
            worktree: "/Users/x/.tcon/worktrees/p-1/T-3".into(),
            session: "0f8fad5b-d9cb-469f-a165-70867728950e".into(),
            extra: vec![("estimate".into(), "3".into())],
            description: "Users report a loop.\n\n## Notes from the meeting\n- happens on Safari".into(),
            sections: "## Plan\n1. look\n\n## Progress log\n- 2026-11-27 10:00 — Created\n\n## Verification".into(),
        }
    }

    #[test]
    fn quitting_marks_running_agents_interrupted() {
        let root = tmp("quit");
        let r = root.to_str().unwrap();
        let mut a = sample();
        a.id = "T-1".into();
        let mut b = sample();
        b.id = "T-2".into();
        b.agent = "idle".into();
        let mut c = sample();
        c.id = "T-3".into();
        c.session = String::new();
        fs::create_dir_all(tasks_dir(r)).unwrap();
        for t in [&a, &b, &c] {
            write_task(r, t).unwrap();
        }
        assert_eq!(mark_closing_in(r), vec!["T-1".to_string()]);
        let a = read_task(r, "T-1").unwrap();
        assert_eq!(a.agent, "interrupted");
        assert!(a.pane_id.is_empty());
        assert!(a.sections.contains("App closed — will resume"));
        assert_eq!(read_task(r, "T-2").unwrap().agent, "idle");
        assert_eq!(read_task(r, "T-3").unwrap().agent, "running");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn frontmatter_round_trip() {
        let t = sample();
        let text = serialize_task(&t);
        let back = parse_task(&text, "ignored");
        assert_eq!(back, t);
        // Serializing again is stable.
        assert_eq!(serialize_task(&back), text);
    }

    #[test]
    fn parses_hand_written_yaml() {
        let text = "---\r\nid: T-9\r\ntitle: 'It''s broken'   # comment\r\nstatus: In Progress\r\nlabels:\r\n  - ui\r\n  - \"a, b\"\r\ncommits: []\r\nowner: me\r\n---\r\nBody line\r\n";
        let t = parse_task(text, "T-9");
        assert_eq!(t.title, "It's broken");
        assert_eq!(t.status, "in-progress");
        assert_eq!(t.labels, vec!["ui".to_string(), "a, b".to_string()]);
        assert!(t.commits.is_empty());
        assert_eq!(t.priority, "none");
        assert_eq!(t.agent, "idle");
        assert_eq!(t.extra, vec![("owner".to_string(), "me".to_string())]);
        assert_eq!(t.description, "Body line");
    }

    #[test]
    fn no_frontmatter_uses_first_line() {
        let t = parse_task("# Quick note\nmore", "T-1");
        assert_eq!(t.title, "Quick note");
        assert_eq!(t.status, "inbox");
    }

    #[test]
    fn append_log_inserts_into_section() {
        let s = "## Plan\nx\n\n## Progress log\n- a\n\n## Verification\nok";
        let out = append_log(s, "- b");
        assert_eq!(
            out,
            "## Plan\nx\n\n## Progress log\n- a\n- b\n\n## Verification\nok"
        );
        let out = append_log("## Plan\n\n## Verification\n", "- c");
        assert!(out.contains("## Progress log\n- c\n"));
        assert!(out.find("Progress log").unwrap() < out.find("Verification").unwrap());
        assert_eq!(append_log("", "- d"), "## Progress log\n- d\n");
    }

    #[test]
    fn board_ordering_reconciles() {
        let mut board = Board::default();
        let mk = |id: &str, status: &str, created: &str| Task {
            id: id.into(),
            status: status.into(),
            created: created.into(),
            ..Default::default()
        };
        let tasks = vec![
            mk("T-1", "todo", "2026-01-01"),
            mk("T-2", "todo", "2026-01-02"),
            mk("T-3", "todo", "2026-01-03"),
            mk("T-4", "weird", "2026-01-04"),
            mk("T-5", "done", "2026-01-05"),
        ];
        // Stored order lists T-3 first, a stale id, and T-5 in the wrong column.
        board.order.insert(
            "todo".into(),
            vec!["T-3".into(), "T-gone".into(), "T-5".into()],
        );
        let o = reconcile(&board, &tasks);
        assert_eq!(o["todo"], vec!["T-3", "T-1", "T-2"]);
        assert_eq!(o["inbox"], vec!["T-4"]); // unknown status → first column
        assert_eq!(o["done"], vec!["T-5"]);
        assert!(o["review"].is_empty());

        let mut o2 = o.clone();
        move_in_order(&mut o2, "T-1", "done", 0);
        assert_eq!(o2["todo"], vec!["T-3", "T-2"]);
        assert_eq!(o2["done"], vec!["T-1", "T-5"]);
        move_in_order(&mut o2, "T-2", "done", 99);
        assert_eq!(o2["done"], vec!["T-1", "T-5", "T-2"]);
    }

    #[test]
    fn create_move_update_delete_on_disk() {
        let root = tmp("ops");
        let r = root.to_string_lossy().to_string();
        let a = create(&r, "First", "notes", "inbox").unwrap();
        let b = create(&r, "Second", "", "todo").unwrap();
        assert_eq!(a.id, "T-1");
        assert_eq!(b.id, "T-2");
        assert!(root.join(".tcon/PROTOCOL.md").exists());
        for (name, body) in SKILL_FILES {
            assert_eq!(
                fs::read_to_string(root.join(".tcon/protocol").join(name)).unwrap(),
                *body
            );
        }

        let st = move_task(&r, "T-1", "todo", 0).unwrap();
        assert_eq!(st.columns["todo"], vec!["T-1", "T-2"]);
        let t1 = st.tasks.iter().find(|t| t.id == "T-1").unwrap();
        assert_eq!(t1.status, "todo");
        assert!(t1.sections.contains("Moved to Todo"));

        let u = update(
            &r,
            "T-2",
            TaskPatch {
                agent: Some("running".into()),
                log: Some("Started".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(u.agent, "running");
        assert!(u.sections.contains("— Started"));
        assert_eq!(u.description, "");

        let keyed = update(
            &r,
            "T-2",
            TaskPatch {
                plan_keys: Some(vec![
                    ("plan".into(), "p1".into()),
                    ("stream".into(), "a".into()),
                    ("bogus".into(), "x".into()),
                ]),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            keyed.extra,
            vec![
                ("plan".to_string(), "p1".to_string()),
                ("stream".to_string(), "a".to_string())
            ]
        );
        let cleared = update(
            &r,
            "T-2",
            TaskPatch {
                plan_keys: Some(vec![("stream".into(), "".into())]),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(cleared.extra.len(), 1);

        delete(&r, "T-1").unwrap();
        // Ids are not reused after deletion.
        let c = create(&r, "Third", "", "inbox").unwrap();
        assert_eq!(c.id, "T-3");
        let st = load(&r);
        assert_eq!(st.tasks.len(), 2);
        assert_eq!(st.columns["todo"], vec!["T-2"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn exclude_line_add_remove() {
        let root = tmp("excl");
        let p = root.join("exclude");
        fs::write(&p, "# git ls-files --others\n*.log").unwrap();
        set_exclude_in(&p, true).unwrap();
        set_exclude_in(&p, true).unwrap();
        let s = fs::read_to_string(&p).unwrap();
        assert_eq!(s.matches(".tcon/").count(), 1);
        assert!(s.starts_with("# git ls-files --others\n*.log\n"));
        set_exclude_in(&p, false).unwrap();
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            "# git ls-files --others\n*.log\n"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn settings_migrate_and_normalize() {
        let b: Board = serde_json::from_str(
            r#"{"settings":{"askOnTodo":true,"maxAgents":40,"runMode":"weird"}}"#,
        )
        .unwrap();
        let s = b.settings.normalize();
        assert_eq!(s.auto_pickup, "ask");
        assert_eq!(s.max_agents, 16);
        assert_eq!(s.run_mode, "rolling");
        assert_eq!(s.pickup_position, "end");
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("askOnTodo"));
        let b: Board =
            serde_json::from_str(r#"{"settings":{"askOnTodo":false,"autoPickup":"auto"}}"#)
                .unwrap();
        assert_eq!(b.settings.normalize().auto_pickup, "auto");
    }

    #[test]
    fn queue_keeps_known_ids_once() {
        let root = tmp("queue");
        let r = root.to_string_lossy().to_string();
        create(&r, "A", "", "todo").unwrap();
        create(&r, "B", "", "todo").unwrap();
        let b = set_queue(
            &r,
            vec!["T-2".into(), "T-9".into(), "T-1".into(), "T-2".into()],
            Some(vec!["T-1".into()]),
        )
        .unwrap();
        assert_eq!(b.run_queue, vec!["T-2", "T-1"]);
        assert_eq!(b.batch, vec!["T-1"]);
        assert_eq!(load(&r).board.run_queue, vec!["T-2", "T-1"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_patches_moves_and_deletes() {
        let root = tmp("bulk");
        let r = root.to_string_lossy().to_string();
        for n in ["A", "B", "C"] {
            create(&r, n, "", "inbox").unwrap();
        }
        set_queue(&r, vec!["T-3".into()], None).unwrap();
        let ops = vec![
            BulkOp {
                id: "T-1".into(),
                patch: Some(TaskPatch {
                    priority: Some("high".into()),
                    ..Default::default()
                }),
                column: Some("todo".into()),
                ..Default::default()
            },
            BulkOp {
                id: "T-2".into(),
                column: Some("todo".into()),
                ..Default::default()
            },
            BulkOp {
                id: "T-3".into(),
                delete: true,
                ..Default::default()
            },
            BulkOp {
                id: "T-9".into(),
                column: Some("todo".into()),
                ..Default::default()
            },
        ];
        let (st, failed) = bulk(&r, ops).unwrap();
        assert_eq!(st.columns["todo"], vec!["T-1", "T-2"]);
        assert!(st.columns["inbox"].is_empty());
        assert_eq!(
            st.tasks.iter().find(|t| t.id == "T-1").unwrap().priority,
            "high"
        );
        assert_eq!(st.tasks.len(), 2);
        assert!(st.board.run_queue.is_empty());
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, "T-9");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_bad_ids() {
        assert!(task_path("/x", "../etc").is_err());
        assert!(task_path("/x", "").is_err());
        assert!(task_path("/x", "T-1").is_ok());
    }

    #[test]
    fn refresh_skill_only_touches_installed_copies() {
        let root = tmp("skill");
        let a = root.join("a");
        let b = root.join("b");
        let pa = a.join("skills/tcon-tasks/SKILL.md");
        fs::create_dir_all(pa.parent().unwrap()).unwrap();
        fs::write(&pa, "old").unwrap();
        let dirs = vec![
            a.to_string_lossy().into_owned(),
            b.to_string_lossy().into_owned(),
        ];
        let out = refresh_skill(&dirs).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(fs::read_to_string(&pa).unwrap(), SKILL_MD);
        for (name, body) in SKILL_FILES {
            assert_eq!(
                fs::read_to_string(a.join("skills/tcon-tasks").join(name)).unwrap(),
                *body
            );
        }
        assert!(!b.join("skills").exists());
        assert!(refresh_skill(&dirs).unwrap().is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn skill_has_frontmatter() {
        assert!(SKILL_MD.starts_with("---\nname: tcon-tasks\ndescription: "));
        // The core file stays small: agents read the on-demand files only for their job.
        assert!(SKILL_MD.len() < 4000);
        for f in [
            "work.md",
            "triage.md",
            "review-agent.md",
            "ship-agent.md",
            "create-tasks.md",
            "manage-queue.md",
        ] {
            assert!(SKILL_MD.contains(f), "SKILL.md must point at {f}");
        }
    }
}
