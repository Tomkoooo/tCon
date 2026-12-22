//! What a device wants to be notified about: the notification kinds, per-kind switches and quiet
//! hours. The host (`tcon-host`, Web Push) and the registry tools (`notify_settings_*`) share it;
//! the desktop's list is `src/notifyKinds.ts` (a test keeps the two equal).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub struct KindInfo {
    pub kind: &'static str,
    /// On unless a device or the host turns it off.
    pub default: bool,
    pub label: &'static str,
}

/// Every notification kind. Keep in step with `src/notifyKinds.ts` (checked by a test).
pub const KINDS: &[KindInfo] = &[
    KindInfo {
        kind: "agentBlocked",
        default: true,
        label: "An agent needs you",
    },
    KindInfo {
        kind: "agentFinished",
        default: true,
        label: "An agent finished (ready for review)",
    },
    KindInfo {
        kind: "agentFailed",
        default: true,
        label: "An agent failed",
    },
    KindInfo {
        kind: "agentInterrupted",
        default: true,
        label: "An agent was interrupted",
    },
    KindInfo {
        kind: "usageLimit",
        default: true,
        label: "An agent hit a usage limit",
    },
    KindInfo {
        kind: "usageReserve",
        default: true,
        label: "The usage reserve holds the queue",
    },
    KindInfo {
        kind: "accountSwitched",
        default: true,
        label: "Claude account switched",
    },
    KindInfo {
        kind: "accountsExhausted",
        default: true,
        label: "Every Claude account is limited",
    },
    KindInfo {
        kind: "codeStale",
        default: true,
        label: "The host couldn't update a project's code",
    },
    KindInfo {
        kind: "queueStopped",
        default: true,
        label: "The queue stopped after the running agents",
    },
    KindInfo {
        kind: "queueDrained",
        default: true,
        label: "The run queue finished",
    },
    KindInfo {
        kind: "prMerged",
        default: true,
        label: "A pull request was merged",
    },
    KindInfo {
        kind: "landFailed",
        default: true,
        label: "A task couldn't land",
    },
];

pub fn kind_default(kind: &str) -> Option<bool> {
    KINDS.iter().find(|k| k.kind == kind).map(|k| k.default)
}

/// Quiet hours: minutes since midnight in the device's own time (`tz` = minutes east of UTC).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Quiet {
    pub start: u16,
    pub end: u16,
    #[serde(default)]
    pub tz: i32,
}

impl Quiet {
    /// Is `now_min` (minutes since the Unix epoch) inside the quiet window? start == end: never.
    pub fn covers(&self, now_min: i64) -> bool {
        if self.start == self.end || self.start >= 1440 || self.end >= 1440 {
            return false;
        }
        let local = (now_min + i64::from(self.tz)).rem_euclid(1440) as u16;
        if self.start < self.end {
            (self.start..self.end).contains(&local)
        } else {
            local >= self.start || local < self.end
        }
    }
}

/// What a device (or the host's defaults) changes about [`KINDS`].
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Overrides {
    #[serde(default)]
    pub kinds: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<Quiet>,
}

impl Overrides {
    /// Drop unknown kinds and impossible times.
    pub fn cleaned(mut self) -> Self {
        self.kinds.retain(|k, _| kind_default(k).is_some());
        self.quiet = self
            .quiet
            .filter(|q| q.start < 1440 && q.end < 1440 && q.tz.abs() <= 14 * 60);
        self
    }
}

/// Should a device with these settings get `kind` now? `defaults` are the host's, `own` the device's.
pub fn wanted(kind: &str, defaults: &Overrides, own: &Overrides, now_min: i64) -> bool {
    let Some(base) = kind_default(kind) else {
        return false;
    };
    let on = own
        .kinds
        .get(kind)
        .or_else(|| defaults.kinds.get(kind))
        .copied()
        .unwrap_or(base);
    let quiet = own.quiet.or(defaults.quiet);
    on && !quiet.is_some_and(|q| q.covers(now_min))
}

/// The host-wide defaults file inside a `~/.tcon` folder.
pub fn defaults_path(dir: &Path) -> PathBuf {
    dir.join("notify-settings.json")
}

pub fn load_defaults(dir: &Path) -> Overrides {
    std::fs::read_to_string(defaults_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str::<Overrides>(&t).ok())
        .unwrap_or_default()
        .cleaned()
}

pub fn save_defaults(dir: &Path, o: &Overrides) -> Result<(), String> {
    use std::io::Write;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = defaults_path(dir);
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let text = serde_json::to_string_pretty(&o.clone().cleaned()).map_err(|e| e.to_string())?;
    opts.open(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn quiet(start: u16, end: u16) -> Quiet {
        Quiet { start, end, tz: 0 }
    }

    #[test]
    fn quiet_hours_wrap_around_midnight() {
        let q = quiet(22 * 60, 7 * 60);
        assert!(q.covers(23 * 60));
        assert!(q.covers(3 * 60));
        assert!(!q.covers(12 * 60));
        assert!(!quiet(5, 5).covers(5));
        // 02:00 UTC is 22:00 the evening before in UTC-4
        let ny = Quiet {
            start: 22 * 60,
            end: 23 * 60,
            tz: -4 * 60,
        };
        assert!(ny.covers(2 * 60));
        assert!(!ny.covers(5 * 60));
    }

    #[test]
    fn device_settings_beat_host_defaults_beat_kind_defaults() {
        let mut host = Overrides::default();
        let mut own = Overrides::default();
        assert!(wanted("agentBlocked", &host, &own, 0));
        host.kinds.insert("agentBlocked".into(), false);
        assert!(!wanted("agentBlocked", &host, &own, 0));
        own.kinds.insert("agentBlocked".into(), true);
        assert!(wanted("agentBlocked", &host, &own, 0));
        assert!(!wanted("nonsense", &host, &own, 0));
        own.quiet = Some(quiet(0, 600));
        assert!(!wanted("agentBlocked", &host, &own, 60));
        assert!(wanted("agentBlocked", &host, &own, 700));
    }

    #[test]
    fn settings_are_cleaned() {
        let mut o = Overrides::default();
        o.kinds.insert("agentBlocked".into(), false);
        o.kinds.insert("bogus".into(), true);
        o.quiet = Some(Quiet {
            start: 2000,
            end: 1,
            tz: 0,
        });
        let c = o.cleaned();
        assert_eq!(c.kinds.len(), 1);
        assert!(c.quiet.is_none());
    }

    #[test]
    fn kinds_are_unique() {
        let mut seen = HashSet::new();
        assert!(KINDS.iter().all(|k| seen.insert(k.kind)));
    }

    #[test]
    fn defaults_round_trip_privately() {
        let dir = std::env::temp_dir().join(format!("tcon-notify-set-{}", std::process::id()));
        let mut o = Overrides::default();
        o.kinds.insert("queueDrained".into(), false);
        save_defaults(&dir, &o).unwrap();
        assert_eq!(load_defaults(&dir), o);
        let _ = std::fs::remove_dir_all(dir);
    }
}
