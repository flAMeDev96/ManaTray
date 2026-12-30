// Windows: do not open a console window in release builds (tray-only app).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// `#[macro_use]`: makes the `tr!`/`trs!` macros from i18n usable in all
// subsequent modules. That is why this module is listed first.
#[macro_use]
mod i18n;

mod app;
mod cleanup;
mod cli;
mod config;
mod login;
mod look;
mod model;
mod placement;
mod platform;
mod providers;
mod secrets;
mod state;
mod tray;

fn main() {
    // `collect` gathers the command-line arguments into a Vec<String>.
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);

    if has("--help") || has("-h") {
        std::process::exit(cli::print_help());
    }
    if has("--version") || has("-V") {
        std::process::exit(cli::print_version());
    }
    if has("--remove-all-data") {
        std::process::exit(cleanup::run());
    }
    if has("--once") {
        std::process::exit(cli::run_once());
    }
    if has("--list-chatgpt-workspaces") {
        std::process::exit(cli::list_chatgpt_workspaces());
    }
    app::run(has("--show"));
}
