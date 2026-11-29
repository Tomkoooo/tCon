//! The bearer token in `~/.tcon/host-token`: 32 random bytes as hex, file mode 0600.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn default_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join(".tcon")
        .join("host-token")
}

fn generate() -> Result<String, String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| format!("no random source: {e}"))?;
    Ok(hex::encode(buf))
}

#[cfg(unix)]
fn restrict(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.permissions().mode() & 0o077 != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[cfg(not(unix))]
fn restrict(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Read the token, creating the file on first use. Returns `(token, created)`.
pub fn load_or_create(path: &Path) -> Result<(String, bool), String> {
    if let Ok(s) = fs::read_to_string(path) {
        let t = s.trim().to_string();
        if t.len() >= 32 {
            restrict(path)?;
            return Ok((t, false));
        }
        if !t.is_empty() {
            return Err(format!(
                "{} holds a token that is too short; delete it to get a new one",
                path.display()
            ));
        }
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let token = generate()?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .map_err(|e| format!("can't write {}: {e}", path.display()))?;
    f.write_all(format!("{token}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    restrict(path)?;
    Ok((token, true))
}

/// Constant-time comparison, so response timing doesn't leak how much of a guess matched.
pub fn matches(expected: &str, given: &str) -> bool {
    let (a, b) = (expected.as_bytes(), given.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_once_with_private_mode() {
        let dir = std::env::temp_dir().join(format!("tcon-host-token-{}", uuid::Uuid::new_v4()));
        let p = dir.join("host-token");
        let (a, created) = load_or_create(&p).unwrap();
        assert!(created);
        assert_eq!(a.len(), 64);
        let (b, created) = load_or_create(&p).unwrap();
        assert!(!created);
        assert_eq!(a, b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(matches(&a, &b));
        assert!(!matches(&a, &a[1..]));
        let _ = fs::remove_dir_all(dir);
    }
}
