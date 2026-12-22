//! Notifications from host agents: one `notify` event per state change (deduped), shown by open
//! apps from the event stream and delivered to closed ones as Web Push (see [`crate::push`]).
//!
//! [`KINDS`] is the list of everything the desktop app notifies about, with the same wording
//! (`src/notifyKinds.ts`); a test fails when the two lists drift apart.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use tcon_core::agent::pump::pending_count;
use tcon_core::tasks;

use crate::events::{Bus, HostEvent};
use crate::push::{self, Sent, Store, Subscription, Vapid};

pub use tcon_core::notify_settings::{KINDS, Overrides, Quiet, kind_default, wanted};

/// One notification, as sent in the `notify` event and in the push payload.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Notification {
    pub kind: String,
    pub root: String,
    pub project: String,
    pub task: String,
    pub title: String,
    pub body: String,
    /// Hash route that opens the card (or the board).
    pub url: String,
    /// Same tag = same notification: a push and the in-page one replace each other.
    pub tag: String,
    /// About work that runs on this host (not an agent of a desktop whose board synced here):
    /// the desktop app shows only these, it already knows about its own.
    pub host: bool,
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn route(root: &str, task: &str) -> String {
    if task.is_empty() {
        format!("/#/b/{}", enc(root))
    } else {
        format!("/#/t/{}/{}", enc(root), enc(task))
    }
}

impl Notification {
    fn new(kind: &str, root: &str, project: &str, task: &str, title: String, body: String) -> Self {
        let url = route(root, task);
        Self {
            kind: kind.into(),
            root: root.into(),
            project: project.into(),
            task: task.into(),
            tag: format!("{kind}:{root}:{task}"),
            title,
            body: body.chars().take(240).collect(),
            url,
            host: true,
        }
    }
}

#[derive(Clone, PartialEq)]
struct Snap {
    agent: String,
    status: String,
}

#[derive(Default)]
struct Seen {
    tasks: HashMap<(String, String), Snap>,
    /// Roots whose first look only seeds the state.
    roots: HashSet<String>,
    had_work: HashSet<String>,
    was_busy: HashSet<String>,
    /// Roots where an agent of this host (a tmux pane) has worked.
    own: HashSet<String>,
}

pub struct Notifier {
    dir: PathBuf,
    bus: Bus,
    seen: Mutex<Seen>,
    store: Store,
    vapid: Mutex<Option<Arc<Vapid>>>,
    /// `kind:root:task` of the last event notification, so a repeated event doesn't repeat it.
    last_event: Mutex<HashMap<String, i64>>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// A project's display name: its folder name.
fn project_name(root: &str) -> String {
    std::path::Path::new(root)
        .file_name()
        .map_or_else(|| root.to_string(), |n| n.to_string_lossy().into_owned())
}

impl Notifier {
    /// `dir` is the host's `~/.tcon`.
    pub fn new(dir: PathBuf, bus: Bus) -> Self {
        Self {
            store: Store::new(dir.join("push-subscriptions.json")),
            dir,
            bus,
            seen: Mutex::default(),
            vapid: Mutex::new(None),
            last_event: Mutex::default(),
        }
    }

    pub fn defaults(&self) -> Overrides {
        tcon_core::notify_settings::load_defaults(&self.dir)
    }

    pub fn set_defaults(&self, o: Overrides) -> Result<(), String> {
        tcon_core::notify_settings::save_defaults(&self.dir, &o)
    }

    /// The VAPID key pair, created on first use.
    pub fn vapid(&self) -> Result<Arc<Vapid>, String> {
        let mut g = self.vapid.lock();
        if let Some(v) = g.as_ref() {
            return Ok(v.clone());
        }
        let v = Arc::new(Vapid::load_or_create(&self.dir.join("push-vapid.json"))?);
        *g = Some(v.clone());
        Ok(v)
    }

    pub fn subscriptions(&self) -> Vec<Subscription> {
        self.store.load()
    }

    pub fn subscribe(&self, mut sub: Subscription) -> Result<String, String> {
        if !push::endpoint_ok(&sub.endpoint) {
            return Err("the push endpoint must be a public https address".into());
        }
        if sub.p256dh.is_empty() || sub.auth.is_empty() {
            return Err("the subscription has no keys".into());
        }
        sub.label = sub.label.chars().take(60).collect();
        sub.settings = sub.settings.cleaned();
        let id = sub.id();
        let mut all = self.store.load();
        all.retain(|s| s.endpoint != sub.endpoint);
        all.push(sub);
        self.store.save(&all)?;
        Ok(id)
    }

    pub fn unsubscribe(&self, endpoint: &str) -> Result<bool, String> {
        let mut all = self.store.load();
        let before = all.len();
        all.retain(|s| s.endpoint != endpoint);
        let removed = all.len() != before;
        if removed {
            self.store.save(&all)?;
        }
        Ok(removed)
    }

    /// Change one device's settings (`device` = [`Subscription::id`]).
    pub fn set_device(&self, device: &str, o: Overrides) -> Result<bool, String> {
        let mut all = self.store.load();
        let Some(s) = all.iter_mut().find(|s| s.id() == device) else {
            return Ok(false);
        };
        s.settings = o.cleaned();
        self.store.save(&all)?;
        Ok(true)
    }

    /// Publish the `notify` event and push it to the devices that want it.
    pub fn send(&self, n: Notification) {
        let ev = json!({
            "kind": n.kind, "root": n.root, "project": n.project, "task": n.task,
            "title": n.title, "body": n.body, "url": n.url, "tag": n.tag, "at": now_ms(),
            "host": n.host,
        });
        self.bus.send(HostEvent {
            name: "notify",
            data: ev,
        });
        self.deliver(&n, false);
    }

    /// Push to every device (`force`: ignore their settings, for tests). Returns how many pushes
    /// were handed to a push service.
    pub fn deliver(&self, n: &Notification, force: bool) -> usize {
        let subs = self.store.load();
        if subs.is_empty() {
            return 0;
        }
        let defaults = self.defaults();
        let now_min = now_ms() / 60_000;
        let targets: Vec<Subscription> = subs
            .into_iter()
            .filter(|s| force || wanted(&n.kind, &defaults, &s.settings, now_min))
            .collect();
        if targets.is_empty() {
            return 0;
        }
        let Ok(vapid) = self.vapid() else { return 0 };
        let payload = json!({
            "title": n.title, "body": n.body, "url": n.url, "tag": n.tag, "kind": n.kind,
        })
        .to_string();
        let mut sent = 0;
        let mut gone = vec![];
        std::thread::scope(|sc| {
            let jobs: Vec<_> = targets
                .iter()
                .map(|s| {
                    let (v, p) = (vapid.clone(), payload.as_bytes());
                    sc.spawn(move || push::send(&v, s, p))
                })
                .collect();
            for (s, j) in targets.iter().zip(jobs) {
                match j.join() {
                    Ok(Sent::Ok) => sent += 1,
                    Ok(Sent::Gone) => gone.push(s.endpoint.clone()),
                    Ok(Sent::Failed(why)) => eprintln!("tcon-host: push to {}: {why}", s.id()),
                    Err(_) => {}
                }
            }
        });
        if !gone.is_empty() {
            let mut all = self.store.load();
            all.retain(|s| !gone.contains(&s.endpoint));
            let _ = self.store.save(&all);
        }
        sent
    }

    /// A test notification to every device (and open apps), whatever their settings.
    pub fn test(&self) -> usize {
        let n = Notification::new(
            "test",
            "",
            "tCon",
            "",
            "tCon test notification".into(),
            "Notifications from this host work.".into(),
        );
        self.bus.send(HostEvent {
            name: "notify",
            data: json!({
                "kind": n.kind, "root": n.root, "project": n.project, "task": n.task,
                "title": n.title, "body": n.body, "url": "/#/", "tag": format!("test:{}", now_ms()),
                "host": true,
                "at": now_ms(),
            }),
        });
        self.deliver(
            &Notification {
                url: "/#/".into(),
                ..n
            },
            true,
        )
    }

    /// Look at a project's board and notify what changed since the last look. The first look
    /// at a project only records its state.
    pub fn observe(&self, root: &str) {
        let state = tasks::load(root);
        if !state.initialized {
            return;
        }
        let name = project_name(root);
        let mut out: Vec<Notification> = vec![];
        {
            let mut seen = self.seen.lock();
            let first = seen.roots.insert(root.to_string());
            let mut busy = 0;
            for t in &state.tasks {
                let now = Snap {
                    agent: t.agent.clone(),
                    status: t.status.clone(),
                };
                if matches!(t.agent.as_str(), "running" | "blocked" | "planning") {
                    busy += 1;
                    if t.pane_id.starts_with("tmux:") {
                        seen.own.insert(root.to_string());
                    }
                }
                let key = (root.to_string(), t.id.clone());
                let was = seen.tasks.insert(key, now.clone());
                let Some(was) = was.filter(|_| !first) else {
                    continue;
                };
                if was == now {
                    continue;
                }
                let n = |kind: &str, title: String| {
                    Notification::new(kind, root, &name, &t.id, title, t.title.clone())
                };
                let before = out.len();
                if was.agent != now.agent {
                    match now.agent.as_str() {
                        "blocked" => {
                            out.push(n("agentBlocked", format!("{name} · {} needs you", t.id)))
                        }
                        "failed" => out.push(n("agentFailed", format!("{name} · {} failed", t.id))),
                        "interrupted" => out.push(Notification::new(
                            "agentInterrupted",
                            root,
                            &name,
                            &t.id,
                            format!("{name} · {} was interrupted", t.id),
                            format!("{} — resume it from the board.", t.title),
                        )),
                        "limited" => out.push(Notification::new(
                            "usageLimit",
                            root,
                            &name,
                            &t.id,
                            format!("{name} · usage limit"),
                            format!("{} paused. It continues when the limit resets.", t.id),
                        )),
                        "done" if matches!(was.agent.as_str(), "running" | "blocked") => {
                            out.push(n(
                                "agentFinished",
                                format!("{name} · {} is ready for review", t.id),
                            ))
                        }
                        _ => {}
                    }
                } else if now.status == "review"
                    && was.status != "review"
                    && !out
                        .iter()
                        .any(|o| o.task == t.id && o.kind == "agentFinished")
                {
                    out.push(n(
                        "agentFinished",
                        format!("{name} · {} is ready for review", t.id),
                    ));
                }
                for n in &mut out[before..] {
                    n.host = t.pane_id.starts_with("tmux:");
                }
            }
            let waiting = pending_count(&state, tcon_core::machine::HOST);
            let paused = state.board.settings.paused;
            // Only cards that had to wait make a queue: one agent on its own is not one.
            if waiting > 0 {
                seen.had_work.insert(root.to_string());
            }
            if busy > 0 {
                seen.was_busy.insert(root.to_string());
            } else if !first && seen.was_busy.remove(root) && paused {
                out.push(Notification::new(
                    "queueStopped",
                    root,
                    &name,
                    "",
                    format!("{name} · Queue stopped — {waiting} waiting"),
                    "The running agents have finished.".into(),
                ));
            }
            if busy == 0 && waiting == 0 && !paused && !first && seen.had_work.remove(root) {
                out.push(Notification::new(
                    "queueDrained",
                    root,
                    &name,
                    "",
                    format!("{name} · run queue finished"),
                    "Every queued task has been worked on.".into(),
                ));
            }
            for n in out.iter_mut().filter(|n| n.task.is_empty()) {
                n.host = seen.own.contains(root);
            }
        }
        for n in out {
            self.send(n);
        }
    }

    /// Notifications for engine events that aren't board changes. `None`: not one of them.
    pub fn from_event(&self, name: &str, d: &Value) -> Option<Notification> {
        let s = |k: &str| d[k].as_str().unwrap_or("").to_string();
        let root = s("root");
        let project = project_name(&root);
        let n = match name {
            "queue.held" => Notification::new(
                "usageReserve",
                &root,
                &project,
                "",
                format!("{project} · usage reserve"),
                format!(
                    "{}. {}",
                    s("reason"),
                    if d["resume"].as_bool().unwrap_or(false) {
                        "The queue continues once the limit resets."
                    } else {
                        "The queue is stopped; resume it when you want."
                    }
                ),
            ),
            "account.switched" => Notification::new(
                "accountSwitched",
                &root,
                &project,
                "",
                "Claude account switched".into(),
                format!(
                    "{} hit its usage limit. New sessions and limited agents now use {}.",
                    s("from"),
                    s("to")
                ),
            ),
            "account.exhausted" => Notification::new(
                "accountsExhausted",
                &root,
                &project,
                "",
                "Every Claude account is limited".into(),
                "Agents wait for the first reset; switch accounts by hand when one is free.".into(),
            ),
            "review.landed" => {
                let id = s("id");
                let msg = s("message");
                if msg.to_lowercase().contains("opened") {
                    Notification::new(
                        "agentFinished",
                        &root,
                        &project,
                        &id,
                        format!("{project} · {id} pull request opened"),
                        msg,
                    )
                } else {
                    Notification::new(
                        "prMerged",
                        &root,
                        &project,
                        "",
                        format!("{project} · pull request merged"),
                        format!("{id} moved to Done and cleaned up."),
                    )
                }
            }
            "code.stale" => {
                let mut n = Notification::new(
                    "codeStale",
                    &root,
                    &project,
                    "",
                    format!("{project} · code not updated"),
                    s("message"),
                );
                n.host = true;
                n
            }
            "review.landing_failed" => {
                let id = s("id");
                Notification::new(
                    "landFailed",
                    &root,
                    &project,
                    &id,
                    format!("{project} · {id} couldn't land"),
                    s("error"),
                )
            }
            _ => return None,
        };
        // The same event twice within a minute (a retry loop) notifies once.
        let key = format!("{}|{}", n.tag, n.body);
        let now = now_ms();
        let mut last = self.last_event.lock();
        last.retain(|_, t| now - *t < 60_000);
        if last.insert(key, now).is_some() {
            return None;
        }
        Some(n)
    }

    /// Follow the event bus until it closes: every board or engine event may mean a notification.
    pub fn run(self: Arc<Self>) {
        let mut rx = self.bus.subscribe();
        loop {
            let ev = match rx.blocking_recv() {
                Ok(ev) => ev,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            };
            if ev.id == 0 || ev.name == "notify" {
                continue;
            }
            let root = ev.data["root"].as_str().unwrap_or("").to_string();
            if root.is_empty() {
                continue;
            }
            if let Some(n) = self.from_event(ev.name, &ev.data) {
                self.send(n);
            }
            self.observe(&root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_links_open_the_card() {
        assert_eq!(route("/work/my app", "T-1"), "/#/t/%2Fwork%2Fmy%20app/T-1");
        assert_eq!(route("/work/a", ""), "/#/b/%2Fwork%2Fa");
    }

    fn work_board() -> (PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("tcon-notify-{}", uuid::Uuid::new_v4()));
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        let root = proj.canonicalize().unwrap().to_string_lossy().into_owned();
        tasks::init(&root).unwrap();
        (dir, root)
    }

    fn events_of(
        rx: &mut tokio::sync::broadcast::Receiver<crate::events::Stamped>,
    ) -> Vec<(String, String)> {
        let mut v = vec![];
        while let Ok(ev) = rx.try_recv() {
            if ev.name == "notify" {
                v.push((
                    ev.data["kind"].as_str().unwrap().to_string(),
                    ev.data["task"].as_str().unwrap().to_string(),
                ));
            }
        }
        v
    }

    fn set_agent(root: &str, id: &str, agent: &str) {
        tasks::update(
            root,
            id,
            tasks::TaskPatch {
                agent: Some(agent.into()),
                ..Default::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn each_state_change_notifies_once() {
        let (dir, root) = work_board();
        let bus = crate::events::bus();
        let mut rx = bus.subscribe();
        let n = Notifier::new(dir.join("home"), bus);
        let t = tasks::create(&root, "Fix it", "", "in-progress").unwrap();
        n.observe(&root); // first look: seeds
        set_agent(&root, &t.id, "running");
        n.observe(&root);
        assert!(events_of(&mut rx).is_empty());
        set_agent(&root, &t.id, "blocked");
        n.observe(&root);
        n.observe(&root); // nothing changed: nothing sent
        assert_eq!(
            events_of(&mut rx),
            vec![("agentBlocked".into(), t.id.clone())]
        );
        set_agent(&root, &t.id, "running");
        set_agent(&root, &t.id, "failed");
        n.observe(&root);
        assert_eq!(
            events_of(&mut rx),
            vec![("agentFailed".into(), t.id.clone())]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finishing_notifies_once_even_when_agent_and_status_change_together() {
        let (dir, root) = work_board();
        let bus = crate::events::bus();
        let mut rx = bus.subscribe();
        let n = Notifier::new(dir.join("home"), bus);
        let t = tasks::create(&root, "Ship it", "", "in-progress").unwrap();
        set_agent(&root, &t.id, "running");
        n.observe(&root);
        tasks::update(
            &root,
            &t.id,
            tasks::TaskPatch {
                agent: Some("done".into()),
                status: Some("review".into()),
                ..Default::default()
            },
        )
        .unwrap();
        n.observe(&root);
        // a card that never waited in the queue is not a finished queue
        assert_eq!(
            events_of(&mut rx),
            vec![("agentFinished".into(), t.id.clone())]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn queue_finishes_only_after_the_last_waiting_card() {
        for (waiting_as, stream) in [("queued", true), ("queued", false), ("limited", false)] {
            let (dir, root) = work_board();
            let bus = crate::events::bus();
            let mut rx = bus.subscribe();
            let n = Notifier::new(dir.join("home"), bus);
            let card = |title: &str, agent: &str| {
                let t = tasks::create(&root, title, "", "in-progress").unwrap();
                if stream {
                    let file = PathBuf::from(&root).join(format!(".tcon/tasks/{}.md", t.id));
                    let text = std::fs::read_to_string(&file).unwrap();
                    let text = text.replacen("---\n", "---\nplan: p1\nstream: a\n", 1);
                    std::fs::write(&file, text).unwrap();
                }
                set_agent(&root, &t.id, agent);
                t.id
            };
            let first = card("First", "running");
            let second = card("Second", waiting_as);
            n.observe(&root);
            let finish = |id: &str| {
                let patch = tasks::TaskPatch {
                    agent: Some("done".into()),
                    status: Some("review".into()),
                    ..Default::default()
                };
                tasks::update(&root, id, patch).unwrap();
                n.observe(&root);
            };
            finish(&first);
            assert_eq!(events_of(&mut rx), vec![("agentFinished".into(), first)]);
            set_agent(&root, &second, "running");
            n.observe(&root);
            finish(&second);
            assert_eq!(
                events_of(&mut rx),
                vec![
                    ("agentFinished".into(), second),
                    ("queueDrained".into(), String::new())
                ]
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn repeated_engine_events_notify_once() {
        let n = Notifier::new(
            std::env::temp_dir().join("tcon-notify-none"),
            crate::events::bus(),
        );
        let d = json!({ "root": "/w/p", "id": "T-1", "error": "conflict" });
        assert_eq!(
            n.from_event("review.landing_failed", &d).unwrap().kind,
            "landFailed"
        );
        assert!(n.from_event("review.landing_failed", &d).is_none());
        assert!(n.from_event("agent", &d).is_none());
    }
}
