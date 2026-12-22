//! Device identity, pairing and per-request authorization for remote access.
//!
//! Model (details and threats in `docs/remote-security.md`):
//! * The host has an Ed25519 identity ([`HostIdentity`]); every remote device has its own
//!   Ed25519 key. Devices are identified by the SHA-256 fingerprint of their public key.
//! * Pairing ([`PairingManager`]): the host shows `host public key + one-time secret`
//!   (QR). The device answers with a proof that it knows the secret (the secret itself
//!   never travels) and signs it with its key. The host then asks the user on screen to
//!   approve the device and pick a [`Scope`]; `terminal` needs a typed code. This is the
//!   only approval a device ever needs.
//! * Every later request is signed ([`Authenticator::verify`]): strictly increasing
//!   counter (replay), timestamp window, host key bound into the signed bytes (no
//!   cross-host replay), revoked / expired devices rejected, scope checked.
//!
//! This layer authenticates and authorizes; confidentiality comes from the channel
//! (Noise / pinned TLS) below it, which must be in place before any of this is exposed.
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A pairing offer is valid for this long.
pub const OFFER_TTL_SECS: i64 = 120;
/// How long a verified pairing request waits for the user to approve it on the host.
pub const PENDING_TTL_SECS: i64 = 120;
/// Wrong proofs allowed per offer before it is burned.
pub const MAX_PAIR_FAILURES: u32 = 5;
/// After an offer was burned by failures, no new offer can be made for this long.
pub const LOCKOUT_SECS: i64 = 60;
/// Allowed clock difference between device and host for signed requests.
pub const MAX_SKEW_SECS: i64 = 60;
/// Longest accepted device name (shown in the approval dialog, so keep it short).
pub const MAX_NAME_LEN: usize = 40;
/// Pending approvals the host keeps at the same time.
const MAX_PENDING: usize = 4;

const PAIR_TAG: &[u8] = b"tcon-pair-v1";
const REQ_TAG: &[u8] = b"tcon-req-v1";

// ───────────────────────────── errors ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    /// Input could not be decoded (bad base64, wrong key length, …).
    Malformed(&'static str),
    /// No active pairing offer (never started, already used, burned).
    NoOffer,
    OfferExpired,
    /// Too many wrong proofs; no pairing until the lockout ends.
    Locked,
    BadProof,
    BadSignature,
    /// The pending approval does not exist (expired, rejected, already handled).
    NoPending,
    /// The typed confirmation code for the `terminal` scope was wrong.
    BadConfirmCode,
    UnknownDevice,
    Revoked,
    DeviceExpired,
    /// Counter did not increase: a replayed or reordered message.
    Replay,
    /// Timestamp too far from the host's clock.
    Stale,
    Scope {
        have: Scope,
        need: Scope,
    },
    Storage(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuthError::Malformed(w) => write!(f, "malformed {w}"),
            AuthError::NoOffer => f.write_str("no active pairing offer"),
            AuthError::OfferExpired => f.write_str("pairing code expired"),
            AuthError::Locked => f.write_str("pairing is locked after too many failures"),
            AuthError::BadProof => f.write_str("wrong pairing secret"),
            AuthError::BadSignature => f.write_str("bad signature"),
            AuthError::NoPending => f.write_str("no such pending pairing"),
            AuthError::BadConfirmCode => f.write_str("wrong confirmation code"),
            AuthError::UnknownDevice => f.write_str("unknown device"),
            AuthError::Revoked => f.write_str("device was revoked"),
            AuthError::DeviceExpired => f.write_str("device access expired"),
            AuthError::Replay => f.write_str("replayed message"),
            AuthError::Stale => f.write_str("timestamp outside the allowed window"),
            AuthError::Scope { have, need } => {
                write!(f, "scope {have:?} does not allow {need:?}")
            }
            AuthError::Storage(e) => write!(f, "storage error: {e}"),
        }
    }
}

impl std::error::Error for AuthError {}

fn storage(e: impl fmt::Display) -> AuthError {
    AuthError::Storage(e.to_string())
}

// ───────────────────────────── helpers ─────────────────────────────

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    // The OS CSPRNG failing means the machine is unusable; never fall back to weak randomness.
    getrandom::fill(&mut b).expect("OS random number generator unavailable");
    b
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time equality for secrets and codes.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn decode32(s: &str, what: &'static str) -> Result<[u8; 32], AuthError> {
    let v = B64.decode(s).map_err(|_| AuthError::Malformed(what))?;
    v.try_into().map_err(|_| AuthError::Malformed(what))
}

fn verifying_key(public: &[u8; 32]) -> Result<VerifyingKey, AuthError> {
    VerifyingKey::from_bytes(public).map_err(|_| AuthError::Malformed("public key"))
}

/// Stable device id: first 16 bytes of SHA-256(public key), hex.
pub fn device_id(public: &[u8; 32]) -> String {
    hex(&Sha256::digest(public)[..16])
}

/// Strip control characters and cap the length: the name is shown in the approval dialog
/// and the audit log, so it must not be able to fake a line or a prompt.
pub fn sanitize_name(raw: &str) -> String {
    let s: String = raw.chars().filter(|c| !c.is_control()).collect();
    let s = s.trim();
    let s: String = s.chars().take(MAX_NAME_LEN).collect();
    if s.is_empty() {
        "Unnamed device".into()
    } else {
        s
    }
}

fn write_private(path: &Path, data: &[u8], create_new: bool) -> std::io::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true);
    if create_new {
        o.create_new(true);
    } else {
        o.create(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    f.write_all(data)?;
    f.sync_all()
}

#[cfg(unix)]
fn ensure_private(path: &Path) -> Result<(), AuthError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path).map_err(storage)?.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(AuthError::Storage(format!(
            "{} must not be accessible by others (mode {mode:o}, expected 600)",
            path.display()
        )));
    }
    Ok(())
}
#[cfg(not(unix))]
fn ensure_private(_: &Path) -> Result<(), AuthError> {
    Ok(())
}

// ───────────────────────────── scopes ─────────────────────────────

/// What a paired device may do. Ordered: each scope includes the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Read boards and agent status.
    View,
    /// Create, plan, start and stop tasks, answer agent prompts.
    Tasks,
    /// Raw pty access: code execution as the user.
    Terminal,
}

impl Scope {
    pub fn allows(self, need: Scope) -> bool {
        self >= need
    }
}

// ───────────────────────────── host identity ─────────────────────────────

/// The host's long-term Ed25519 key. Stored as a 0600 file in the app data dir; only Rust
/// ever reads it (never the webview).
pub struct HostIdentity {
    key: SigningKey,
}

impl HostIdentity {
    pub fn generate() -> Self {
        Self {
            key: SigningKey::from_bytes(&random::<32>()),
        }
    }

    /// Load the key at `path`, or create it (mode 0600) when missing. A key file that
    /// other users can read is refused instead of silently used.
    pub fn load_or_create(path: &Path) -> Result<Self, AuthError> {
        if path.exists() {
            ensure_private(path)?;
            let text = fs::read_to_string(path).map_err(storage)?;
            let seed = decode32(text.trim(), "host key file")?;
            return Ok(Self {
                key: SigningKey::from_bytes(&seed),
            });
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(storage)?;
        }
        let me = Self::generate();
        write_private(path, B64.encode(me.key.to_bytes()).as_bytes(), true).map_err(storage)?;
        Ok(me)
    }

    pub fn public(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    pub fn public_b64(&self) -> String {
        B64.encode(self.public())
    }

    /// Fingerprint the user can compare out of band (first 16 bytes of SHA-256, hex).
    pub fn fingerprint(&self) -> String {
        device_id(&self.public())
    }

    pub fn sign(&self, msg: &[u8]) -> [u8; 64] {
        self.key.sign(msg).to_bytes()
    }
}

// ───────────────────────────── devices ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Ed25519 public key, base64url.
    pub public: String,
    pub scope: Scope,
    pub created: i64,
    pub last_seen: i64,
    /// Unix time after which the device must be paired again. `None`: never.
    pub expires_at: Option<i64>,
    /// When set, `expires_at` is pushed to `now + renew_secs` on every accepted request
    /// (silent renewal while the device is in use).
    pub renew_secs: Option<i64>,
    pub revoked: bool,
    /// Highest request counter accepted so far.
    pub last_counter: u64,
}

/// Paired devices, optionally persisted as JSON (mode 0600).
#[derive(Debug, Default)]
pub struct DeviceStore {
    devices: HashMap<String, Device>,
    path: Option<PathBuf>,
}

impl DeviceStore {
    pub fn in_memory() -> Self {
        Self::default()
    }

    pub fn load(path: &Path) -> Result<Self, AuthError> {
        let mut s = Self {
            devices: HashMap::new(),
            path: Some(path.to_path_buf()),
        };
        if path.exists() {
            ensure_private(path)?;
            let text = fs::read_to_string(path).map_err(storage)?;
            let list: Vec<Device> = serde_json::from_str(&text).map_err(storage)?;
            s.devices = list.into_iter().map(|d| (d.id.clone(), d)).collect();
        }
        Ok(s)
    }

    fn save(&self) -> Result<(), AuthError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(storage)?;
        }
        let mut list: Vec<&Device> = self.devices.values().collect();
        list.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
        let json = serde_json::to_vec_pretty(&list).map_err(storage)?;
        // Write next to the target and rename: a crash never leaves a half-written file.
        let tmp = path.with_extension("tmp");
        write_private(&tmp, &json, false).map_err(storage)?;
        fs::rename(&tmp, path).map_err(storage)
    }

    pub fn get(&self, id: &str) -> Option<&Device> {
        self.devices.get(id)
    }

    /// All devices, oldest first (for the "connected devices" list).
    pub fn list(&self) -> Vec<&Device> {
        let mut v: Vec<&Device> = self.devices.values().collect();
        v.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
        v
    }

    fn insert(&mut self, d: Device) -> Result<(), AuthError> {
        self.devices.insert(d.id.clone(), d);
        self.save()
    }

    /// Revoke one device. It stays in the list (marked) so the audit trail makes sense;
    /// a revoked device can only come back by pairing again.
    pub fn revoke(&mut self, id: &str) -> Result<(), AuthError> {
        self.devices
            .get_mut(id)
            .ok_or(AuthError::UnknownDevice)?
            .revoked = true;
        self.save()
    }

    /// The "Disconnect all" kill switch. Returns how many devices were revoked.
    pub fn revoke_all(&mut self) -> Result<usize, AuthError> {
        let mut n = 0;
        for d in self.devices.values_mut().filter(|d| !d.revoked) {
            d.revoked = true;
            n += 1;
        }
        self.save()?;
        Ok(n)
    }

    /// Forget a device completely.
    pub fn remove(&mut self, id: &str) -> Result<(), AuthError> {
        self.devices.remove(id).ok_or(AuthError::UnknownDevice)?;
        self.save()
    }
}

// ───────────────────────────── pairing ─────────────────────────────

/// What the host shows (QR / short link) to start pairing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingOffer {
    pub host_public: String,
    pub secret: String,
    pub expires_at: i64,
}

impl PairingOffer {
    /// The text put into the QR code.
    pub fn to_link(&self) -> String {
        format!("tcon-pair:v1:{}.{}", self.host_public, self.secret)
    }

    pub fn from_link(link: &str, expires_at: i64) -> Result<Self, AuthError> {
        let rest = link
            .strip_prefix("tcon-pair:v1:")
            .ok_or(AuthError::Malformed("pairing link"))?;
        let (h, s) = rest
            .split_once('.')
            .ok_or(AuthError::Malformed("pairing link"))?;
        Ok(Self {
            host_public: h.into(),
            secret: s.into(),
            expires_at,
        })
    }
}

/// Sent by the new device. No secret inside, only a proof bound to both keys.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairRequest {
    pub device_public: String,
    pub name: String,
    pub proof: String,
    pub signature: String,
}

fn pair_proof(secret: &[u8; 32], host: &[u8; 32], device: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(PAIR_TAG);
    h.update(secret);
    h.update(host);
    h.update(device);
    h.finalize().into()
}

/// A verified request waiting for the user's decision on the host.
#[derive(Debug, Clone)]
pub struct PendingPairing {
    pub id: String,
    /// Sanitized name to show in "Pair '…'?".
    pub name: String,
    pub device_public: [u8; 32],
    pub device_fingerprint: String,
    /// Shown on the host; the user types it back to grant the `terminal` scope.
    pub terminal_code: String,
    pub expires_at: i64,
}

struct ActiveOffer {
    secret: [u8; 32],
    expires_at: i64,
    failures: u32,
}

pub struct PairingManager {
    offer: Option<ActiveOffer>,
    pending: HashMap<String, PendingPairing>,
    locked_until: i64,
}

impl Default for PairingManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PairingManager {
    pub fn new() -> Self {
        Self {
            offer: None,
            pending: HashMap::new(),
            locked_until: 0,
        }
    }

    /// Start pairing: a fresh single-use secret, replacing any earlier offer.
    pub fn start_offer(
        &mut self,
        host: &HostIdentity,
        now: i64,
    ) -> Result<PairingOffer, AuthError> {
        if now < self.locked_until {
            return Err(AuthError::Locked);
        }
        let secret = random::<32>();
        let expires_at = now + OFFER_TTL_SECS;
        self.offer = Some(ActiveOffer {
            secret,
            expires_at,
            failures: 0,
        });
        Ok(PairingOffer {
            host_public: host.public_b64(),
            secret: B64.encode(secret),
            expires_at,
        })
    }

    pub fn cancel_offer(&mut self) {
        self.offer = None;
    }

    /// Check a pairing request. On success the offer is consumed (single use) and a
    /// pending approval is created; the device is **not** trusted yet.
    pub fn handle_request(
        &mut self,
        host: &HostIdentity,
        req: &PairRequest,
        now: i64,
    ) -> Result<PendingPairing, AuthError> {
        self.pending.retain(|_, p| p.expires_at > now);
        if now < self.locked_until {
            return Err(AuthError::Locked);
        }
        let offer = self.offer.as_mut().ok_or(AuthError::NoOffer)?;
        if now >= offer.expires_at {
            self.offer = None;
            return Err(AuthError::OfferExpired);
        }
        let device_public = decode32(&req.device_public, "device key")?;
        let proof = decode32(&req.proof, "proof")?;
        let sig_bytes = B64
            .decode(&req.signature)
            .map_err(|_| AuthError::Malformed("signature"))?;
        let sig =
            Signature::from_slice(&sig_bytes).map_err(|_| AuthError::Malformed("signature"))?;
        let vk = verifying_key(&device_public)?;

        let expected = pair_proof(&offer.secret, &host.public(), &device_public);
        let proof_ok = ct_eq(&expected, &proof);
        // The signature proves the device holds the private key it presents.
        let sig_ok = vk.verify(&[PAIR_TAG, &proof[..]].concat(), &sig).is_ok();
        if !(proof_ok && sig_ok) {
            offer.failures += 1;
            if offer.failures >= MAX_PAIR_FAILURES {
                self.offer = None;
                self.locked_until = now + LOCKOUT_SECS;
            }
            return Err(if proof_ok {
                AuthError::BadSignature
            } else {
                AuthError::BadProof
            });
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(AuthError::Locked);
        }
        self.offer = None; // single use
        let code = u32::from_be_bytes(random::<4>()) % 1_000_000;
        let p = PendingPairing {
            id: hex(&random::<8>()),
            name: sanitize_name(&req.name),
            device_public,
            device_fingerprint: device_id(&device_public),
            terminal_code: format!("{code:06}"),
            expires_at: now + PENDING_TTL_SECS,
        };
        self.pending.insert(p.id.clone(), p.clone());
        Ok(p)
    }

    /// Every request waiting for the user (expired ones included until the next request).
    pub fn pending_list(&self) -> Vec<&PendingPairing> {
        self.pending.values().collect()
    }

    pub fn pending(&self, id: &str) -> Option<&PendingPairing> {
        self.pending.get(id)
    }

    pub fn reject(&mut self, id: &str) {
        self.pending.remove(id);
    }

    /// The user's decision on the host. `typed_code` must equal the pending
    /// `terminal_code` when `scope` is [`Scope::Terminal`]. `expires_in`/`renew` set the
    /// optional device expiry (see [`Device::renew_secs`]).
    #[allow(clippy::too_many_arguments)]
    pub fn confirm(
        &mut self,
        id: &str,
        scope: Scope,
        typed_code: Option<&str>,
        expires_in: Option<i64>,
        renew: bool,
        store: &mut DeviceStore,
        now: i64,
    ) -> Result<Device, AuthError> {
        let p = self.pending.get(id).ok_or(AuthError::NoPending)?;
        if now >= p.expires_at {
            self.pending.remove(id);
            return Err(AuthError::NoPending);
        }
        if scope == Scope::Terminal
            && !typed_code.is_some_and(|c| ct_eq(c.trim().as_bytes(), p.terminal_code.as_bytes()))
        {
            // Keep the pending entry so the user can retry; it still expires.
            return Err(AuthError::BadConfirmCode);
        }
        let p = self.pending.remove(id).ok_or(AuthError::NoPending)?;
        let device = Device {
            id: p.device_fingerprint,
            name: p.name,
            public: B64.encode(p.device_public),
            scope,
            created: now,
            last_seen: now,
            expires_at: expires_in.map(|s| now + s),
            renew_secs: if renew { expires_in } else { None },
            revoked: false,
            last_counter: 0,
        };
        store.insert(device.clone())?;
        Ok(device)
    }
}

// ───────────────────────────── requests ─────────────────────────────

/// A signed remote request (one per message once the channel is up).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedRequest {
    pub device_id: String,
    pub counter: u64,
    pub timestamp: i64,
    /// Request body; only its hash is signed, so framing is up to the transport.
    pub body: Vec<u8>,
    pub signature: String,
}

fn request_bytes(
    host: &[u8; 32],
    device_id: &str,
    counter: u64,
    timestamp: i64,
    body: &[u8],
) -> Vec<u8> {
    let mut v = Vec::with_capacity(160);
    v.extend_from_slice(REQ_TAG);
    v.extend_from_slice(host);
    v.extend_from_slice(&(device_id.len() as u32).to_be_bytes());
    v.extend_from_slice(device_id.as_bytes());
    v.extend_from_slice(&counter.to_be_bytes());
    v.extend_from_slice(&timestamp.to_be_bytes());
    v.extend_from_slice(&Sha256::digest(body));
    v
}

pub struct Authenticator;

impl Authenticator {
    /// Authenticate and authorize one request. Returns the device on success.
    ///
    /// Order matters: unknown / revoked / expired are rejected before any signature work,
    /// state (counter, last seen, renewal) only changes after the signature is valid, and
    /// the scope is checked last so an authentic-but-too-weak message still burns its
    /// counter (it cannot be replayed with a different `need`).
    pub fn verify(
        host: &HostIdentity,
        store: &mut DeviceStore,
        req: &SignedRequest,
        need: Scope,
        now: i64,
    ) -> Result<Device, AuthError> {
        let dev = store
            .devices
            .get(&req.device_id)
            .ok_or(AuthError::UnknownDevice)?;
        if dev.revoked {
            return Err(AuthError::Revoked);
        }
        if dev.expires_at.is_some_and(|t| now >= t) {
            return Err(AuthError::DeviceExpired);
        }
        let vk = verifying_key(&decode32(&dev.public, "stored device key")?)?;
        let sig_bytes = B64
            .decode(&req.signature)
            .map_err(|_| AuthError::Malformed("signature"))?;
        let sig =
            Signature::from_slice(&sig_bytes).map_err(|_| AuthError::Malformed("signature"))?;
        let msg = request_bytes(
            &host.public(),
            &req.device_id,
            req.counter,
            req.timestamp,
            &req.body,
        );
        vk.verify(&msg, &sig).map_err(|_| AuthError::BadSignature)?;
        if (now - req.timestamp).abs() > MAX_SKEW_SECS {
            return Err(AuthError::Stale);
        }
        if req.counter <= dev.last_counter {
            return Err(AuthError::Replay);
        }

        let dev = store
            .devices
            .get_mut(&req.device_id)
            .ok_or(AuthError::UnknownDevice)?;
        dev.last_counter = req.counter;
        dev.last_seen = now;
        if let Some(r) = dev.renew_secs {
            dev.expires_at = Some(now + r);
        }
        let out = dev.clone();
        store.save()?; // persist the counter: a restart must not reopen the replay window
        if !out.scope.allows(need) {
            return Err(AuthError::Scope {
                have: out.scope,
                need,
            });
        }
        Ok(out)
    }
}

// ───────────────────────────── audit log ─────────────────────────────

/// Append-only log of remote actions (`~/.tcon/remote-audit.log`, mode 0600), one line each:
/// `<rfc3339 time> <device id> <device name> <action> <outcome>`.
pub struct AuditLog {
    path: PathBuf,
}

impl AuditLog {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn clean(s: &str) -> String {
        s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    }

    pub fn record(
        &self,
        now: i64,
        device: Option<&Device>,
        action: &str,
        outcome: &str,
    ) -> Result<(), AuthError> {
        let time = chrono::DateTime::from_timestamp(now, 0)
            .map(|t| t.to_rfc3339())
            .unwrap_or_default();
        let (id, name) = device
            .map(|d| (d.id.as_str(), d.name.as_str()))
            .unwrap_or(("-", "-"));
        let line = format!(
            "{time} {id} {} {} {}\n",
            Self::clean(name).replace(' ', "_"),
            Self::clean(action).replace(' ', "_"),
            Self::clean(outcome)
        );
        let mut o = fs::OpenOptions::new();
        o.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(storage)?;
        }
        o.open(&self.path)
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(storage)
    }
}

// ───────────────────────────── client side (tests, reference) ─────────────────────────────

/// Reference implementation of what a device does. The PWA reimplements this with
/// WebCrypto Ed25519; native apps can use it as is. Also drives the tests.
pub struct DeviceKey {
    key: SigningKey,
    counter: u64,
}

impl DeviceKey {
    pub fn generate() -> Self {
        Self {
            key: SigningKey::from_bytes(&random::<32>()),
            counter: 0,
        }
    }

    /// Rebuild a stored key (the desktop client keeps it in `~/.tcon/remote/hosts.json`).
    pub fn from_secret(secret_b64: &str, counter: u64) -> Result<Self, AuthError> {
        Ok(Self {
            key: SigningKey::from_bytes(&decode32(secret_b64, "device key")?),
            counter,
        })
    }

    pub fn secret_b64(&self) -> String {
        B64.encode(self.key.to_bytes())
    }

    /// The last counter this key signed; store it so a restarted client never goes back.
    pub fn counter(&self) -> u64 {
        self.counter
    }

    pub fn public(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    pub fn id(&self) -> String {
        device_id(&self.public())
    }

    pub fn pair_request(&self, offer: &PairingOffer, name: &str) -> Result<PairRequest, AuthError> {
        let secret = decode32(&offer.secret, "secret")?;
        let host = decode32(&offer.host_public, "host key")?;
        let proof = pair_proof(&secret, &host, &self.public());
        let sig = self.key.sign(&[PAIR_TAG, &proof[..]].concat());
        Ok(PairRequest {
            device_public: B64.encode(self.public()),
            name: name.into(),
            proof: B64.encode(proof),
            signature: B64.encode(sig.to_bytes()),
        })
    }

    pub fn sign_request(&mut self, host_public: &[u8; 32], body: &[u8], now: i64) -> SignedRequest {
        self.counter += 1;
        self.sign_with(host_public, self.counter, body, now)
    }

    /// Sign with an explicit counter (tests use it for replay and ordering cases).
    pub fn sign_with(
        &self,
        host_public: &[u8; 32],
        counter: u64,
        body: &[u8],
        now: i64,
    ) -> SignedRequest {
        let id = self.id();
        let msg = request_bytes(host_public, &id, counter, now, body);
        SignedRequest {
            device_id: id,
            counter,
            timestamp: now,
            body: body.to_vec(),
            signature: B64.encode(self.key.sign(&msg).to_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000;

    /// Stored pairings are keyed by this id, so it must not change with the hashing library.
    #[test]
    fn device_ids_match_earlier_releases() {
        assert_eq!(device_id(&[3; 32]), "648aa5c579fb30f38af744d97d6ec840");
    }

    struct Rig {
        host: HostIdentity,
        pm: PairingManager,
        store: DeviceStore,
    }

    #[test]
    fn device_key_survives_a_restart() {
        let mut k = DeviceKey::generate();
        let host = HostIdentity::generate();
        k.sign_request(&host.public(), b"x", T0);
        let again = DeviceKey::from_secret(&k.secret_b64(), k.counter()).unwrap();
        assert_eq!(again.public(), k.public());
        assert_eq!(again.counter(), 1);
        assert!(DeviceKey::from_secret("nope", 0).is_err());
    }

    fn rig() -> Rig {
        Rig {
            host: HostIdentity::generate(),
            pm: PairingManager::new(),
            store: DeviceStore::in_memory(),
        }
    }

    /// Full happy-path pairing; returns the device key and its record.
    fn pair(
        r: &mut Rig,
        scope: Scope,
        expires_in: Option<i64>,
        renew: bool,
    ) -> (DeviceKey, Device) {
        let dk = DeviceKey::generate();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let req = dk.pair_request(&offer, "iPhone").unwrap();
        let p = r.pm.handle_request(&r.host, &req, T0 + 5).unwrap();
        let code = p.terminal_code.clone();
        let d =
            r.pm.confirm(
                &p.id,
                scope,
                Some(&code),
                expires_in,
                renew,
                &mut r.store,
                T0 + 10,
            )
            .unwrap();
        (dk, d)
    }

    fn host_pub(r: &Rig) -> [u8; 32] {
        r.host.public()
    }

    #[test]
    fn pairing_then_request_works() {
        let mut r = rig();
        let (mut dk, d) = pair(&mut r, Scope::Tasks, None, false);
        assert_eq!(d.name, "iPhone");
        let req = dk.sign_request(&host_pub(&r), b"start T-1", T0 + 20);
        let got =
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::Tasks, T0 + 21).unwrap();
        assert_eq!(got.id, dk.id());
    }

    #[test]
    fn expired_offer_is_rejected() {
        let mut r = rig();
        let dk = DeviceKey::generate();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let req = dk.pair_request(&offer, "x").unwrap();
        let err =
            r.pm.handle_request(&r.host, &req, T0 + OFFER_TTL_SECS)
                .unwrap_err();
        assert_eq!(err, AuthError::OfferExpired);
        // and it is gone for good
        assert_eq!(
            r.pm.handle_request(&r.host, &req, T0 + 1).unwrap_err(),
            AuthError::NoOffer
        );
    }

    #[test]
    fn offer_is_single_use() {
        let mut r = rig();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let a = DeviceKey::generate();
        let b = DeviceKey::generate();
        r.pm.handle_request(&r.host, &a.pair_request(&offer, "a").unwrap(), T0 + 1)
            .unwrap();
        // Same secret, second device (e.g. someone who photographed the QR)
        let err =
            r.pm.handle_request(&r.host, &b.pair_request(&offer, "b").unwrap(), T0 + 2)
                .unwrap_err();
        assert_eq!(err, AuthError::NoOffer);
    }

    #[test]
    fn wrong_secret_fails_and_locks_out() {
        let mut r = rig();
        let mut offer = r.pm.start_offer(&r.host, T0).unwrap();
        let real = offer.secret.clone();
        offer.secret = B64.encode(random::<32>());
        for _ in 0..MAX_PAIR_FAILURES {
            let dk = DeviceKey::generate();
            let req = dk.pair_request(&offer, "evil").unwrap();
            assert_eq!(
                r.pm.handle_request(&r.host, &req, T0 + 1).unwrap_err(),
                AuthError::BadProof
            );
        }
        // The offer is burned: even the real secret no longer works, and no new offer yet.
        offer.secret = real;
        let dk = DeviceKey::generate();
        let req = dk.pair_request(&offer, "late").unwrap();
        assert_eq!(
            r.pm.handle_request(&r.host, &req, T0 + 2).unwrap_err(),
            AuthError::Locked
        );
        assert_eq!(
            r.pm.start_offer(&r.host, T0 + 3).unwrap_err(),
            AuthError::Locked
        );
        assert!(r.pm.start_offer(&r.host, T0 + LOCKOUT_SECS + 1).is_ok());
    }

    /// Interop with the phone app: tests/pwaProtocol.test.ts signs the same request with WebCrypto
    /// and must produce this exact id and signature (Ed25519 is deterministic).
    #[test]
    fn the_browser_request_format_matches() {
        let seed: [u8; 32] = std::array::from_fn(|i| i as u8);
        let dev = DeviceKey {
            key: SigningKey::from_bytes(&seed),
            counter: 0,
        };
        assert_eq!(dev.id(), "56475aa75463474c0285df5dbf2bcab7");
        let body = br#"{"id":1,"cmd":"host.info","args":{}}"#;
        let req = dev.sign_with(&[7u8; 32], 5, body, 1_800_000_000);
        assert_eq!(
            req.signature,
            "pn_AjGcxDTkAsTfAV-bNyNjDJ2oRuM23zG2DB4_nqQdbShXZm2ylo9BIoWIhwMzTGvxXUWcVIHhSZfPQXqmqBw"
        );
    }

    #[test]
    fn proof_is_bound_to_the_device_key() {
        // An observer who sees a valid request cannot re-send it with their own key.
        let mut r = rig();
        let victim = DeviceKey::generate();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let mut req = victim.pair_request(&offer, "iPhone").unwrap();
        let attacker = DeviceKey::generate();
        req.device_public = B64.encode(attacker.public());
        assert_eq!(
            r.pm.handle_request(&r.host, &req, T0 + 1).unwrap_err(),
            AuthError::BadProof
        );
    }

    #[test]
    fn pairing_needs_key_possession() {
        // Right proof, signature made with a different key.
        let mut r = rig();
        let dk = DeviceKey::generate();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let mut req = dk.pair_request(&offer, "x").unwrap();
        let other = DeviceKey::generate().pair_request(&offer, "x").unwrap();
        req.signature = other.signature;
        assert_eq!(
            r.pm.handle_request(&r.host, &req, T0 + 1).unwrap_err(),
            AuthError::BadSignature
        );
    }

    #[test]
    fn device_is_not_trusted_before_confirmation() {
        let mut r = rig();
        let dk = DeviceKey::generate();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let p =
            r.pm.handle_request(&r.host, &dk.pair_request(&offer, "x").unwrap(), T0 + 1)
                .unwrap();
        let req = dk.sign_with(&host_pub(&r), 1, b"x", T0 + 2);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, T0 + 2).unwrap_err(),
            AuthError::UnknownDevice
        );
        r.pm.reject(&p.id);
        let err =
            r.pm.confirm(&p.id, Scope::View, None, None, false, &mut r.store, T0 + 3)
                .unwrap_err();
        assert_eq!(err, AuthError::NoPending);
    }

    #[test]
    fn pending_approval_expires() {
        let mut r = rig();
        let dk = DeviceKey::generate();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let p =
            r.pm.handle_request(&r.host, &dk.pair_request(&offer, "x").unwrap(), T0 + 1)
                .unwrap();
        let err =
            r.pm.confirm(
                &p.id,
                Scope::View,
                None,
                None,
                false,
                &mut r.store,
                T0 + 1 + PENDING_TTL_SECS,
            )
            .unwrap_err();
        assert_eq!(err, AuthError::NoPending);
    }

    #[test]
    fn terminal_scope_needs_the_typed_code() {
        let mut r = rig();
        let dk = DeviceKey::generate();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let p =
            r.pm.handle_request(&r.host, &dk.pair_request(&offer, "x").unwrap(), T0 + 1)
                .unwrap();
        let wrong = if p.terminal_code == "000000" {
            "000001"
        } else {
            "000000"
        };
        for code in [None, Some(wrong)] {
            let e =
                r.pm.confirm(
                    &p.id,
                    Scope::Terminal,
                    code,
                    None,
                    false,
                    &mut r.store,
                    T0 + 2,
                )
                .unwrap_err();
            assert_eq!(e, AuthError::BadConfirmCode);
        }
        // a click is enough for the lower scopes, and the entry survived the failures
        let d =
            r.pm.confirm(&p.id, Scope::Tasks, None, None, false, &mut r.store, T0 + 3)
                .unwrap();
        assert_eq!(d.scope, Scope::Tasks);
    }

    #[test]
    fn terminal_scope_with_right_code() {
        let mut r = rig();
        let (_, d) = pair(&mut r, Scope::Terminal, None, false);
        assert_eq!(d.scope, Scope::Terminal);
    }

    #[test]
    fn replayed_message_is_rejected() {
        let mut r = rig();
        let (mut dk, _) = pair(&mut r, Scope::Tasks, None, false);
        let req = dk.sign_request(&host_pub(&r), b"stop T-1", T0 + 20);
        Authenticator::verify(&r.host, &mut r.store, &req, Scope::Tasks, T0 + 20).unwrap();
        let e =
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::Tasks, T0 + 21).unwrap_err();
        assert_eq!(e, AuthError::Replay);
        // an older counter is a replay too, even if the signature is genuine
        let old = dk.sign_with(&host_pub(&r), 1, b"x", T0 + 22);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &old, Scope::Tasks, T0 + 22).unwrap_err(),
            AuthError::Replay
        );
    }

    #[test]
    fn tampered_body_or_counter_fails() {
        let mut r = rig();
        let (mut dk, _) = pair(&mut r, Scope::Tasks, None, false);
        let mut req = dk.sign_request(&host_pub(&r), b"view", T0 + 20);
        req.body = b"rm -rf".to_vec();
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::Tasks, T0 + 20).unwrap_err(),
            AuthError::BadSignature
        );
        let mut req = dk.sign_request(&host_pub(&r), b"view", T0 + 20);
        req.counter += 100;
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::Tasks, T0 + 20).unwrap_err(),
            AuthError::BadSignature
        );
    }

    #[test]
    fn wrong_key_is_rejected() {
        let mut r = rig();
        let (dk, _) = pair(&mut r, Scope::Tasks, None, false);
        // Attacker knows the device id but signs with their own key.
        let mut forged = DeviceKey::generate().sign_with(&host_pub(&r), 5, b"x", T0 + 20);
        forged.device_id = dk.id();
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &forged, Scope::View, T0 + 20)
                .unwrap_err(),
            AuthError::BadSignature
        );
        // Unknown id
        let stranger = DeviceKey::generate().sign_with(&host_pub(&r), 1, b"x", T0 + 20);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &stranger, Scope::View, T0 + 20)
                .unwrap_err(),
            AuthError::UnknownDevice
        );
    }

    #[test]
    fn request_for_another_host_is_rejected() {
        let mut r = rig();
        let (mut dk, _) = pair(&mut r, Scope::Tasks, None, false);
        let other_host = HostIdentity::generate();
        let req = dk.sign_request(&other_host.public(), b"x", T0 + 20);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, T0 + 20).unwrap_err(),
            AuthError::BadSignature
        );
    }

    #[test]
    fn stale_or_future_timestamp_is_rejected() {
        let mut r = rig();
        let (mut dk, _) = pair(&mut r, Scope::Tasks, None, false);
        let old = dk.sign_request(&host_pub(&r), b"x", T0 + 20);
        assert_eq!(
            Authenticator::verify(
                &r.host,
                &mut r.store,
                &old,
                Scope::View,
                T0 + 20 + MAX_SKEW_SECS + 1
            )
            .unwrap_err(),
            AuthError::Stale
        );
        let future = dk.sign_request(&host_pub(&r), b"x", T0 + 500);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &future, Scope::View, T0 + 20)
                .unwrap_err(),
            AuthError::Stale
        );
    }

    #[test]
    fn scope_escalation_is_denied() {
        let mut r = rig();
        let (mut dk, _) = pair(&mut r, Scope::View, None, false);
        let req = dk.sign_request(&host_pub(&r), b"pty write", T0 + 20);
        let e = Authenticator::verify(&r.host, &mut r.store, &req, Scope::Terminal, T0 + 20)
            .unwrap_err();
        assert_eq!(
            e,
            AuthError::Scope {
                have: Scope::View,
                need: Scope::Terminal
            }
        );
        // The same message cannot be resent under a weaker requirement (counter was used).
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, T0 + 21).unwrap_err(),
            AuthError::Replay
        );
        // A stored scope edit on the wire is meaningless: scope only comes from the host's store.
        let ok = dk.sign_request(&host_pub(&r), b"read", T0 + 22);
        Authenticator::verify(&r.host, &mut r.store, &ok, Scope::View, T0 + 22).unwrap();
    }

    #[test]
    fn scopes_are_ordered() {
        assert!(Scope::Terminal.allows(Scope::Tasks));
        assert!(Scope::Tasks.allows(Scope::View));
        assert!(!Scope::View.allows(Scope::Tasks));
        assert!(!Scope::Tasks.allows(Scope::Terminal));
    }

    #[test]
    fn revoked_device_is_rejected_and_revoke_all_works() {
        let mut r = rig();
        let (mut a, da) = pair(&mut r, Scope::Tasks, None, false);
        let (mut b, _) = pair(&mut r, Scope::View, None, false);
        let req = a.sign_request(&host_pub(&r), b"x", T0 + 20);
        Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, T0 + 20).unwrap();
        r.store.revoke(&da.id).unwrap();
        let req = a.sign_request(&host_pub(&r), b"x", T0 + 21);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, T0 + 21).unwrap_err(),
            AuthError::Revoked
        );
        // b still works until "Disconnect all"
        let req = b.sign_request(&host_pub(&r), b"x", T0 + 22);
        Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, T0 + 22).unwrap();
        assert_eq!(r.store.revoke_all().unwrap(), 1);
        let req = b.sign_request(&host_pub(&r), b"x", T0 + 23);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, T0 + 23).unwrap_err(),
            AuthError::Revoked
        );
    }

    #[test]
    fn expired_device_is_rejected() {
        let mut r = rig();
        let (mut dk, d) = pair(&mut r, Scope::Tasks, Some(1000), false);
        assert_eq!(d.expires_at, Some(T0 + 10 + 1000));
        let ok = dk.sign_request(&host_pub(&r), b"x", T0 + 500);
        Authenticator::verify(&r.host, &mut r.store, &ok, Scope::View, T0 + 500).unwrap();
        let late = dk.sign_request(&host_pub(&r), b"x", T0 + 2000);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &late, Scope::View, T0 + 2000)
                .unwrap_err(),
            AuthError::DeviceExpired
        );
    }

    #[test]
    fn expiry_renews_silently_while_in_use() {
        let mut r = rig();
        let (mut dk, _) = pair(&mut r, Scope::Tasks, Some(1000), true);
        for i in 1..=5 {
            let now = T0 + i * 800; // each gap is below the 1000 s window
            let req = dk.sign_request(&host_pub(&r), b"x", now);
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, now).unwrap();
        }
        let now = T0 + 5 * 800 + 1001;
        let req = dk.sign_request(&host_pub(&r), b"x", now);
        assert_eq!(
            Authenticator::verify(&r.host, &mut r.store, &req, Scope::View, now).unwrap_err(),
            AuthError::DeviceExpired
        );
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(
            sanitize_name("iPhone\n2026 pair 'root'?\u{7}"),
            "iPhone2026 pair 'root'?"
        );
        assert_eq!(sanitize_name("   "), "Unnamed device");
        assert_eq!(
            sanitize_name(&"x".repeat(500)).chars().count(),
            MAX_NAME_LEN
        );
    }

    #[test]
    fn pairing_link_roundtrip() {
        let mut r = rig();
        let offer = r.pm.start_offer(&r.host, T0).unwrap();
        let back = PairingOffer::from_link(&offer.to_link(), offer.expires_at).unwrap();
        assert_eq!(back, offer);
        assert!(PairingOffer::from_link("http://evil", 0).is_err());
    }

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tcon-auth-test-{name}-{}", hex(&random::<6>())));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    #[test]
    fn host_key_persists_with_mode_600_and_rejects_loose_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp_dir("hostkey");
        let path = dir.join("remote").join("host.key");
        let a = HostIdentity::load_or_create(&path).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let b = HostIdentity::load_or_create(&path).unwrap();
        assert_eq!(a.public(), b.public());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            HostIdentity::load_or_create(&path),
            Err(AuthError::Storage(_))
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn device_store_and_counter_survive_restart() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp_dir("devices");
        let path = dir.join("devices.json");
        let host = HostIdentity::generate();
        let mut pm = PairingManager::new();
        let mut store = DeviceStore::load(&path).unwrap();
        let mut dk = DeviceKey::generate();
        let offer = pm.start_offer(&host, T0).unwrap();
        let p = pm
            .handle_request(&host, &dk.pair_request(&offer, "iPhone").unwrap(), T0 + 1)
            .unwrap();
        pm.confirm(&p.id, Scope::Tasks, None, None, false, &mut store, T0 + 2)
            .unwrap();
        let req = dk.sign_request(&host.public(), b"x", T0 + 3);
        Authenticator::verify(&host, &mut store, &req, Scope::View, T0 + 3).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // "Restart": reload from disk; the old message must still be a replay.
        let mut store2 = DeviceStore::load(&path).unwrap();
        assert_eq!(
            Authenticator::verify(&host, &mut store2, &req, Scope::View, T0 + 4).unwrap_err(),
            AuthError::Replay
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn audit_log_is_private_and_one_line_per_event() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp_dir("audit");
        let path = dir.join("remote-audit.log");
        let log = AuditLog::new(path.clone());
        let mut r = rig();
        let (_, d) = pair(&mut r, Scope::View, None, false);
        log.record(T0, Some(&d), "tasks.start", "ok").unwrap();
        log.record(T0 + 1, None, "pair\nFAKE LINE", "denied")
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.lines().next().unwrap().contains("iPhone"));
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
