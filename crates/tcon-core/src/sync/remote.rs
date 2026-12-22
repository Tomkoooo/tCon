//! The client side of the host API: `POST /api/rpc/<command>` with a bearer token, over
//! `https://` (for example Tailscale Serve's address, the same one the phone app uses) or plain
//! `http://` (a tailnet address or a local proxy). TLS is rustls with the bundled web roots.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::engine::{Manifest, PushFile, PushResult, Remote};
use super::matching::ProjectRef;

const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE: usize = 32 * 1024 * 1024;

/// Where to find the host: `~/.tcon/sync-host.json` (mode 0600), or the env vars
/// `TCON_SYNC_URL` / `TCON_SYNC_TOKEN`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct HostConfig {
    pub url: String,
    pub token: String,
}

pub fn config_path() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".tcon").join("sync-host.json"))
}

pub fn load_config() -> Option<HostConfig> {
    if let (Ok(url), Ok(token)) = (
        std::env::var("TCON_SYNC_URL"),
        std::env::var("TCON_SYNC_TOKEN"),
    ) {
        return Some(HostConfig { url, token });
    }
    let t = std::fs::read_to_string(config_path()?).ok()?;
    let c: HostConfig = serde_json::from_str(&t).ok()?;
    (!c.url.is_empty() && !c.token.is_empty()).then_some(c)
}

/// Forget the host (deletes `~/.tcon/sync-host.json`; env vars are not touched).
pub fn remove_config() -> Result<(), String> {
    let p = config_path().ok_or("no home folder")?;
    match std::fs::remove_file(&p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub fn save_config(c: &HostConfig) -> Result<(), String> {
    let p = config_path().ok_or("no home folder")?;
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    let t = serde_json::to_string_pretty(c).map_err(|e| e.to_string())?;
    std::fs::write(&p, t).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Check a host URL and return it without a trailing slash: `http(s)://host[:port][/prefix]`.
pub fn normalize_url(url: &str) -> Result<String, String> {
    let u = url.trim().trim_end_matches('/');
    let rest = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
        .ok_or("the host URL must start with https:// or http://")?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') || u.contains(char::is_whitespace) {
        return Err("the host URL needs a host name and no user name or password in it".into());
    }
    Ok(u.to_string())
}

pub struct HttpHost {
    cfg: HostConfig,
    agent: ureq::Agent,
}

impl HttpHost {
    pub fn new(cfg: HostConfig) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(TIMEOUT)
            // Per read/write, not for the whole request: a big pull on a slow link may take longer.
            .timeout_read(TIMEOUT)
            .timeout_write(TIMEOUT)
            .redirects(0)
            .build();
        Self { cfg, agent }
    }

    pub fn rpc(&self, cmd: &str, args: &Value) -> Result<Value, String> {
        self.call(&self.agent, cmd, args)
    }

    /// [`rpc`](Self::rpc) for requests that keep the host busy for a while.
    pub fn rpc_within(&self, cmd: &str, args: &Value, wait: Duration) -> Result<Value, String> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(TIMEOUT)
            .timeout_read(wait)
            .timeout_write(wait)
            .redirects(0)
            .build();
        self.call(&agent, cmd, args)
    }

    fn call(&self, agent: &ureq::Agent, cmd: &str, args: &Value) -> Result<Value, String> {
        let base = normalize_url(&self.cfg.url)?;
        let res = agent
            .post(&format!("{base}/api/rpc/{cmd}"))
            .set("Authorization", &format!("Bearer {}", self.cfg.token))
            .set("Content-Type", "application/json")
            .send_string(&args.to_string());
        let (status, resp) = match res {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(ureq::Error::Transport(t)) => {
                return Err(format!("host unreachable ({base}): {t}"));
            }
        };
        let mut body = Vec::new();
        resp.into_reader()
            .take(MAX_RESPONSE as u64)
            .read_to_end(&mut body)
            .map_err(|e| format!("host read failed: {e}"))?;
        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            let msg = v["error"]
                .as_str()
                .or(v["message"].as_str())
                .unwrap_or("request failed");
            return Err(format!("host answered {status}: {msg}"));
        }
        Ok(v)
    }

    /// Follow the host's live events (`GET /api/events`, Server-Sent Events). `since` resumes
    /// after an event id. Reads time out after 45 s: the host sends a keep-alive every 15 s, so a
    /// timeout means the connection is gone.
    pub fn events(&self, since: Option<&str>) -> Result<EventStream, String> {
        let base = normalize_url(&self.cfg.url)?;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(TIMEOUT)
            .timeout_read(Duration::from_secs(45))
            .redirects(0)
            .build();
        let mut req = agent
            .get(&format!("{base}/api/events"))
            .set("Authorization", &format!("Bearer {}", self.cfg.token))
            .set("Accept", "text/event-stream");
        if let Some(id) = since {
            req = req.set("Last-Event-ID", id);
        }
        match req.call() {
            Ok(r) => Ok(EventStream {
                reader: Box::new(BufReader::new(r.into_reader())),
                parser: SseParser::default(),
            }),
            Err(ureq::Error::Status(code, _)) => Err(format!("host answered {code}")),
            Err(ureq::Error::Transport(t)) => Err(format!("host unreachable ({base}): {t}")),
        }
    }

    /// The host's projects with their git remotes.
    pub fn projects_match(
        &self,
        me: &ProjectRef,
        by_name: bool,
    ) -> Result<Vec<ProjectRef>, String> {
        let v = self.rpc(
            "projects_match",
            &json!({"name": me.name, "remote": me.remote, "byName": by_name}),
        )?;
        serde_json::from_value(v).map_err(|e| format!("bad answer: {e}"))
    }

    pub fn for_root(&self, root: &str) -> HttpRemote<'_> {
        HttpRemote {
            host: self,
            root: root.to_string(),
        }
    }
}

pub struct HttpRemote<'a> {
    host: &'a HttpHost,
    root: String,
}

impl Remote for HttpRemote<'_> {
    fn manifest(&self) -> Result<Manifest, String> {
        let v = self
            .host
            .rpc("sync_manifest", &json!({"root": self.root}))?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    fn pull(&self, paths: &[String]) -> Result<BTreeMap<String, String>, String> {
        let v = self
            .host
            .rpc("sync_pull", &json!({"root": self.root, "paths": paths}))?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    fn push(&self, files: &[PushFile]) -> Result<Vec<PushResult>, String> {
        let v = self
            .host
            .rpc("sync_push", &json!({"root": self.root, "files": files}))?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
}

/// One Server-Sent Event.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SseEvent {
    pub id: Option<String>,
    /// `message` when the event has no `event:` line.
    pub event: String,
    pub data: String,
}

/// Turns SSE lines into events (an event ends at a blank line; `:` lines are comments).
#[derive(Default)]
pub struct SseParser {
    cur: SseEvent,
    has: bool,
}

impl SseParser {
    pub fn line(&mut self, line: &str) -> Option<SseEvent> {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            if !self.has {
                return None;
            }
            self.has = false;
            let mut e = std::mem::take(&mut self.cur);
            if e.event.is_empty() {
                e.event = "message".into();
            }
            return Some(e);
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.cur.event = value.to_string(),
            "data" => {
                if !self.cur.data.is_empty() {
                    self.cur.data.push('\n');
                }
                self.cur.data.push_str(value);
            }
            "id" => self.cur.id = Some(value.to_string()),
            _ => return None,
        }
        self.has = true;
        None
    }
}

/// A live connection to the host's events.
pub struct EventStream {
    reader: Box<dyn BufRead + Send>,
    parser: SseParser,
}

impl EventStream {
    /// The next line's outcome: `Ok(Some(event))` when an event is complete, `Ok(None)` for any
    /// other line (keep-alives included, so callers get a chance to stop), `Err` when the
    /// connection ended.
    pub fn read(&mut self) -> Result<Option<SseEvent>, String> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => Err("the host closed the event stream".into()),
            Ok(_) => Ok(self.parser.line(&line)),
            Err(e) => Err(format!("host read failed: {e}")),
        }
    }
}

/// `.tcon/sync.lock`, removed on drop. A lock older than two minutes is left over from a crash.
pub(crate) struct SyncLock(std::path::PathBuf);

impl SyncLock {
    pub(crate) fn acquire(root: &Path) -> Result<Self, String> {
        Self::named(root, "sync.lock")
    }

    /// Keep a long-running holder from looking crashed.
    pub(crate) fn touch(&self) {
        let _ = std::fs::write(&self.0, std::process::id().to_string());
    }

    pub(crate) fn named(root: &Path, name: &str) -> Result<Self, String> {
        let dir = root.join(".tcon");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(name);
        let start = std::time::Instant::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    use std::io::Write;
                    let _ = write!(f, "{}", std::process::id());
                    return Ok(Self(path));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(120));
                    if stale {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    if start.elapsed() > Duration::from_secs(60) {
                        return Err("another sync of this project is still running".into());
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }
}

impl Drop for SyncLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Run one full sync for a project against the configured host: find the project on the host
/// (by remote; by folder name when neither side has one; remembered afterwards), sync, and
/// record the outcome (offline included).
pub fn sync_now(root: &Path, by_name: bool) -> Result<super::engine::Report, String> {
    use super::engine::{load_state, save_state, sync_project};
    let cfg = load_config().ok_or(
        "no host configured: run `tcon sync connect <https://host>` (token via TCON_SYNC_TOKEN)",
    )?;
    // One sync per project at a time: the desktop's live sync, `tcon sync now` from an agent and
    // the MCP tool all load, renumber and save the same state.
    let _lock = SyncLock::acquire(root)?;
    let host = HttpHost::new(cfg.clone());
    let mut st = load_state(root);
    st.machine = crate::machine::me();
    let outcome = (|| {
        if st.host_root.is_empty() || st.host_url != cfg.url {
            let me = super::matching::local_ref(root);
            // A project matched before (e.g. by name) keeps its host folder when only the
            // address changed (http:// → https://).
            let known = st.host_root.clone();
            // Without a remote on either side the folder name is all there is to match on.
            let by_name_now = by_name || me.remote.is_none() || !known.is_empty();
            let found = host.projects_match(&me, by_name_now)?;
            let found: Vec<ProjectRef> =
                if !known.is_empty() && found.iter().any(|p| p.root == known) {
                    found.into_iter().filter(|p| p.root == known).collect()
                } else if by_name {
                    found
                } else {
                    found
                        .into_iter()
                        .filter(|p| p.remote == me.remote)
                        .collect()
                };
            match found.as_slice() {
                [one] => {
                    st.host_root = one.root.clone();
                    st.host_url = cfg.url.clone();
                }
                [] if crate::workspace::is_workspace(root) => {
                    return Err(format!(
                        "the host has no project for {}. It is not a git repository, so the host can't clone it: copy it there with `tcon sync workspace push` (workspace sync)",
                        me.name
                    ));
                }
                [] => {
                    return Err(format!(
                        "the host has no project with the remote of {} ({}): clone it there first, or pass by-name for a project without a git remote",
                        me.name,
                        me.remote.as_deref().unwrap_or("no remote")
                    ));
                }
                many => {
                    return Err(format!(
                        "more than one host project matches: {}",
                        many.iter()
                            .map(|p| p.root.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
        }
        sync_project(root, &host.for_root(&st.host_root.clone()), &mut st)
    })();
    match &outcome {
        Ok(_) => {}
        Err(e) => {
            st.last_error = e.clone();
            if (e.contains("unreachable") || e.contains("resolve") || e.contains("read failed"))
                && st.offline_since.is_empty()
            {
                st.offline_since =
                    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            }
            if st.host_url.is_empty() {
                st.host_url = cfg.url.clone();
            }
        }
    }
    save_state(root, &st)?;
    outcome
}

/// Have the host serve this project by its git remote (`project_register`, no clone is made
/// yet), so a project created here shows up there. Needs an `origin` without credentials.
pub fn register_on_host(root: &Path) -> Result<(), String> {
    let cfg = load_config().ok_or("no host configured")?;
    if crate::workspace::is_workspace(root) {
        return Err("it is not a git repository, so the host can't clone it: use workspace sync (`tcon sync workspace push`)".into());
    }
    let repo = crate::repo::detect(root, false)
        .ok_or("this project has no https or ssh git remote (origin), so the host can't get it")?;
    HttpHost::new(cfg).rpc(
        "project_register",
        &json!({"remote": repo.remote, "name": repo.name}),
    )?;
    Ok(())
}

/// The host has no project for this folder (the error of [`sync_now`]).
pub fn is_not_on_host(error: &str) -> bool {
    error.contains("has no project")
}

/// What the host, which clones from the git remote, can't see of this checkout.
pub fn unpushed_warning(root: &Path) -> Option<String> {
    let dir = root.to_string_lossy();
    let git = |args: &[&str]| crate::process::git(&dir, args);
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]).ok()?;
    let mut parts = vec![];
    // Commits on no remote-tracking branch (also covers a branch without an upstream).
    let ahead = git(&["rev-list", "--count", "HEAD", "--not", "--remotes"]).ok()?;
    if ahead != "0" {
        parts.push(format!("{ahead} unpushed commit(s) on {branch}"));
    }
    // The board itself travels by sync, not by git.
    let dirty = git(&["status", "--porcelain", "--", ".", ":(exclude).tcon"]).ok()?;
    if !dirty.is_empty() {
        parts.push("uncommitted changes".to_string());
    }
    (!parts.is_empty()).then(|| format!("The host won't see your {}.", parts.join(" and ")))
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HostStart {
    /// The card's id on the host (a sync may have renumbered it).
    pub id: String,
    pub warning: Option<String>,
}

/// Sync the board, then start card `id` on the host (`mode`: `work` or `plan`).
pub fn start_on_host(root: &Path, id: &str, mode: &str) -> Result<HostStart, String> {
    // The card is the host's from now on, before the two sides compare notes: otherwise this
    // machine's queue could still start it.
    let was = hand_to_host(root, id, &crate::machine::me())?;
    let res = start_stamped(root, id, mode);
    if res.is_err() {
        let _ = set_runner(root, id, &was);
    }
    res
}

fn set_runner(root: &Path, id: &str, runner: &str) -> Result<(), String> {
    let patch = crate::tasks::TaskPatch {
        runner: Some(runner.to_string()),
        ..Default::default()
    };
    crate::tasks::update(&root.to_string_lossy(), id, patch).map(|_| ())
}

/// Stamp the card for the host and return its previous runner. A card an agent here is working
/// on is refused.
fn hand_to_host(root: &Path, id: &str, me: &str) -> Result<String, String> {
    let (all, _) = crate::tasks::read_tasks(&root.to_string_lossy());
    let t = all
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no task {id}"))?;
    let here = crate::machine::runs_here(t.runner(), me);
    if here
        && matches!(
            t.agent.as_str(),
            "running" | "blocked" | "planning" | "limited"
        )
    {
        return Err(format!(
            "{id} has an agent on this machine ({}): stop it first",
            t.agent
        ));
    }
    let was = t.runner().to_string();
    set_runner(root, id, crate::machine::HOST)?;
    Ok(was)
}

fn start_stamped(root: &Path, id: &str, mode: &str) -> Result<HostStart, String> {
    let report = sync_now(root, false)?;
    let id = report
        .renumbered
        .iter()
        .find(|(old, _)| old == id)
        .map_or(id, |(_, new)| new)
        .to_string();
    let rel = format!(".tcon/tasks/{id}.md");
    if report.conflicts.contains(&rel) || report.skipped.iter().any(|(p, _)| *p == rel) {
        return Err(format!("{id} did not sync cleanly; resolve that first"));
    }
    let cfg = load_config().ok_or("no host configured")?;
    let host_root = super::engine::load_state(root).host_root;
    HttpHost::new(cfg).rpc(
        "agent_start",
        &json!({"root": host_root, "id": id, "mode": mode}),
    )?;
    Ok(HostStart {
        id,
        warning: unpushed_warning(root),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_about_what_the_host_cannot_see() {
        let dir = std::env::temp_dir().join(format!("tcon-unpushed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(".tcon")).unwrap();
        let d = dir.to_string_lossy().into_owned();
        let git = |args: &[&str]| crate::process::git(&d, args).unwrap();
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".tcon/board.json"), "{}").unwrap();
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "one",
        ]);
        let w = unpushed_warning(&dir).unwrap();
        assert!(w.contains("1 unpushed commit(s) on main"), "{w}");
        assert!(!w.contains("uncommitted"), "the board is not code: {w}");
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        assert_eq!(unpushed_warning(&dir), None);
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        assert!(unpushed_warning(&dir).unwrap().contains("uncommitted"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sync_lock_serializes_and_cleans_up() {
        let root = std::env::temp_dir().join(format!("tcon-sync-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let first = SyncLock::acquire(&root).unwrap();
        let lock = root.join(".tcon/sync.lock");
        assert!(lock.exists());
        let r2 = root.clone();
        let waiter = std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let _second = SyncLock::acquire(&r2).unwrap();
            t.elapsed()
        });
        std::thread::sleep(Duration::from_millis(500));
        drop(first);
        assert!(
            waiter.join().unwrap() >= Duration::from_millis(400),
            "second sync waited"
        );
        assert!(!lock.exists(), "lock removed on drop");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn url_checks() {
        assert_eq!(
            normalize_url("https://box.tail.ts.net/").unwrap(),
            "https://box.tail.ts.net"
        );
        assert_eq!(
            normalize_url(" http://box:8787/tcon/ ").unwrap(),
            "http://box:8787/tcon"
        );
        assert!(normalize_url("ftp://box").is_err());
        assert!(normalize_url("https://").is_err());
        assert!(normalize_url("https://user:pw@box").is_err());
    }

    #[test]
    fn sse_lines_make_events() {
        let mut p = SseParser::default();
        let mut got = Vec::new();
        for l in [
            ": keep-alive\n",
            "\n",
            "id: 7\n",
            "event: board-changed\n",
            "data: {\"root\":\"/w/x\"}\r\n",
            "\n",
            "data: a\n",
            "data:b\n",
            "\n",
        ] {
            got.extend(p.line(l));
        }
        assert_eq!(
            got,
            vec![
                SseEvent {
                    id: Some("7".into()),
                    event: "board-changed".into(),
                    data: "{\"root\":\"/w/x\"}".into()
                },
                SseEvent {
                    id: None,
                    event: "message".into(),
                    data: "a\nb".into()
                }
            ]
        );
    }

    #[test]
    fn unreachable_host_reads_as_offline() {
        let h = HttpHost::new(HostConfig {
            url: "http://127.0.0.1:9".into(),
            token: "t".into(),
        });
        let e = h.rpc("sync_manifest", &json!({})).unwrap_err();
        assert!(e.contains("unreachable"), "{e}");
    }
}
