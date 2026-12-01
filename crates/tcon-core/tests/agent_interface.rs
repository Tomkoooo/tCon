//! The agent-first rule, enforced (see CLAUDE.md "Agents ⇄ tCon" and docs/agent-interface.md):
//!
//! 1. every Tauri command in the board, task, plan, queue, agent, worktree and skill area is
//!    either backed by a registry tool or listed as UI only (with a reason) in the "Command
//!    coverage" table of `docs/agent-interface.md`, and the table has no stale rows;
//! 2. every registry tool is listed in that doc and described in the skill's reference
//!    (`src-tauri/resources/tcon-tasks/`).
//!
//! The skill's version is the app version (T-72 stamps it on install), so it cannot be forgotten.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tcon_core::tools::registry;

/// Command-name prefixes that belong to the agent-first rule.
const PREFIXES: &[&str] = &[
    "tasks_",
    "task_",
    "agent_",
    "plan_",
    "plans_",
    "queue_",
    "worktree_",
    "skill_",
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Names of `#[tauri::command]` functions in `src-tauri/src` that the rule covers.
fn commands(dir: &Path) -> Vec<String> {
    let mut files = vec![];
    rust_files(dir, &mut files);
    let mut found = vec![];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let mut armed = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with("#[tauri::command") {
                armed = true;
            } else if armed && !line.starts_with("#[") && !line.starts_with("//") {
                armed = false;
                let rest = line.strip_prefix("pub ").unwrap_or(line);
                let rest = rest.strip_prefix("async ").unwrap_or(rest);
                if let Some(name) = rest.strip_prefix("fn ") {
                    let name: String = name
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if PREFIXES.iter().any(|p| name.starts_with(p)) {
                        found.push(name);
                    }
                }
            }
        }
    }
    found.sort();
    found
}

/// Rows of the "Command coverage" table: command -> the cell that says where it stands.
fn coverage(doc: &str) -> BTreeMap<String, String> {
    let mut rows = BTreeMap::new();
    let mut inside = false;
    for line in doc.lines() {
        if line.starts_with("## ") {
            inside = line.contains("Command coverage");
        } else if inside && line.starts_with('|') {
            let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
            if let [cmd, status] = cells[..]
                && cmd.starts_with('`')
                && cmd.ends_with('`')
            {
                rows.insert(cmd.trim_matches('`').to_string(), status.to_string());
            }
        }
    }
    rows
}

fn backticked(s: &str) -> Vec<&str> {
    s.split('`').skip(1).step_by(2).collect()
}

fn check_commands(cmds: &[String], doc: &str, tools: &[&str]) -> Vec<String> {
    let rows = coverage(doc);
    let mut problems = vec![];
    for c in cmds {
        match rows.get(c) {
            None => problems.push(format!(
                "Tauri command `{c}` has no registry tool and is not in the \"Command coverage\" \
                 table of docs/agent-interface.md: add a registry tool (crates/tcon-core/src/tools/), \
                 or a row `| `{c}` | UI only: <reason> |`"
            )),
            Some(status) if status.starts_with("UI only") => {
                if status.trim_start_matches("UI only").trim_start_matches(':').trim().len() < 10 {
                    problems.push(format!("`{c}` is UI only without a reason"));
                }
            }
            Some(status) => {
                let named = backticked(status);
                if named.is_empty() {
                    problems.push(format!("`{c}`: write a `tool` name or `UI only: reason`"));
                }
                for t in named {
                    if !tools.contains(&t) {
                        problems.push(format!("`{c}` points to `{t}`, which is not a registry tool"));
                    }
                }
            }
        }
    }
    for k in rows.keys() {
        if !cmds.contains(k) {
            problems.push(format!(
                "docs/agent-interface.md lists `{k}`, but no such Tauri command exists: remove the row"
            ));
        }
    }
    problems
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(repo().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn every_agent_area_command_is_a_tool_or_ui_only() {
    let cmds = commands(&repo().join("src-tauri/src"));
    assert!(
        cmds.len() > 10,
        "found only {} commands: scanner broken?",
        cmds.len()
    );
    let reg = registry();
    let tools: Vec<&str> = reg.iter().map(|t| t.name).collect();
    let problems = check_commands(&cmds, &read("docs/agent-interface.md"), &tools);
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn every_tool_is_documented_and_in_the_skill() {
    let doc = read("docs/agent-interface.md");
    let mut skill = String::new();
    let dir = repo().join("src-tauri/resources/tcon-tasks");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    for f in files {
        skill += &std::fs::read_to_string(f).unwrap();
    }
    let mut problems = vec![];
    for t in registry() {
        if !doc.contains(&format!("`{}`", t.name)) {
            problems.push(format!(
                "tool `{}` is missing from docs/agent-interface.md",
                t.name
            ));
        }
        if !skill.contains(&format!("`{}`", t.name)) {
            problems.push(format!(
                "tool `{}` is not described in src-tauri/resources/tcon-tasks/ (add it to manage-queue.md)",
                t.name
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn the_checker_catches_an_unregistered_command() {
    let doc = "## Command coverage\n| Command | Status |\n|---|---|\n\
               | `task_create` | `tasks_create` |\n| `task_x` | UI only: it needs the window |\n\
               | `task_gone` | UI only: removed long ago |\n| `task_bad` | `nope` |\n";
    let cmds: Vec<String> = ["task_create", "task_x", "task_new", "task_bad"]
        .map(String::from)
        .to_vec();
    let p = check_commands(&cmds, doc, &["tasks_create"]);
    assert_eq!(p.len(), 3, "{p:#?}");
    assert!(p[0].contains("task_new") && p[0].contains("no registry tool"));
    assert!(p.iter().any(|m| m.contains("`nope`")));
    assert!(p.iter().any(|m| m.contains("task_gone")));
}
