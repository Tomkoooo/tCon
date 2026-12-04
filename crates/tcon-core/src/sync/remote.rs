//! The client side of the host API: `POST /api/rpc/<command>` with a bearer token, over
//! `https://` (for example Tailscale Serve's address, the same one the phone app uses) or plain
//! `http://` (a tailnet address or a local proxy). TLS is rustls with the bundled web roots.
use std::collections::BTreeMap;
use std::io::Read;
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
            .timeout(TIMEOUT)
            .redirects(0)
            .build();
        Self { cfg, agent }
    }

    pub fn rpc(&self, cmd: &str, args: &Value) -> Result<Value, String> {
        let base = normalize_url(&self.cfg.url)?;
        let res = self
            .agent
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

/// Run one full sync for a project against the configured host: find the project on the host
/// (by remote, remembered afterwards), sync, and record the outcome (offline included).
pub fn sync_now(root: &Path, by_name: bool) -> Result<super::engine::Report, String> {
    use super::engine::{load_state, save_state, sync_project};
    let cfg = load_config().ok_or(
        "no host configured: run `tcon sync connect <https://host>` (token via TCON_SYNC_TOKEN)",
    )?;
    let host = HttpHost::new(cfg.clone());
    let mut st = load_state(root);
    let outcome = (|| {
        if st.host_root.is_empty() || st.host_url != cfg.url {
            let me = super::matching::local_ref(root);
            let found = host.projects_match(&me, by_name)?;
            match found.as_slice() {
                [one] => {
                    st.host_root = one.root.clone();
                    st.host_url = cfg.url.clone();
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn unreachable_host_reads_as_offline() {
        let h = HttpHost::new(HostConfig {
            url: "http://127.0.0.1:9".into(),
            token: "t".into(),
        });
        let e = h.rpc("sync_manifest", &json!({})).unwrap_err();
        assert!(e.contains("unreachable"), "{e}");
    }
}
