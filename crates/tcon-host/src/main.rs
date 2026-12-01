//! `tcon-host serve …` / `tcon-host token`. See docs/host-api.md.
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use tcon_host::{AppState, Options, REAP_EVERY, router, token};

const USAGE: &str = "tCon headless host (experimental)

Usage:
  tcon-host serve [--bind 127.0.0.1:8787] [--work /work] [--web <dir>] [--allow-origin <origin>]...
                  [--tmux-socket <name>] [--claude <bin>] [--token-file <path>] [--no-terminals]
                  [--checkouts <dir>] [--checkout-ttl 30m|0|keep]
  tcon-host token [--token-file <path>]

--work defaults to $TCON_WORK, then /work. Projects registered by git remote are cloned into
--checkouts (default ~/.tcon/checkouts) when an agent needs them and deleted --checkout-ttl
after the last agent ended (default 30m; `0` right away, `keep` never), unless work is unpushed. The bearer token lives in ~/.tcon/host-token.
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
    checkouts: Option<PathBuf>,
    checkout_ttl: Option<Duration>,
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
        checkouts: None,
        checkout_ttl: Some(Duration::from_secs(30 * 60)),
        allow_local_remotes: false,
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
            "--token-file" => a.token_file = PathBuf::from(val()?),
            "--checkouts" => a.checkouts = Some(PathBuf::from(val()?)),
            "--checkout-ttl" => a.checkout_ttl = parse_ttl(&val()?)?,
            "--allow-local-remotes" => a.allow_local_remotes = true,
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
        terminals: args.terminals,
        tmux_socket: args.tmux_socket,
        claude: args.claude,
        home,
        checkouts: args.checkouts,
        checkout_ttl: args.checkout_ttl,
        allow_local_remotes: args.allow_local_remotes,
    })
    .unwrap_or_else(|e| fail(&e));

    let rt = tokio::runtime::Runtime::new().unwrap_or_else(|e| fail(&e.to_string()));
    rt.block_on(async move {
        let s = st.clone();
        let _ = tokio::task::spawn_blocking(move || s.adopt_all()).await;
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
