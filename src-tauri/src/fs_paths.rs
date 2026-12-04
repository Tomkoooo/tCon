//! Which of the paths a terminal shows exist (T-102): the terminal underlines only those, and a
//! click opens them in the editor. Paths tCon won't open (credential folders) come back as `None`.
use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPath {
    pub path: String,
    pub is_dir: bool,
}

/// Absolute paths in, one answer per path out.
pub fn resolve_paths(
    paths: &[String],
    allowed: impl Fn(&str) -> bool,
) -> Vec<Option<ResolvedPath>> {
    paths
        .iter()
        .map(|p| {
            if !p.starts_with('/') || !allowed(p) {
                return None;
            }
            let meta = std::fs::metadata(p).ok()?;
            Some(ResolvedPath {
                path: p.clone(),
                is_dir: meta.is_dir(),
            })
        })
        .collect()
}

#[tauri::command]
pub async fn fs_resolve_paths(paths: Vec<String>) -> Result<Vec<Option<ResolvedPath>>, String> {
    if paths.len() > 200 {
        return Err("too many paths".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        resolve_paths(&paths, |p| crate::security::check_fs_access(p).is_ok())
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn existing_missing_denied_and_relative() {
        let dir = std::env::temp_dir().join(format!("tcon-paths-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let s = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
        let paths = vec![
            s(dir.join("a.txt")),
            s(dir.join("sub")),
            s(dir.join("missing.txt")),
            "relative/a.txt".into(),
            s(dir.join("secret.txt")),
        ];
        std::fs::write(dir.join("secret.txt"), "x").unwrap();
        let got = resolve_paths(&paths, |p| !p.ends_with("secret.txt"));
        assert_eq!(got[0].as_ref().map(|r| r.is_dir), Some(false));
        assert_eq!(got[1].as_ref().map(|r| r.is_dir), Some(true));
        assert_eq!(got[2], None);
        assert_eq!(got[3], None);
        assert_eq!(got[4], None, "denied paths are not reported");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn credential_folders_are_denied() {
        let home = crate::security::home().unwrap();
        let ssh = home
            .join(".ssh")
            .join("id_ed25519")
            .to_string_lossy()
            .into_owned();
        assert!(crate::security::check_fs_access(&ssh).is_err());
    }
}
