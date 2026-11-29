// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `tcon --hook <name>`: a Claude Code hook, handled without starting the app.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, name] = args.as_slice()
        && flag == "--hook"
    {
        std::process::exit(tcon_core::platform::run_hook(name));
    }
    tcon_lib::run()
}
