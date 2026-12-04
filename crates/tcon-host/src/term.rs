//! Terminals and answers on the host. A terminal is a tmux session named
//! `tcon-<project>-term-<n>` (agents keep `tcon-<project>-<task id>`), so closing a browser tab
//! never kills it and any device can attach again (`termws`). `kind` ("shell" | "claude") is kept
//! in the tmux session option `@tcon_kind`.
//!
//! Answering agents: [`detect_prompt`] finds Claude's numbered permission / question prompt in
//! the pane text; `answer` types Allow (Enter on the default option), Deny (Esc) or free text.
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use tcon_core::agent::accounts::host_accounts;
use tcon_core::tasks;

use crate::runner::{self, Runner, find_task, is_session_id, session_of};

/// A terminal nobody is attached to and nothing happened in for this long is closed.
pub const IDLE_REAP: Duration = Duration::from_secs(24 * 3600);

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TermInfo {
    /// The tmux session name; what `/api/term/ws?id=` attaches to.
    pub id: String,
    /// `shell`, `claude` or `agent` (a card's agent, see `task`).
    pub kind: String,
    /// The card id for `agent`, else "".
    pub task: String,
    /// Clients attached right now.
    pub attached: u32,
    /// Unix seconds.
    pub created: i64,
    pub activity: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Prompt {
    pub question: String,
    pub options: Vec<String>,
}

/// `tcon-<project folder>-term-`.
pub fn term_prefix(root: &str) -> String {
    let n = runner::session_name(root, "term");
    format!("{n}-")
}

/// Session names the host may attach to or send keys to: only its own (`tcon-…`), in tmux's
/// plain name alphabet, so a client can't aim at someone else's tmux session or inject a target.
pub fn valid_id(id: &str) -> bool {
    id.starts_with("tcon-")
        && id.len() <= 200
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_model(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 80
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/@[]-".contains(c))
}

/// Keys `term_send` accepts besides literal text (tmux `send-keys` names).
pub const KEYS: &[&str] = &[
    "Enter", "Escape", "Tab", "BTab", "Space", "BSpace", "Up", "Down", "Left", "Right", "C-c",
    "C-d", "C-l", "C-z",
];

impl Runner {
    fn term_info(&self, line: &str) -> Option<TermInfo> {
        let f: Vec<&str> = line.split('\t').collect();
        let [name, kind, attached, created, activity] = f[..] else {
            return None;
        };
        Some(TermInfo {
            id: name.into(),
            kind: if kind.is_empty() { "shell" } else { kind }.into(),
            task: String::new(),
            attached: attached.parse().unwrap_or(0),
            created: created.parse().unwrap_or(0),
            activity: activity.parse().unwrap_or(0),
        })
    }

    /// Every live tmux session of the host with its terminal facts, by name.
    fn sessions_info(&self) -> HashMap<String, TermInfo> {
        let fmt = "#{session_name}\t#{@tcon_kind}\t#{session_attached}\t#{session_created}\t#{session_activity}";
        self.tmux_ok(&["list-sessions", "-F", fmt])
            .unwrap_or_default()
            .lines()
            .filter_map(|l| self.term_info(l))
            .map(|t| (t.id.clone(), t))
            .collect()
    }

    /// The project's terminals and its cards' agent sessions (the ones that run).
    pub fn term_list(&self, root: &str) -> Vec<TermInfo> {
        let all = self.sessions_info();
        let prefix = term_prefix(root);
        let mut out: Vec<TermInfo> = all
            .values()
            .filter(|t| {
                t.id.strip_prefix(&prefix)
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            })
            .cloned()
            .collect();
        // Creation time is in whole seconds: terminals opened in the same second keep their
        // number order (term-1 before term-2), not the hash map's.
        out.sort_by_key(|t| {
            let n: u64 = t.id[prefix.len()..].parse().unwrap_or(u64::MAX);
            (t.created, n)
        });
        for task in tasks::load(root).tasks {
            if let Some(mut t) = all.get(&session_of(root, &task)).cloned() {
                t.kind = "agent".into();
                t.task = task.id;
                if !out.iter().any(|o| o.id == t.id) {
                    out.push(t);
                }
            }
        }
        out
    }

    /// A terminal of `root` (by id) or an agent session of one of its cards.
    pub fn term_owned(&self, root: &str, id: &str) -> bool {
        valid_id(id) && self.term_list(root).iter().any(|t| t.id == id)
    }

    /// Start a shell or a Claude session in `root`. `resume` continues a Claude session
    /// (`claude --resume <uuid>`), `account` is one of the host's Claude config dirs (`""` =
    /// default) and `model` goes to `--model`. A Claude terminal drops to a shell when Claude exits.
    pub fn term_open(
        &self,
        root: &str,
        kind: &str,
        resume: Option<&str>,
        model: Option<&str>,
        account: Option<&str>,
    ) -> Result<TermInfo, String> {
        if kind != "shell" && kind != "claude" {
            return Err(format!("unknown terminal kind: {kind}"));
        }
        if let Some(r) = resume
            && !is_session_id(r)
        {
            return Err("resume needs a Claude session id".into());
        }
        if let Some(m) = model
            && !valid_model(m)
        {
            return Err(format!("bad model name: {m}"));
        }
        let config_dir = match account.filter(|a| !a.is_empty()) {
            Some(a) if host_accounts(&self.home).iter().any(|x| x == a) => Some(a.to_string()),
            Some(a) => return Err(format!("unknown Claude account: {a}")),
            None => None,
        };
        if !Path::new(root).is_dir() {
            return Err(format!("not a folder: {root}"));
        }
        let _g = self.lock.lock();
        let live = self.live_sessions();
        let prefix = term_prefix(root);
        let n = (1u32..)
            .find(|n| !live.contains(&format!("{prefix}{n}")))
            .unwrap_or(1);
        let name = format!("{prefix}{n}");
        let mut args = vec![
            "new-session",
            "-d",
            "-s",
            &name,
            "-x",
            "120",
            "-y",
            "40",
            "-c",
            root,
        ];
        let cmd;
        if kind == "claude" {
            let resume = resume
                .map(|r| format!(" --resume {}", r.trim()))
                .unwrap_or_default();
            let c = self.claude_cmd_with(root, config_dir, model);
            // When Claude ends the terminal stays, as a login shell, so it can be started again.
            cmd = format!("{c}{resume}; exec \"${{SHELL:-/bin/sh}}\" -l");
            args.push(&cmd);
        }
        self.tmux_ok(&args)?;
        let _ = self.tmux_ok(&["set-option", "-t", &format!("={name}:"), "@tcon_kind", kind]);
        self.sessions_info()
            .remove(&name)
            .ok_or_else(|| format!("terminal {name} ended right away"))
    }

    /// Kill a terminal of `root`. Agent sessions are stopped with `agent_stop`, not here.
    pub fn term_close(&self, root: &str, id: &str) -> Result<(), String> {
        let t = self
            .term_list(root)
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("no terminal {id} in this project"))?;
        if t.kind == "agent" {
            return Err(format!("{id} is the agent of {}: use agent_stop", t.task));
        }
        self.tmux_ok(&["kill-session", "-t", &format!("={id}")])
            .map(|_| ())
    }

    /// Close terminals nobody is attached to that were idle for [`IDLE_REAP`]. Returns their ids.
    pub fn reap_terminals(&self, root: &str, idle: Duration) -> Vec<String> {
        let now = chrono::Utc::now().timestamp();
        let mut closed = vec![];
        for t in self.term_list(root) {
            let idle_for = now.saturating_sub(t.activity.max(t.created));
            if t.kind != "agent"
                && t.attached == 0
                && idle_for >= idle.as_secs() as i64
                && self.term_close(root, &t.id).is_ok()
            {
                closed.push(t.id);
            }
        }
        closed
    }

    /// Type into a terminal or an agent session: literal `text`, then the named `keys`
    /// (see [`KEYS`]), in this order.
    pub fn term_send(
        &self,
        root: &str,
        id: &str,
        text: &str,
        keys: &[String],
    ) -> Result<(), String> {
        if !self.term_owned(root, id) {
            return Err(format!("no terminal {id} in this project"));
        }
        if let Some(k) = keys.iter().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!("unknown key: {k} (allowed: {})", KEYS.join(", ")));
        }
        let target = format!("={id}:");
        if !text.is_empty() {
            self.tmux_ok(&["send-keys", "-t", &target, "-l", text])?;
        }
        for k in keys {
            self.tmux_ok(&["send-keys", "-t", &target, k])?;
        }
        Ok(())
    }

    /// The numbered prompt an agent waits on, if one is on its screen right now.
    pub fn agent_prompt(&self, root: &str, task: &str) -> Result<Option<Prompt>, String> {
        let text = self.tail(root, task, 40)?;
        Ok(detect_prompt(&text))
    }

    /// Answer an agent: `allow` / `deny` only while a prompt is showing (so a stale tap can't
    /// type into the middle of Claude's input box); any other value is typed as text + Enter.
    pub fn agent_answer(&self, root: &str, task: &str, answer: &str) -> Result<(), String> {
        let t = find_task(root, task)?;
        let id = session_of(root, &t);
        match answer {
            "allow" | "deny" => {
                if self.agent_prompt(root, task)?.is_none() {
                    return Err(format!("{task} is not waiting on a prompt right now"));
                }
                let key = if answer == "allow" { "Enter" } else { "Escape" };
                self.tmux_ok(&["send-keys", "-t", &format!("={id}:"), key])
                    .map(|_| ())
            }
            text if !text.trim().is_empty() => {
                self.tmux_ok(&["send-keys", "-t", &format!("={id}:"), "-l", text])?;
                self.tmux_ok(&["send-keys", "-t", &format!("={id}:"), "Enter"])
                    .map(|_| ())
            }
            _ => Err("empty answer".into()),
        }
    }
}

/// Find Claude Code's numbered choice prompt (permission, question) at the bottom of `text`:
/// a run of `1. …`, `2. …` option lines (the selected one may start with `❯`/`>`) with the
/// question above it, followed by at most a few footer lines such as "Esc to cancel".
pub fn detect_prompt(text: &str) -> Option<Prompt> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let opt = |l: &str| -> Option<(u32, String)> {
        let t = l.trim_start().trim_start_matches(['❯', '>', '›', '│', ' ']);
        let (n, rest) = t.split_once(". ")?;
        Some((n.parse().ok()?, rest.trim().to_string()))
    };
    // The last option line, with only footer lines (short, no option) after it.
    let last = lines.iter().rposition(|l| opt(l).is_some())?;
    if lines.len() - last > 6 {
        return None;
    }
    let mut first = last;
    while first > 0 && opt(lines[first - 1]).is_some() {
        first -= 1;
    }
    let options: Vec<String> = lines[first..=last]
        .iter()
        .filter_map(|l| opt(l))
        .map(|(_, t)| t)
        .collect();
    let nums: Vec<u32> = lines[first..=last]
        .iter()
        .filter_map(|l| opt(l))
        .map(|(n, _)| n)
        .collect();
    if nums.first() != Some(&1) || options.len() < 2 || nums.windows(2).any(|w| w[1] != w[0] + 1) {
        return None;
    }
    // It must look like Claude's chooser, not a numbered list in the output: a footer or a
    // selection marker.
    let footer = lines[last + 1..].join("\n").to_lowercase();
    let marked = lines[first..=last].iter().any(|l| l.contains('❯'));
    if !(marked || footer.contains("esc to") || footer.contains("enter to")) {
        return None;
    }
    let question = lines[..first]
        .iter()
        .rev()
        .map(|l| l.trim().trim_matches(['│', ' ']).to_string())
        .find(|l| l.ends_with('?') || l.ends_with(':'))
        .unwrap_or_default();
    Some(Prompt { question, options })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_the_hosts_own_sessions_only() {
        assert!(valid_id("tcon-app-term-1"));
        assert!(valid_id("tcon-app-T-12"));
        assert!(!valid_id("work"));
        assert!(!valid_id("tcon-x;rm -rf"));
        assert!(!valid_id("tcon-a:0.1"));
        assert!(!valid_id("=tcon-a"));
    }

    #[test]
    fn terminal_names_follow_the_project_folder() {
        assert_eq!(term_prefix("/w/my app/"), "tcon-my_app-term-");
    }

    #[test]
    fn model_names_are_checked() {
        assert!(valid_model("opus"));
        assert!(valid_model("claude-opus-5-5"));
        assert!(valid_model("sonnet[1m]"));
        assert!(!valid_model("a b"));
        assert!(!valid_model("x;y"));
        assert!(!valid_model(""));
    }

    #[test]
    fn finds_a_permission_prompt_and_ignores_plain_lists() {
        let prompt = "Some output\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don't ask again\n   3. No, and tell Claude what to do differently (esc)\n\n Esc to cancel";
        let p = detect_prompt(prompt).unwrap();
        assert_eq!(p.question, "Do you want to proceed?");
        assert_eq!(p.options.len(), 3);
        assert_eq!(p.options[0], "Yes");
        // A numbered list in normal output, nothing after it, no marker.
        assert!(detect_prompt("Steps:\n1. one\n2. two\n3. three\n$ ").is_none());
        // Text that scrolled past: the prompt is far above the bottom.
        let old = format!("{prompt}\n{}", "done\n".repeat(10));
        assert!(detect_prompt(&old).is_none());
        assert!(detect_prompt("").is_none());
    }
}
