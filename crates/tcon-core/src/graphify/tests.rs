use std::fs;
use std::path::PathBuf;

use serde_json::json;

use super::*;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tcon-graph-{name}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&d).unwrap();
    fs::canonicalize(d).unwrap()
}

fn fake_cli(home: &Path) {
    let cli = venv_bin(&data_dir(home).join("venv"), "graphify");
    fs::create_dir_all(cli.parent().unwrap()).unwrap();
    fs::write(cli, "").unwrap();
}

#[test]
fn python_range() {
    for v in ["3.11.5", "3.13.7", "3.14.0\n"] {
        assert!(python_fits(v), "{v}");
    }
    for v in ["3.9.6", "3.11.4", "3.15.0", "", "nonsense"] {
        assert!(!python_fits(v), "{v}");
    }
}

#[test]
fn off_by_default_and_worktrees_share_the_switch() {
    let (home, root) = (temp("home"), temp("repo"));
    let repo = git2::Repository::init(&root).unwrap();
    assert!(!enabled(&home, &root));
    set_enabled(&home, &root, true).unwrap();
    assert!(enabled(&home, &root));

    let sig = git2::Signature::now("t", "t@t").unwrap();
    let tree = repo.index().unwrap().write_tree().unwrap();
    let tree = repo.find_tree(tree).unwrap();
    repo.commit(Some("HEAD"), &sig, &sig, "x", &tree, &[])
        .unwrap();
    let wt = temp("wt").join("w");
    repo.worktree("w", &wt, None).unwrap();
    assert_eq!(main_root(&wt), root);
}

#[test]
fn a_session_is_told_only_when_on_and_built() {
    let (home, root) = (temp("home"), temp("repo"));
    git2::Repository::init(&root).unwrap();
    fake_cli(&home);
    let input = json!({"cwd": root, "session_id": "s1", "transcript_path": root.join("s1.jsonl")});
    let skill = home.join(".claude/skills/tcon-graphify/SKILL.md");

    assert_eq!(session::context(&home, None, &input), None);
    set_enabled(&home, &root, true).unwrap();
    assert_eq!(session::context(&home, None, &input), None, "no graph yet");
    fs::create_dir_all(root.join(OUT_DIR)).unwrap();
    fs::write(graph_path(&root), "{}").unwrap();
    let text = session::context(&home, None, &input).unwrap();
    assert!(text.contains("def NAME") && text.contains("graph.json"));
    assert!(skill.is_file());

    set_enabled(&home, &root, false).unwrap();
    assert!(!skill.exists());
    assert!(
        graph_path(&root).is_file(),
        "a graph we didn't create stays"
    );
    fs::write(root.join(OUT_DIR).join(OWNED), "").unwrap();
    set_enabled(&home, &root, false).unwrap();
    assert!(!root.join(OUT_DIR).exists());
}

#[test]
fn usage_counts_each_message_once_and_splits_by_graph() {
    let (home, root) = (temp("home"), temp("repo"));
    set_enabled(&home, &root, false).unwrap();
    let transcript = root.join("s1.jsonl");
    let line = |id: &str, read: u64| {
        json!({"message": {"id": id, "usage": {"input_tokens": 10, "cache_read_input_tokens": read, "output_tokens": 5}}})
            .to_string()
    };
    fs::write(
        &transcript,
        [line("a", 100), line("a", 100), line("b", 200)].join("\n"),
    )
    .unwrap();
    let input = json!({"cwd": root, "session_id": "s1", "transcript_path": transcript});
    session::context(&home, None, &input);
    session::context(&home, None, &input);
    let u = session::usage(&home, &root);
    assert_eq!(u.with_graph, session::Arm::default());
    assert_eq!(
        u.without_graph,
        session::Arm {
            sessions: 1,
            input: 320,
            new_input: 20,
            output: 10
        }
    );
}
