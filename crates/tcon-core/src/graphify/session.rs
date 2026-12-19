//! What a Claude session gets from the code graph (the SessionStart hook), and the log that lets
//! the user compare token use with and without it.
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;

const SKILL: &str = include_str!("../../../../src-tauri/resources/tcon-graphify/SKILL.md");
const MARKER: &str = "<!-- tcon-graphify: ";

#[derive(Serialize, Deserialize)]
struct Entry {
    session: String,
    root: String,
    graph: bool,
    transcript: String,
}

/// Averages per session, in tokens.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Arm {
    pub sessions: u64,
    /// Everything read: new input, cache writes and cache reads.
    pub input: u64,
    /// The part that was not a cache read.
    pub new_input: u64,
    pub output: u64,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub with_graph: Arm,
    pub without_graph: Arm,
}

fn skill_path(config: &Path) -> PathBuf {
    config.join("skills/tcon-graphify/SKILL.md")
}

/// Only a file carrying our marker (or a missing one) is ever written or removed.
fn ours(path: &Path) -> bool {
    match fs::read_to_string(path) {
        Ok(t) => t.contains(MARKER),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

fn install_skill(config: &Path) {
    let path = skill_path(config);
    let want = SKILL.replace("{{version}}", env!("CARGO_PKG_VERSION"));
    if ours(&path) && fs::read_to_string(&path).ok().as_deref() != Some(&want) {
        let dir = path.parent().unwrap_or(config);
        let _ = fs::create_dir_all(dir).and_then(|_| fs::write(&path, want));
    }
}

pub(super) fn remove_skill(config: &Path) {
    let path = skill_path(config);
    if path.is_file() && ours(&path) {
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(path.parent().unwrap_or(config));
    }
}

fn hint(cli: &Path, root: &Path) -> String {
    let cli = cli.to_string_lossy().replace('\\', "/");
    let graph = graph_path(root).to_string_lossy().replace('\\', "/");
    format!(
        "\n## Code graph (tCon)\n\
         This project has a code graph. Use it first to find code, instead of reading through the repository:\n\
         `\"{cli}\" def NAME --graph \"{graph}\"`, and the same way `callers NAME`, `callees NAME`, `importers FILE`, \
         `outline FILE`, `query \"question\"`.\n\
         Then read only what you will edit or must verify. If an answer is missing, ambiguous or not enough, or you are \
         not sure it is right, search and read the code yourself. The graph can lag behind uncommitted and worktree \
         changes, and `callers` can miss some: the code wins. Details: the `tcon-graphify` skill. \
         Give subagents these commands too.\n"
    )
}

fn log_path(home: &Path) -> PathBuf {
    data_dir(home).join("sessions.jsonl")
}

fn record(home: &Path, root: &Path, graph: bool, input: &Value) {
    let (Some(session), Some(transcript)) = (
        input["session_id"].as_str(),
        input["transcript_path"].as_str(),
    ) else {
        return;
    };
    let entry = Entry {
        session: session.into(),
        root: root.to_string_lossy().into(),
        graph,
        transcript: transcript.into(),
    };
    let Ok(line) = serde_json::to_string(&entry) else {
        return;
    };
    let _ = fs::create_dir_all(data_dir(home)).and_then(|_| {
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path(home))?;
        writeln!(f, "{line}")
    });
}

/// The text to add to a new session (when the project is on and has a graph). Also keeps the
/// skill in place and logs the session of every project that was ever switched.
pub fn context(home: &Path, config_dir: Option<&Path>, input: &Value) -> Option<String> {
    let config = config_dir.map_or_else(|| home.join(".claude"), Path::to_path_buf);
    let projects = load(home).projects;
    if !projects.values().any(|on| *on) {
        remove_skill(&config);
    }
    if projects.is_empty() {
        return None;
    }
    let root = main_root(Path::new(input["cwd"].as_str()?));
    let on = *projects.get(&*root.to_string_lossy())?;
    let cli = find_cli(home).filter(|_| on && graph_path(&root).is_file());
    record(home, &root, cli.is_some(), input);
    if on {
        install_skill(&config);
    }
    cli.map(|cli| hint(&cli, &root))
}

/// Refresh the graph in the background: a session must not wait for it.
pub fn refresh_in_background(home: &Path, input: &Value) {
    let Some(cwd) = input["cwd"].as_str() else {
        return;
    };
    let root = main_root(Path::new(cwd));
    if !enabled(home, &root) || find_cli(home).is_none() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut c = Command::new(exe);
    c.args(["--hook", "graphify-build"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let _ = c.spawn();
}

/// Token totals of one transcript, one count per API message.
fn add_transcript(path: &Path, messages: &mut HashMap<String, [u64; 3]>) {
    let Ok(file) = fs::File::open(path) else {
        return;
    };
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        if !line.contains("\"usage\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let (Some(id), Some(u)) = (
            v["message"]["id"].as_str(),
            v["message"]["usage"].as_object(),
        ) else {
            continue;
        };
        let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        let new = n("input_tokens") + n("cache_creation_input_tokens");
        messages.insert(
            id.into(),
            [new + n("cache_read_input_tokens"), new, n("output_tokens")],
        );
    }
}

fn session_tokens(transcript: &Path) -> Option<[u64; 3]> {
    let mut messages = HashMap::new();
    add_transcript(transcript, &mut messages);
    let subagents = transcript.with_extension("").join("subagents");
    for e in fs::read_dir(subagents).into_iter().flatten().flatten() {
        add_transcript(&e.path(), &mut messages);
    }
    (!messages.is_empty()).then(|| {
        messages
            .values()
            .fold([0; 3], |a, m| [a[0] + m[0], a[1] + m[1], a[2] + m[2]])
    })
}

/// Average token use of the logged sessions of `root`, with and without the graph.
pub fn usage(home: &Path, root: &Path) -> Usage {
    let root = root.to_string_lossy();
    let text = fs::read_to_string(log_path(home)).unwrap_or_default();
    // A resumed or compacted session is logged again; its first entry decides the arm.
    let mut sessions = BTreeMap::new();
    for e in text
        .lines()
        .filter_map(|l| serde_json::from_str::<Entry>(l).ok())
    {
        if e.root == root {
            sessions.entry(e.session.clone()).or_insert(e);
        }
    }
    let mut usage = Usage::default();
    for e in sessions.values() {
        let Some(t) = session_tokens(Path::new(&e.transcript)) else {
            continue;
        };
        let arm = if e.graph {
            &mut usage.with_graph
        } else {
            &mut usage.without_graph
        };
        arm.sessions += 1;
        arm.input += t[0];
        arm.new_input += t[1];
        arm.output += t[2];
    }
    for arm in [&mut usage.with_graph, &mut usage.without_graph] {
        let n = arm.sessions.max(1);
        arm.input /= n;
        arm.new_input /= n;
        arm.output /= n;
    }
    usage
}
