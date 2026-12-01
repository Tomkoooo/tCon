//! Memory guard for small hosts: the pump doesn't start another agent while little memory is
//! free (`minFreeMemMb`). Pure parts here; the launcher supplies the numbers
//! ([`AgentLauncher::memory`](super::pump::AgentLauncher::memory)).

/// Memory of the machine, in MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemInfo {
    pub total_mb: u64,
    /// Memory that can be given to programs without swapping (`MemAvailable`).
    pub available_mb: u64,
}

/// Hosts with less RAM than this keep [`DEFAULT_MIN_FREE_MB`] free by default.
pub const SMALL_HOST_MB: u64 = 16 * 1024;
pub const DEFAULT_MIN_FREE_MB: u64 = 1500;

/// Read `MemTotal` and `MemAvailable` from the text of `/proc/meminfo`.
pub fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let kb = |key: &str| -> Option<u64> {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|r| r.trim_start_matches(':').split_whitespace().next())
            .and_then(|n| n.parse::<u64>().ok())
    };
    Some(MemInfo {
        total_mb: kb("MemTotal")? / 1024,
        available_mb: kb("MemAvailable")? / 1024,
    })
}

/// The machine's memory now: `/proc/meminfo` on Linux, the system API elsewhere.
pub fn read() -> Option<MemInfo> {
    if let Ok(t) = std::fs::read_to_string("/proc/meminfo")
        && let Some(m) = parse_meminfo(&t)
    {
        return Some(m);
    }
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    let total = sys.total_memory() / (1024 * 1024);
    (total > 0).then(|| MemInfo {
        total_mb: total,
        available_mb: sys.available_memory() / (1024 * 1024),
    })
}

/// The board setting as a number of MiB to keep free: `setting` < 0 = guard off, 0 = automatic
/// ([`DEFAULT_MIN_FREE_MB`] on hosts under 16 GB, else off), > 0 = that many MiB.
pub fn min_free_mb(setting: i32, total_mb: u64) -> u64 {
    match setting {
        s if s < 0 => 0,
        0 if total_mb < SMALL_HOST_MB => DEFAULT_MIN_FREE_MB,
        0 => 0,
        s => s as u64,
    }
}

/// Why no agent starts now, or `None` when memory is fine.
pub fn hold_reason(setting: i32, mem: MemInfo) -> Option<String> {
    let min = min_free_mb(setting, mem.total_mb);
    (min > 0 && mem.available_mb < min).then(|| {
        format!(
            "Waiting for memory: {} MB free, {} MB needed to start another agent",
            mem.available_mb, min
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROC: &str = "MemTotal:        4035632 kB\nMemFree:          200000 kB\nMemAvailable:    1024000 kB\nBuffers: 1 kB\n";

    #[test]
    fn parses_proc_meminfo() {
        assert_eq!(
            parse_meminfo(PROC),
            Some(MemInfo {
                total_mb: 3941,
                available_mb: 1000
            })
        );
        assert_eq!(parse_meminfo("MemTotal: 1 kB\n"), None);
    }

    #[test]
    fn small_hosts_keep_memory_free_by_default() {
        assert_eq!(min_free_mb(0, 4096), DEFAULT_MIN_FREE_MB);
        assert_eq!(min_free_mb(0, 32 * 1024), 0);
        assert_eq!(min_free_mb(-1, 4096), 0);
        assert_eq!(min_free_mb(800, 64 * 1024), 800);
    }

    #[test]
    fn holds_only_below_the_minimum() {
        let low = parse_meminfo(PROC).unwrap();
        let why = hold_reason(0, low).unwrap();
        assert!(
            why.contains("1000 MB free") && why.contains("1500 MB"),
            "{why}"
        );
        assert!(hold_reason(-1, low).is_none());
        assert!(hold_reason(900, low).is_none());
        let roomy = MemInfo {
            total_mb: 4096,
            available_mb: 3000,
        };
        assert!(hold_reason(0, roomy).is_none());
    }
}
