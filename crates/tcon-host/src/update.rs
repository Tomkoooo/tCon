//! Self-update of the host: find a newer release, download and verify it, swap the binary and
//! the web app, and keep the previous version for a rollback. See `docs/self-hosting/updating.md`.
//!
//! Releases publish `host-latest.json` (`.github/workflows/release.yml`): the version and, per
//! platform, a URL + sha256 for the `tcon-host` binary, plus one `web` archive (`tcon-web.tar.gz`,
//! the built phone app). The manifest comes over HTTPS from the project's GitHub release, and
//! every download is checked against the sha256 in it (no extra signing secret).
//!
//! Files are fetched with `curl` and unpacked with `tar` (both on every supported host), so the
//! host needs no TLS stack of its own. A swap prepares everything next to its target first and
//! only then renames, so a failed update leaves the old version running.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The release manifest of the newest tCon release.
pub const DEFAULT_URL: &str =
    "https://github.com/Tomkoooo/tCon/releases/latest/download/host-latest.json";
/// Exit code after an update: the supervisor (launchd `KeepAlive`, systemd `Restart=always`)
/// starts the new version.
pub const RESTART_CODE: i32 = 75;
/// How long an automatic update may wait for busy agents before it only notifies.
pub const MAX_WAIT_SECS: i64 = 24 * 3600;

/// The version this binary was built as.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    /// `linux-x86_64`, `linux-aarch64`, `darwin-universal` and `web`.
    pub assets: HashMap<String, Asset>,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let m: Manifest =
            serde_json::from_str(text).map_err(|e| format!("bad update manifest: {e}"))?;
        if Version::parse(&m.version).is_none() {
            return Err(format!("update manifest: bad version {:?}", m.version));
        }
        for (k, a) in &m.assets {
            let hex_ok = a.sha256.len() == 64 && a.sha256.bytes().all(|b| b.is_ascii_hexdigit());
            if !hex_ok {
                return Err(format!("update manifest: bad sha256 for {k}"));
            }
            if a.url.is_empty() {
                return Err(format!("update manifest: no url for {k}"));
            }
        }
        Ok(m)
    }
}

/// The manifest key of the binary for this machine.
pub fn target_key() -> Result<String, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", _) => Ok("darwin-universal".into()),
        ("linux", "x86_64") => Ok("linux-x86_64".into()),
        ("linux", "aarch64") => Ok("linux-aarch64".into()),
        (os, arch) => Err(format!(
            "no tcon-host release for {os}/{arch}; use `tcon-host update --from-source <repo>`"
        )),
    }
}

/// A SemVer version (`0.4.0-alpha.3`), ordered as SemVer says: a prerelease is older than its
/// release, numeric identifiers compare as numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<String>,
}

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches('v');
        let s = s.split('+').next()?;
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, p.split('.').map(str::to_string).collect()),
            None => (s, vec![]),
        };
        let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
        let v = Version {
            core: [it.next()??, it.next()??, it.next()??],
            pre,
        };
        (it.next().is_none() && v.pre.iter().all(|p| !p.is_empty())).then_some(v)
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering::*;
        self.core.cmp(&o.core).then_with(|| {
            match (self.pre.is_empty(), o.pre.is_empty()) {
                (true, true) => return Equal,
                (true, false) => return Greater,
                (false, true) => return Less,
                _ => {}
            }
            for (a, b) in self.pre.iter().zip(&o.pre) {
                let ord = match (a.parse::<u64>(), b.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Less,
                    (Err(_), Ok(_)) => Greater,
                    _ => a.cmp(b),
                };
                if ord != Equal {
                    return ord;
                }
            }
            self.pre.len().cmp(&o.pre.len())
        })
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

/// Is `latest` newer than `current`? Unparseable versions never count as newer.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (Version::parse(latest), Version::parse(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Where the host lives on disk.
#[derive(Debug, Clone)]
pub struct Install {
    /// The `tcon-host` binary the supervisor starts.
    pub bin: PathBuf,
    /// The served phone app (`--web`), when there is one.
    pub web: Option<PathBuf>,
    /// `~/.tcon/host`: staging (`update/<version>`) and the previous version (`previous/`).
    pub state: PathBuf,
}

impl Install {
    fn previous(&self) -> PathBuf {
        self.state.join("previous")
    }
    /// The version a rollback would restore.
    pub fn previous_version(&self) -> Option<String> {
        fs::read_to_string(self.previous().join("version"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
}

/// The version of the served web app (`version.json`, stamped by `npm run build:pwa`).
pub fn web_version(web: &Path) -> Option<String> {
    let text = fs::read_to_string(web.join("version.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["version"].as_str().map(str::to_string)
}

fn run(cmd: &mut Command, what: &str) -> Result<Vec<u8>, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("{what}: can't run: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{what} failed: {}", err.trim()));
    }
    Ok(out.stdout)
}

/// `curl` with a protocol allowlist: https only for the project's own release, http/https/file
/// when the person passed their own `--update-url`.
fn curl(url: &str, custom: bool) -> Command {
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--connect-timeout", "15", "--max-time", "900"])
        .args([
            "--proto",
            if custom { "=http,https,file" } else { "=https" },
        ])
        .arg(url);
    c
}

pub fn fetch_manifest(url: &str, custom: bool) -> Result<Manifest, String> {
    let body = run(&mut curl(url, custom), "fetching the update manifest")?;
    Manifest::parse(&String::from_utf8_lossy(&body))
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut f = fs::File::open(path).map_err(err)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

fn download(asset: &Asset, dest: &Path, custom: bool) -> Result<(), String> {
    let mut c = curl(&asset.url, custom);
    c.arg("-o").arg(dest);
    run(&mut c, &format!("downloading {}", asset.url))?;
    let got = sha256_file(dest)?;
    if !got.eq_ignore_ascii_case(&asset.sha256) {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "checksum mismatch for {} (expected {}, got {got})",
            asset.url, asset.sha256
        ));
    }
    Ok(())
}

/// What a download or a source build produced, ready to swap in.
#[derive(Debug)]
pub struct Staged {
    pub dir: PathBuf,
    pub version: String,
}

fn set_executable(p: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let _ = p;
    Ok(())
}

/// The version a `tcon-host` binary reports (`tcon-host --version`), or None if it won't run.
pub fn binary_version(bin: &Path) -> Option<String> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let v = text.split_whitespace().last()?.to_string();
    Version::parse(&v).map(|_| v)
}

/// Download the binary (and the web app, when the host serves one) of `m` into
/// `<state>/update/<version>/` and check them. Nothing is installed yet.
pub fn stage(m: &Manifest, install: &Install, custom: bool) -> Result<Staged, String> {
    let dir = install.state.join("update").join(&m.version);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let res = (|| {
        let key = target_key()?;
        let bin = m
            .assets
            .get(&key)
            .ok_or_else(|| format!("release {} has no tcon-host for {key}", m.version))?;
        let bin_path = dir.join("tcon-host");
        download(bin, &bin_path, custom)?;
        set_executable(&bin_path)?;
        // A corrupt or wrong-platform binary must never replace a working one.
        match binary_version(&bin_path) {
            Some(v) if v == m.version => {}
            Some(v) => {
                return Err(format!(
                    "downloaded tcon-host is {v}, expected {}",
                    m.version
                ));
            }
            None => return Err("the downloaded tcon-host does not run on this machine".into()),
        }
        if install.web.is_some() {
            let web = m
                .assets
                .get("web")
                .ok_or_else(|| format!("release {} has no web app", m.version))?;
            let tgz = dir.join("tcon-web.tar.gz");
            download(web, &tgz, custom)?;
            let out = dir.join("web");
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            run(
                Command::new("tar")
                    .arg("-xzf")
                    .arg(&tgz)
                    .arg("-C")
                    .arg(&out),
                "unpacking the web app",
            )?;
            let _ = fs::remove_file(&tgz);
            if !out.join("index.html").is_file() {
                return Err("the web app archive has no index.html".into());
            }
        }
        Ok(())
    })();
    match res {
        Ok(()) => Ok(Staged {
            dir,
            version: m.version.clone(),
        }),
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for e in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// Rename, or copy + delete when `from` and `to` are on different filesystems.
fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        copy_dir(from, to)?;
        fs::remove_dir_all(from).map_err(|e| e.to_string())
    } else {
        fs::copy(from, to).map_err(|e| format!("{}: {e}", from.display()))?;
        fs::remove_file(from).map_err(|e| e.to_string())
    }
}

fn sibling(p: &Path, suffix: &str) -> PathBuf {
    let mut name = p.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    p.with_file_name(name)
}

/// Install `staged`: the old binary and web app go to `<state>/previous/` (with `version`), the
/// new ones replace them. Both are prepared next to their target first; the final steps are
/// renames, and the web app is put back if the binary rename fails.
pub fn swap(install: &Install, staged: &Staged) -> Result<(), String> {
    let new_bin = staged.dir.join("tcon-host");
    let new_web = staged.dir.join("web");
    if !new_bin.is_file() {
        return Err(format!(
            "{}: no tcon-host in the staged update",
            staged.dir.display()
        ));
    }
    let old_version = binary_version(&install.bin).unwrap_or_else(|| "unknown".into());
    let prev = install.previous();
    let prev_tmp = sibling(&prev, ".new");
    let _ = fs::remove_dir_all(&prev_tmp);
    fs::create_dir_all(&prev_tmp).map_err(|e| format!("{}: {e}", prev_tmp.display()))?;

    // 1. prepare the new files beside their targets
    let bin_new = sibling(&install.bin, ".new");
    fs::copy(&new_bin, &bin_new).map_err(|e| format!("{}: {e}", bin_new.display()))?;
    set_executable(&bin_new)?;
    let web_new = install.web.as_ref().map(|w| sibling(w, ".new"));
    if let (Some(dst), true) = (&web_new, new_web.is_dir()) {
        let _ = fs::remove_dir_all(dst);
        copy_dir(&new_web, dst)?;
    }
    let fail = |e: String| {
        let _ = fs::remove_file(&bin_new);
        if let Some(w) = &web_new {
            let _ = fs::remove_dir_all(w);
        }
        let _ = fs::remove_dir_all(&prev_tmp);
        e
    };

    // 2. keep what runs now
    if install.bin.is_file() {
        fs::copy(&install.bin, prev_tmp.join("tcon-host")).map_err(|e| fail(e.to_string()))?;
    }
    fs::write(prev_tmp.join("version"), &old_version).map_err(|e| fail(e.to_string()))?;

    // 3. web app: move the old one away, put the new one in place
    let mut web_swapped = false;
    if let (Some(web), Some(web_new)) = (&install.web, &web_new)
        && web_new.is_dir()
    {
        if web.is_dir() {
            move_path(web, &prev_tmp.join("web")).map_err(fail)?;
        }
        if let Err(e) = move_path(web_new, web) {
            // put the old one back
            let _ = move_path(&prev_tmp.join("web"), web);
            return Err(fail(e));
        }
        web_swapped = true;
    }

    // 4. binary: one atomic rename, last
    if let Err(e) = fs::rename(&bin_new, &install.bin) {
        if web_swapped && let Some(web) = &install.web {
            let _ = fs::remove_dir_all(web);
            let _ = move_path(&prev_tmp.join("web"), web);
        }
        return Err(fail(format!("{}: {e}", install.bin.display())));
    }

    // 5. the new "previous" replaces the old one
    let _ = fs::remove_dir_all(&prev);
    fs::rename(&prev_tmp, &prev).map_err(|e| format!("{}: {e}", prev.display()))?;
    let _ = fs::remove_dir_all(&staged.dir);
    Ok(())
}

/// Put the previous version back. The version that was running becomes the new "previous", so a
/// second rollback goes forward again.
pub fn rollback(install: &Install) -> Result<String, String> {
    let version = install
        .previous_version()
        .ok_or("no previous version to roll back to")?;
    let from = install.previous();
    let hold = install.state.join("rollback");
    let _ = fs::remove_dir_all(&hold);
    fs::rename(&from, &hold).map_err(|e| e.to_string())?;
    let staged = Staged {
        dir: hold.clone(),
        version: version.clone(),
    };
    if let Err(e) = swap(install, &staged) {
        // swap failed before touching `previous`: put it back
        let _ = fs::rename(&hold, &from);
        return Err(e);
    }
    Ok(version)
}

/// Build from a checkout (for machines without a release binary): `cargo build --release -p
/// tcon-host` and `npm run build:pwa`, then stage the results.
pub fn stage_from_source(repo: &Path, install: &Install) -> Result<Staged, String> {
    run(
        Command::new("cargo")
            .args(["build", "--release", "-p", "tcon-host"])
            .current_dir(repo),
        "cargo build",
    )?;
    let bin = repo.join("target/release/tcon-host");
    let version = binary_version(&bin).ok_or("the built tcon-host does not run")?;
    let dir = install.state.join("update").join(&version);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::copy(&bin, dir.join("tcon-host")).map_err(|e| e.to_string())?;
    if install.web.is_some() {
        run(
            Command::new("npm")
                .args(["ci", "--ignore-scripts"])
                .current_dir(repo),
            "npm ci",
        )?;
        run(
            Command::new("npm")
                .args(["run", "build:pwa"])
                .current_dir(repo),
            "npm run build:pwa",
        )?;
        copy_dir(&repo.join("dist-pwa"), &dir.join("web"))?;
    }
    Ok(Staged { dir, version })
}

// ---- automatic updates -------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Off,
    Notify,
    Apply,
}

impl Policy {
    pub fn parse(s: &str) -> Result<Policy, String> {
        match s {
            "off" => Ok(Policy::Off),
            "notify" => Ok(Policy::Notify),
            "apply" => Ok(Policy::Apply),
            _ => Err(format!(
                "--auto-update: expected off, notify or apply, got {s:?}"
            )),
        }
    }
}

/// A daily time window in minutes since midnight; `start > end` wraps past midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start: u32,
    pub end: u32,
}

impl Window {
    /// `03:00-05:00`.
    pub fn parse(s: &str) -> Result<Window, String> {
        let bad = || format!("--update-window: expected HH:MM-HH:MM, got {s:?}");
        let (a, b) = s.split_once('-').ok_or_else(bad)?;
        let t = |x: &str| -> Result<u32, String> {
            let (h, m) = x.trim().split_once(':').ok_or_else(bad)?;
            let (h, m): (u32, u32) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
            (h < 24 && m < 60).then_some(h * 60 + m).ok_or_else(bad)
        };
        let w = Window {
            start: t(a)?,
            end: t(b)?,
        };
        if w.start == w.end {
            return Err(bad());
        }
        Ok(w)
    }
    pub fn contains(&self, minute: u32) -> bool {
        if self.start < self.end {
            (self.start..self.end).contains(&minute)
        } else {
            minute >= self.start || minute < self.end
        }
    }
    pub fn label(&self) -> String {
        format!(
            "{:02}:{:02}-{:02}:{:02}",
            self.start / 60,
            self.start % 60,
            self.end / 60,
            self.end % 60
        )
    }
}

/// What the periodic check does about an available update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Tell clients (once per version).
    Notify,
    Apply,
}

/// Decide what to do with an update that has been available since `since` (unix seconds).
/// `apply` waits for the window and for idle agents; after [`MAX_WAIT_SECS`] it only notifies.
pub fn decide(
    policy: Policy,
    window: Option<Window>,
    minute: u32,
    busy: bool,
    since: i64,
    now: i64,
) -> Step {
    match policy {
        Policy::Off => Step::Nothing,
        Policy::Notify => Step::Notify,
        Policy::Apply => {
            if window.is_none_or(|w| w.contains(minute)) && !busy {
                Step::Apply
            } else if now - since >= MAX_WAIT_SECS {
                Step::Notify
            } else {
                Step::Nothing
            }
        }
    }
}

/// How the host's updater is configured (`tcon-host serve --auto-update … --update-window …`).
#[derive(Clone)]
pub struct Config {
    pub url: String,
    /// `--update-url` was given: other protocols are allowed (tests, a mirror).
    pub custom_url: bool,
    pub policy: Policy,
    pub window: Option<Window>,
    pub check_every: std::time::Duration,
    pub install: Install,
    /// Called after an update was installed; the real one exits so the supervisor restarts us.
    pub restart: fn(),
}

pub fn exit_for_restart() {
    std::process::exit(RESTART_CODE);
}

/// What the host knows about updates; served as part of `GET /api/info`.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    /// `idle`, `up-to-date`, `available`, `applying`, `updated` (restart pending) or `error`.
    pub state: String,
    pub latest: Option<String>,
    pub notes: String,
    pub checked_at: Option<String>,
    pub error: Option<String>,
    /// When the available version was first seen (unix seconds); not sent to clients.
    #[serde(skip)]
    pub since: i64,
    #[serde(skip)]
    pub notified: Option<String>,
    #[serde(skip)]
    pub manifest: Option<Manifest>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tcon-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A fake `tcon-host` that reports `version`.
    #[cfg(unix)]
    fn fake_bin(path: &Path, version: &str) {
        fs::write(path, format!("#!/bin/sh\necho tcon-host {version}\n")).unwrap();
        set_executable(path).unwrap();
    }

    #[test]
    fn versions_order_like_semver() {
        assert!(is_newer("0.4.0-alpha.4", "0.4.0-alpha.3"));
        assert!(is_newer("0.4.0-alpha.10", "0.4.0-alpha.9"));
        assert!(is_newer("0.4.0", "0.4.0-rc.1"));
        assert!(is_newer("0.5.0-alpha.1", "0.4.9"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.4.0-alpha.3", "0.4.0-alpha.3"));
        assert!(!is_newer("0.4.0-alpha.2", "0.4.0-alpha.3"));
        assert!(!is_newer("0.4.0-beta.1", "0.4.0"));
        assert!(!is_newer("garbage", "0.4.0"));
    }

    #[test]
    fn manifest_parses_and_rejects_bad_checksums() {
        let sha = "a".repeat(64);
        let ok = format!(
            r#"{{"version":"0.5.0","notes":"n","assets":{{"web":{{"url":"https://x/web.tgz","sha256":"{sha}"}}}}}}"#
        );
        let m = Manifest::parse(&ok).unwrap();
        assert_eq!(m.version, "0.5.0");
        assert_eq!(m.assets["web"].sha256, sha);
        let short = ok.replace(&sha, "abc");
        assert!(Manifest::parse(&short).unwrap_err().contains("sha256"));
        assert!(Manifest::parse(&ok.replace("0.5.0", "five")).is_err());
        assert!(Manifest::parse("{").is_err());
    }

    #[test]
    fn windows_wrap_midnight() {
        let w = Window::parse("03:00-05:00").unwrap();
        assert!(w.contains(3 * 60) && w.contains(4 * 60 + 59));
        assert!(!w.contains(5 * 60) && !w.contains(2 * 60 + 59));
        let n = Window::parse("23:00-02:00").unwrap();
        assert!(n.contains(23 * 60 + 30) && n.contains(30) && !n.contains(12 * 60));
        assert_eq!(n.label(), "23:00-02:00");
        assert!(Window::parse("3-5").is_err());
        assert!(Window::parse("25:00-26:00").is_err());
        assert!(Window::parse("03:00-03:00").is_err());
    }

    #[test]
    fn auto_apply_waits_for_window_and_idle_agents() {
        let w = Some(Window::parse("03:00-05:00").unwrap());
        let (in_win, out_win) = (4 * 60, 12 * 60);
        let apply = |minute, busy, since, now| decide(Policy::Apply, w, minute, busy, since, now);
        assert_eq!(apply(in_win, false, 0, 10), Step::Apply);
        assert_eq!(apply(out_win, false, 0, 10), Step::Nothing);
        assert_eq!(apply(in_win, true, 0, 10), Step::Nothing);
        // waited a day: tell people instead
        assert_eq!(apply(in_win, true, 0, MAX_WAIT_SECS), Step::Notify);
        assert_eq!(apply(out_win, false, 0, MAX_WAIT_SECS + 1), Step::Notify);
        // no window: only agents matter
        assert_eq!(
            decide(Policy::Apply, None, out_win, false, 0, 1),
            Step::Apply
        );
        assert_eq!(decide(Policy::Notify, w, in_win, false, 0, 1), Step::Notify);
        assert_eq!(decide(Policy::Off, w, in_win, false, 0, 1), Step::Nothing);
    }

    #[cfg(unix)]
    fn setup(name: &str) -> (PathBuf, Install, Staged) {
        let d = tmp(name);
        let bin = d.join("bin/tcon-host");
        let web = d.join("share/tcon-web");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::create_dir_all(&web).unwrap();
        fake_bin(&bin, "0.4.0");
        fs::write(web.join("index.html"), "old").unwrap();
        let install = Install {
            bin,
            web: Some(web),
            state: d.join("state"),
        };
        let sdir = install.state.join("update/0.5.0");
        fs::create_dir_all(sdir.join("web")).unwrap();
        fake_bin(&sdir.join("tcon-host"), "0.5.0");
        fs::write(sdir.join("web/index.html"), "new").unwrap();
        (
            d,
            install,
            Staged {
                dir: sdir,
                version: "0.5.0".into(),
            },
        )
    }

    #[cfg(unix)]
    #[test]
    fn swap_installs_the_update_and_keeps_the_previous_version() {
        let (d, install, staged) = setup("swap");
        swap(&install, &staged).unwrap();
        assert_eq!(binary_version(&install.bin).as_deref(), Some("0.5.0"));
        let web = install.web.clone().unwrap();
        assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "new");
        assert_eq!(install.previous_version().as_deref(), Some("0.4.0"));
        assert_eq!(
            binary_version(&install.previous().join("tcon-host")).as_deref(),
            Some("0.4.0")
        );
        assert_eq!(
            fs::read_to_string(install.previous().join("web/index.html")).unwrap(),
            "old"
        );
        // nothing half-done is left beside the targets
        assert!(!sibling(&install.bin, ".new").exists());
        assert!(!sibling(&web, ".new").exists());
        assert!(!staged.dir.exists());
        let _ = fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn rollback_restores_and_a_second_one_goes_forward() {
        let (d, install, staged) = setup("rollback");
        swap(&install, &staged).unwrap();
        assert_eq!(rollback(&install).unwrap(), "0.4.0");
        assert_eq!(binary_version(&install.bin).as_deref(), Some("0.4.0"));
        let web = install.web.clone().unwrap();
        assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "old");
        assert_eq!(install.previous_version().as_deref(), Some("0.5.0"));
        assert_eq!(rollback(&install).unwrap(), "0.5.0");
        assert_eq!(binary_version(&install.bin).as_deref(), Some("0.5.0"));
        assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "new");
        let _ = fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn rollback_without_a_previous_version_fails() {
        let (d, install, _) = setup("noprev");
        assert!(rollback(&install).unwrap_err().contains("no previous"));
        assert_eq!(binary_version(&install.bin).as_deref(), Some("0.4.0"));
        let _ = fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_swap_leaves_the_old_version_running() {
        let (d, install, staged) = setup("failswap");
        // the staged binary is missing
        fs::remove_file(staged.dir.join("tcon-host")).unwrap();
        assert!(swap(&install, &staged).is_err());
        assert_eq!(binary_version(&install.bin).as_deref(), Some("0.4.0"));
        let web = install.web.clone().unwrap();
        assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "old");
        assert!(install.previous_version().is_none());
        let _ = fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn stage_downloads_verifies_and_rejects_a_wrong_checksum() {
        let (d, mut install, _) = setup("stage");
        // a release served from local files (file:// needs the custom-url mode)
        let rel = d.join("rel");
        fs::create_dir_all(&rel).unwrap();
        let bin = rel.join("tcon-host-bin");
        fake_bin(&bin, "0.6.0");
        let web_src = rel.join("web-src");
        fs::create_dir_all(&web_src).unwrap();
        fs::write(web_src.join("index.html"), "v6").unwrap();
        let tgz = rel.join("tcon-web.tar.gz");
        run(
            Command::new("tar")
                .arg("-czf")
                .arg(&tgz)
                .arg("-C")
                .arg(&web_src)
                .arg("."),
            "tar",
        )
        .unwrap();
        let key = target_key().unwrap();
        let manifest = |bin_sha: String| Manifest {
            version: "0.6.0".into(),
            notes: String::new(),
            assets: HashMap::from([
                (
                    key.clone(),
                    Asset {
                        url: format!("file://{}", bin.display()),
                        sha256: bin_sha,
                    },
                ),
                (
                    "web".into(),
                    Asset {
                        url: format!("file://{}", tgz.display()),
                        sha256: sha256_file(&tgz).unwrap(),
                    },
                ),
            ]),
        };
        let staged = stage(&manifest(sha256_file(&bin).unwrap()), &install, true).unwrap();
        swap(&install, &staged).unwrap();
        assert_eq!(binary_version(&install.bin).as_deref(), Some("0.6.0"));
        let web = install.web.clone().unwrap();
        assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "v6");

        // a tampered download is refused and nothing is left staged
        let err = stage(&manifest("0".repeat(64)), &install, true).unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
        assert!(!install.state.join("update/0.6.0").exists());
        // the project's own URL never speaks file://
        install.web = None;
        assert!(stage(&manifest(sha256_file(&bin).unwrap()), &install, false).is_err());
        let _ = fs::remove_dir_all(d);
    }
}
