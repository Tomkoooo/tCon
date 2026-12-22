//! One side of a workspace sync as a folder: scan, read in chunks, write without ever
//! overwriting, clone a nested repository. `tcon-host` serves this; tests use it as the host.
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::scan::{self, MAX_FILE_BYTES, Scan};

/// Bytes per request; base64 of it stays under the host's 2 MB body limit.
pub const CHUNK: usize = 1024 * 1024;

/// What a workspace sync needs from the other side.
pub trait Side {
    fn scan(&self) -> Result<Scan, String>;
    fn read(&self, path: &str, offset: u64) -> Result<Vec<u8>, String>;
    /// Append `data` at `offset`; with `hash` (of the whole file) it was the last chunk.
    fn write(&self, path: &str, offset: u64, data: &[u8], hash: Option<&str>)
    -> Result<(), String>;
    fn clone_repo(&self, path: &str, remote: &str, branch: &str) -> Result<(), String>;
}

pub struct Dir {
    pub root: PathBuf,
    /// Allow local paths as clone sources (tests, single-machine setups).
    pub allow_local: bool,
}

impl Dir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            allow_local: false,
        }
    }

    /// `rel` inside the folder, refused when it isn't syncable or a symlink leads it elsewhere.
    fn target(&self, rel: &str) -> Result<PathBuf, String> {
        if !scan::allowed(rel) {
            return Err(format!("refused path: {rel}"));
        }
        let mut p = self.root.clone();
        for part in rel.split('/') {
            p.push(part);
            if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!("refused path (symlink): {rel}"));
            }
        }
        Ok(p)
    }

    fn part_of(&self, rel: &str) -> PathBuf {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(rel, &mut h);
        let n = std::hash::Hasher::finish(&h);
        self.root
            .join(".tcon/ws-tmp")
            .join(format!("{n:016x}.part"))
    }
}

/// Move `tmp` to `target` unless something is there already.
fn place(tmp: &Path, target: &Path) -> Result<(), String> {
    let done = match fs::hard_link(tmp, target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let same = scan::hash_file(tmp).ok() == scan::hash_file(target).ok();
            if same {
                Ok(())
            } else {
                Err("a different file is already there".to_string())
            }
        }
        // No hard links on this filesystem.
        Err(_) if !target.exists() => fs::rename(tmp, target).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let _ = fs::remove_file(tmp);
    // Only goes when it is empty.
    if let Some(d) = tmp.parent() {
        let _ = fs::remove_dir(d);
    }
    done
}

impl Side for Dir {
    fn scan(&self) -> Result<Scan, String> {
        Ok(scan::scan(&self.root))
    }

    fn read(&self, path: &str, offset: u64) -> Result<Vec<u8>, String> {
        let p = self.target(path)?;
        let read = || -> std::io::Result<Vec<u8>> {
            let mut f = fs::File::open(&p)?;
            f.seek(SeekFrom::Start(offset))?;
            let mut buf = Vec::new();
            f.take(CHUNK as u64).read_to_end(&mut buf)?;
            Ok(buf)
        };
        read().map_err(|e| format!("{path}: {e}"))
    }

    fn write(
        &self,
        path: &str,
        offset: u64,
        data: &[u8],
        hash: Option<&str>,
    ) -> Result<(), String> {
        let target = self.target(path)?;
        if data.len() > CHUNK || offset + data.len() as u64 > MAX_FILE_BYTES {
            return Err("file or chunk too large".into());
        }
        let tmp = self.part_of(path);
        let err = |e: std::io::Error| format!("{path}: {e}");
        fs::create_dir_all(tmp.parent().unwrap_or(&self.root)).map_err(err)?;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(offset == 0)
            .open(&tmp)
            .map_err(err)?;
        if f.metadata().map_err(err)?.len() != offset {
            return Err(format!("{path}: chunk out of order"));
        }
        f.seek(SeekFrom::Start(offset)).map_err(err)?;
        f.write_all(data).map_err(err)?;
        drop(f);
        let Some(want) = hash else {
            return Ok(());
        };
        if scan::hash_file(&tmp).map_err(err)? != want {
            let _ = fs::remove_file(&tmp);
            return Err(format!("{path}: changed while it was copied"));
        }
        if let Some(d) = target.parent() {
            fs::create_dir_all(d).map_err(err)?;
        }
        place(&tmp, &target).map_err(|e| format!("{path}: {e}"))
    }

    fn clone_repo(&self, path: &str, remote: &str, branch: &str) -> Result<(), String> {
        let target = self.target(path)?;
        let (_, url) = crate::repo::parse_remote(remote, self.allow_local)?;
        if fs::read_dir(&target).is_ok_and(|mut d| d.next().is_some()) {
            return Err(format!("{path} exists and is not empty"));
        }
        let parent = target.parent().unwrap_or(&self.root).to_path_buf();
        fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
        let env = HashMap::from([("GIT_TERMINAL_PROMPT".to_string(), "0".to_string())]);
        let clone = |branch: &str| -> Result<(), String> {
            let mut args = vec!["clone".to_string(), "-q".to_string()];
            if !branch.is_empty() && !branch.starts_with('-') {
                args.push(format!("--branch={branch}"));
            }
            args.extend([
                "--".into(),
                url.clone(),
                target.to_string_lossy().into_owned(),
            ]);
            let out = crate::process::run("git", &args, parent.to_str(), &env)?;
            if out.ok {
                Ok(())
            } else {
                Err(out.stderr.trim().to_string())
            }
        };
        // The branch may only exist on the other machine.
        clone(branch).or_else(|_| clone(""))
    }
}
