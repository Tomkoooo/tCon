//! The `tcon` command line for hosts without the desktop app: `tcon tasks …`, `tcon queue`,
//! `tcon job -- <cmd>` (see `tcon_core::tools::cli`). Agents on the host use it for heavy jobs.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    let code =
        tcon_core::tools::cli::run(&args, &cwd, &mut std::io::stdout(), &mut std::io::stderr());
    std::process::exit(code);
}
