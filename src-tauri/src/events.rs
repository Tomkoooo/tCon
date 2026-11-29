//! Where live events go.
//!
//! Core code (pty, fs watchers, …) reports state changes through an [`EventSink`] instead of a
//! Tauri `AppHandle`. The desktop app plugs in [`TauriSink`] (events reach the webview). A
//! headless host will plug in a sink that broadcasts to connected remote clients as well. See
//! docs/remote-architecture.md.

use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

pub trait EventSink: Send + Sync + 'static {
    /// Broadcast to every listener.
    fn emit(&self, event: &str, payload: Value);
    /// Deliver to the main UI only (what used to be `emit_to("main", …)`).
    fn emit_to_main(&self, event: &str, payload: Value);
}

/// Shared handle passed into long-running threads.
pub type Sink = Arc<dyn EventSink>;

/// Serialize `payload` and broadcast it.
pub fn emit(sink: &dyn EventSink, event: &str, payload: &impl Serialize) {
    if let Ok(v) = serde_json::to_value(payload) {
        sink.emit(event, v);
    }
}

/// Serialize `payload` and deliver it to the main UI.
pub fn emit_to_main(sink: &dyn EventSink, event: &str, payload: &impl Serialize) {
    if let Ok(v) = serde_json::to_value(payload) {
        sink.emit_to_main(event, v);
    }
}

/// Copy of every broadcast event for host mode (src/remote): the host subscribes, filters by an
/// allowlist and forwards to paired devices. Nobody listening means no cost beyond a counter check.
pub fn tee() -> &'static tokio::sync::broadcast::Sender<(String, Value)> {
    static TEE: std::sync::OnceLock<tokio::sync::broadcast::Sender<(String, Value)>> = std::sync::OnceLock::new();
    TEE.get_or_init(|| tokio::sync::broadcast::channel(256).0)
}

/// Desktop sink: Tauri events.
pub struct TauriSink(AppHandle);

impl TauriSink {
    pub fn new(app: AppHandle) -> Sink {
        Arc::new(TauriSink(app))
    }
}

impl EventSink for TauriSink {
    fn emit(&self, event: &str, payload: Value) {
        if tee().receiver_count() > 0 {
            let _ = tee().send((event.to_string(), payload.clone()));
        }
        let _ = self.0.emit(event, payload);
    }
    fn emit_to_main(&self, event: &str, payload: Value) {
        let _ = self.0.emit_to(crate::background::MAIN_LABEL, event, payload);
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use parking_lot::Mutex;

    /// Records events, for tests.
    #[derive(Default)]
    pub struct RecordingSink(pub Mutex<Vec<(String, Value, bool)>>);

    impl EventSink for RecordingSink {
        fn emit(&self, event: &str, payload: Value) {
            self.0.lock().push((event.into(), payload, false));
        }
        fn emit_to_main(&self, event: &str, payload: Value) {
            self.0.lock().push((event.into(), payload, true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::RecordingSink;
    use super::*;

    #[test]
    fn helpers_serialize_and_route() {
        let s = RecordingSink::default();
        emit(&s, "a", &serde_json::json!({"x": 1}));
        emit_to_main(&s, "b", &"hi");
        let got = s.0.lock();
        assert_eq!(got[0], ("a".to_string(), serde_json::json!({"x": 1}), false));
        assert_eq!(got[1], ("b".to_string(), serde_json::json!("hi"), true));
    }
}
