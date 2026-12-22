//! One board on two machines (the desktop and a tcon-host, synced through a folder remote):
//! every queued card, plan stream and review runs on exactly one of them.
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;

use tcon_core::agent::plans::StreamRef;
use tcon_core::agent::pump::{AgentLauncher, NullSink, pump};
use tcon_core::agent::review::{ReviewDriver, ReviewOps};
use tcon_core::agent_worktree::Integration;
use tcon_core::machine::{self, HOST};
use tcon_core::sync::engine::{DirRemote, SyncState, load_state, save_state, sync_project};
use tcon_core::tasks::{self, TaskPatch};

const MAC: &str = "mac-0000";

struct Launcher {
    me: &'static str,
    live: RefCell<HashSet<String>>,
    started: RefCell<Vec<String>>,
}

impl Launcher {
    fn new(me: &'static str) -> Self {
        Self {
            me,
            live: Default::default(),
            started: Default::default(),
        }
    }
    fn run(&self, root: &str, id: &str, what: &str) -> Result<(), String> {
        self.started.borrow_mut().push(what.to_string());
        self.live.borrow_mut().insert(id.to_string());
        tasks::update(
            root,
            id,
            TaskPatch {
                agent: Some("running".into()),
                runner: Some(self.me.into()),
                ..Default::default()
            },
        )
        .map(|_| ())
    }
}

impl AgentLauncher for Launcher {
    fn machine(&self) -> String {
        self.me.into()
    }
    fn live(&self, _: &str) -> HashSet<String> {
        self.live.borrow().clone()
    }
    fn start(&self, root: &str, id: &str) -> Result<(), String> {
        self.run(root, id, id)
    }
    fn start_stream(&self, root: &str, s: &StreamRef) -> Result<(), String> {
        self.run(root, &s.tasks[0], &s.key)
    }
}

struct Two {
    base: PathBuf,
    mac: String,
    host: String,
}

impl Two {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!("tcon-two-{}", uuid::Uuid::new_v4()));
        let mk = |n: &str| {
            let p = base.join(n);
            std::fs::create_dir_all(&p).unwrap();
            p.to_string_lossy().into_owned()
        };
        let (mac, host) = (mk("mac"), mk("host"));
        tasks::init(&mac).unwrap();
        let two = Self { base, mac, host };
        let mut st = load_state(two.mac.as_ref());
        st.host_root = two.host.clone();
        save_state(two.mac.as_ref(), &st).unwrap();
        two
    }
    fn sync(&self) {
        let mut st: SyncState = load_state(self.mac.as_ref());
        st.machine = MAC.into();
        let remote = DirRemote {
            root: self.host.clone().into(),
        };
        sync_project(self.mac.as_ref(), &remote, &mut st).unwrap();
        save_state(self.mac.as_ref(), &st).unwrap();
    }
    fn task(&self, title: &str) -> String {
        tasks::create(&self.mac, title, "", "todo").unwrap().id
    }
    fn queue(&self, id: &str, runner: Option<&str>) {
        let patch = TaskPatch {
            agent: Some("queued".into()),
            runner: runner.map(Into::into),
            ..Default::default()
        };
        tasks::update(&self.mac, id, patch).unwrap();
    }
    fn runner_of(&self, root: &str, id: &str) -> String {
        let st = tasks::load(root);
        st.tasks
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .runner()
            .into()
    }
    /// Pump both machines; returns what each started.
    fn pump(&self) -> (Vec<String>, Vec<String>) {
        let (m, h) = (Launcher::new(MAC), Launcher::new(HOST));
        pump(&self.mac, &m, &NullSink, false);
        pump(&self.host, &h, &NullSink, false);
        (m.started.take(), h.started.take())
    }
}

impl Drop for Two {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn a_card_queued_for_the_host_starts_only_there() {
    let two = Two::new();
    let (a, b) = (two.task("for the host"), two.task("for the mac"));
    two.queue(&a, Some(HOST));
    two.queue(&b, None);
    two.sync();
    assert_eq!(
        two.runner_of(&two.host, &b),
        MAC,
        "the origin was stamped on the way"
    );
    let (mac, host) = two.pump();
    assert_eq!(mac, vec![b.clone()]);
    assert_eq!(host, vec![a.clone()]);
    // The host's card arrives running; the desktop leaves it alone.
    two.sync();
    let (mac, host) = two.pump();
    assert!(mac.is_empty() && host.is_empty(), "{mac:?} {host:?}");
    let live = HashSet::new();
    let lost = tcon_core::agent::restore::restorable(&tasks::load(&two.mac), &live, &live, MAC);
    assert!(lost.is_empty());
    let all = tasks::read_tasks(&two.mac).0;
    let host_card = all.iter().find(|t| t.id == a).unwrap();
    assert!(machine::refuse_elsewhere(host_card, MAC).is_some());
    machine::take_over(&two.mac, &a, MAC).unwrap();
    assert_eq!(two.runner_of(&two.mac, &a), MAC);
}

#[test]
fn a_card_queued_on_the_host_stays_the_hosts() {
    let two = Two::new();
    let id = two.task("queued over there");
    two.sync();
    // Written by hand on the host: no `runner:`.
    let patch = TaskPatch {
        agent: Some("queued".into()),
        ..Default::default()
    };
    tasks::update(&two.host, &id, patch).unwrap();
    two.sync();
    assert_eq!(two.runner_of(&two.mac, &id), HOST);
    let (mac, host) = two.pump();
    assert!(mac.is_empty());
    assert_eq!(host, vec![id]);
}

#[test]
fn a_plan_stream_starts_on_one_machine_and_never_split() {
    let two = Two::new();
    let (a, b) = (two.task("one"), two.task("two"));
    for root in [&two.mac, &two.host] {
        let dir = PathBuf::from(root).join(".tcon/plans");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("p1.json"), format!(r#"{{"id":"p1","status":"approved","phases":[{{"id":1,"streams":[{{"id":"a","title":"A","tasks":["{a}","{b}"],"files":["x"]}}]}}]}}"#)).unwrap();
    }
    for id in [&a, &b] {
        let patch = TaskPatch {
            agent: Some("queued".into()),
            plan_keys: Some(vec![
                ("plan".into(), "p1".into()),
                ("stream".into(), "a".into()),
            ]),
            ..Default::default()
        };
        tasks::update(&two.mac, id, patch).unwrap();
    }
    // Split between the machines: nobody starts it.
    two.queue(&a, Some(HOST));
    let patch = TaskPatch {
        runner: Some(MAC.into()),
        ..Default::default()
    };
    tasks::update(&two.mac, &b, patch).unwrap();
    two.sync();
    let (mac, host) = two.pump();
    assert!(mac.is_empty() && host.is_empty(), "{mac:?} {host:?}");
    tcon_core::agent::plans::set_stream_runner(&two.mac, &a, HOST);
    two.sync();
    let (mac, host) = two.pump();
    assert!(mac.is_empty(), "{mac:?}");
    assert_eq!(host, vec!["p1-a".to_string()]);
}

struct Review {
    me: &'static str,
    started: RefCell<usize>,
}

impl ReviewOps for Review {
    fn machine(&self) -> String {
        self.me.into()
    }
    fn prepare(&self, _: &str, branches: &[String], _: &str) -> Result<Integration, String> {
        Ok(Integration {
            path: "/tmp/integration".into(),
            branch: "tcon/integration-1".into(),
            base: "main".into(),
            merged: branches.to_vec(),
            conflicts: vec![],
        })
    }
    fn start_custom(&self, _: &str, _: &str, _: &str, _: &str, _: &str) -> Result<(), String> {
        *self.started.borrow_mut() += 1;
        Ok(())
    }
    fn resume(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn land(&self, _: &str, _: &str, _: &str, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn remove_worktree(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn live(&self, _: &str) -> HashSet<String> {
        HashSet::new()
    }
}

/// How often each machine starts a review agent for one finished card, with `autoRunner`.
fn reviews(auto_runner: &str) -> (usize, usize) {
    let two = Two::new();
    let id = two.task("finished");
    let patch = TaskPatch {
        status: Some("review".into()),
        agent: Some("done".into()),
        branch: Some(format!("tcon/{id}")),
        ..Default::default()
    };
    tasks::update(&two.mac, &id, patch).unwrap();
    let mut s = tasks::load(&two.mac).board.settings;
    s.review_mode = "auto".into();
    s.auto_runner = auto_runner.into();
    tasks::save_settings(&two.mac, s).unwrap();
    two.sync();
    let run = |root: &str, me: &'static str| {
        let (driver, ops) = (
            ReviewDriver::default(),
            Review {
                me,
                started: Default::default(),
            },
        );
        driver.tick(root, &ops, &NullSink, 0, "1");
        driver.tick(root, &ops, &NullSink, 60_000, "2");
        ops.started.take()
    };
    (run(&two.mac, MAC), run(&two.host, HOST))
}

#[test]
fn only_one_machine_reviews() {
    assert_eq!(reviews(HOST), (0, 1));
    assert_eq!(reviews(MAC), (1, 0));
    // Not chosen yet: the synced desktop waits.
    assert_eq!(reviews(""), (0, 1));
}
