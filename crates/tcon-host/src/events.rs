//! Live events: a file watcher on every project's `.tcon` folder (debounced per project) and a
//! broadcast channel the SSE endpoint and the agent runner publish to.
use std::collections::{HashMap, HashSet};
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

pub type Bus = broadcast::Sender<HostEvent>;

pub fn bus() -> Bus {
    broadcast::channel(256).0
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
            let _ = bus.send(board_changed(&r.to_string_lossy()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
