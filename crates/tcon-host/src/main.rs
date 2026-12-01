//! `tcon-host serve …` / `tcon-host token`. See docs/host-api.md.
use std::net::SocketAddr;
use std::path::PathBuf;

use tcon_host::{AppState, Options, REAP_EVERY, router, token};

const USAGE: &str = "tCon headless host (experimental)

Usage:
  tcon-host serve [--bind 127.0.0.1:8787] [--work /work] [--web <dir>] [--allow-origin <origin>]...
                  [--tmux-socket <name>] [--claude <bin>] [--token-file <path>]
                  [--max-heavy-jobs <n>]
  tcon-host token [--token-file <path>]

--max-heavy-jobs N runs at most N heavy jobs (builds, tests; `tcon job -- <cmd>`) at a time on this
machine for every board, overriding their `heavyJobs` setting. Use 1 on a small VM; 0 = no limit.
--work defaults to $TCON_WORK, then /work. The bearer token lives in ~/.tcon/host-token.
API: docs/host-api.md in the tCon repository.";

struct Args {
    cmd: String,
    bind: String,
    work: PathBuf,
    web: Option<PathBuf>,
    allow_origins: Vec<String>,
    tmux_socket: Option<String>,
    claude: String,
    token_file: PathBuf,
    max_heavy_jobs: Option<u32>,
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
        tmux_socket: None,
        claude: "claude".into(),
        token_file: token::default_path(),
        max_heavy_jobs: None,
    };
    while let Some(flag) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--bind" => a.bind = val()?,
            "--work" => a.work = PathBuf::from(val()?),
            "--web" => a.web = Some(PathBuf::from(val()?)),
            "--allow-origin" => a.allow_origins.push(val()?),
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
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(a)
}

fn main() {
    let args = match parse_args() {
        Ok(a) if a.cmd == "serve" || a.cmd == "token" => a,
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
    let home = dirs::home_dir().unwrap_or_default();
    let st = AppState::new(Options {
        work: args.work,
        token: tok,
        allow_origins: args.allow_origins,
        tmux_socket: args.tmux_socket,
        claude: args.claude,
        home,
    })
    .unwrap_or_else(|e| fail(&e));
    st.runner.set_max_heavy_jobs(args.max_heavy_jobs);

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

fn fail(msg: &str) -> ! {
    eprintln!("tcon-host: {msg}");
    std::process::exit(2);
}
