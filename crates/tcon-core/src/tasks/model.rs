//! Task and board data types, and the task file format (frontmatter + Markdown body).
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::*;

pub(crate) const AGENT_HEADINGS: [&str; 3] = ["plan", "progress log", "verification"];

// ---------------- model ----------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub labels: Vec<String>,
    pub created: String,
    pub updated: String,
    pub agent: String,
    pub branch: String,
    pub commits: Vec<String>,
    pub pane_id: String,
    /// Tasks that must reach Review/Done before this one may start (`depends: [T-3]`).
    pub depends: Vec<String>,
    /// Git worktree the agent works in (isolation: worktree), "" = the main checkout.
    pub worktree: String,
    /// Claude session id of the agent (resume after a restart / usage limit).
    pub session: String,
    /// Frontmatter keys we don't know, kept verbatim (key, raw value).
    pub extra: Vec<(String, String)>,
    /// Body text before the agent sections.
    pub description: String,
    /// `## Plan` / `## Progress log` / `## Verification` and anything after them.
    pub sections: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub id: String,
    pub title: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BoardSettings {
    /// Old boolean form of `auto_pickup` (`true` = "ask"); read for migration, never written.
    #[serde(skip_serializing)]
    pub ask_on_todo: Option<bool>,
    /// What happens when a task enters Todo: "off" | "ask" | "auto" (queue and start).
    pub auto_pickup: String,
    /// Where a task joins the run queue: "end" | "front" | "priority".
    pub pickup_position: String,
    /// New Inbox tasks get a planning agent automatically.
    pub inbox_auto_plan: bool,
    /// Concurrent agents per board; the rest are queued.
    pub max_agents: u32,
    /// Heavy jobs (builds, tests, installs run through `tcon job --`) allowed at once on the
    /// machine; 0 = no limit. `1` is the setting for small hosts. A host's `--max-heavy-jobs`
    /// overrides it for every board.
    pub heavy_jobs: u32,
    /// MiB of free memory the queue keeps before it starts another agent:
    /// 0 = automatic (1500 on machines under 16 GB RAM), -1 = off.
    pub min_free_mem_mb: i32,
    /// "rolling" (keep max_agents busy) | "batch" (start batch_size, wait for all) |
    /// "parallel-safe" (start non-conflicting groups by the plans' Files lines).
    pub run_mode: String,
    pub batch_size: u32,
    /// Queue stopped: running agents finish, no new ones start.
    pub paused: bool,
    /// "none" | "worktree": each agent gets its own branch + git worktree.
    pub isolation: String,
    /// Shell command run in a new worktree before the agent starts (e.g. `npm ci`).
    pub worktree_setup: String,
    /// Symlink the main checkout's node_modules into new worktrees.
    pub link_node_modules: bool,
    /// Interrupted agents (app closed, machine restarted): "auto" resume | "ask".
    pub resume_interrupted: String,
    /// Switch to the next Claude account when this board's agent hits a usage limit.
    pub auto_switch_account: bool,
    /// Percent of the 5-hour usage limit automation leaves unused; -1 = global setting, 0 = off.
    pub usage_reserve_5h: i32,
    /// Same for the weekly limit.
    pub usage_reserve_weekly: i32,
    /// Continue the queue after the limit resets: "global" | "on" | "off".
    pub usage_resume: String,
    /// Review agent: "off" | "manual" (started from the Review column) | "auto" (starts when
    /// tasks arrive in Review).
    pub review_mode: String,
    /// Where a verified integration goes: "branch" (pull request) | "push-main" (push to the
    /// base branch, never forced).
    pub review_target: String,
    /// Fix tasks the review agent creates start without asking.
    pub review_auto_fix: bool,
    /// How many times a task may fail review before tCon stops sending it round again.
    pub review_rounds: u32,
    /// A one-off review run ("Start review"): acts like `auto` until nothing is left to review.
    pub review_run: bool,
    /// Landing reviewed work requests the ship agent.
    pub ship_after_review: bool,
    /// Start the ship agent once no card is in progress or in review.
    pub ship_requested: bool,
    /// "Done when…" of the run started with "Start queue" (`agent::goal`); "" = no goal run.
    pub run_goal: String,
    /// The ship agent of this goal run may merge pull requests and push. Only the user sets it.
    pub run_may_merge: bool,
    /// … and may deploy the way the goal says. Only the user sets it.
    pub run_may_deploy: bool,
    /// Card of the ship agent that checks this run's goal (set by tCon).
    pub run_goal_card: String,
    /// Share `.tcon/` via git (no `.git/info/exclude` entry).
    pub shared: bool,
    /// Machine that does auto-pickup, inbox planning, review and ship (`crate::machine`).
    pub auto_runner: String,
    /// Time window of scheduled cards, `HH:MM` local time of the machine that runs the queue;
    /// "" = no window, scheduled cards wait. An end before the start crosses midnight.
    pub schedule_start: String,
    pub schedule_end: String,
    /// Days the window starts on, 0 = Monday; empty = every day.
    pub schedule_days: Vec<u8>,
    /// Minutes an agent gets to save its work after the window closes.
    pub schedule_grace_min: u32,
}

impl Default for BoardSettings {
    fn default() -> Self {
        Self {
            ask_on_todo: None,
            auto_pickup: "off".into(),
            pickup_position: "end".into(),
            inbox_auto_plan: false,
            max_agents: 1,
            heavy_jobs: 0,
            min_free_mem_mb: 0,
            run_mode: "rolling".into(),
            batch_size: 2,
            paused: false,
            isolation: "none".into(),
            worktree_setup: String::new(),
            link_node_modules: true,
            resume_interrupted: "ask".into(),
            auto_switch_account: false,
            usage_reserve_5h: -1,
            usage_reserve_weekly: -1,
            usage_resume: "global".into(),
            review_mode: "auto".into(),
            review_target: "push-main".into(),
            review_auto_fix: false,
            review_rounds: 3,
            review_run: false,
            ship_after_review: true,
            ship_requested: false,
            run_goal: String::new(),
            run_may_merge: false,
            run_may_deploy: false,
            run_goal_card: String::new(),
            shared: false,
            auto_runner: String::new(),
            schedule_start: String::new(),
            schedule_end: String::new(),
            schedule_days: Vec::new(),
            schedule_grace_min: 5,
        }
    }
}

impl BoardSettings {
    /// Fill in defaults / migrate the old `askOnTodo` flag and clamp numbers.
    pub(crate) fn normalize(mut self) -> Self {
        if let Some(ask) = self.ask_on_todo.take()
            && ask
            && (self.auto_pickup.is_empty() || self.auto_pickup == "off")
        {
            self.auto_pickup = "ask".into();
        }
        let pick = |v: &str, allowed: &[&str]| {
            if allowed.contains(&v) {
                v.to_string()
            } else {
                allowed[0].to_string()
            }
        };
        self.auto_pickup = pick(&self.auto_pickup, &["off", "ask", "auto"]);
        self.pickup_position = pick(&self.pickup_position, &["end", "front", "priority"]);
        self.run_mode = pick(&self.run_mode, &["rolling", "batch", "parallel-safe"]);
        self.isolation = pick(&self.isolation, &["none", "worktree"]);
        self.resume_interrupted = pick(&self.resume_interrupted, &["ask", "auto"]);
        self.usage_resume = pick(&self.usage_resume, &["global", "on", "off"]);
        self.usage_reserve_5h = self.usage_reserve_5h.clamp(-1, 95);
        self.usage_reserve_weekly = self.usage_reserve_weekly.clamp(-1, 95);
        self.review_mode = pick(&self.review_mode, &["off", "manual", "auto"]);
        self.review_target = pick(&self.review_target, &["branch", "push-main"]);
        self.review_rounds = self.review_rounds.clamp(1, 10);
        self.run_goal = self.run_goal.trim().chars().take(2000).collect();
        if self.run_goal.is_empty() {
            self.run_may_merge = false;
            self.run_may_deploy = false;
            self.run_goal_card.clear();
        }
        self.max_agents = self.max_agents.clamp(1, 16);
        self.heavy_jobs = self.heavy_jobs.min(crate::jobs::MAX_SLOTS as u32);
        self.min_free_mem_mb = self.min_free_mem_mb.clamp(-1, 1_000_000);
        self.batch_size = self.batch_size.clamp(1, 16);
        for t in [&mut self.schedule_start, &mut self.schedule_end] {
            if crate::agent::window::parse_time(t).is_none() {
                t.clear();
            }
        }
        self.schedule_days.retain(|d| *d < 7);
        self.schedule_days.sort_unstable();
        self.schedule_days.dedup();
        self.schedule_grace_min = self.schedule_grace_min.min(60);
        self
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Board {
    pub version: u32,
    pub columns: Vec<Column>,
    /// column id → task ids, top to bottom. Tasks missing here are appended by creation time.
    pub order: BTreeMap<String, Vec<String>>,
    pub next_id: u32,
    pub settings: BoardSettings,
    /// Task ids waiting for an agent, in start order.
    pub run_queue: Vec<String>,
    /// Batch run mode: the ids started together in the current batch.
    pub batch: Vec<String>,
}

impl Default for Board {
    fn default() -> Self {
        let col = |id: &str, title: &str| Column {
            id: id.into(),
            title: title.into(),
        };
        Self {
            version: 1,
            columns: vec![
                col("inbox", "Inbox"),
                col("todo", "Todo"),
                col("in-progress", "In Progress"),
                col("review", "Review"),
                col("done", "Done"),
            ],
            order: BTreeMap::new(),
            next_id: 1,
            settings: BoardSettings::default(),
            run_queue: Vec::new(),
            batch: Vec::new(),
        }
    }
}

/// Everything the UI needs to render a board.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BoardState {
    pub board: Board,
    pub tasks: Vec<Task>,
    /// Effective order: every column id → its task ids.
    pub columns: BTreeMap<String, Vec<String>>,
    /// `.tcon/` exists.
    pub initialized: bool,
    /// Tasks whose file couldn't be parsed (path, error).
    pub errors: Vec<(String, String)>,
}

impl Task {
    /// The machine that runs the card (`runner:` key, see `crate::machine`), "" = not set.
    pub fn runner(&self) -> &str {
        self.extra
            .iter()
            .find(|(k, _)| k == "runner")
            .map_or("", |(_, v)| v.trim().trim_matches('"'))
    }

    /// Who the card is for (`role:` key, see [`crate::tasks::ROLES`]), "" = not set.
    pub fn role(&self) -> &str {
        self.extra
            .iter()
            .find(|(k, _)| k == "role")
            .map_or("", |(_, v)| v.trim().trim_matches('"'))
    }

    /// `window` | `paused` for a scheduled card, else "".
    pub fn schedule(&self) -> &str {
        self.extra
            .iter()
            .find(|(k, _)| k == "schedule")
            .map_or("", |(_, v)| v.trim().trim_matches('"'))
    }
}

/// Partial update of a task; `None` leaves a field unchanged.
#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskPatch {
    pub title: Option<String>,
    pub status: Option<String>,
    pub priority: Option<String>,
    pub labels: Option<Vec<String>>,
    pub agent: Option<String>,
    pub branch: Option<String>,
    pub pane_id: Option<String>,
    pub depends: Option<Vec<String>>,
    pub worktree: Option<String>,
    pub session: Option<String>,
    pub description: Option<String>,
    /// Pull request URL tCon watches until it is merged (`pr:` key, "" clears it).
    pub pr: Option<String>,
    /// `landed:` key: the review card that put this task's work on the base branch while its
    /// goal run still waits for the ship agent ("" removes it; so does leaving Review/Done).
    pub landed: Option<String>,
    /// Plan keys (`plan`, `phase`, `stream`) set in the frontmatter; an empty value removes the key.
    pub plan_keys: Option<Vec<(String, String)>>,
    /// `schedule:` key of a scheduled card (see `agent::window`); "" removes it. Queueing a
    /// card without it removes it too: it then runs as soon as there is room.
    pub schedule: Option<String>,
    /// `runner:` key: the machine that runs the card (`crate::machine`); "" removes it.
    pub runner: Option<String>,
    /// `role:` key: which roster agent does the work (`ROLES`); "" removes it.
    pub role: Option<String>,
    /// Line appended to `## Progress log`.
    pub log: Option<String>,
}

// ---------------- frontmatter ----------------

pub(crate) fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(o) => out.push(o),
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return s[1..s.len() - 1].replace("''", "'");
    }
    s.to_string()
}

/// Strip a trailing ` # comment` that isn't inside quotes.
pub(crate) fn strip_comment(s: &str) -> &str {
    let mut quote: Option<char> = None;
    let bytes: Vec<char> = s.chars().collect();
    let mut byte_idx = 0;
    let mut escaped = false;
    for (i, &c) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            byte_idx += c.len_utf8();
            continue;
        }
        match quote {
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' && (i == 0 || bytes[i - 1].is_whitespace()) => {
                return s[..byte_idx].trim_end();
            }
            None => {}
        }
        byte_idx += c.len_utf8();
    }
    s
}

/// Split `a, "b, c", d` on commas outside quotes.
pub(crate) fn split_list(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in s.chars() {
        if escaped {
            escaped = false;
            cur.push(c);
            continue;
        }
        match quote {
            Some('"') if c == '\\' => {
                escaped = true;
                cur.push(c);
            }
            Some(q) if c == q => {
                quote = None;
                cur.push(c);
            }
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            None if c == ',' => {
                out.push(std::mem::take(&mut cur));
            }
            None => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|x| unquote(&x))
        .filter(|x| !x.is_empty())
        .collect()
}

pub(crate) fn parse_list(raw: &str) -> Vec<String> {
    let t = raw.trim();
    let inner = t
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .unwrap_or(t);
    split_list(inner)
}

pub(crate) fn needs_quotes(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let first = s.chars().next().unwrap();
    s != s.trim()
        || s.contains(": ")
        || s.ends_with(':')
        || s.contains(" #")
        || s.contains('\n')
        || s.contains('"')
        || "[]{}&*!|>'%@`#,?-".contains(first)
        || matches!(
            s.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "yes" | "no" | "~"
        )
}

pub(crate) fn quote(s: &str) -> String {
    if needs_quotes(s) {
        format!(
            "\"{}\"",
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
        )
    } else {
        s.to_string()
    }
}

pub(crate) fn fmt_list(v: &[String]) -> String {
    let items: Vec<String> = v
        .iter()
        .map(|x| {
            if x.contains(',') || x.contains('[') || x.contains(']') || needs_quotes(x) {
                format!("\"{}\"", x.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                x.clone()
            }
        })
        .collect();
    format!("[{}]", items.join(", "))
}

/// Map free-form status text to a column id.
pub fn normalize_status(s: &str) -> String {
    let k = s.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    match k.as_str() {
        "" | "backlog" | "new" | "triage" | "inbox" => "inbox",
        "todo" | "to-do" | "ready" | "open" => "todo",
        "in-progress" | "inprogress" | "doing" | "wip" | "started" | "active" | "blocked" => {
            "in-progress"
        }
        "review" | "in-review" | "testing" | "qa" => "review",
        "done" | "closed" | "complete" | "completed" | "resolved" | "fixed" => "done",
        other => return other.to_string(),
    }
    .to_string()
}

pub(crate) fn is_agent_heading(line: &str) -> bool {
    let t = line.trim();
    t.strip_prefix("## ")
        .map(|h| AGENT_HEADINGS.contains(&h.trim().to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub(crate) fn split_body(body: &str) -> (String, String) {
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if is_agent_heading(line) {
            return (
                body[..offset].trim().to_string(),
                body[offset..].trim_end().to_string(),
            );
        }
        offset += line.len();
    }
    (body.trim().to_string(), String::new())
}

pub fn parse_task(text: &str, fallback_id: &str) -> Task {
    let text = text.replace("\r\n", "\n");
    let mut t = Task {
        id: fallback_id.to_string(),
        ..Default::default()
    };
    let mut body: &str = &text;
    if let Some(rest) = text.strip_prefix("---\n") {
        // Closing fence: a line that is exactly `---` (or `...`).
        let mut end = None;
        let mut off = 0;
        for line in rest.split_inclusive('\n') {
            let l = line.trim_end();
            if l == "---" || l == "..." {
                end = Some((off, off + line.len()));
                break;
            }
            off += line.len();
        }
        if let Some((fm_end, body_start)) = end {
            let fm = &rest[..fm_end];
            body = &rest[body_start..];
            let lines: Vec<&str> = fm.lines().collect();
            let mut i = 0;
            while i < lines.len() {
                let line = lines[i];
                i += 1;
                if line.trim().is_empty()
                    || line.trim_start().starts_with('#')
                    || line.starts_with(' ')
                    || line.starts_with('-')
                {
                    continue;
                }
                let Some((k, v)) = line.split_once(':') else {
                    continue;
                };
                let key = k.trim().to_string();
                let mut raw = strip_comment(v).trim().to_string();
                // YAML block list: `key:` followed by `  - item` lines.
                if raw.is_empty() {
                    let mut items = Vec::new();
                    while i < lines.len() && lines[i].trim_start().starts_with("- ") {
                        items.push(lines[i].trim_start()[2..].trim().to_string());
                        i += 1;
                    }
                    if !items.is_empty() {
                        raw = format!("[{}]", items.join(", "));
                    }
                }
                match key.as_str() {
                    "id" => t.id = unquote(&raw),
                    "title" => t.title = unquote(&raw),
                    "status" => t.status = normalize_status(&unquote(&raw)),
                    "priority" => t.priority = unquote(&raw).to_ascii_lowercase(),
                    "labels" | "tags" => t.labels = parse_list(&raw),
                    "created" => t.created = unquote(&raw),
                    "updated" => t.updated = unquote(&raw),
                    "agent" => t.agent = unquote(&raw).to_ascii_lowercase(),
                    "branch" => t.branch = unquote(&raw),
                    "commits" => t.commits = parse_list(&raw),
                    "pane" | "paneId" => t.pane_id = unquote(&raw),
                    "depends" | "dependsOn" => t.depends = parse_list(&raw),
                    "worktree" => t.worktree = unquote(&raw),
                    "session" => t.session = unquote(&raw),
                    _ => t.extra.push((key, raw)),
                }
            }
        }
    }
    let (description, sections) = split_body(body);
    t.description = description;
    t.sections = sections;
    if t.title.is_empty() {
        // No frontmatter title: use the first heading / line of the body.
        if let Some(first) = t.description.lines().find(|l| !l.trim().is_empty()) {
            t.title = first.trim_start_matches('#').trim().to_string();
        }
    }
    if t.status.is_empty() {
        t.status = "inbox".into();
    }
    if t.priority.is_empty() {
        t.priority = "none".into();
    }
    if t.agent.is_empty() {
        t.agent = "idle".into();
    }
    t
}

pub fn serialize_task(t: &Task) -> String {
    let mut s = String::from("---\n");
    let kv = |s: &mut String, k: &str, v: &str| {
        s.push_str(k);
        s.push(':');
        if !v.is_empty() {
            s.push(' ');
            s.push_str(v);
        }
        s.push('\n');
    };
    kv(&mut s, "id", &quote(&t.id));
    kv(&mut s, "title", &quote(&t.title));
    kv(&mut s, "status", &quote(&t.status));
    kv(&mut s, "priority", &quote(&t.priority));
    kv(&mut s, "labels", &fmt_list(&t.labels));
    kv(&mut s, "created", &quote(&t.created));
    kv(&mut s, "updated", &quote(&t.updated));
    kv(&mut s, "agent", &quote(&t.agent));
    kv(&mut s, "branch", &quote(&t.branch));
    kv(&mut s, "commits", &fmt_list(&t.commits));
    kv(&mut s, "pane", &quote(&t.pane_id));
    if !t.depends.is_empty() {
        kv(&mut s, "depends", &fmt_list(&t.depends));
    }
    if !t.worktree.is_empty() {
        kv(&mut s, "worktree", &quote(&t.worktree));
    }
    if !t.session.is_empty() {
        kv(&mut s, "session", &quote(&t.session));
    }
    for (k, v) in &t.extra {
        kv(&mut s, k, v);
    }
    s.push_str("---\n\n");
    if !t.description.trim().is_empty() {
        s.push_str(t.description.trim());
        s.push_str("\n\n");
    }
    if !t.sections.trim().is_empty() {
        s.push_str(t.sections.trim_end());
        s.push('\n');
    }
    s
}

pub(crate) fn default_sections(created_msg: &str) -> String {
    format!(
        "## Plan\n\n## Progress log\n{}\n\n## Verification\n",
        log_line(created_msg)
    )
}

/// Append a line at the end of the `## Progress log` section (creating it if needed).
pub fn append_log(sections: &str, line: &str) -> String {
    let lines: Vec<&str> = sections.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.trim().eq_ignore_ascii_case("## progress log"));
    match start {
        Some(si) => {
            let end = lines
                .iter()
                .enumerate()
                .skip(si + 1)
                .find(|(_, l)| l.starts_with("## "))
                .map(|(i, _)| i)
                .unwrap_or(lines.len());
            // Insert after the last non-blank line of the section.
            let mut at = end;
            while at > si + 1 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            let mut out: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
            out.insert(at, line.to_string());
            if at + 1 < out.len() && !out[at + 1].trim().is_empty() {
                out.insert(at + 1, String::new());
            }
            out.join("\n")
        }
        None => {
            let section = format!("## Progress log\n{line}\n");
            match lines
                .iter()
                .position(|l| l.trim().eq_ignore_ascii_case("## verification"))
            {
                Some(vi) => {
                    let mut out: Vec<String> = lines[..vi].iter().map(|s| s.to_string()).collect();
                    out.push(section);
                    out.extend(lines[vi..].iter().map(|s| s.to_string()));
                    out.join("\n")
                }
                None if sections.trim().is_empty() => section,
                None => format!("{}\n\n{section}", sections.trim_end()),
            }
        }
    }
}
