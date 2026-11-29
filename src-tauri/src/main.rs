// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `tcon --hook <name>`: a Claude Code hook, handled without starting the app.
    if let [flag, name] = args.as_slice()
        && flag == "--hook"
    {
        std::process::exit(tcon_core::platform::run_hook(name));
    }
    // `tcon tasks list`, `tcon mcp`, …: the same binary is the command-line tool (no window).
    if tcon_lib::cli_requested(&args) {
        std::process::exit(tcon_lib::run_cli(&args));
    }
    tcon_lib::run()
}
