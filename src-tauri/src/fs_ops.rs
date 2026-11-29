//! File operations behind drag and drop in the file tree: move, copy, import from outside,
//! undo of a move, and starting a native drag out to other apps.
//!
//! Rules: nothing is ever overwritten (a name clash gets "name copy.ext"), `.git` is never
//! touched, a folder can't go into itself, symlinks are moved/copied as links (never followed),
//! and a cross-volume move deletes the source only after the copy is verified.
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpItem {
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpResult {
    /// What was moved/copied (source → new path), in order.
    pub done: Vec<OpItem>,
    /// One message per item that failed or was refused; the others still went through.
    pub errors: Vec<String>,
}

fn e2s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn has_git_component(p: &Path) -> bool {
    p.components()
        .any(|c| matches!(c, Component::Normal(s) if s == ".git"))
}

/// Canonical path of the item itself: the parent is resolved, the final name is not (so a
/// symlink stays a symlink).
fn canon_no_follow(p: &Path) -> io::Result<PathBuf> {
    let name = p
        .file_name()
        .ok_or_else(|| io::Error::other("invalid path"))?;
    let parent = p
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(fs::canonicalize(parent)?.join(name))
}

/// `dir/name`, or `dir/stem copy.ext`, `dir/stem copy 2.ext`, … when that exists.
pub(crate) fn unique_dest(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let full = name.to_string_lossy().into_owned();
    // Split at the last dot; a leading dot (".env") is part of the name, not an extension.
    let (stem, ext) = match full.rfind('.') {
        Some(i) if i > 0 => (full[..i].to_string(), full[i..].to_string()),
        _ => (full.clone(), String::new()),
    };
    let mut n = 1;
    loop {
        let label = if n == 1 {
            " copy".to_string()
        } else {
            format!(" copy {n}")
        };
        let cand = dir.join(format!("{stem}{label}{ext}"));
        if fs::symlink_metadata(&cand).is_err() {
            return cand;
        }
        n += 1;
    }
}

fn copy_symlink(src: &Path, dst: &Path) -> io::Result<()> {
    let target = fs::read_link(src)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, dst)
    }
    #[cfg(windows)]
    {
        if fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false) {
            std::os::windows::fs::symlink_dir(target, dst)
        } else {
            std::os::windows::fs::symlink_file(target, dst)
        }
    }
}

/// Recursive copy that never follows symlinks.
pub(crate) fn copy_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        copy_symlink(src, dst)
    } else if ft.is_dir() {
        fs::create_dir(dst)?;
        for ent in fs::read_dir(src)? {
            let ent = ent?;
            copy_recursive(&ent.path(), &dst.join(ent.file_name()))?;
        }
        fs::set_permissions(dst, meta.permissions()).ok();
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

/// (entries, bytes) of a tree, symlinks counted as entries and not followed.
fn tree_stats(p: &Path) -> io::Result<(u64, u64)> {
    let meta = fs::symlink_metadata(p)?;
    if meta.is_dir() {
        let (mut n, mut b) = (1, 0);
        for ent in fs::read_dir(p)? {
            let (cn, cb) = tree_stats(&ent?.path())?;
            n += cn;
            b += cb;
        }
        Ok((n, b))
    } else {
        Ok((
            1,
            if meta.file_type().is_symlink() {
                0
            } else {
                meta.len()
            },
        ))
    }
}

fn remove_any(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

fn is_cross_device(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(unix)]
    {
        e.raw_os_error() == Some(18)
    } // EXDEV
    #[cfg(windows)]
    {
        e.raw_os_error() == Some(17)
    } // ERROR_NOT_SAME_DEVICE
}

/// rename, falling back to copy + verify + delete across volumes.
fn move_path(src: &Path, dst: &Path) -> io::Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if is_cross_device(&e) => {
            copy_recursive(src, dst)?;
            let ok = matches!((tree_stats(src), tree_stats(dst)), (Ok(a), Ok(b)) if a == b);
            if !ok {
                let _ = remove_any(dst);
                return Err(io::Error::other(
                    "copy could not be verified; the original was left in place",
                ));
            }
            remove_any(src)
        }
        Err(e) => Err(e),
    }
}

/// Checks that apply to one source going into `dest_dir` (already known to be a directory).
fn check_pair(src: &Path, dest_dir: &Path, moving: bool) -> Result<(), String> {
    if has_git_component(src) || has_git_component(dest_dir) {
        return Err(format!("{}: .git is never touched", src.display()));
    }
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {}", src.display(), e))?;
    let src_c = canon_no_follow(src).map_err(|e| format!("{}: {}", src.display(), e))?;
    let dest_c =
        fs::canonicalize(dest_dir).map_err(|e| format!("{}: {}", dest_dir.display(), e))?;
    if meta.is_dir() && dest_c.starts_with(&src_c) {
        return Err(format!(
            "Can't put folder \"{}\" into itself",
            src.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    if moving && src_c.parent() == Some(dest_c.as_path()) {
        return Err(String::new()); // already there: silently skipped by the caller
    }
    Ok(())
}

/// Move or copy `sources` into `dest_dir`. `check` validates every path (the security gate).
pub(crate) fn transfer_sync(
    sources: &[String],
    dest_dir: &str,
    moving: bool,
    check: &dyn Fn(&str) -> Result<(), String>,
) -> Result<OpResult, String> {
    check(dest_dir)?;
    let dest = Path::new(dest_dir);
    if !fs::metadata(dest).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(format!("{dest_dir} is not a folder"));
    }
    let mut res = OpResult::default();
    for s in sources {
        let src = Path::new(s);
        if let Err(e) = check(s) {
            res.errors.push(e);
            continue;
        }
        match check_pair(src, dest, moving) {
            Ok(()) => {}
            Err(e) if e.is_empty() => continue,
            Err(e) => {
                res.errors.push(e);
                continue;
            }
        }
        let Some(name) = src.file_name() else {
            res.errors.push(format!("{s}: invalid path"));
            continue;
        };
        let dst = unique_dest(dest, name);
        let r = if moving {
            move_path(src, &dst)
        } else {
            copy_recursive(src, &dst)
        };
        match r {
            Ok(()) => res.done.push(OpItem {
                from: s.clone(),
                to: dst.to_string_lossy().into_owned(),
            }),
            Err(e) => {
                if !moving {
                    let _ = remove_any(&dst);
                }
                res.errors
                    .push(format!("{}: {}", name.to_string_lossy(), e));
            }
        }
    }
    Ok(res)
}

/// Undo a move: put every `to` back at `from`. Refuses to overwrite anything.
pub(crate) fn undo_move_sync(
    items: &[OpItem],
    check: &dyn Fn(&str) -> Result<(), String>,
) -> OpResult {
    let mut res = OpResult::default();
    // Reverse order so nested items unwind correctly.
    for it in items.iter().rev() {
        let (from, to) = (Path::new(&it.from), Path::new(&it.to));
        let r = (|| -> Result<(), String> {
            check(&it.from)?;
            check(&it.to)?;
            if has_git_component(from) || has_git_component(to) {
                return Err(".git is never touched".into());
            }
            if fs::symlink_metadata(from).is_ok() {
                return Err("the original place is taken again".into());
            }
            if fs::symlink_metadata(to).is_err() {
                return Err("it is no longer there".into());
            }
            if !from.parent().map(|p| p.is_dir()).unwrap_or(false) {
                return Err("the original folder is gone".into());
            }
            move_path(to, from).map_err(e2s)
        })();
        match r {
            Ok(()) => res.done.push(OpItem {
                from: it.to.clone(),
                to: it.from.clone(),
            }),
            Err(e) => res.errors.push(format!(
                "{}: {}",
                from.file_name().unwrap_or_default().to_string_lossy(),
                e
            )),
        }
    }
    res
}

// ---------- commands ----------

use crate::security::check_fs_access;

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(e2s)?
}

#[tauri::command]
pub async fn fs_move(sources: Vec<String>, dest_dir: String) -> Result<OpResult, String> {
    blocking(move || transfer_sync(&sources, &dest_dir, true, &check_fs_access)).await
}

#[tauri::command]
pub async fn fs_copy(sources: Vec<String>, dest_dir: String) -> Result<OpResult, String> {
    blocking(move || transfer_sync(&sources, &dest_dir, false, &check_fs_access)).await
}

/// Files dropped from outside the app are always copied, so nothing is lost from the source.
#[tauri::command]
pub async fn fs_import(paths: Vec<String>, dest_dir: String) -> Result<OpResult, String> {
    blocking(move || transfer_sync(&paths, &dest_dir, false, &check_fs_access)).await
}

#[tauri::command]
pub async fn fs_undo_move(items: Vec<OpItem>) -> Result<OpResult, String> {
    blocking(move || Ok(undo_move_sync(&items, &check_fs_access))).await
}

const DRAG_ICON: &[u8] = include_bytes!("../icons/drag-out.png");

/// Start a native OS drag session so the files can be dropped in Finder or other apps.
/// Runs on the main thread (sync command). Only the `main` window may call it.
#[tauri::command]
pub fn fs_drag_out(window: tauri::WebviewWindow, paths: Vec<String>) -> Result<(), String> {
    if window.label() != "main" {
        return Err("not allowed".into());
    }
    let mut files = Vec::new();
    for p in &paths {
        check_fs_access(p)?;
        if has_git_component(Path::new(p)) {
            return Err(".git is never dragged out".into());
        }
        if fs::symlink_metadata(p).is_err() {
            return Err(format!("{p} does not exist"));
        }
        files.push(PathBuf::from(p));
    }
    if files.is_empty() {
        return Ok(());
    }
    // On Linux the drag crate wants the GTK window, elsewhere the Tauri window.
    #[cfg(target_os = "linux")]
    let target = window.gtk_window().map_err(e2s)?;
    #[cfg(not(target_os = "linux"))]
    let target = &window;
    drag::start_drag(
        &target,
        drag::DragItem::Files(files),
        drag::Image::Raw(DRAG_ICON.to_vec()),
        |_, _| {},
        drag::Options::default(),
    )
    .map_err(e2s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tcon-fsops-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&d).unwrap();
        fs::canonicalize(d).unwrap()
    }
    fn ok(_: &str) -> Result<(), String> {
        Ok(())
    }
    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn moves_file_and_folder() {
        let r = tmp("move");
        fs::create_dir_all(r.join("a/sub")).unwrap();
        fs::write(r.join("a/sub/x.txt"), "x").unwrap();
        fs::write(r.join("f.txt"), "f").unwrap();
        fs::create_dir(r.join("dest")).unwrap();
        let res = transfer_sync(
            &[s(&r.join("a")), s(&r.join("f.txt"))],
            &s(&r.join("dest")),
            true,
            &ok,
        )
        .unwrap();
        assert_eq!(res.done.len(), 2);
        assert!(res.errors.is_empty());
        assert!(r.join("dest/a/sub/x.txt").exists());
        assert!(r.join("dest/f.txt").exists());
        assert!(!r.join("a").exists() && !r.join("f.txt").exists());
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn name_conflicts_never_overwrite() {
        let r = tmp("conflict");
        fs::create_dir(r.join("dest")).unwrap();
        fs::write(r.join("dest/a.txt"), "old").unwrap();
        fs::write(r.join("dest/a copy.txt"), "old2").unwrap();
        fs::write(r.join("a.txt"), "new").unwrap();
        let res = transfer_sync(&[s(&r.join("a.txt"))], &s(&r.join("dest")), true, &ok).unwrap();
        assert_eq!(fs::read_to_string(r.join("dest/a.txt")).unwrap(), "old");
        assert_eq!(
            fs::read_to_string(r.join("dest/a copy 2.txt")).unwrap(),
            "new"
        );
        assert!(res.done[0].to.ends_with("a copy 2.txt"));
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn unique_dest_handles_dotfiles_and_no_extension() {
        let r = tmp("names");
        fs::write(r.join(".env"), "").unwrap();
        fs::write(r.join("Makefile"), "").unwrap();
        assert_eq!(unique_dest(&r, ".env".as_ref()), r.join(".env copy"));
        assert_eq!(
            unique_dest(&r, "Makefile".as_ref()),
            r.join("Makefile copy")
        );
        assert_eq!(unique_dest(&r, "new.txt".as_ref()), r.join("new.txt"));
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn folder_into_itself_or_descendant_is_refused() {
        let r = tmp("self");
        fs::create_dir_all(r.join("a/b")).unwrap();
        let res = transfer_sync(&[s(&r.join("a"))], &s(&r.join("a/b")), true, &ok).unwrap();
        assert!(res.done.is_empty());
        assert_eq!(res.errors.len(), 1);
        let res = transfer_sync(&[s(&r.join("a"))], &s(&r.join("a")), false, &ok).unwrap();
        assert!(res.done.is_empty() && res.errors.len() == 1);
        assert!(r.join("a/b").is_dir());
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn moving_into_the_same_folder_is_a_silent_noop() {
        let r = tmp("same");
        fs::write(r.join("a.txt"), "").unwrap();
        let res = transfer_sync(&[s(&r.join("a.txt"))], &s(&r), true, &ok).unwrap();
        assert!(res.done.is_empty() && res.errors.is_empty());
        assert!(r.join("a.txt").exists());
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn copying_into_the_same_folder_makes_a_copy() {
        let r = tmp("dup");
        fs::write(r.join("a.txt"), "1").unwrap();
        let res = transfer_sync(&[s(&r.join("a.txt"))], &s(&r), false, &ok).unwrap();
        assert_eq!(res.done.len(), 1);
        assert_eq!(fs::read_to_string(r.join("a copy.txt")).unwrap(), "1");
        fs::remove_dir_all(&r).ok();
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_kept_as_links() {
        let r = tmp("link");
        fs::create_dir_all(r.join("real")).unwrap();
        fs::write(r.join("real/big.txt"), "data").unwrap();
        std::os::unix::fs::symlink(r.join("real"), r.join("lnk")).unwrap();
        fs::create_dir(r.join("dest")).unwrap();
        // copy: the link is recreated, the target folder is not duplicated
        let res = transfer_sync(&[s(&r.join("lnk"))], &s(&r.join("dest")), false, &ok).unwrap();
        assert_eq!(res.done.len(), 1);
        assert!(
            fs::symlink_metadata(r.join("dest/lnk"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_link(r.join("dest/lnk")).unwrap(), r.join("real"));
        // move: still a link, and the target is untouched
        let res = transfer_sync(&[s(&r.join("lnk"))], &s(&r.join("dest")), true, &ok).unwrap();
        assert_eq!(res.done.len(), 1);
        assert!(
            fs::symlink_metadata(r.join("dest/lnk copy"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(r.join("real/big.txt").exists());
        // a link to the destination's ancestor may be moved (it is the link, not the folder)
        std::os::unix::fs::symlink(&r, r.join("up")).unwrap();
        let res = transfer_sync(&[s(&r.join("up"))], &s(&r.join("dest")), true, &ok).unwrap();
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn copy_recursive_copies_folders() {
        let r = tmp("copy");
        fs::create_dir_all(r.join("a/b")).unwrap();
        fs::write(r.join("a/b/x.txt"), "x").unwrap();
        fs::create_dir(r.join("dest")).unwrap();
        let res = transfer_sync(&[s(&r.join("a"))], &s(&r.join("dest")), false, &ok).unwrap();
        assert!(res.errors.is_empty());
        assert!(r.join("dest/a/b/x.txt").exists() && r.join("a/b/x.txt").exists());
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn cross_volume_fallback_verifies_before_deleting() {
        // Exercise the fallback path directly: copy + verify + remove.
        let r = tmp("xvol");
        fs::create_dir_all(r.join("a")).unwrap();
        fs::write(r.join("a/x.txt"), "xyz").unwrap();
        copy_recursive(&r.join("a"), &r.join("b")).unwrap();
        assert_eq!(
            tree_stats(&r.join("a")).unwrap(),
            tree_stats(&r.join("b")).unwrap()
        );
        fs::write(r.join("b/extra.txt"), "1").unwrap();
        assert_ne!(
            tree_stats(&r.join("a")).unwrap(),
            tree_stats(&r.join("b")).unwrap()
        );
        let e = io::Error::from(io::ErrorKind::CrossesDevices);
        assert!(is_cross_device(&e));
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn blocked_paths_and_git_are_refused() {
        let r = tmp("blocked");
        fs::create_dir_all(r.join(".git")).unwrap();
        fs::write(r.join(".git/HEAD"), "").unwrap();
        fs::write(r.join("a.txt"), "").unwrap();
        fs::create_dir(r.join("dest")).unwrap();
        // .git as source
        let res = transfer_sync(&[s(&r.join(".git"))], &s(&r.join("dest")), true, &ok).unwrap();
        assert!(res.done.is_empty() && res.errors.len() == 1);
        assert!(r.join(".git/HEAD").exists());
        // .git as destination
        let res = transfer_sync(&[s(&r.join("a.txt"))], &s(&r.join(".git")), true, &ok).unwrap();
        assert!(res.done.is_empty() && res.errors.len() == 1);
        // security gate
        let deny = |p: &str| {
            if p.ends_with("a.txt") {
                Err("denied".to_string())
            } else {
                Ok(())
            }
        };
        let res = transfer_sync(&[s(&r.join("a.txt"))], &s(&r.join("dest")), true, &deny).unwrap();
        assert!(res.done.is_empty() && res.errors == vec!["denied".to_string()]);
        // destination must be a folder
        assert!(transfer_sync(&[s(&r.join("a.txt"))], &s(&r.join("a.txt")), true, &ok).is_err());
        fs::remove_dir_all(&r).ok();
    }

    #[test]
    fn undo_restores_and_never_overwrites() {
        let r = tmp("undo");
        fs::write(r.join("a.txt"), "a").unwrap();
        fs::create_dir(r.join("dest")).unwrap();
        let res = transfer_sync(&[s(&r.join("a.txt"))], &s(&r.join("dest")), true, &ok).unwrap();
        let back = undo_move_sync(&res.done, &ok);
        assert!(back.errors.is_empty(), "{:?}", back.errors);
        assert!(r.join("a.txt").exists() && !r.join("dest/a.txt").exists());
        // original place taken again: refuse
        let res = transfer_sync(&[s(&r.join("a.txt"))], &s(&r.join("dest")), true, &ok).unwrap();
        fs::write(r.join("a.txt"), "new").unwrap();
        let back = undo_move_sync(&res.done, &ok);
        assert_eq!(back.errors.len(), 1);
        assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap(), "new");
        assert!(r.join("dest/a.txt").exists());
        fs::remove_dir_all(&r).ok();
    }
}
