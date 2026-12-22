//! Heavy jobs (builds, test suites, installs) run one at a time on a small host.
//!
//! A machine-wide counting semaphore made of lock files in `~/.tcon/locks/heavy/`: slot `i` is
//! the file `slot-<i>.lock`, held with an advisory file lock (`flock`) for as long as the job
//! runs. The operating system drops the lock when the process ends, however it ends, so a
//! crashed job never leaves a slot stuck. Every project and board on the machine shares the
//! same slots. Waiting jobs poll every half second (not strictly first come, first served).
//!
//! `tcon job -- <command…>` ([`run_cli`]) waits for a slot, runs the command and frees the slot.
//! [`status`] says who holds the slots and who waits. `limit == 0` means "no limit": the
//! command runs at once without touching any file.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Most slots a limit can name (the board setting is clamped to this).
pub const MAX_SLOTS: usize = 32;
/// How often a waiting job looks for a free slot.
pub const POLL: Duration = Duration::from_millis(500);
/// Env var that carries the effective limit into agent terminals (`0` / unset = no limit).
pub const ENV_LIMIT: &str = "TCON_HEAVY_JOBS";
/// Env var naming the task an agent works on; shown as the holder of a slot.
pub const ENV_TASK: &str = "TCON_TASK";

/// Who holds or waits for a slot.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct JobInfo {
    pub pid: u32,
    /// Task id of the agent that started the job (`TCON_TASK`), if any.
    pub task: String,
    /// What runs, e.g. `cargo test --workspace`.
    pub label: String,
    /// When the job started (or began waiting), RFC 3339.
    pub since: String,
}

impl JobInfo {
    /// `T-12: cargo test` or just `cargo test`.
    pub fn describe(&self) -> String {
        if self.task.is_empty() {
            self.label.clone()
        } else {
            format!("{}: {}", self.task, self.label)
        }
    }
}

/// A job that holds a slot, as [`status`] reports it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Holder {
    pub slot: usize,
    #[serde(flatten)]
    pub job: JobInfo,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct JobsStatus {
    pub running: Vec<Holder>,
    pub waiting: Vec<JobInfo>,
}

/// `~/.tcon/locks/heavy`.
pub fn lock_dir(home: &Path) -> PathBuf {
    home.join(".tcon").join("locks").join("heavy")
}

fn slot_path(dir: &Path, i: usize) -> PathBuf {
    dir.join(format!("slot-{i}.lock"))
}

fn waiting_dir(dir: &Path) -> PathBuf {
    dir.join("waiting")
}

fn open_rw(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

/// Is `f` locked by someone else? (Takes the lock and lets go again when it is free.)
fn held_by_other(f: &File) -> bool {
    match f.try_lock() {
        Ok(()) => {
            let _ = f.unlock();
            false
        }
        Err(_) => true,
    }
}

fn read_info(path: &Path) -> Option<JobInfo> {
    let mut s = String::new();
    File::open(path).ok()?.read_to_string(&mut s).ok()?;
    serde_json::from_str(&s).ok()
}

fn write_info(f: &mut File, info: &JobInfo) {
    let json = serde_json::to_string(info).unwrap_or_default();
    let _ = f.set_len(0);
    let _ = f.rewind();
    let _ = f.write_all(json.as_bytes());
    let _ = f.flush();
}

/// A held slot; dropping it frees the slot.
#[derive(Debug)]
pub struct Guard {
    file: Option<File>,
    pub slot: Option<usize>,
}

impl Guard {
    /// The guard of an unlimited run: holds nothing.
    pub fn none() -> Self {
        Guard {
            file: None,
            slot: None,
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(f) = self.file.take() {
            let _ = f.set_len(0);
            let _ = f.unlock();
        }
    }
}

/// Take a free slot below `limit` now, or `None`. `limit == 0` always succeeds (no slot used).
pub fn try_acquire(dir: &Path, limit: usize, info: &JobInfo) -> Option<Guard> {
    if limit == 0 {
        return Some(Guard::none());
    }
    if fs::create_dir_all(dir).is_err() {
        // A host that can't write its lock folder must not stop every build: run unlimited.
        return Some(Guard::none());
    }
    for i in 0..limit.min(MAX_SLOTS) {
        let Ok(mut f) = open_rw(&slot_path(dir, i)) else {
            continue;
        };
        if f.try_lock().is_ok() {
            write_info(&mut f, info);
            return Some(Guard {
                file: Some(f),
                slot: Some(i),
            });
        }
    }
    None
}

/// A waiting job's marker file; locked while it waits so [`status`] can tell a live waiter from a
/// leftover.
struct Waiter {
    file: Option<File>,
    path: PathBuf,
}

impl Waiter {
    fn new(dir: &Path, info: &JobInfo) -> Self {
        let wd = waiting_dir(dir);
        let _ = fs::create_dir_all(&wd);
        let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
        let path = wd.join(format!("{}-{nanos}.json", info.pid));
        let file = open_rw(&path).ok().map(|mut f| {
            let _ = f.try_lock();
            write_info(&mut f, info);
            f
        });
        Waiter { file, path }
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        if let Some(f) = self.file.take() {
            let _ = f.unlock();
        }
        let _ = fs::remove_file(&self.path);
    }
}

/// Wait for a slot below `limit`. `on_wait` is called once, with the current holders, when the
/// first try fails (the "waiting for build slot" message); `poll` is the pause between tries.
pub fn acquire(
    dir: &Path,
    limit: usize,
    info: &JobInfo,
    poll: Duration,
    on_wait: &mut dyn FnMut(&JobsStatus),
) -> Guard {
    if let Some(g) = try_acquire(dir, limit, info) {
        return g;
    }
    let _waiter = Waiter::new(dir, info);
    on_wait(&status(dir));
    loop {
        std::thread::sleep(poll);
        if let Some(g) = try_acquire(dir, limit, info) {
            return g;
        }
    }
}

/// Who holds the slots and who waits, machine-wide. Stale files are ignored (and cleaned up).
pub fn status(dir: &Path) -> JobsStatus {
    let mut out = JobsStatus::default();
    for i in 0..MAX_SLOTS {
        let p = slot_path(dir, i);
        let Ok(f) = File::open(&p) else { continue };
        if held_by_other(&f)
            && let Some(job) = read_info(&p)
        {
            out.running.push(Holder { slot: i, job });
        }
    }
    if let Ok(rd) = fs::read_dir(waiting_dir(dir)) {
        for e in rd.flatten() {
            let p = e.path();
            let Ok(f) = File::open(&p) else { continue };
            if held_by_other(&f) {
                if let Some(job) = read_info(&p) {
                    out.waiting.push(job);
                }
            } else {
                let _ = fs::remove_file(&p); // its job is gone
            }
        }
    }
    out.waiting.sort_by(|a, b| a.since.cmp(&b.since));
    out
}

/// "waiting for build slot (held by T-12: cargo test)".
pub fn wait_message(s: &JobsStatus) -> String {
    let held: Vec<String> = s.running.iter().map(|h| h.job.describe()).collect();
    if held.is_empty() {
        "waiting for build slot".into()
    } else {
        format!("waiting for build slot (held by {})", held.join(", "))
    }
}

/// The limit for a `tcon job`: `--slots`, else `TCON_HEAVY_JOBS`, else the board setting
/// `heavyJobs` of the project the command runs in, else 0 (no limit).
pub fn effective_limit(slots_flag: Option<usize>, env: Option<&str>, board: u32) -> usize {
    let from_env = env.and_then(|v| v.trim().parse::<usize>().ok());
    slots_flag
        .or(from_env)
        .unwrap_or(board as usize)
        .min(MAX_SLOTS)
}

fn short(cmd: &[String]) -> String {
    let s = cmd.join(" ");
    if s.chars().count() > 80 {
        format!("{}…", s.chars().take(79).collect::<String>())
    } else {
        s
    }
}

pub const JOB_USAGE: &str = "\
tcon job: run a heavy command (build, test, install) when a slot is free

  tcon job [--label TEXT] [--slots N] -- COMMAND [ARGS...]
  tcon job status                    who holds the slots and who waits

The number of slots comes from --slots, then $TCON_HEAVY_JOBS, then the board setting
`heavyJobs`; 0 or unset means no limit (the command just runs). Exit code = the command's.
";

/// `tcon job …`: wait for a slot, run the command, free the slot. Returns the exit code.
/// `args` are the words after `job`.
pub fn run_cli(
    args: &[String],
    cwd: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
    home: &Path,
) -> i32 {
    let (mut label, mut slots) = (None, None);
    let mut i = 0;
    let mut cmd: Vec<String> = vec![];
    while i < args.len() {
        match args[i].as_str() {
            "--" => {
                cmd = args[i + 1..].to_vec();
                break;
            }
            "-h" | "--help" => {
                let _ = write!(out, "{JOB_USAGE}");
                return 0;
            }
            "--label" | "--slots" => {
                let Some(v) = args.get(i + 1) else {
                    let _ = writeln!(err, "tcon job: {} needs a value", args[i]);
                    return 2;
                };
                if args[i] == "--label" {
                    label = Some(v.clone());
                } else {
                    match v.parse::<usize>() {
                        Ok(n) => slots = Some(n),
                        Err(_) => {
                            let _ = writeln!(err, "tcon job: --slots must be a number");
                            return 2;
                        }
                    }
                }
                i += 2;
            }
            other => {
                let _ = writeln!(
                    err,
                    "tcon job: unexpected `{other}`; put the command after `--`\n{JOB_USAGE}"
                );
                return 2;
            }
        }
    }
    if cmd.is_empty() {
        let _ = write!(err, "tcon job: no command given\n{JOB_USAGE}");
        return 2;
    }
    let board = crate::tools::project_root(cwd)
        .map(|r| crate::tasks::load(&r).board.settings.heavy_jobs)
        .unwrap_or(0);
    let limit = effective_limit(slots, std::env::var(ENV_LIMIT).ok().as_deref(), board);
    let info = JobInfo {
        pid: std::process::id(),
        task: std::env::var(ENV_TASK).unwrap_or_default(),
        label: label.unwrap_or_else(|| short(&cmd)),
        since: chrono::Utc::now().to_rfc3339(),
    };
    let dir = lock_dir(home);
    let guard = acquire(&dir, limit, &info, POLL, &mut |s| {
        let _ = writeln!(err, "tcon job: {}", wait_message(s));
    });
    let code = match Command::new(&cmd[0]).args(&cmd[1..]).status() {
        Ok(st) => exit_code(&st),
        Err(e) => {
            let _ = writeln!(err, "tcon job: can't run `{}`: {e}", cmd[0]);
            127
        }
    };
    drop(guard);
    code
}

#[cfg(unix)]
fn exit_code(st: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    st.code().unwrap_or_else(|| 128 + st.signal().unwrap_or(0))
}

#[cfg(not(unix))]
fn exit_code(st: &std::process::ExitStatus) -> i32 {
    st.code().unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tcon-jobs-{name}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn info(task: &str, label: &str) -> JobInfo {
        JobInfo {
            pid: std::process::id(),
            task: task.into(),
            label: label.into(),
            since: chrono::Utc::now().to_rfc3339(),
        }
    }

    #[test]
    fn limit_zero_never_blocks() {
        let d = tmp("zero");
        let a = try_acquire(&d, 0, &info("T-1", "a")).unwrap();
        let b = try_acquire(&d, 0, &info("T-2", "b")).unwrap();
        assert!(a.slot.is_none() && b.slot.is_none());
        assert!(!d.exists(), "an unlimited run touches no files");
    }

    #[test]
    fn one_slot_is_exclusive_and_freed_on_drop() {
        let d = tmp("one");
        let a = try_acquire(&d, 1, &info("T-1", "cargo test")).unwrap();
        assert_eq!(a.slot, Some(0));
        assert!(try_acquire(&d, 1, &info("T-2", "next build")).is_none());
        let s = status(&d);
        assert_eq!(s.running.len(), 1);
        assert_eq!(s.running[0].job.describe(), "T-1: cargo test");
        drop(a);
        assert!(status(&d).running.is_empty());
        assert!(try_acquire(&d, 1, &info("T-2", "next build")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn two_slots_let_two_run() {
        let d = tmp("two");
        let a = try_acquire(&d, 2, &info("T-1", "a")).unwrap();
        let b = try_acquire(&d, 2, &info("T-2", "b")).unwrap();
        assert_eq!((a.slot, b.slot), (Some(0), Some(1)));
        assert!(try_acquire(&d, 2, &info("T-3", "c")).is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn second_job_waits_until_the_first_ends() {
        let d = tmp("wait");
        let first = try_acquire(&d, 1, &info("T-1", "cargo build")).unwrap();
        let running = std::sync::Arc::new(AtomicUsize::new(0));
        let max_seen = std::sync::Arc::new(AtomicUsize::new(0));
        let (d2, r2, m2) = (d.clone(), running.clone(), max_seen.clone());
        let msg = std::sync::Arc::new(parking_lot::Mutex::new(String::new()));
        let msg2 = msg.clone();
        let t = std::thread::spawn(move || {
            let g = acquire(
                &d2,
                1,
                &info("T-2", "npm run build"),
                Duration::from_millis(20),
                &mut |s| *msg2.lock() = wait_message(s),
            );
            let n = r2.fetch_add(1, Ordering::SeqCst) + 1;
            m2.fetch_max(n, Ordering::SeqCst);
            r2.fetch_sub(1, Ordering::SeqCst);
            drop(g);
        });
        // The waiter shows up in the status while the first job holds the slot.
        let mut seen = false;
        for _ in 0..100 {
            // The marker appears before the waiter reads who holds the slot: wait for both, or
            // the slot can be freed in between and the message names nobody.
            if status(&d).waiting.len() == 1 && !msg.lock().is_empty() {
                seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(seen, "the waiting job is listed");
        assert_eq!(running.load(Ordering::SeqCst), 0, "it has not started");
        drop(first);
        t.join().unwrap();
        assert_eq!(max_seen.load(Ordering::SeqCst), 1);
        assert_eq!(
            msg.lock().as_str(),
            "waiting for build slot (held by T-1: cargo build)"
        );
        assert!(status(&d).waiting.is_empty(), "the marker is gone");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn leftover_files_are_stale_not_held() {
        let d = tmp("stale");
        fs::create_dir_all(waiting_dir(&d)).unwrap();
        // A crashed job left its info behind; nobody holds the lock any more.
        fs::write(
            slot_path(&d, 0),
            serde_json::to_string(&info("T-9", "dead build")).unwrap(),
        )
        .unwrap();
        fs::write(
            waiting_dir(&d).join("1-1.json"),
            serde_json::to_string(&info("T-8", "dead wait")).unwrap(),
        )
        .unwrap();
        let s = status(&d);
        assert!(s.running.is_empty() && s.waiting.is_empty());
        assert!(!waiting_dir(&d).join("1-1.json").exists(), "cleaned up");
        // And the slot can be taken.
        assert!(try_acquire(&d, 1, &info("T-1", "x")).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn limit_comes_from_flag_then_env_then_board() {
        assert_eq!(effective_limit(Some(2), Some("1"), 3), 2);
        assert_eq!(effective_limit(None, Some("1"), 3), 1);
        assert_eq!(effective_limit(None, Some("junk"), 3), 3);
        assert_eq!(effective_limit(None, None, 0), 0);
        assert_eq!(effective_limit(None, Some("500"), 0), MAX_SLOTS);
    }

    #[cfg(unix)]
    #[test]
    fn cli_runs_the_command_and_returns_its_exit_code() {
        let home = tmp("cli");
        let cwd = std::env::temp_dir();
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let a: Vec<String> = ["--slots", "1", "--", "sh", "-c", "exit 7"]
            .map(String::from)
            .to_vec();
        assert_eq!(run_cli(&a, &cwd, &mut o, &mut e, &home), 7);
        // The slot is free again afterwards.
        assert!(status(&lock_dir(&home)).running.is_empty());
        let none: Vec<String> = vec!["--slots".into(), "1".into()];
        assert_eq!(run_cli(&none, &cwd, &mut o, &mut e, &home), 2);
        let _ = fs::remove_dir_all(&home);
    }
}
