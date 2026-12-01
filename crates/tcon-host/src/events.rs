//! Live events: a file watcher on every project's `.tcon` folder (debounced per project) and a
//! broadcast channel the SSE endpoint and the agent runner publish to.
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::broadcast;

pub const DEBOUNCE: Duration = Duration::from_millis(300);

/// One server-sent event: `event: <name>` + `data: <json>`.
#[derive(Clone, Debug, PartialEq)]
pub struct HostEvent {
    pub name: &'static str,
    pub data: Value,
}

/// An event with its journal id (the SSE `id:`). Derefs to the event, so `ev.name` works.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamped {
    /// 0 for ephemeral events (`agent.output`): not journalled, not replayed.
    pub id: u64,
    pub event: HostEvent,
}

impl std::ops::Deref for Stamped {
    type Target = HostEvent;
    fn deref(&self) -> &HostEvent {
        &self.event
    }
}

/// How many recent events a reconnecting client can catch up on.
pub const JOURNAL: usize = 1024;

/// What a (re)connecting client gets before the live events.
#[derive(Debug, PartialEq)]
pub enum Replay {
    /// A first connection: nothing to replay; `0` is the id to resume from later.
    Fresh(u64),
    /// Everything after its last id (possibly nothing).
    Events(Vec<Stamped>),
    /// Its last id is too old or from another host run: reload everything.
    Resync,
}

struct Journal {
    next: u64,
    log: VecDeque<Stamped>,
}

/// The host's event bus: a broadcast channel plus a journal of the last [`JOURNAL`] events, so
/// a client that reconnects with `Last-Event-ID` gets what it missed instead of reloading.
#[derive(Clone)]
pub struct Bus {
    tx: broadcast::Sender<Stamped>,
    journal: Arc<Mutex<Journal>>,
}

impl Bus {
    fn starting_at(first: u64) -> Self {
        Self {
            tx: broadcast::channel(1024).0,
            journal: Arc::new(Mutex::new(Journal {
                next: first.max(1),
                log: VecDeque::new(),
            })),
        }
    }

    /// Journal `ev` and publish it. Returns its id.
    pub fn send(&self, ev: HostEvent) -> u64 {
        let mut j = self.journal.lock();
        let id = j.next;
        j.next += 1;
        let s = Stamped { id, event: ev };
        if j.log.len() == JOURNAL {
            j.log.pop_front();
        }
        j.log.push_back(s.clone());
        // Under the lock, so `subscribe_since` never sees an event both replayed and live.
        let _ = self.tx.send(s);
        id
    }

    /// Publish without journalling (high-rate, only useful live: agent output).
    pub fn send_ephemeral(&self, ev: HostEvent) {
        let _ = self.tx.send(Stamped { id: 0, event: ev });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Stamped> {
        self.tx.subscribe()
    }

    /// A live receiver plus the events after `last` (the client's `Last-Event-ID`), taken
    /// atomically: every journalled event arrives exactly once, in order.
    pub fn subscribe_since(&self, last: Option<u64>) -> (Replay, broadcast::Receiver<Stamped>) {
        let j = self.journal.lock();
        let rx = self.tx.subscribe();
        let Some(last) = last else {
            return (Replay::Fresh(j.next - 1), rx);
        };
        let lo = j.log.front().map_or(j.next, |s| s.id);
        // An id from the future is from another host run (or made up); one before `lo - 1`
        // means events fell out of the journal. Either way the client must reload.
        let replay = if last >= j.next || last + 1 < lo {
            Replay::Resync
        } else {
            Replay::Events(j.log.iter().filter(|s| s.id > last).cloned().collect())
        };
        (replay, rx)
    }

    /// The id the next event gets.
    pub fn next_id(&self) -> u64 {
        self.journal.lock().next
    }
}

/// A new bus whose ids start at the current time in ms, so ids a client kept from an earlier
/// host run are never mistaken for this run's.
pub fn bus() -> Bus {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_millis() as u64);
    Bus::starting_at(now)
}

pub fn resync() -> HostEvent {
    HostEvent {
        name: "resync",
        data: json!({}),
    }
}

/// The last lines of a watched agent's terminal (see `rpc::agent_watch`).
pub fn agent_output(root: &str, id: &str, text: &str) -> HostEvent {
    HostEvent {
        name: "agent.output",
        data: json!({ "root": root, "id": id, "text": text }),
    }
}

pub fn board_changed(root: &str) -> HostEvent {
    HostEvent {
        name: "board-changed",
        data: json!({ "root": root }),
    }
}

pub fn agent(root: &str, id: &str, state: &str) -> HostEvent {
    HostEvent {
        name: "agent",
        data: json!({ "root": root, "id": id, "state": state }),
    }
}

/// Watches `<root>/.tcon` of each project it is given and sends `board-changed` 300 ms after
/// the last change in a project.
pub struct Watchers {
    watcher: Mutex<Option<RecommendedWatcher>>,
    roots: Arc<Mutex<HashSet<PathBuf>>>,
}

impl Watchers {
    pub fn start(bus: Bus) -> Arc<Self> {
        let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
        let roots: Arc<Mutex<HashSet<PathBuf>>> = Arc::default();
        let watcher = match notify::recommended_watcher(tx) {
            Ok(w) => Some(w),
            Err(e) => {
                eprintln!("tcon-host: file watching is off ({e}); boards won't push live changes");
                None
            }
        };
        let r = roots.clone();
        std::thread::spawn(move || debounce_loop(rx, r, bus));
        Arc::new(Self {
            watcher: Mutex::new(watcher),
            roots,
        })
    }

    /// Start watching `root` (canonical) if it has a `.tcon` folder and isn't watched yet.
    pub fn ensure(&self, root: &str) {
        let root = PathBuf::from(root);
        let dir = root.join(".tcon");
        if self.roots.lock().contains(&root) || !dir.is_dir() {
            return;
        }
        if let Some(w) = self.watcher.lock().as_mut() {
            match w.watch(&dir, RecursiveMode::Recursive) {
                Ok(()) => {
                    self.roots.lock().insert(root);
                }
                Err(e) => eprintln!("tcon-host: can't watch {}: {e}", dir.display()),
            }
        }
    }
}

fn root_of(roots: &HashSet<PathBuf>, path: &Path) -> Option<PathBuf> {
    roots
        .iter()
        .filter(|r| path.starts_with(r.join(".tcon")))
        .max_by_key(|r| r.as_os_str().len())
        .cloned()
}

fn debounce_loop(
    rx: mpsc::Receiver<notify::Result<notify::Event>>,
    roots: Arc<Mutex<HashSet<PathBuf>>>,
    bus: Bus,
) {
    let mut pending: HashMap<PathBuf, Instant> = HashMap::new();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(ev)) => {
                if matches!(ev.kind, notify::EventKind::Access(_)) {
                    continue;
                }
                let roots = roots.lock();
                for p in &ev.paths {
                    if let Some(r) = root_of(&roots, p) {
                        pending.insert(r, Instant::now());
                    }
                }
            }
            Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        let due: Vec<PathBuf> = pending
            .iter()
            .filter(|(_, t)| t.elapsed() >= DEBOUNCE)
            .map(|(r, _)| r.clone())
            .collect();
        for r in due {
            pending.remove(&r);
            bus.send(board_changed(&r.to_string_lossy()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(n: u64) -> HostEvent {
        HostEvent {
            name: "agent",
            data: json!({ "n": n }),
        }
    }

    #[test]
    fn replays_what_a_client_missed() {
        let b = Bus::starting_at(100);
        let ids: Vec<u64> = (0..5).map(|n| b.send(ev(n))).collect();
        assert_eq!(ids, vec![100, 101, 102, 103, 104]);
        let (r, _) = b.subscribe_since(Some(102));
        let Replay::Events(got) = r else {
            panic!("expected events")
        };
        assert_eq!(got.iter().map(|s| s.id).collect::<Vec<_>>(), vec![103, 104]);
        assert_eq!(b.subscribe_since(Some(104)).0, Replay::Events(vec![]));
        assert_eq!(b.subscribe_since(None).0, Replay::Fresh(104));
        // resuming from a fresh cursor misses nothing
        assert_eq!(b.subscribe_since(Some(104)).0, Replay::Events(vec![]));
        // the id before the first event is still a full catch-up
        let Replay::Events(all) = b.subscribe_since(Some(99)).0 else {
            panic!()
        };
        assert_eq!(all.len(), 5);
    }

    #[test]
    fn foreign_or_too_old_ids_resync() {
        let b = Bus::starting_at(100);
        for n in 0..(JOURNAL as u64 + 10) {
            b.send(ev(n));
        }
        // oldest kept is 110: 108 missed 109 for good
        assert_eq!(b.subscribe_since(Some(108)).0, Replay::Resync);
        assert!(matches!(b.subscribe_since(Some(109)).0, Replay::Events(v) if v.len() == JOURNAL));
        // an id from the future (another host run) can't be trusted
        assert_eq!(b.subscribe_since(Some(b.next_id())).0, Replay::Resync);
        let empty = Bus::starting_at(500);
        assert_eq!(empty.subscribe_since(Some(10)).0, Replay::Resync);
        assert_eq!(empty.subscribe_since(None).0, Replay::Fresh(499));
        assert_eq!(empty.subscribe_since(Some(499)).0, Replay::Events(vec![]));
    }

    #[test]
    fn live_events_follow_the_replay_without_gaps() {
        let b = Bus::starting_at(1);
        b.send(ev(0));
        let (r, mut rx) = b.subscribe_since(Some(0));
        b.send(ev(1));
        b.send_ephemeral(ev(9));
        let Replay::Events(got) = r else { panic!() };
        assert_eq!(got.len(), 1);
        assert_eq!(rx.try_recv().unwrap().id, 2);
        let eph = rx.try_recv().unwrap();
        assert_eq!((eph.id, eph.name), (0, "agent"));
        // ephemeral events are not journalled
        let Replay::Events(again) = b.subscribe_since(Some(0)).0 else {
            panic!()
        };
        assert_eq!(again.len(), 2);
    }

    #[test]
    fn maps_paths_to_the_deepest_root() {
        let roots: HashSet<PathBuf> = ["/w/a", "/w/ab"].iter().map(PathBuf::from).collect();
        assert_eq!(
            root_of(&roots, Path::new("/w/ab/.tcon/tasks/T-1.md")),
            Some(PathBuf::from("/w/ab"))
        );
        assert_eq!(
            root_of(&roots, Path::new("/w/a/.tcon/board.json")),
            Some(PathBuf::from("/w/a"))
        );
        assert_eq!(root_of(&roots, Path::new("/w/a/src/x.rs")), None);
    }
}
