//! Web Push (RFC 8030) with VAPID (RFC 8292) and aes128gcm payload encryption (RFC 8291).
//!
//! The host generates a VAPID key pair on first use (`~/.tcon/push-vapid.json`, 0600) and keeps
//! one subscription per device in `~/.tcon/push-subscriptions.json` (0600). Pushes go out from
//! here over HTTPS to the browser vendor's push service; nothing comes in. The private key and
//! the subscriptions (endpoints are bearer-like secrets) never reach logs or API responses.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Contact the push services may use; a public URL, never a person's address.
const VAPID_SUBJECT: &str = "https://github.com/Tomkoooo/tCon";
/// Push services keep an undelivered message this long (seconds).
const TTL: u32 = 3600;
const RECORD_SIZE: u32 = 4096;

/// What a device subscribed with (`PushSubscription.toJSON()` in the browser) plus its settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    /// A name for the device ("iPhone"), shown in settings.
    #[serde(default)]
    pub label: String,
    /// Per-device overrides of the host defaults (see `notify::Settings`).
    #[serde(default)]
    pub settings: crate::notify::Overrides,
}

impl Subscription {
    /// A short stable id derived from the endpoint, safe to show and send back.
    pub fn id(&self) -> String {
        hex::encode(&Sha256::digest(self.endpoint.as_bytes())[..6])
    }
}

/// Is `endpoint` something we may POST to: https, and not a local or private address?
pub fn endpoint_ok(endpoint: &str) -> bool {
    let Some(rest) = endpoint.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("").to_ascii_lowercase();
    !(name.is_empty()
        || name == "localhost"
        || name.ends_with(".local")
        || name.ends_with(".internal")
        || name.parse::<std::net::IpAddr>().is_ok()
        || name.starts_with('[')
        || !name.contains('.'))
}

pub struct Vapid {
    key: SigningKey,
}

impl Vapid {
    /// Load the key pair, creating it on first use.
    pub fn load_or_create(path: &Path) -> Result<Self, String> {
        if let Ok(text) = fs::read_to_string(path) {
            let v: serde_json::Value = serde_json::from_str(&text)
                .map_err(|_| format!("{} is not valid JSON", path.display()))?;
            let raw = v["private"].as_str().unwrap_or("");
            let bytes = B64.decode(raw).map_err(|_| "bad VAPID key".to_string())?;
            let key = SigningKey::from_slice(&bytes).map_err(|_| "bad VAPID key".to_string())?;
            return Ok(Self { key });
        }
        let mut seed = [0u8; 32];
        let key = loop {
            getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
            if let Ok(k) = SigningKey::from_slice(&seed) {
                break k;
            }
        };
        let body = serde_json::json!({ "private": B64.encode(seed) }).to_string();
        write_private(path, body.as_bytes())?;
        Ok(Self { key })
    }

    /// The public key a browser needs (`applicationServerKey`), base64url.
    pub fn public_key(&self) -> String {
        B64.encode(self.key.verifying_key().to_encoded_point(false).as_bytes())
    }

    /// `Authorization` value for a push to `endpoint`.
    pub fn authorization(&self, endpoint: &str, now: u64) -> String {
        let aud = origin(endpoint);
        let head = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64.encode(
            serde_json::json!({ "aud": aud, "exp": now + 12 * 3600, "sub": VAPID_SUBJECT })
                .to_string(),
        );
        let signing = format!("{head}.{claims}");
        let sig: Signature = self.key.sign(signing.as_bytes());
        format!(
            "vapid t={signing}.{}, k={}",
            B64.encode(sig.to_bytes()),
            self.public_key()
        )
    }
}

fn origin(endpoint: &str) -> String {
    let (scheme, rest) = endpoint.split_once("://").unwrap_or(("https", endpoint));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{scheme}://{host}")
}

/// Write `bytes` to `path` readable by the owner only.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&tmp)
        .map_err(|e| format!("can't write {}: {e}", path.display()))?;
    f.write_all(bytes).map_err(|e| e.to_string())?;
    drop(f);
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Encrypt `plain` for a subscription (RFC 8291, one record). `secret` and `salt` are random
/// per message; they are parameters so the RFC's test vector can check this.
pub fn encrypt(
    ua_public: &[u8],
    auth: &[u8],
    plain: &[u8],
    secret: &SecretKey,
    salt: &[u8; 16],
) -> Result<Vec<u8>, String> {
    let ua = PublicKey::from_sec1_bytes(ua_public).map_err(|_| "bad p256dh key".to_string())?;
    let as_public = secret.public_key().to_encoded_point(false);
    let shared = p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), ua.as_affine());
    let mut info = b"WebPush: info\0".to_vec();
    info.extend_from_slice(ua_public);
    info.extend_from_slice(as_public.as_bytes());
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), shared.raw_secret_bytes())
        .expand(&info, &mut ikm)
        .map_err(|e| e.to_string())?;
    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let mut cek = [0u8; 16];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|e| e.to_string())?;
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|e| e.to_string())?;
    let mut data = plain.to_vec();
    data.push(2); // last record
    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|e| e.to_string())?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), data.as_slice())
        .map_err(|_| "encryption failed".to_string())?;
    let mut out = Vec::with_capacity(21 + 65 + ct.len());
    out.extend_from_slice(salt);
    out.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    out.push(65);
    out.extend_from_slice(as_public.as_bytes());
    out.extend_from_slice(&ct);
    Ok(out)
}

/// How a push ended.
#[derive(Debug, PartialEq)]
pub enum Sent {
    Ok,
    /// 404/410: the device unsubscribed; forget it.
    Gone,
    Failed(String),
}

/// Encrypt and POST one message. Blocking; call it off the async workers.
pub fn send(vapid: &Vapid, sub: &Subscription, payload: &[u8]) -> Sent {
    if !endpoint_ok(&sub.endpoint) {
        return Sent::Gone;
    }
    let (Ok(p256dh), Ok(auth)) = (B64.decode(&sub.p256dh), B64.decode(&sub.auth)) else {
        return Sent::Gone;
    };
    let mut seed = [0u8; 32];
    let mut salt = [0u8; 16];
    let secret = loop {
        if getrandom::fill(&mut seed).is_err() || getrandom::fill(&mut salt).is_err() {
            return Sent::Failed("no randomness".into());
        }
        if let Ok(k) = SecretKey::from_slice(&seed) {
            break k;
        }
    };
    let body = match encrypt(&p256dh, &auth, payload, &secret, &salt) {
        Ok(b) => b,
        Err(_) => return Sent::Gone,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .redirects(0)
        .build();
    let res = agent
        .post(&sub.endpoint)
        .set("Authorization", &vapid.authorization(&sub.endpoint, now))
        .set("Content-Encoding", "aes128gcm")
        .set("Content-Type", "application/octet-stream")
        .set("TTL", &TTL.to_string())
        .set("Urgency", "high")
        .send_bytes(&body);
    match res {
        Ok(_) => Sent::Ok,
        Err(ureq::Error::Status(404 | 410, _)) => Sent::Gone,
        // Never include the endpoint (a secret) in what we report.
        Err(ureq::Error::Status(code, _)) => Sent::Failed(format!("push service answered {code}")),
        Err(_) => Sent::Failed("push service unreachable".into()),
    }
}

/// The subscriptions file.
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
    pub fn load(&self) -> Vec<Subscription> {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, subs: &[Subscription]) -> Result<(), String> {
        let text = serde_json::to_string_pretty(subs).map_err(|e| e.to_string())?;
        write_private(&self.path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unb64(s: &str) -> Vec<u8> {
        B64.decode(s).unwrap()
    }

    /// RFC 8291 section 5: the worked example.
    #[test]
    fn matches_the_rfc_8291_example() {
        let secret =
            SecretKey::from_slice(&unb64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        let ua = unb64(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let auth = unb64("BTBZMqHH6r4Tts7J_aSIgg");
        let salt: [u8; 16] = unb64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let body = encrypt(
            &ua,
            &auth,
            b"When I grow up, I want to be a watermelon",
            &secret,
            &salt,
        )
        .unwrap();
        assert_eq!(
            B64.encode(body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn vapid_key_is_created_once_and_kept_private() {
        let dir = std::env::temp_dir().join(format!("tcon-vapid-{}", uuid::Uuid::new_v4()));
        let path = dir.join("push-vapid.json");
        let a = Vapid::load_or_create(&path).unwrap();
        let b = Vapid::load_or_create(&path).unwrap();
        assert_eq!(a.public_key(), b.public_key());
        assert_eq!(unb64(&a.public_key()).len(), 65);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let auth = a.authorization("https://push.example.com/send/abc", 1_000);
        assert!(auth.starts_with("vapid t="));
        assert!(auth.ends_with(&format!("k={}", a.public_key())));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_public_https_endpoints_are_used() {
        assert!(endpoint_ok("https://fcm.googleapis.com/fcm/send/abc"));
        assert!(endpoint_ok("https://web.push.apple.com/xyz"));
        for bad in [
            "http://fcm.googleapis.com/x",
            "https://localhost/x",
            "https://127.0.0.1/x",
            "https://192.168.0.12:8443/x",
            "https://[::1]/x",
            "https://nas/x",
            "https://printer.local/x",
            "file:///etc/passwd",
        ] {
            assert!(!endpoint_ok(bad), "{bad}");
        }
    }

    #[test]
    fn ids_do_not_reveal_the_endpoint() {
        let s = Subscription {
            endpoint: "https://push.example.com/secret-token".into(),
            ..Default::default()
        };
        assert_eq!(s.id().len(), 12);
        assert!(!s.id().contains("secret"));
    }
}
