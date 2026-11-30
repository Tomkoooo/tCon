//! Bounded buffer holding the most recent output of a terminal.

/// Output kept per session.
pub const RING_BYTES: usize = 256 * 1024;

#[derive(Debug, Default)]
pub struct Ring {
    buf: Vec<u8>,
}

impl Ring {
    /// Append, dropping the oldest bytes beyond [`RING_BYTES`].
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
        if self.buf.len() > RING_BYTES {
            let cut = self.buf.len() - RING_BYTES;
            self.buf.drain(..cut);
        }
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
}
