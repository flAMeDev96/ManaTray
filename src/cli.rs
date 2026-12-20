//! Terminal-Befehle ohne UI:
//! - `manatray --once`: alle Werte einmal ausgeben.
//! - `manatray --list-chatgpt-workspaces`: Workspaces der ChatGPT-Anmeldungen auflisten.

use chrono::Utc;

use crate::config;
use crate::model::{UsageWindow, format_local, format_percent, format_reset};
use crate::providers;
use crate::state::AppState;

/// `manatray --help`: kurze Übersicht der Befehle.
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
  manatray --version                   zeigt die Version
  manatray --help                      zeigt diese Hilfe",
            "Shows the remaining quota of your AI subscriptions in the Windows tray.

Usage:
  manatray                             starts the tray app
  manatray --show                      starts with the panel open (stays open)
  manatray --once                      prints all values once (exit code 1 on errors)
  manatray --list-chatgpt-workspaces   lists the workspaces of your Codex logins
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

/// Gibt den Exit-Code zurück: 0 = alles gelesen, 1 = mindestens ein Fehler.
pub fn run_once() -> i32 {
    attach_parent_console();

    let (config, config_error) = config::load();
    if let Some(err) = &config_error {
        eprintln!("{}", tr!("Konfiguration: {err}", "Configuration: {err}"));
        // Kaputte Konfiguration ist ein Fehler, auch wenn danach nichts abgefragt wird.
        return 1;
    }
    let state = AppState::new(config, config_error);

    // Tauri bringt eine async-Laufzeit (tokio) mit; `block_on` wartet hier synchron.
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

    // Spaltenbreite nach der längsten Bezeichnung (mindestens 34 Zeichen).
    // `chars().count()` statt `len()`: `len()` zählt Bytes, und "·" oder "ü" sind mehrere Bytes.
    let width = snapshot
        .providers
        .iter()
        .filter_map(|p| p.usage.as_ref())
        .flat_map(|u| u.windows.iter())
        .map(|w| window_label(w).chars().count())
        .max()
        .unwrap_or(0)
        .max(34);

    // Nicht eingerichtete Anbieter sind kein Fehler: am Ende in einer Zeile sammeln,
    // statt für jeden einen eigenen Block auszugeben.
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
            // `{label:<width$}`: linksbündig auf `width` Zeichen auffüllen.
            println!(
                "  {label:<width$} {:>9}  {reset}",
                format_percent(w.remaining_fraction)
            );
            if let Some(detail) = &w.detail {
                println!("  {:<width$} {detail}", "");
            }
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

/// "Gemini Models · 5 Stunden" bzw. nur "5 Stunden" ohne Gruppe.
fn window_label(w: &UsageWindow) -> String {
    match &w.group {
        Some(group) => format!("{group} · {}", w.label),
        None => w.label.clone(),
    }
}

/// Listet die Workspaces aller konfigurierten ChatGPT-Anmeldungen auf (nur lesend)
/// und schlägt passende Einträge für die config.toml vor.
pub fn list_chatgpt_workspaces() -> i32 {
    attach_parent_console();
    let (config, config_error) = config::load();
    if let Some(err) = &config_error {
        eprintln!("{}", tr!("Konfiguration: {err}", "Configuration: {err}"));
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

/// Name eines Workspaces; persönliche haben bei ChatGPT oft keinen.
fn display_name(w: &providers::WorkspaceInfo) -> String {
    let name = w.name.as_deref().map(clean).unwrap_or_default();
    match name.trim() {
        "" if w.personal => trs!("Persönlich", "Personal").to_string(),
        "" => "Workspace".to_string(),
        trimmed => trimmed.to_string(),
    }
}

/// Steuerzeichen (Zeilenumbrüche, Terminal-Escape-Sequenzen) aus Server-Texten
/// entfernen, bevor sie im Terminal landen.
fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// Text als gültiger TOML-String samt Anführungszeichen und Escapes.
/// Das übernimmt das `toml`-Crate – von Hand vergisst man leicht `\` oder `'`.
fn toml_string(text: &str) -> String {
    toml::Value::String(text.to_string()).to_string()
}
/// Im Release-Build ist die App eine reine Fensteranwendung ohne Konsole.
/// Damit `--once` trotzdem im aufrufenden Terminal schreibt, hängen wir uns
/// an dessen Konsole an. Im Debug-Build hat die App ohnehin eine Konsole.
fn attach_parent_console() {
    #[cfg(all(windows, not(debug_assertions)))]
    // `unsafe`: Aufruf einer Windows-C-Funktion, deren Regeln der Compiler nicht prüfen kann.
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
        // Workspace-Namen und Pfade mit Sonderzeichen müssen gültiges TOML ergeben
        // (sonst startete ManaTray im Sicherheitsmodus).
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
