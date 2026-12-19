//! Optional code graph per project, built by the external `graphify` CLI (PyPI `graphifyy`), so
//! Claude can locate code with a few cheap lookups instead of reading through the repository.
//! Off until a project is switched on. The graph lives in the main checkout's `graphify-out/`
//! (worktrees share it) and is built with `--code-only` / `update`: local parsing, no LLM.
//! [`session`] is the Claude side: the SessionStart hint, the skill and the usage log.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

pub mod session;
#[cfg(test)]
mod tests;

/// The pinned release tCon installs.
pub const PACKAGE: &str = "graphifyy==0.9.131";
pub const OUT_DIR: &str = "graphify-out";
/// In `graphify-out/`: tCon created the folder, so switching the project off may delete it.
const OWNED: &str = ".tcon-owned";
const EXCLUDE_LINE: &str = "graphify-out/";

#[derive(Serialize, Deserialize, Default)]
struct Config {
    /// Main checkout → on. Projects switched off stay listed so their sessions are still logged.
    #[serde(default)]
    projects: BTreeMap<String, bool>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub root: String,
    pub enabled: bool,
    /// Path of the `graphify` command; `None` = not installed.
    pub cli: Option<String>,
    pub graph: bool,
    pub usage: session::Usage,
}

fn data_dir(home: &Path) -> PathBuf {
    home.join(".tcon").join("graphify")
}

fn config_path(home: &Path) -> PathBuf {
    home.join(".tcon").join("graphify.json")
}

fn load(home: &Path) -> Config {
    fs::read_to_string(config_path(home))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The main checkout `dir` belongs to (itself outside git). Worktrees map to it.
pub fn main_root(dir: &Path) -> PathBuf {
    let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let common = git2::Repository::discover(&dir)
        .ok()
        .and_then(|r| fs::canonicalize(r.commondir()).ok());
    match common {
        Some(c) if c.file_name().is_some_and(|n| n == ".git") => {
            c.parent().map_or_else(|| dir.clone(), Path::to_path_buf)
        }
        _ => dir,
    }
}

pub fn graph_path(root: &Path) -> PathBuf {
    root.join(OUT_DIR).join("graph.json")
}

/// Is `root` (a main checkout) switched on?
pub fn enabled(home: &Path, root: &Path) -> bool {
    load(home).projects.get(&*root.to_string_lossy()) == Some(&true)
}

fn any_enabled(home: &Path) -> bool {
    load(home).projects.values().any(|on| *on)
}

/// Switch a project on or off. Off removes the graph folder if tCon created it.
pub fn set_enabled(home: &Path, dir: &Path, on: bool) -> Result<(), String> {
    let root = main_root(dir);
    if !root.is_dir() {
        return Err(format!("not a folder: {}", root.display()));
    }
    let mut config = load(home);
    config
        .projects
        .insert(root.to_string_lossy().into_owned(), on);
    fs::create_dir_all(data_dir(home)).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    let tmp = data_dir(home).join(format!("config.{}.tmp", std::process::id()));
    fs::write(&tmp, text)
        .and_then(|_| fs::rename(&tmp, config_path(home)))
        .map_err(|e| e.to_string())?;
    if !on {
        let out = root.join(OUT_DIR);
        if out.join(OWNED).is_file() {
            fs::remove_dir_all(&out).map_err(|e| e.to_string())?;
        }
        if !any_enabled(home) {
            session::remove_skill(&home.join(".claude"));
        }
    }
    Ok(())
}

fn venv_bin(venv: &Path, name: &str) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join(format!("{name}.exe"))
    } else {
        venv.join("bin").join(name)
    }
}

/// Folders to search beside `PATH`: an app started from the desktop has a short one.
fn search_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.push(home.join(".local/bin"));
    if cfg!(unix) {
        dirs.push("/opt/homebrew/bin".into());
        dirs.push("/usr/local/bin".into());
        dirs.push("/Library/Frameworks/Python.framework/Versions/Current/bin".into());
    }
    dirs
}

fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    dirs.iter().map(|d| d.join(&name)).find(|p| p.is_file())
}

/// tCon's own install first, then one the user already has.
pub fn find_cli(home: &Path) -> Option<PathBuf> {
    let own = venv_bin(&data_dir(home).join("venv"), "graphify");
    if own.is_file() {
        return Some(own);
    }
    find_in(&search_dirs(home), "graphify")
}

/// A command without tCon's build variables or anything secret-looking: graphify must not find
/// an API key to send the code anywhere with.
fn clean_command(program: &Path) -> Command {
    let mut c = Command::new(program);
    for (k, _) in std::env::vars_os() {
        let Some(k) = k.to_str() else { continue };
        if crate::env::is_secret_env_name(k) || crate::env::is_build_env_name(k) {
            c.env_remove(k);
        }
    }
    c.stdin(Stdio::null());
    c
}

fn run(mut c: Command, what: &str) -> Result<(), String> {
    let out = c.output().map_err(|e| format!("{what}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = err.lines().collect();
    let tail = lines[lines.len().saturating_sub(5)..].join("\n");
    Err(format!("{what} failed: {tail}"))
}

/// Is this `major.minor.patch` one graphify runs on (3.11.5 up to, not including, 3.15)?
fn python_fits(version: &str) -> bool {
    let v: Vec<u32> = version
        .trim()
        .split('.')
        .filter_map(|n| n.parse().ok())
        .collect();
    v.len() == 3 && (v[0], v[1], v[2]) >= (3, 11, 5) && (v[0], v[1]) < (3, 15)
}

fn find_python(home: &Path) -> Option<PathBuf> {
    let dirs = search_dirs(home);
    let names = [
        "python3.14",
        "python3.13",
        "python3.12",
        "python3.11",
        "python3",
        "python",
    ];
    names.iter().filter_map(|n| find_in(&dirs, n)).find(|p| {
        clean_command(p)
            .args(["-c", "import platform;print(platform.python_version())"])
            .output()
            .is_ok_and(|o| python_fits(&String::from_utf8_lossy(&o.stdout)))
    })
}

/// Install [`PACKAGE`] into tCon's own virtualenv. Only ever on the user's request.
pub fn install(home: &Path) -> Result<PathBuf, String> {
    let python = find_python(home).ok_or("Python 3.11.5 to 3.14 is needed to install graphify")?;
    let venv = data_dir(home).join("venv");
    fs::create_dir_all(data_dir(home)).map_err(|e| e.to_string())?;
    let mut create = clean_command(&python);
    create.args(["-m", "venv", "--clear"]).arg(&venv);
    run(create, "creating the virtualenv")?;
    let mut pip = clean_command(&venv_bin(&venv, "python"));
    pip.args(["-m", "pip", "install", "--quiet", PACKAGE]);
    run(pip, "installing graphify")?;
    find_cli(home).ok_or_else(|| "graphify is missing after the install".into())
}

fn set_exclude(root: &Path) -> Result<(), String> {
    let Some(path) = crate::tasks::exclude_file(&root.to_string_lossy()) else {
        return Ok(());
    };
    let mut text = fs::read_to_string(&path).unwrap_or_default();
    if text.lines().any(|l| l.trim() == EXCLUDE_LINE) {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(EXCLUDE_LINE);
    text.push('\n');
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(&path, text).map_err(|e| e.to_string())
}

/// Build or refresh the graph of an enabled project. `Ok(false)`: nothing to do (another build
/// is running, or the repository tracks its own graph).
pub fn build(home: &Path, dir: &Path) -> Result<bool, String> {
    let root = main_root(dir);
    if !enabled(home, &root) {
        return Err("the code graph is off for this project".into());
    }
    let cli = find_cli(home).ok_or("graphify is not installed")?;
    // A committed graph is the team's: use it, never rewrite it.
    if git(&root, &["ls-files", "--", OUT_DIR]).is_some_and(|f| !f.is_empty()) {
        return Ok(false);
    }
    let key: String = root
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let info = crate::jobs::JobInfo {
        pid: std::process::id(),
        label: "graphify".into(),
        ..Default::default()
    };
    let locks = data_dir(home).join("locks").join(key);
    let Some(_guard) = crate::jobs::try_acquire(&locks, 1, &info) else {
        return Ok(false);
    };
    let out = root.join(OUT_DIR);
    let created = !out.exists();
    set_exclude(&root)?;
    let mut c = clean_command(&cli);
    c.current_dir(&root);
    if graph_path(&root).is_file() {
        // --force: a refactor that deletes code must still replace the old graph.
        c.args(["update", ".", "--force"]);
    } else {
        c.args(["extract", ".", "--code-only"]);
    }
    let result = run(c, "building the graph");
    if created && out.is_dir() {
        let _ = fs::write(out.join(OWNED), "");
    }
    result.map(|_| true)
}

pub fn status(home: &Path, dir: &Path) -> Status {
    let root = main_root(dir);
    Status {
        enabled: enabled(home, &root),
        cli: find_cli(home).map(|p| p.to_string_lossy().into_owned()),
        graph: graph_path(&root).is_file(),
        usage: session::usage(home, &root),
        root: root.to_string_lossy().into_owned(),
    }
}
