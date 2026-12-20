// Im Release-Build kein Konsolenfenster öffnen (reine Tray-App).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// `#[macro_use]`: Die Makros `tr!`/`trs!` aus i18n sind danach in allen
// folgenden Modulen nutzbar. Deshalb steht dieses Modul ganz oben.
#[macro_use]
mod i18n;

mod app;
mod cli;
mod config;
mod login;
mod look;
mod model;
mod placement;
mod providers;
mod secrets;
mod state;
mod tray;

fn main() {
    // `collect` sammelt die Kommandozeilen-Argumente in einen Vec<String>.
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);

    if has("--help") || has("-h") {
        std::process::exit(cli::print_help());
    }
    if has("--version") || has("-V") {
        std::process::exit(cli::print_version());
    }
    if has("--once") {
        std::process::exit(cli::run_once());
    }
    if has("--list-chatgpt-workspaces") {
        std::process::exit(cli::list_chatgpt_workspaces());
    }
    app::run(has("--show"));
}
