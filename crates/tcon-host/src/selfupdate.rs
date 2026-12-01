//! The host's updater as seen by the server: state, `GET /api/info`, the `host_update` command
//! and the periodic check. The file work (download, verify, swap, rollback) is in [`crate::update`].
use chrono::Timelike;
use serde_json::{Value, json};

use crate::AppState;
use crate::error::ApiError;
use crate::events::HostEvent;
use crate::update::{self, Policy, Step, VERSION};

impl AppState {
    fn update_cfg(&self) -> Result<&update::Config, ApiError> {
        self.update
            .as_ref()
            .ok_or_else(|| ApiError::bad("updates are not set up on this host"))
    }

    /// `GET /api/info`: versions and update state.
    pub fn info(&self) -> Value {
        let s = self.update_state.lock().clone();
        let cfg = self.update.as_ref();
        let latest = s.latest.clone().unwrap_or_else(|| VERSION.to_string());
        json!({
            "version": VERSION,
            "latest": latest,
            "updateAvailable": s.state == "available" && update::is_newer(&latest, VERSION),
            "updateState": if cfg.is_none() { "unavailable" } else { s.state.as_str() },
            "notes": s.notes,
            "checkedAt": s.checked_at,
            "error": s.error,
            "autoUpdate": cfg.map(|c| c.policy),
            "updateWindow": cfg.and_then(|c| c.window).map(|w| w.label()),
            "previous": cfg.and_then(|c| c.install.previous_version()),
            "webVersion": self.web.as_deref().and_then(update::web_version),
            "canUpdate": cfg.is_some() && update::target_key().is_ok(),
        })
    }

    fn emit(&self, name: &'static str, data: Value) {
        let _ = self.bus.send(HostEvent { name, data });
    }

    /// Any agent that is working: an update would only restart the host (agents survive), but a
    /// person watching a running agent should not see the app flicker, so `apply` waits.
    pub fn agents_busy(&self) -> bool {
        crate::projects::list(&self.work).iter().any(|p| {
            tcon_core::tasks::load(&p.root)
                .tasks
                .iter()
                .any(|t| matches!(t.agent.as_str(), "running" | "planning"))
        })
    }

    /// Fetch the manifest and record whether a newer version exists.
    pub fn update_check(&self) -> Result<Value, ApiError> {
        let cfg = self.update_cfg()?;
        let fetched = update::fetch_manifest(&cfg.url, cfg.custom_url);
        {
            let mut s = self.update_state.lock();
            s.checked_at = Some(chrono::Utc::now().to_rfc3339());
            match fetched {
                Ok(m) => {
                    s.error = None;
                    s.latest = Some(m.version.clone());
                    s.notes = m.notes.clone();
                    if update::is_newer(&m.version, VERSION) {
                        if s.state != "available"
                            || s.manifest.as_ref().map(|x| &x.version) != Some(&m.version)
                        {
                            s.since = chrono::Utc::now().timestamp();
                        }
                        if s.state != "applying" && s.state != "updated" {
                            s.state = "available".into();
                        }
                        s.manifest = Some(m);
                    } else {
                        s.state = "up-to-date".into();
                        s.manifest = None;
                    }
                }
                Err(e) => {
                    s.error = Some(e);
                    s.state = if s.manifest.is_some() {
                        "available"
                    } else {
                        "error"
                    }
                    .into();
                }
            }
        }
        Ok(self.info())
    }

    /// Tell clients once per version that an update waits.
    fn notify_available(&self) {
        let version = {
            let mut s = self.update_state.lock();
            match (&s.manifest, &s.notified) {
                (Some(m), n) if n.as_deref() != Some(&m.version) => {
                    let v = m.version.clone();
                    s.notified = Some(v.clone());
                    v
                }
                _ => return,
            }
        };
        self.emit(
            "host.update_available",
            json!({ "version": version, "current": VERSION }),
        );
    }

    /// Download, verify and install the available version, then restart the host.
    pub fn update_apply(&self) -> Result<Value, ApiError> {
        let cfg = self.update_cfg()?;
        if update::target_key().is_err() {
            return Err(ApiError::bad(
                "no release binary for this platform; update from source",
            ));
        }
        if self.update_state.lock().manifest.is_none() {
            self.update_check()?;
        }
        let (manifest, prev_state) = {
            let mut s = self.update_state.lock();
            if s.state == "applying" || s.state == "updated" {
                return Err(ApiError::bad("an update is already in progress"));
            }
            let Some(m) = s.manifest.clone() else {
                return Err(ApiError::bad(format!(
                    "already on the latest version ({VERSION})"
                )));
            };
            let prev = std::mem::replace(&mut s.state, "applying".into());
            (m, prev)
        };
        let done = update::stage(&manifest, &cfg.install, cfg.custom_url)
            .and_then(|staged| update::swap(&cfg.install, &staged));
        if let Err(e) = done {
            let mut s = self.update_state.lock();
            s.state = prev_state;
            s.error = Some(e.clone());
            return Err(ApiError::bad(e));
        }
        self.update_state.lock().state = "updated".into();
        self.finish_update(&manifest.version);
        Ok(self.info())
    }

    /// Put the previous version back and restart.
    pub fn update_rollback(&self) -> Result<Value, ApiError> {
        let cfg = self.update_cfg()?;
        {
            let mut s = self.update_state.lock();
            if s.state == "applying" || s.state == "updated" {
                return Err(ApiError::bad("an update is already in progress"));
            }
            s.state = "applying".into();
        }
        match update::rollback(&cfg.install) {
            Ok(v) => {
                self.update_state.lock().state = "updated".into();
                self.finish_update(&v);
                Ok(self.info())
            }
            Err(e) => {
                self.update_state.lock().state = "idle".into();
                Err(ApiError::bad(e))
            }
        }
    }

    /// Announce the new version, then restart a moment later so the reply and the event go out.
    fn finish_update(&self, to: &str) {
        self.emit("host.updated", json!({ "from": VERSION, "to": to }));
        if let Some(cfg) = &self.update {
            let restart = cfg.restart;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                restart();
            });
        }
    }

    /// One round of the periodic check (see `--auto-update`).
    pub fn update_tick(&self) {
        let Some(cfg) = &self.update else { return };
        if cfg.policy == Policy::Off || self.update_check().is_err() {
            return;
        }
        let (available, since) = {
            let s = self.update_state.lock();
            (s.state == "available", s.since)
        };
        if !available {
            return;
        }
        let now = chrono::Local::now();
        let minute = now.hour() * 60 + now.minute();
        let busy = cfg.policy == Policy::Apply && self.agents_busy();
        match update::decide(cfg.policy, cfg.window, minute, busy, since, now.timestamp()) {
            Step::Nothing => {}
            Step::Notify => self.notify_available(),
            Step::Apply => {
                if let Err(e) = self.update_apply() {
                    eprintln!("tcon-host: automatic update failed: {}", e.msg);
                }
            }
        }
    }
}

/// `host_update` arguments.
#[derive(serde::Deserialize)]
pub struct UpdateArgs {
    #[serde(default)]
    pub action: Option<String>,
}

/// RPC `host_update {action: check|apply|rollback}` (default `check`).
pub fn host_update(st: &AppState, v: Value) -> Result<Value, ApiError> {
    let a: UpdateArgs =
        serde_json::from_value(v).map_err(|e| ApiError::bad(format!("bad arguments: {e}")))?;
    match a.action.as_deref().unwrap_or("check") {
        "check" => {
            let info = st.update_check()?;
            st.notify_available();
            Ok(info)
        }
        "apply" => st.update_apply(),
        "rollback" => st.update_rollback(),
        other => Err(ApiError::bad(format!(
            "action must be check, apply or rollback, not {other:?}"
        ))),
    }
}
