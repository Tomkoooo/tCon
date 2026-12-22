//! `tcon-host serve …` / `token` / `update`. See docs/host-api.md and docs/self-hosting/updating.md.
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use tcon_host::update::{self, Install, Policy, Window};
use tcon_host::{AppState, Options, REAP_EVERY, router, token};

const USAGE: &str = "tCon headless host (experimental)

Usage:
  tcon-host serve [--bind 127.0.0.1:8787] [--work /work] [--web <dir>] [--allow-origin <origin>]...
                  [--tmux-socket <name>] [--claude <bin>] [--token-file <path>] [--no-terminals]
                  [--checkouts <dir>] [--checkout-ttl 30m|0|keep]
                  [--fetch-every 15m|off]
                  [--max-heavy-jobs <n>]
                  [--auto-update off|notify|apply] [--update-window HH:MM-HH:MM]
                  [--update-check-hours <n>] [--update-url <manifest-url>]
  tcon-host token [--token-file <path>]
  tcon-host update [--check | --apply | --rollback] [--ref latest|<tag>] [--from-source <repo>]
                   [--web <dir>] [--bin <path>] [--update-url <manifest-url>]
  tcon-host --version

--auto-update defaults to notify: the host checks every 6 h and tells clients. With apply it
installs inside --update-window, and only while no agent is running (waits up to 24 h).
`update --apply` swaps the binary and web app and keeps the old ones for `update --rollback`;
restart the host afterwards (the supervisor does it when the process exits).

--max-heavy-jobs N runs at most N heavy jobs (builds, tests; `tcon job -- <cmd>`) at a time on this
machine for every board, overriding their `heavyJobs` setting. Use 1 on a small VM; 0 = no limit.
--work defaults to $TCON_WORK, then /work. Projects registered by git remote are cloned into
--checkouts (default ~/.tcon/checkouts) when an agent needs them and deleted --checkout-ttl
after the last agent ended (default 30m; `0` right away, `keep` never), unless work is unpushed.
Every --fetch-every (default 15m) the host fetches each project and fast-forwards it; it never
touches uncommitted or unpushed work, and tells you when it can't update one. The bearer token lives in ~/.tcon/host-token.
API: docs/host-api.md in the tCon repository.";

struct Args {
    cmd: String,
    bind: String,
    work: PathBuf,
    web: Option<PathBuf>,
    allow_origins: Vec<String>,
    terminals: bool,
    tmux_socket: Option<String>,
    claude: String,
    token_file: PathBuf,
    max_heavy_jobs: Option<u32>,
    auto_update: Policy,
    update_window: Option<Window>,
    check_hours: f64,
    update_url: Option<String>,
    // `update` only
    action: String,
    git_ref: String,
    from_source: Option<PathBuf>,
    bin: Option<PathBuf>,
    checkouts: Option<PathBuf>,
    checkout_ttl: Option<Duration>,
    fetch_every: Option<Duration>,
    allow_local_remotes: bool,
}

/// `30m`, `90s`, `2h`, `0` (right away) or `keep` (never delete).
fn parse_ttl(v: &str) -> Result<Option<Duration>, String> {
    if v == "keep" {
        return Ok(None);
    }
    let (num, unit) = v.split_at(v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len()));
    let n: u64 = num
        .parse()
        .map_err(|_| format!("--checkout-ttl {v}: use 30m, 90s, 2h, 0 or keep"))?;
    let mul = match unit {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return Err(format!("--checkout-ttl {v}: use 30m, 90s, 2h, 0 or keep")),
    };
    Ok(Some(Duration::from_secs(n * mul)))
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_default();
    let mut a = Args {
        cmd,
        bind: "127.0.0.1:8787".into(),
        work: std::env::var_os("TCON_WORK")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/work")),
        web: None,
        allow_origins: vec![],
        terminals: true,
        tmux_socket: None,
        claude: "claude".into(),
        token_file: token::default_path(),
        max_heavy_jobs: None,
        auto_update: Policy::Notify,
        update_window: None,
        check_hours: 6.0,
        update_url: None,
        action: "check".into(),
        git_ref: "latest".into(),
        from_source: None,
        bin: None,
        checkouts: None,
        checkout_ttl: Some(Duration::from_secs(30 * 60)),
        allow_local_remotes: false,
        fetch_every: Some(Duration::from_secs(15 * 60)),
    };
    while let Some(flag) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--bind" => a.bind = val()?,
            "--work" => a.work = PathBuf::from(val()?),
            "--web" => a.web = Some(PathBuf::from(val()?)),
            "--allow-origin" => a.allow_origins.push(val()?),
            "--no-terminals" => a.terminals = false,
            "--tmux-socket" => a.tmux_socket = Some(val()?),
            "--claude" => a.claude = val()?,
            "--max-heavy-jobs" => {
                a.max_heavy_jobs = Some(
                    val()?
                        .parse()
                        .map_err(|_| "--max-heavy-jobs must be a number".to_string())?,
                )
            }
            "--token-file" => a.token_file = PathBuf::from(val()?),
            "--auto-update" => a.auto_update = Policy::parse(&val()?)?,
            "--update-window" => a.update_window = Some(Window::parse(&val()?)?),
            "--update-check-hours" => {
                a.check_hours = val()?
                    .parse::<f64>()
                    .ok()
                    .filter(|h| *h > 0.0)
                    .ok_or("--update-check-hours: expected a number above 0")?
            }
            "--update-url" => a.update_url = Some(val()?),
            "--check" => a.action = "check".into(),
            "--apply" => a.action = "apply".into(),
            "--rollback" => a.action = "rollback".into(),
            "--ref" => a.git_ref = val()?,
            "--from-source" => a.from_source = Some(PathBuf::from(val()?)),
            "--bin" => a.bin = Some(PathBuf::from(val()?)),
            "--checkouts" => a.checkouts = Some(PathBuf::from(val()?)),
            "--checkout-ttl" => a.checkout_ttl = parse_ttl(&val()?)?,
            "--fetch-every" => {
                let v = val()?;
                a.fetch_every = match v.as_str() {
                    "off" | "0" => None,
                    _ => parse_ttl(&v)
                        .ok()
                        .flatten()
                        .filter(|d| d.as_secs() >= 60)
                        .map(Some)
                        .ok_or("--fetch-every: use 15m, 1h (at least 1m) or off")?,
                }
            }
            "--allow-local-remotes" => a.allow_local_remotes = true,
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(a)
}

fn main() {
    // `tcon-host --hook <name>`: a Claude Code hook (see `Runner::hook_exe`).
    let mut raw = std::env::args().skip(1);
    if raw.next().as_deref() == Some("--hook") {
        let name = raw.next().unwrap_or_default();
        std::process::exit(tcon_core::platform::run_hook(&name));
    }
    let args = match parse_args() {
        Ok(a) if a.cmd == "--version" || a.cmd == "-V" || a.cmd == "version" => {
            println!("tcon-host {}", update::VERSION);
            return;
        }
        Ok(a) if a.cmd == "serve" || a.cmd == "token" || a.cmd == "update" => a,
        Ok(a) if a.cmd.is_empty() || a.cmd == "-h" || a.cmd == "--help" || a.cmd == "help" => {
            println!("{USAGE}");
            return;
        }
        Ok(a) => fail(&format!("unknown command: {}", a.cmd)),
        Err(e) if e.is_empty() => {
            println!("{USAGE}");
            return;
        }
        Err(e) => fail(&e),
    };
    if args.cmd == "update" {
        return run_update(args);
    }
    let (tok, created) = token::load_or_create(&args.token_file).unwrap_or_else(|e| fail(&e));
    if args.cmd == "token" {
        println!("{tok}");
        return;
    }
    if created {
        eprintln!(
            "Created a new token in {}. Show it with `tcon-host token`.",
            args.token_file.display()
        );
    }
    let bind: SocketAddr = args
        .bind
        .parse()
        .unwrap_or_else(|e| fail(&format!("--bind {}: {e}", args.bind)));
    if let Some(web) = &args.web
        && !web.join("index.html").is_file()
    {
        fail(&format!("--web {}: no index.html there", web.display()));
    }
    tcon_core::machine::set_headless();
    let home = dirs::home_dir().unwrap_or_default();
    let update = update_config(&args, &home);
    let check_every = update.as_ref().map(|c| c.check_every);
    let auto = args.auto_update != Policy::Off;
    let fetch_every = args.fetch_every;
    let st = AppState::new(Options {
        work: args.work,
        token: tok,
        allow_origins: args.allow_origins,
        terminals: args.terminals,
        tmux_socket: args.tmux_socket,
        claude: args.claude,
        home,
        web: args.web.clone(),
        update,
        checkouts: args.checkouts,
        checkout_ttl: args.checkout_ttl,
        allow_local_remotes: args.allow_local_remotes,
        hook_exe: std::env::current_exe().ok(),
        ..Default::default()
    })
    .unwrap_or_else(|e| fail(&e));
    st.runner.set_max_heavy_jobs(args.max_heavy_jobs);
    // Model routing agents and skill (setting `claude.modelRouter`) in every Claude account.
    let accounts = tcon_core::agent::accounts::host_accounts(&st.home);
    for s in tcon_core::tasks::sync_router(&st.home, &accounts, true) {
        if let Some(e) = s.error {
            eprintln!("model routing in {}: {e}", s.config_dir);
        }
    }
    for s in tcon_core::tasks::sync_roster(&st.home, &accounts, true) {
        if let Some(e) = s.error {
            eprintln!("role agents in {}: {e}", s.config_dir);
        }
    }

    // The `tcon` command and MCP server reach the agents through this socket.
    #[cfg(unix)]
    if let Some(dir) = tcon_core::tools::ipc::run_dir() {
        st.serve_tools(&dir);
    }

    let rt = tokio::runtime::Runtime::new().unwrap_or_else(|e| fail(&e.to_string()));
    rt.block_on(async move {
        let s = st.clone();
        let _ = tokio::task::spawn_blocking(move || s.adopt_all()).await;
        st.start_notifier();
        let s = st.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(REAP_EVERY);
            loop {
                tick.tick().await;
                let s = s.clone();
                let _ = tokio::task::spawn_blocking(move || s.sweep()).await;
            }
        });
        let s = st.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(tcon_host::OUTPUT_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let s = s.clone();
                let _ = tokio::task::spawn_blocking(move || s.tail_watched()).await;
            }
        });
        if let Some(every) = fetch_every {
            // Its own task: a slow remote must not hold up the reaper.
            let s = st.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(every);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    let s = s.clone();
                    let _ = tokio::task::spawn_blocking(move || s.sweep_code()).await;
                }
            });
        }
        if let (true, Some(every)) = (auto, check_every) {
            let s = st.clone();
            tokio::spawn(async move {
                // a minute after start, so a crash loop never hammers the release server
                tokio::time::sleep(Duration::from_secs(60)).await;
                let mut tick = tokio::time::interval(every);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    let s = s.clone();
                    let _ = tokio::task::spawn_blocking(move || s.update_tick()).await;
                }
            });
        }
        let listener = tokio::net::TcpListener::bind(bind)
            .await
            .unwrap_or_else(|e| fail(&format!("can't listen on {bind}: {e}")));
        eprintln!(
            "tcon-host listening on http://{bind} (work folder {})",
            st.work.display()
        );
        let app = router(st, args.web).into_make_service_with_connect_info::<SocketAddr>();
        let shutdown = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        if let Err(e) = axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await
        {
            fail(&e.to_string());
        }
    });
}

fn manifest_url(args: &Args) -> (String, bool) {
    match (&args.update_url, args.git_ref.as_str()) {
        (Some(u), _) => (u.clone(), true),
        (None, "latest") => (update::DEFAULT_URL.into(), false),
        (None, tag) => (
            format!("https://github.com/Tomkoooo/tCon/releases/download/{tag}/host-latest.json"),
            false,
        ),
    }
}

fn install_of(args: &Args, home: &std::path::Path) -> Install {
    Install {
        bin: args
            .bin
            .clone()
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_else(|| PathBuf::from("tcon-host")),
        web: args.web.clone(),
        state: home.join(".tcon").join("host"),
    }
}

fn update_config(args: &Args, home: &std::path::Path) -> Option<update::Config> {
    let (url, custom_url) = manifest_url(args);
    Some(update::Config {
        url,
        custom_url,
        policy: args.auto_update,
        window: args.update_window,
        check_every: Duration::from_secs_f64(args.check_hours * 3600.0),
        install: install_of(args, home),
        restart: update::exit_for_restart,
    })
}

/// `tcon-host update`: check, apply or roll back from the command line.
fn run_update(args: Args) {
    let home = dirs::home_dir().unwrap_or_default();
    let install = install_of(&args, &home);
    let version = update::binary_version(&install.bin).unwrap_or_else(|| update::VERSION.into());
    let restart_hint = "Restart tcon-host to run it (the supervisor does that when the process exits, or `pkill -x tcon-host`).";
    match args.action.as_str() {
        "rollback" => match update::rollback(&install) {
            Ok(v) => println!("Rolled back to {v}. {restart_hint}"),
            Err(e) => fail(&e),
        },
        _ if args.from_source.is_some() && args.action == "apply" => {
            let repo = args
                .from_source
                .as_deref()
                .unwrap_or(std::path::Path::new("."));
            let staged = update::stage_from_source(repo, &install).unwrap_or_else(|e| fail(&e));
            update::swap(&install, &staged).unwrap_or_else(|e| fail(&e));
            println!(
                "Installed {} (was {version}). {restart_hint}",
                staged.version
            );
        }
        action => {
            let (url, custom) = manifest_url(&args);
            let m = update::fetch_manifest(&url, custom).unwrap_or_else(|e| fail(&e));
            if !update::is_newer(&m.version, &version) && args.git_ref == "latest" {
                println!("tcon-host {version} is the latest version.");
                return;
            }
            if action == "check" {
                println!("tcon-host {version}: version {} is available.", m.version);
                if !m.notes.is_empty() {
                    println!("\n{}", m.notes.trim());
                }
                println!("\nInstall it with `tcon-host update --apply`.");
                return;
            }
            let staged = update::stage(&m, &install, custom).unwrap_or_else(|e| fail(&e));
            update::swap(&install, &staged).unwrap_or_else(|e| fail(&e));
            println!("Installed {} (was {version}). {restart_hint}", m.version);
        }
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("tcon-host: {msg}");
    std::process::exit(2);
}
