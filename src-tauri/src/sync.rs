//! IDE sync: an encrypted, offline bundle of the things that may move between devices
//! (settings, keybindings, the project list, profile names/colors). See `docs/sync.md`.
//!
//! No server, no account: the bundle is sealed with a passphrase (Argon2id → ChaCha20-Poly1305)
//! and the user carries the file, or later the paired-device channel carries it.
//!
//! What is **never** synced is enforced here, not just by convention:
//! * the bundle only has the sections in [`Bundle`] (an allowlist by construction),
//! * [`is_syncable_path`] (in `tcon_core::sync`) is the gate any file-based sync must pass,
//! * profile `env` values are dropped on export and never overwritten on import.
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use chacha20poly1305::ChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::db::Db;

const FORMAT: &str = "tcon-sync-v1";
const MIN_PASSPHRASE: usize = 8;
/// Refuse to decrypt absurdly large inputs.
const MAX_BUNDLE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncProject {
    pub path: String,
    pub pinned: bool,
    /// Clone URL of `origin` (never with credentials), so another device or a server can get the
    /// project by its repository instead of by folder. Older bundles don't have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
}

/// Profile without `env`: env values can hold secrets and stay on the device.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncProfile {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bundle {
    pub created_at: String,
    /// Text of ~/.tcon/settings.json.
    pub settings: Option<String>,
    /// Text of ~/.tcon/keybindings.json.
    pub keybindings: Option<String>,
    pub projects: Vec<SyncProject>,
    pub profiles: Vec<SyncProfile>,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    salt: String,
    nonce: String,
    ct: String,
}

fn derive(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let mut key = [0u8; 32];
    // Part of the file format: written out so a library default can't change it.
    let params = Params::new(19 * 1024, 2, 1, Some(32))
        .map_err(|e| format!("key derivation failed: {e}"))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| format!("key derivation failed: {e}"))?;
    Ok(key)
}

/// Encrypt a bundle with a passphrase. Output is a small JSON text.
pub fn seal(bundle: &Bundle, passphrase: &str) -> Result<String, String> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(format!(
            "Passphrase must be at least {MIN_PASSPHRASE} characters."
        ));
    }
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut salt).map_err(|e| e.to_string())?;
    getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
    let key = derive(passphrase, &salt)?;
    let plain = serde_json::to_vec(bundle).map_err(|e| e.to_string())?;
    let ct = ChaCha20Poly1305::new(&key.into())
        .encrypt(&nonce.into(), plain.as_ref())
        .map_err(|_| "encryption failed".to_string())?;
    serde_json::to_string(&Envelope {
        format: FORMAT.into(),
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        ct: B64.encode(ct),
    })
    .map_err(|e| e.to_string())
}

/// Decrypt and validate a bundle. A wrong passphrase and a tampered file look the same.
pub fn open(text: &str, passphrase: &str) -> Result<Bundle, String> {
    if text.len() > MAX_BUNDLE_BYTES {
        return Err("Sync file is too large.".into());
    }
    let env: Envelope =
        serde_json::from_str(text).map_err(|_| "Not a tCon sync file.".to_string())?;
    if env.format != FORMAT {
        return Err("Unsupported sync file version.".into());
    }
    let dec = |s: &str| B64.decode(s).map_err(|_| "Corrupt sync file.".to_string());
    let (salt, nonce, ct) = (dec(&env.salt)?, dec(&env.nonce)?, dec(&env.ct)?);
    let nonce: [u8; 12] = nonce
        .try_into()
        .map_err(|_| "Corrupt sync file.".to_string())?;
    if salt.len() < 8 {
        return Err("Corrupt sync file.".into());
    }
    let key = derive(passphrase, &salt)?;
    let plain = ChaCha20Poly1305::new(&key.into())
        .decrypt(&nonce.into(), ct.as_ref())
        .map_err(|_| "Wrong passphrase or damaged file.".to_string())?;
    let bundle: Bundle = serde_json::from_slice(&plain)
        .map_err(|_| "Sync file has unexpected content.".to_string())?;
    // Refuse bundles from a modified exporter that carry paths pointing at credential areas.
    for p in &bundle.projects {
        if !Path::new(&p.path).is_absolute() || p.path.contains("..") {
            return Err("Sync file contains an invalid project path.".into());
        }
    }
    Ok(bundle)
}

fn config_text(name: &str) -> Option<String> {
    std::fs::read_to_string(crate::themes::tcon_dir().join(name)).ok()
}

fn collect(db: &Db) -> Result<Bundle, String> {
    let projects = db
        .recent(500)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|r| {
            // Only repositories with a safe `origin` carry a remote (credentials are refused).
            let repo = std::path::Path::new(&r.path)
                .is_dir()
                .then(|| tcon_core::repo::detect(std::path::Path::new(&r.path), false))
                .flatten();
            SyncProject {
                path: r.path,
                pinned: r.pinned,
                remote: repo.as_ref().map(|x| x.remote.clone()),
                default_branch: repo.map(|x| x.default_branch),
            }
        })
        .collect();
    let profiles = db
        .profiles()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|p| SyncProfile {
            id: p.id,
            name: p.name,
            color: p.color,
        })
        .collect();
    Ok(Bundle {
        created_at: chrono::Utc::now().to_rfc3339(),
        settings: config_text("settings.json"),
        keybindings: config_text("keybindings.json"),
        projects,
        profiles,
    })
}

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub settings: bool,
    pub keybindings: bool,
    pub projects_added: usize,
    pub profiles_added: usize,
    /// Projects whose folder doesn't exist here but that have a remote: "Clone…" candidates.
    pub missing: Vec<MissingProject>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MissingProject {
    pub path: String,
    pub name: String,
    pub remote: String,
}

fn apply(db: &Db, b: Bundle) -> Result<ImportReport, String> {
    let mut rep = ImportReport::default();
    let dir = crate::themes::tcon_dir();
    for (name, text, flag) in [
        ("settings.json", &b.settings, &mut rep.settings),
        ("keybindings.json", &b.keybindings, &mut rep.keybindings),
    ] {
        if let Some(t) = text {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let target = dir.join(name);
            // Keep the previous file next to it so an import is reversible.
            if target.exists() {
                let _ = std::fs::copy(&target, dir.join(format!("{name}.before-sync")));
            }
            std::fs::write(&target, t).map_err(|e| e.to_string())?;
            *flag = true;
        }
    }
    let known: std::collections::HashSet<String> = db
        .recent(5000)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|r| r.path)
        .collect();
    for p in b.projects {
        // A remote from a modified exporter (credentials, local paths) is dropped, not trusted.
        if let Some(r) = p.remote.as_deref()
            && !std::path::Path::new(&p.path).exists()
            && tcon_core::repo::parse_remote(r, false).is_ok()
        {
            rep.missing.push(MissingProject {
                name: std::path::Path::new(&p.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: p.path.clone(),
                remote: r.to_string(),
            });
        }
        if !known.contains(&p.path) {
            db.touch_recent(&p.path).map_err(|e| e.to_string())?;
            rep.projects_added += 1;
        }
        if p.pinned {
            db.set_pinned(&p.path, true).map_err(|e| e.to_string())?;
        }
    }
    let have: std::collections::HashSet<String> = db
        .profiles()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|p| p.id)
        .collect();
    for p in b.profiles {
        // Existing profiles keep their env; new ones arrive with an empty env.
        if !have.contains(&p.id) {
            db.save_profile(&crate::db::Profile {
                id: p.id,
                name: p.name,
                color: p.color,
                env: Default::default(),
            })
            .map_err(|e| e.to_string())?;
            rep.profiles_added += 1;
        }
    }
    Ok(rep)
}

/// Encrypted sync file text for the current settings, projects and profiles.
#[tauri::command]
pub fn sync_export(db: State<'_, Db>, passphrase: String) -> Result<String, String> {
    seal(&collect(&db)?, &passphrase)
}

/// Decrypt a sync file and merge it in. Settings/keybindings replace the local file (a
/// `.before-sync` copy is kept); projects and profiles are only added.
#[tauri::command]
pub fn sync_import(
    db: State<'_, Db>,
    text: String,
    passphrase: String,
) -> Result<ImportReport, String> {
    apply(&db, open(&text, &passphrase)?)
}

/// Clone a project that came with a sync file into `<parent>/<repo name>` and add it to the
/// recent projects. Only https/ssh remotes without credentials; never overwrites a folder.
#[tauri::command]
pub async fn sync_clone_project(
    db: State<'_, Db>,
    remote: String,
    parent: String,
) -> Result<String, String> {
    let (id, url) = tcon_core::repo::parse_remote(&remote, false)?;
    let parent_path = Path::new(&parent);
    if !parent_path.is_absolute() || parent.contains("..") {
        return Err("Pick an absolute folder to clone into.".into());
    }
    let name = id.rsplit('/').next().unwrap_or("project").to_string();
    let dest = parent_path.join(&name);
    if dest.exists() {
        return Err(format!("{} already exists.", dest.display()));
    }
    std::fs::create_dir_all(parent_path).map_err(|e| e.to_string())?;
    let (cwd, dest_s) = (parent.clone(), dest.to_string_lossy().into_owned());
    tauri::async_runtime::spawn_blocking(move || {
        tcon_core::process::git(&cwd, &["clone", "--quiet", "--", &url, &dest_s])
    })
    .await
    .map_err(|e| e.to_string())??;
    let dest_s = dest.to_string_lossy().into_owned();
    db.touch_recent(&dest_s).map_err(|e| e.to_string())?;
    Ok(dest_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Bundle {
        Bundle {
            created_at: "2026-11-29T00:00:00Z".into(),
            settings: Some("{ \"update.autoCheck\": true }".into()),
            keybindings: None,
            projects: vec![SyncProject {
                path: "/Users/a/proj".into(),
                pinned: true,
                remote: Some("https://github.com/a/proj.git".into()),
                default_branch: Some("main".into()),
            }],
            profiles: vec![SyncProfile {
                id: "p1".into(),
                name: "Work".into(),
                color: "#fff".into(),
            }],
        }
    }

    #[test]
    fn round_trip() {
        let sealed = seal(&sample(), "correct horse").unwrap();
        assert!(!sealed.contains("autoCheck"));
        assert_eq!(open(&sealed, "correct horse").unwrap(), sample());
    }

    /// Written with argon2 0.5.3 and chacha20poly1305 0.10.1, the versions of tCon 0.4.0-alpha.7:
    /// files exported by earlier releases must keep opening.
    /// Unix only: the fixture's project path isn't absolute on Windows.
    #[cfg(unix)]
    #[test]
    fn opens_a_file_exported_by_an_earlier_release() {
        const OLD: &str = r#"{"format":"tcon-sync-v1","salt":"BwcHBwcHBwcHBwcHBwcHBw==","nonce":"CQkJCQkJCQkJCQkJ","ct":"Vmpbf1ACnR/9kqdn6KPGcrBdJJCSo8KdmkDEdIbCiRqPjVi5M3VTXUcrr6VzKJre5CoMDvCgYXbkePxuUrKvrJOdBW+bJl0V5goHMO2F6ysePpG5o1TybCODzXBvVa3XIpLBEdI+rKs938nwxEccWSGiAxWWJ3SoTUda7IQ3QPRUPPXDah1oI6qGR6XwIscF7/6KZ5wCzmP7vhpe4DoyPOULJKcltTShmc7+rT7QXeveKKCqfwu98xVnnJ2k6hyhuwoFbir2cojAGzb1nyNB153AhZowscoOVkCDD3r7BB4cXFhORqQsJ9fxGAfWu+m83/jpvL3UC7hdmjCGtSYlLerk0bMdaw7JAFvu1Gmd1LvYbL0zk8Rl2UxEovcH"}"#;
        assert_eq!(open(OLD, "correct horse").unwrap(), sample());
    }

    #[test]
    fn wrong_passphrase_and_tamper_fail() {
        let sealed = seal(&sample(), "correct horse").unwrap();
        assert!(open(&sealed, "wrong horse!").is_err());
        let mut env: Envelope = serde_json::from_str(&sealed).unwrap();
        let mut ct = B64.decode(&env.ct).unwrap();
        ct[0] ^= 1;
        env.ct = B64.encode(ct);
        assert!(open(&serde_json::to_string(&env).unwrap(), "correct horse").is_err());
        assert!(open("garbage", "correct horse").is_err());
    }

    #[test]
    fn old_bundles_without_a_remote_still_open() {
        let b: Bundle = serde_json::from_str(
            r#"{"createdAt":"x","projects":[{"path":"/a/b","pinned":false}],"profiles":[]}"#,
        )
        .unwrap();
        assert_eq!(b.projects[0].remote, None);
        // And the field is left out when there is none.
        let json = serde_json::to_string(&b).unwrap();
        assert!(!json.contains("remote"));
    }

    #[test]
    fn short_passphrase_rejected() {
        assert!(seal(&sample(), "short").is_err());
    }

    #[test]
    fn bundle_has_no_env_or_session_fields() {
        let json = serde_json::to_string(&sample()).unwrap();
        for bad in ["env", "session", "token", "claude", "credential"] {
            assert!(!json.to_lowercase().contains(bad), "{bad}");
        }
        // Unknown sections are refused, so a bundle can't smuggle extra data in.
        assert!(
            serde_json::from_str::<Bundle>(
                r#"{"createdAt":"x","projects":[],"profiles":[],"sessions":["a"]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn import_rejects_relative_project_paths() {
        let mut b = sample();
        b.projects[0].path = "../../.claude".into();
        let sealed = seal(&b, "correct horse").unwrap();
        assert!(open(&sealed, "correct horse").is_err());
    }
}
