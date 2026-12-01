//! Bounded buffer holding the most recent output of a terminal, plus the taps of clients that
//! follow it live (host mode).
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

/// Output kept per session.
pub const RING_BYTES: usize = 256 * 1024;
/// Output chunks a tap may fall behind before it is cut off (see [`Ring::tap`]).
pub const TAP_CHUNKS: usize = 256;

#[derive(Debug, Default)]
pub struct Ring {
    buf: Vec<u8>,
    taps: Vec<SyncSender<Vec<u8>>>,
}

impl Ring {
    /// Append, dropping the oldest bytes beyond [`RING_BYTES`], and hand the chunk to every tap.
    /// Never blocks: a tap whose queue is full is dropped (its receiver sees the channel close
    /// once it has drained it, and resyncs from a fresh snapshot).
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
        if self.buf.len() > RING_BYTES {
            let cut = self.buf.len() - RING_BYTES;
            self.buf.drain(..cut);
        }
        if !self.taps.is_empty() {
            self.taps.retain(|t| match t.try_send(data.to_vec()) {
                Ok(()) => true,
                Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
            });
        }
    }

    /// The current contents and a receiver for everything pushed after them (no gap, no overlap).
    pub fn tap(&mut self, capacity: usize) -> (Vec<u8>, Receiver<Vec<u8>>) {
        let (tx, rx) = sync_channel(capacity.max(1));
        self.taps.push(tx);
        (self.buf.clone(), rx)
    }

    pub fn contents(&self) -> Vec<u8> {
        self.buf.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_newest_bytes() {
        let mut r = Ring::default();
        r.push(&vec![b'a'; RING_BYTES]);
        r.push(b"tail");
        let c = r.contents();
        assert_eq!(c.len(), RING_BYTES);
        assert!(c.ends_with(b"tail") && c.starts_with(b"aaa"));
    }

    #[test]
    fn taps_follow_without_gaps_and_a_slow_tap_is_cut_off() {
        let mut r = Ring::default();
        r.push(b"old");
        let (snap, rx) = r.tap(2);
        assert_eq!(snap, b"old");
        r.push(b"a");
        r.push(b"b");
        // Full: the push must not block; the tap is dropped instead.
        r.push(b"c");
        assert_eq!(rx.recv().unwrap(), b"a");
        assert_eq!(rx.recv().unwrap(), b"b");
        assert!(rx.recv().is_err(), "a slow tap ends and must resync");
        assert!(r.taps.is_empty());
        assert!(r.contents().ends_with(b"abc"));
    }
}
