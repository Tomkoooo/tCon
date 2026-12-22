//! Approved plans (`.tcon/plans/<id>.json`) as the queue sees them: the streams to run, in
//! phases. Lenient reader of the files `src/tasks/plan.ts` validates and writes; drafts and
//! unreadable files are ignored. The branch of a stream is `tcon/<plan>-<stream>`.
use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use super::schedule::StreamSched;
use crate::tasks::{BoardState, Task};

#[derive(Deserialize, Default)]
#[serde(default)]
struct PlanFile {
    id: String,
    status: String,
    phases: Vec<PhaseFile>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct PhaseFile {
    id: u32,
    streams: Vec<StreamFile>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct StreamFile {
    id: String,
    title: String,
    tasks: Vec<String>,
    base: String,
    files: Vec<String>,
}

/// One stream of an approved plan.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamRef {
    pub plan: String,
    pub phase: u32,
    pub stream: String,
    pub title: String,
    /// `<plan>-<stream>`
    pub key: String,
    /// `tcon/<plan>-<stream>`
    pub branch: String,
    pub tasks: Vec<String>,
    pub files: Vec<String>,
    /// Id of the stream this one builds on ("" = the base branch).
    pub base: String,
}

impl StreamRef {
    pub fn sched(&self) -> StreamSched {
        StreamSched {
            key: self.key.clone(),
            phase: self.phase,
            tasks: self.tasks.clone(),
            files: self.files.clone(),
        }
    }
}

/// Streams of every approved plan of the project, plans in id order.
pub fn approved_streams(root: &str) -> Vec<StreamRef> {
    let dir = Path::new(root).join(".tcon").join("plans");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    let mut out = vec![];
    for p in files {
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        let Ok(plan) = serde_json::from_str::<PlanFile>(&text) else {
            continue;
        };
        if plan.status != "approved" || plan.id.is_empty() {
            continue;
        }
        for ph in plan.phases {
            for s in ph.streams {
                let key = format!("{}-{}", plan.id, s.id);
                out.push(StreamRef {
                    plan: plan.id.clone(),
                    phase: ph.id,
                    stream: s.id,
                    title: s.title,
                    branch: format!("tcon/{key}"),
                    key,
                    tasks: s.tasks,
                    files: s.files,
                    base: s.base,
                });
            }
        }
    }
    out
}

/// `<plan>-<stream>` from the `plan:` and `stream:` frontmatter keys tCon writes on approval.
pub fn task_stream_key(t: &Task) -> String {
    let get = |k: &str| {
        t.extra
            .iter()
            .find(|(x, _)| x == k)
            .map(|(_, v)| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
            .unwrap_or_default()
    };
    let (plan, stream) = (get("plan"), get("stream"));
    if plan.is_empty() || stream.is_empty() {
        String::new()
    } else {
        format!("{plan}-{stream}")
    }
}

/// A plan stream moves as a whole: give the open, not yet started cards of `id`'s stream the
/// same `runner:`.
pub fn set_stream_runner(root: &str, id: &str, runner: &str) {
    let (all, _) = crate::tasks::read_tasks(root);
    let Some(key) = all.iter().find(|t| t.id == id).map(task_stream_key) else {
        return;
    };
    if key.is_empty() {
        return;
    }
    for t in all.iter().filter(|t| {
        t.id != id
            && task_stream_key(t) == key
            && !matches!(t.status.as_str(), "review" | "done")
            && matches!(t.agent.as_str(), "" | "idle" | "queued" | "failed")
            && t.runner() != runner
    }) {
        let _ = crate::tasks::update(
            root,
            &t.id,
            crate::tasks::TaskPatch {
                runner: Some(runner.to_string()),
                ..Default::default()
            },
        );
    }
}

/// Stream keys with a live agent (a `running`/`blocked` task of the stream with a terminal).
pub fn running_stream_keys(
    state: &BoardState,
    live: &std::collections::HashSet<String>,
) -> Vec<String> {
    let mut v: Vec<String> = state
        .tasks
        .iter()
        .filter(|t| matches!(t.agent.as_str(), "running" | "blocked") && live.contains(&t.id))
        .map(task_stream_key)
        .filter(|k| !k.is_empty())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Branches a stream starts from: its base stream and the unlanded branches its tasks depend on.
pub fn start_branches(refs: &[StreamRef], r: &StreamRef, tasks: &[&Task]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut add = |b: String| {
        if b != r.branch && !out.contains(&b) {
            out.push(b);
        }
    };
    if !r.base.is_empty()
        && let Some(b) = refs.iter().find(|x| x.plan == r.plan && x.stream == r.base)
    {
        add(b.branch.clone());
    }
    let owner: HashMap<&str, &StreamRef> = refs
        .iter()
        .flat_map(|x| x.tasks.iter().map(move |t| (t.as_str(), x)))
        .collect();
    for t in tasks {
        for d in &t.depends {
            match owner.get(d.as_str()) {
                Some(o) => add(o.branch.clone()),
                None => add(format!("tcon/{d}")),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_approved_plans() {
        let d = std::env::temp_dir().join(format!("tcon-plans-{}", uuid::Uuid::new_v4()));
        let p = d.join(".tcon/plans");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("p1.json"), r#"{"id":"p1","status":"approved","phases":[{"id":1,"streams":[{"id":"a","title":"A","tasks":["T-1","T-2"],"files":["src/a"]}]},{"id":2,"streams":[{"id":"b","title":"B","tasks":["T-3"],"base":"a","files":[]}]}]}"#).unwrap();
        std::fs::write(
            p.join("p2.json"),
            r#"{"id":"p2","status":"draft","phases":[]}"#,
        )
        .unwrap();
        std::fs::write(p.join("p3.json"), "not json").unwrap();
        let s = approved_streams(&d.to_string_lossy());
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].key, "p1-a");
        assert_eq!(s[0].branch, "tcon/p1-a");
        assert_eq!(s[1].phase, 2);
        let t3 = Task {
            id: "T-3".into(),
            depends: vec!["T-1".into(), "T-9".into()],
            ..Default::default()
        };
        assert_eq!(
            start_branches(&s, &s[1], &[&t3]),
            vec!["tcon/p1-a".to_string(), "tcon/T-9".to_string()]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stream_key_from_frontmatter() {
        let mut t = Task::default();
        t.extra.push(("plan".into(), "p1".into()));
        assert_eq!(task_stream_key(&t), "");
        t.extra.push(("stream".into(), "\"a\"".into()));
        assert_eq!(task_stream_key(&t), "p1-a");
    }
}
