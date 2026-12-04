//! Explorer file actions (T-100): new file or folder, rename, move to the Trash.
//! Same rules as the drag-and-drop operations in `fs_ops`: credential folders are refused,
//! `.git` is never touched and nothing is overwritten. Deleting always goes to the OS Trash.
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::security::check_fs_access;

fn has_git(p: &Path) -> bool {
    p.components()
        .any(|c| matches!(c, Component::Normal(s) if s == ".git"))
}

/// A single file or folder name: not empty, no slash, not `.`/`..`/`.git`.
pub fn check_name(name: &str) -> Result<(), String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("the name is empty".into());
    }
    if n.contains('/') || n.contains('\0') || n.contains('\\') {
        return Err("a name can't contain / or \\".into());
    }
    if n == "." || n == ".." || n == ".git" {
        return Err(format!("\"{n}\" can't be used as a name"));
    }
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

pub fn create_sync(
    dir: &str,
    name: &str,
    is_dir: bool,
    allowed: &dyn Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    check_name(name)?;
    let dir = Path::new(dir);
    if !dir.is_dir() {
        return Err("the folder does not exist".into());
    }
    let target: PathBuf = dir.join(name.trim());
    let t = target.to_string_lossy().into_owned();
    allowed(&t)?;
    if has_git(&target) {
        return Err(".git is never changed".into());
    }
    if fs::symlink_metadata(&target).is_ok() {
        return Err(format!("{} already exists", name.trim()));
    }
    if is_dir {
        fs::create_dir(&target).map_err(|e| e.to_string())?;
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|e| e.to_string())?;
    }
    Ok(t)
}

pub fn rename_sync(
    path: &str,
    new_name: &str,
    allowed: &dyn Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    check_name(new_name)?;
    let src = Path::new(path);
    allowed(path)?;
    if has_git(src) {
        return Err(".git is never changed".into());
    }
    fs::symlink_metadata(src).map_err(|_| format!("{path} does not exist"))?;
    let parent = src.parent().ok_or("can't rename this")?;
    let target = parent.join(new_name.trim());
    let t = target.to_string_lossy().into_owned();
    allowed(&t)?;
    if target == src {
        return Ok(t);
    }
    // A clash is refused, except a case-only rename of the same file (macOS: a.txt → A.txt).
    if fs::symlink_metadata(&target).is_ok() && !same_file(src, &target) {
        return Err(format!("{} already exists", new_name.trim()));
    }
    fs::rename(src, &target).map_err(|e| e.to_string())?;
    Ok(t)
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrashResult {
    pub done: Vec<String>,
    pub errors: Vec<String>,
}

pub fn trash_sync(
    paths: &[String],
    allowed: &dyn Fn(&str) -> Result<(), String>,
    delete: &dyn Fn(&Path) -> Result<(), String>,
) -> TrashResult {
    let mut r = TrashResult::default();
    for p in paths {
        let path = Path::new(p);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.clone());
        let res = allowed(p)
            .and_then(|_| {
                if has_git(path) {
                    Err(".git is never deleted".into())
                } else {
                    Ok(())
                }
            })
            .and_then(|_| {
                fs::symlink_metadata(path)
                    .map(|_| ())
                    .map_err(|_| "it does not exist".to_string())
            })
            .and_then(|_| delete(path));
        match res {
            Ok(()) => r.done.push(p.clone()),
            Err(e) => r.errors.push(format!("{name}: {e}")),
        }
    }
    r
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn fs_create(dir: String, name: String, is_dir: bool) -> Result<String, String> {
    blocking(move || create_sync(&dir, &name, is_dir, &check_fs_access)).await?
}

#[tauri::command]
pub async fn fs_rename(path: String, new_name: String) -> Result<String, String> {
    blocking(move || rename_sync(&path, &new_name, &check_fs_access)).await?
}

#[tauri::command]
pub async fn fs_trash(paths: Vec<String>) -> Result<TrashResult, String> {
    blocking(move || {
        trash_sync(&paths, &check_fs_access, &|p: &Path| {
            trash::delete(p).map_err(|e| e.to_string())
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tcon-manage-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    const OK: &dyn Fn(&str) -> Result<(), String> = &|_| Ok(());

    #[test]
    fn names_are_checked() {
        for bad in ["", "  ", "a/b", "..", ".", ".git", "a\\b"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_name("notes.md").is_ok());
        assert!(check_name(".env.example").is_ok());
    }

    #[test]
    fn create_never_overwrites() {
        let d = tmp("create");
        let s = d.to_string_lossy();
        let f = create_sync(&s, "a.txt", false, OK).unwrap();
        assert!(Path::new(&f).is_file());
        assert!(create_sync(&s, "a.txt", false, OK).is_err());
        assert!(create_sync(&s, "a.txt", true, OK).is_err());
        assert!(Path::new(&create_sync(&s, "sub", true, OK).unwrap()).is_dir());
        assert!(create_sync(&s, "x", false, &|_| Err("denied".into())).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rename_refuses_clashes_and_git() {
        let d = tmp("rename");
        fs::write(d.join("a.txt"), "a").unwrap();
        fs::write(d.join("b.txt"), "b").unwrap();
        fs::create_dir_all(d.join(".git")).unwrap();
        fs::write(d.join(".git/config"), "").unwrap();
        let a = d.join("a.txt").to_string_lossy().into_owned();
        assert!(rename_sync(&a, "b.txt", OK).is_err());
        assert_eq!(fs::read_to_string(d.join("b.txt")).unwrap(), "b");
        let c = rename_sync(&a, "c.txt", OK).unwrap();
        assert_eq!(fs::read_to_string(&c).unwrap(), "a");
        assert!(rename_sync(&d.join(".git/config").to_string_lossy(), "x", OK).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn trash_reports_per_item_and_skips_git() {
        let d = tmp("trash");
        fs::write(d.join("a.txt"), "a").unwrap();
        fs::create_dir_all(d.join(".git")).unwrap();
        let paths = vec![
            d.join("a.txt").to_string_lossy().into_owned(),
            d.join(".git").to_string_lossy().into_owned(),
            d.join("missing").to_string_lossy().into_owned(),
        ];
        let deleted = std::cell::RefCell::new(Vec::new());
        let r = trash_sync(&paths, OK, &|p: &Path| {
            deleted.borrow_mut().push(p.to_path_buf());
            Ok(())
        });
        assert_eq!(r.done, vec![paths[0].clone()]);
        assert_eq!(r.errors.len(), 2);
        assert_eq!(
            deleted.borrow().len(),
            1,
            "only the allowed item reaches the trash"
        );
        let _ = fs::remove_dir_all(&d);
    }
}
