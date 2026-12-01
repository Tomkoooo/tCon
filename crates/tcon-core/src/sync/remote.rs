//! The client side of the host API: `POST /api/rpc/<command>` with a bearer token, over plain
//! HTTP (the host sits on a tailnet or behind a reverse proxy; for https use the proxy's
//! plain-http side or a tunnel). No TLS stack in the core on purpose.
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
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

/// `http://host:port[/prefix]` → `(host:port, prefix)`.
fn split_url(url: &str) -> Result<(String, String), String> {
    let rest = url
        .trim()
        .strip_prefix("http://")
        .ok_or("the sync URL must start with http:// (use your tailnet address)")?;
    let (hostport, prefix) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
        None => (rest, ""),
    };
    let hostport = if hostport.contains(':') {
        hostport.to_string()
    } else {
        format!("{hostport}:80")
    };
    Ok((hostport, prefix.to_string()))
}

pub struct HttpHost {
    cfg: HostConfig,
}

impl HttpHost {
    pub fn new(cfg: HostConfig) -> Self {
        Self { cfg }
    }

    pub fn rpc(&self, cmd: &str, args: &Value) -> Result<Value, String> {
        let (hostport, prefix) = split_url(&self.cfg.url)?;
        let addr = hostport
            .to_socket_addrs()
            .map_err(|e| format!("cannot resolve {hostport}: {e}"))?
            .next()
            .ok_or_else(|| format!("cannot resolve {hostport}"))?;
        let mut s = TcpStream::connect_timeout(&addr, TIMEOUT)
            .map_err(|e| format!("host unreachable ({hostport}): {e}"))?;
        s.set_read_timeout(Some(TIMEOUT)).ok();
        s.set_write_timeout(Some(TIMEOUT)).ok();
        let body = args.to_string();
        let req = format!(
            "POST {prefix}/api/rpc/{cmd} HTTP/1.1\r\nHost: {hostport}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.cfg.token,
            body.len()
        );
        s.write_all(req.as_bytes())
            .map_err(|e| format!("host unreachable: {e}"))?;
        let mut raw = Vec::new();
        s.take(MAX_RESPONSE as u64)
            .read_to_end(&mut raw)
            .map_err(|e| format!("host read failed: {e}"))?;
        let (status, body) = parse_response(&raw)?;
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

fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("bad answer from the host")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let body = &raw[split + 4..];
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("bad answer from the host")?;
    let chunked = head.lines().any(|l| {
        l.to_ascii_lowercase().starts_with("transfer-encoding:")
            && l.to_ascii_lowercase().contains("chunked")
    });
    if !chunked {
        return Ok((status, body.to_vec()));
    }
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(nl) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..nl]).trim(), 16)
            .map_err(|_| "bad chunk in the host answer")?;
        if size == 0 {
            break;
        }
        let start = nl + 2;
        if rest.len() < start + size {
            return Err("truncated host answer".into());
        }
        out.extend_from_slice(&rest[start..start + size]);
        rest = rest.get(start + size + 2..).unwrap_or(&[]);
    }
    Ok((status, out))
}

/// Run one full sync for a project against the configured host: find the project on the host
/// (by remote, remembered afterwards), sync, and record the outcome (offline included).
pub fn sync_now(root: &Path, by_name: bool) -> Result<super::engine::Report, String> {
    use super::engine::{load_state, save_state, sync_project};
    let cfg = load_config().ok_or(
        "no host configured: run `tcon sync connect <http://host:port>` (token via TCON_SYNC_TOKEN)",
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
    fn url_split() {
        assert_eq!(
            split_url("http://box:8787").unwrap(),
            ("box:8787".into(), "".into())
        );
        assert_eq!(
            split_url("http://box/tcon/").unwrap(),
            ("box:80".into(), "/tcon".into())
        );
        assert!(split_url("https://box").is_err());
    }

    #[test]
    fn parses_plain_and_chunked() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(parse_response(plain).unwrap(), (200, b"{}".to_vec()));
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n[1,\r\n2\r\n2]\r\n0\r\n\r\n";
        assert_eq!(parse_response(chunked).unwrap().1, b"[1,2]".to_vec());
    }
}
