//! Headless terminal commands:
//! - `manatray --once`: print all values once.
//! - `manatray --list-chatgpt-workspaces`: list workspaces for ChatGPT logins.

use chrono::Utc;

use crate::config;
use crate::model::{UsageWindow, format_local, format_reset};
use crate::providers;
use crate::state::AppState;

/// `manatray --help`: brief overview of available commands.
pub fn print_help() -> i32 {
    attach_parent_console();
    crate::i18n::set(crate::i18n::system());
    println!("ManaTray {}", env!("CARGO_PKG_VERSION"));
    println!(
        "{}",
        trs!(
            "Zeigt Restkontingente von KI-Abos im Windows-Infobereich.

Aufruf:
  manatray                             startet die Tray-App
  manatray --show                      startet mit geöffnetem Panel (bleibt offen)
  manatray --once                      gibt alle Werte einmal aus (Exit-Code 1 bei Fehlern)
  manatray --list-chatgpt-workspaces   listet die Workspaces der Codex-Anmeldungen
  manatray --remove-all-data           löscht Einstellungen und gespeicherte Schlüssel
  manatray --version                   zeigt die Version
  manatray --help                      zeigt diese Hilfe",
            "Shows the remaining quota of your AI subscriptions in the Windows tray.

Usage:
  manatray                             starts the tray app
  manatray --show                      starts with the panel open (stays open)
  manatray --once                      prints all values once (exit code 1 on errors)
  manatray --list-chatgpt-workspaces   lists the workspaces of your Codex logins
  manatray --remove-all-data           deletes settings and saved keys
  manatray --version                   prints the version
  manatray --help                      prints this help"
        )
    );
    0
}

/// `manatray --version`
pub fn print_version() -> i32 {
    attach_parent_console();
    println!("ManaTray {}", env!("CARGO_PKG_VERSION"));
    0
}

/// Returns the exit code: 0 = all read successfully, 1 = at least one error.
pub fn run_once() -> i32 {
    attach_parent_console();

    let (config, config_error) = config::load();
    if let Some(err) = &config_error {
        eprintln!("{}", tr!("Konfiguration: {err}", "Configuration: {err}"));
        // A broken configuration is an error even though nothing is queried afterward.
        return 1;
    }
    let state = AppState::new(config, config_error);

    // Tauri bundles an async runtime (tokio); `block_on` waits synchronously here.
    let snapshot = tauri::async_runtime::block_on(state.refresh());
    let now = Utc::now();
    let mut exit_code = 0;

    if snapshot.providers.is_empty() {
        println!(
            "{}",
            tr!(
                "Kein Provider aktiv. Konfiguration: {}",
                "No active providers. Configuration: {}",
                snapshot.config_path
            )
        );
    }

    // Column width based on the longest label (at least 34 characters).
    // `chars().count()` instead of `len()`: `len()` counts bytes, and "·" or "ü" are multi-byte.
    let width = snapshot
        .providers
        .iter()
        .filter_map(|p| p.usage.as_ref())
        .flat_map(|u| u.windows.iter())
        .map(|w| window_label(w).chars().count())
        .max()
        .unwrap_or(0)
        .max(34);

    // Unconfigured providers are not an error: collect them on one line at the end
    // instead of printing a separate block for each.
    let mut not_configured = Vec::new();
    for provider in &snapshot.providers {
        if provider.configured == Some(false) {
            not_configured.push(provider.display_name.as_str());
            continue;
        }
        println!("{}", provider.display_name);
        if let Some(err) = &provider.error {
            println!("{}", tr!("  FEHLER: {err}", "  ERROR: {err}"));
            exit_code = 1;
        }
        let Some(usage) = &provider.usage else {
            continue;
        };
        if let Some(plan) = &usage.plan {
            println!("  Plan: {plan}");
        }
        if let Some(source) = &usage.source {
            println!("{}", tr!("  Quelle: {source}", "  Source: {source}"));
        }
        for w in &usage.windows {
            let label = window_label(w);
            let reset = match w.resets_at {
                Some(at) => format!("{} ({})", format_reset(at, now), format_local(at)),
                None => String::new(),
            };
            // `{label:<width$}`: left-align and pad to `width` characters.
            println!("  {label:<width$} {:>9}  {reset}", w.value_text());
            if let Some(detail) = &w.detail {
                println!("  {:<width$} {detail}", "");
            }
        }
        if let Some(extra) = &usage.extra {
            let blocked = match extra.active {
                Some(false) => trs!(
                    " (zurzeit nicht nutzbar, Limit erreicht)",
                    " (not usable right now, limit reached)"
                ),
                _ => "",
            };
            println!(
                "  {:<width$} {}{blocked}",
                trs!("Extra-Nutzung", "Extra usage"),
                extra.detail
            );
        }
    }
    if !not_configured.is_empty() {
        println!(
            "{}",
            tr!(
                "Nicht eingerichtet: {}",
                "Not configured: {}",
                not_configured.join(", ")
            )
        );
    }
    exit_code
}

/// "Gemini Models · 5 hours", or just "5 hours" without a group.
fn window_label(w: &UsageWindow) -> String {
    match &w.group {
        Some(group) => format!("{group} · {}", w.label),
        None => w.label.clone(),
    }
}

/// Lists the workspaces of all configured ChatGPT logins (read-only)
/// and suggests matching entries for `config.toml`.
pub fn list_chatgpt_workspaces() -> i32 {
    attach_parent_console();
    let (config, config_error) = config::load();
    if let Some(err) = &config_error {
        eprintln!("{}", tr!("Konfiguration: {err}", "Configuration: {err}"));
        return 1;
    }
    // A disabled provider must not touch its credentials, not even from the CLI.
    if !config.is_enabled("chatgpt", true) {
        eprintln!(
            "{}",
            trs!(
                "ChatGPT ist in der Konfiguration deaktiviert.",
                "ChatGPT is disabled in the configuration."
            )
        );
        return 1;
    }

    let logins = tauri::async_runtime::block_on(providers::list_workspaces(&config));
    let mut exit_code = 0;
    for login in logins {
        let home = login
            .codex_home
            .as_ref()
            .map(|h| h.display().to_string())
            .unwrap_or_else(|| {
                trs!(
                    "Standard (%USERPROFILE%\\.codex)",
                    "default (%USERPROFILE%\\.codex)"
                )
                .to_string()
            });
        println!("{}", tr!("Codex-Anmeldung: {home}", "Codex login: {home}"));
        let workspaces = match login.result {
            Ok(list) => list,
            Err(err) => {
                println!("{}", tr!("  FEHLER: {err:#}", "  ERROR: {err:#}"));
                exit_code = 1;
                continue;
            }
        };
        if workspaces.is_empty() {
            println!(
                "{}",
                trs!("  keine Workspaces gemeldet", "  no workspaces reported")
            );
            continue;
        }
        for w in &workspaces {
            println!(
                "  {} {:<24} {:<10} {:<10} {}{}",
                if w.current { "*" } else { " " },
                display_name(w),
                clean(w.plan.as_deref().unwrap_or("?")),
                if w.personal {
                    trs!("persönlich", "personal")
                } else {
                    trs!("Team", "team")
                },
                w.id,
                if w.deactivated {
                    trs!("  (deaktiviert)", "  (deactivated)")
                } else {
                    ""
                },
            );
        }
        println!(
            "{}",
            trs!(
                "  (* = Workspace, mit dem diese Anmeldung erstellt wurde)",
                "  (* = workspace this login was created with)"
            )
        );
        println!();
        println!(
            "{}",
            trs!(
                "  Vorschlag für %APPDATA%\\ManaTray\\config.toml:",
                "  Suggestion for %APPDATA%\\ManaTray\\config.toml:"
            )
        );
        for w in workspaces.iter().filter(|w| !w.deactivated) {
            println!();
            println!("  [[providers.chatgpt.accounts]]");
            println!("  name = {}", toml_string(&display_name(w)));
            if let Some(h) = &login.codex_home {
                println!("  codex_home = {}", toml_string(&h.display().to_string()));
            }
            println!("  workspace_id = {}", toml_string(&w.id));
        }
        println!();
    }
    exit_code
}

/// Display name of a workspace; personal ones in ChatGPT often have none.
fn display_name(w: &providers::WorkspaceInfo) -> String {
    let name = w.name.as_deref().map(clean).unwrap_or_default();
    match name.trim() {
        "" if w.personal => trs!("Persönlich", "Personal").to_string(),
        "" => "Workspace".to_string(),
        trimmed => trimmed.to_string(),
    }
}

/// Strip control characters (newlines, terminal escape sequences) from server text
/// before printing it to the terminal.
fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// Format text as a valid TOML string with quotes and escapes.
/// Handled by the `toml` crate – doing it manually makes it easy to miss `\` or `'`.
fn toml_string(text: &str) -> String {
    toml::Value::String(text.to_string()).to_string()
}
/// In release builds the app is a pure GUI application without a console.
/// Attach to the parent terminal's console so `--once` can still write to it.
/// Debug builds already have a console.
pub fn attach_parent_console() {
    #[cfg(all(windows, not(debug_assertions)))]
    // `unsafe`: calling a Windows C API whose invariants the compiler cannot verify.
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_snippet_survives_special_characters() {
        // Workspace names and paths with special characters must produce valid TOML
        // (otherwise ManaTray would start in safe mode).
        for text in [
            r#"Team "Nord""#,
            r"Firma\West",
            "O'Brien",
            r"C:\Users\O'Brien\.codex",
        ] {
            let snippet = format!("value = {}", toml_string(text));
            let parsed: toml::Table = toml::from_str(&snippet).unwrap();
            assert_eq!(parsed["value"].as_str(), Some(text));
        }
        assert_eq!(clean("Team\n\u{1b}[31mRot"), "Team[31mRot");
    }
}
