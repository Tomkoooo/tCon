//! Terminal sharing: a tap on every pty's output.
//!
//! The pty reader thread pushes each chunk here. The hub keeps the last [`REPLAY_BYTES`] per pane
//! (so a device that attaches later sees the current screen, not a blank one) and fans the chunk
//! out through a bounded `broadcast` channel. A slow device lags and loses the oldest chunks; the
//! pty thread never waits for anyone. A lagging device is resynchronized from the replay buffer.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Output kept per pane for devices that attach later.
pub const REPLAY_BYTES: usize = 128 * 1024;
/// Chunks a subscriber may fall behind before it starts losing the oldest ones.
pub const QUEUE_CHUNKS: usize = 256;

struct Pane {
    replay: Vec<u8>,
    tx: broadcast::Sender<Arc<Vec<u8>>>,
}

#[derive(Default)]
pub struct PaneHub {
    panes: Mutex<HashMap<String, Pane>>,
}

/// What a device gets when it attaches: the screen so far, then everything after it.
pub struct Attached {
    pub replay: Vec<u8>,
    pub rx: broadcast::Receiver<Arc<Vec<u8>>>,
}

impl PaneHub {
    /// Called by the pty reader thread for every chunk of output. Never blocks.
    pub fn push(&self, pane: &str, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let mut panes = self.panes.lock();
        let p = panes.entry(pane.to_string()).or_insert_with(|| Pane { replay: Vec::new(), tx: broadcast::channel(QUEUE_CHUNKS).0 });
        p.replay.extend_from_slice(data);
        // Trim in bigger steps than one chunk so this stays cheap on a busy pane.
        if p.replay.len() > REPLAY_BYTES * 2 {
            let cut = p.replay.len() - REPLAY_BYTES;
            p.replay.drain(..cut);
        }
        // No receivers is not an error: nobody is watching.
        let _ = p.tx.send(Arc::new(data.to_vec()));
    }

    /// Replay + live stream, taken under one lock so no chunk is lost or doubled in between.
    pub fn attach(&self, pane: &str) -> Option<Attached> {
        let panes = self.panes.lock();
        let p = panes.get(pane)?;
        let start = p.replay.len().saturating_sub(REPLAY_BYTES);
        Some(Attached { replay: p.replay[start..].to_vec(), rx: p.tx.subscribe() })
    }

    /// The pane's session ended: subscribers see the channel close.
    pub fn remove(&self, pane: &str) {
        self.panes.lock().remove(pane);
    }

    pub fn list(&self) -> Vec<String> {
        let mut v: Vec<String> = self.panes.lock().keys().cloned().collect();
        v.sort();
        v
    }
}

/// Binary frame sent to a device: `[pane id length: u8][pane id][bytes]`.
pub fn frame(pane: &str, data: &[u8]) -> Vec<u8> {
    let id = pane.as_bytes();
    let id = &id[..id.len().min(255)];
    let mut v = Vec::with_capacity(1 + id.len() + data.len());
    v.push(id.len() as u8);
    v.extend_from_slice(id);
    v.extend_from_slice(data);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_attach_gets_the_replay_then_live_output() {
        let hub = PaneHub::default();
        hub.push("p", b"hello ");
        let mut a = hub.attach("p").unwrap();
        assert_eq!(a.replay, b"hello ");
        hub.push("p", b"world");
        assert_eq!(&**a.rx.try_recv().as_ref().unwrap(), b"world");
        assert!(hub.attach("other").is_none());
    }

    #[test]
    fn replay_is_bounded() {
        let hub = PaneHub::default();
        let chunk = vec![b'x'; 64 * 1024];
        for _ in 0..10 {
            hub.push("p", &chunk);
        }
        let a = hub.attach("p").unwrap();
        assert!(a.replay.len() <= REPLAY_BYTES, "{}", a.replay.len());
        assert!(a.replay.len() > REPLAY_BYTES / 2);
    }

    #[test]
    fn a_slow_subscriber_loses_old_output_and_never_blocks_the_pty() {
        let hub = PaneHub::default();
        hub.push("p", b"first");
        let mut a = hub.attach("p").unwrap();
        for i in 0..(QUEUE_CHUNKS * 3) {
            hub.push("p", format!("{i};").as_bytes()); // returns immediately even though nobody reads
        }
        match a.rx.try_recv() {
            Err(broadcast::error::TryRecvError::Lagged(n)) => assert!(n > 0),
            other => panic!("expected lag, got {other:?}"),
        }
        // After the lag notice the newest chunks are still delivered.
        assert!(a.rx.try_recv().is_ok());
    }

    #[test]
    fn removing_a_pane_closes_subscribers() {
        let hub = PaneHub::default();
        hub.push("p", b"x");
        let mut a = hub.attach("p").unwrap();
        hub.remove("p");
        assert!(matches!(a.rx.try_recv(), Err(broadcast::error::TryRecvError::Closed)));
        assert!(hub.list().is_empty());
    }

    #[test]
    fn frames_carry_the_pane_id() {
        let f = frame("abc", b"\x1b[0m");
        assert_eq!(f[0], 3);
        assert_eq!(&f[1..4], b"abc");
        assert_eq!(&f[4..], b"\x1b[0m");
    }
}
