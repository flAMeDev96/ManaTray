//! Gemeinsame Datentypen, die alle Provider liefern und Panel/CLI anzeigen.
//!
//! `#[derive(Serialize)]` lässt serde automatisch Code erzeugen, der die Struktur
//! in JSON umwandelt. So kann Tauri sie direkt an das Panel (JavaScript) schicken.

use chrono::{DateTime, Local, Utc};
use serde::Serialize;

use crate::i18n::Lang;

/// Ein Kontingent-Fenster, z. B. "5 Stunden" oder "Woche".
#[derive(Debug, Clone, Serialize)]
pub struct UsageWindow {
    /// Optionale Gruppe innerhalb eines Anbieters (Antigravity: "Gemini Models").
    pub group: Option<String>,
    pub label: String,
    /// Restkontingent von 0.0 bis 1.0. `None` heißt "unbekannt" – nicht "erschöpft".
    /// (Bekannt = `Some`.)
    pub remaining_fraction: Option<f64>,
    /// Wann das Fenster wieder voll ist (falls der Anbieter das meldet).
    pub resets_at: Option<DateTime<Utc>>,
    /// Optionaler Zusatztext in absoluten Zahlen, z. B. "180 von 300 s übrig".
    pub detail: Option<String>,
    /// Nebensächliches Fenster: Das Panel zeigt seine Gruppe eingeklappt
    /// (aufklappbar). Für Tray-Icon und Tooltip zählt es trotzdem mit.
    pub collapsed: bool,
}

/// Alles, was ein Provider bei einer Abfrage zurückgibt.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ProviderUsage {
    pub plan: Option<String>,
    /// Woher die Werte stammen, z. B. "OAuth (Claude Code)".
    pub source: Option<String>,
    pub windows: Vec<UsageWindow>,
}

impl ProviderUsage {
    /// Das Fenster mit dem niedrigsten bekannten Restkontingent.
    ///
    /// `iter()` läuft über die Fenster, `filter` behält nur bekannte Werte,
    /// `min_by` sucht das kleinste. `f64` hat wegen NaN keine "totale" Ordnung,
    /// deshalb vergleichen wir mit `total_cmp` statt mit `<`.
    pub fn lowest(&self) -> Option<&UsageWindow> {
        self.windows
            .iter()
            .filter(|w| w.remaining_fraction.is_some())
            .min_by(|a, b| {
                let a = a.remaining_fraction.unwrap_or(1.0);
                let b = b.remaining_fraction.unwrap_or(1.0);
                a.total_cmp(&b)
            })
    }
}

/// Zustand eines Anbieters, wie ihn das Panel anzeigt.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderSnapshot {
    /// Eindeutige Karten-ID (Reihenfolge, Aufklappzustand).
    pub id: String,
    /// Art des Anbieters (Farbe, Symbol, Anmelde-Karte), z. B. "chatgpt".
    pub kind: String,
    pub display_name: String,
    /// Letzte erfolgreich gelesene Werte (bleiben bei einem Fehler stehen).
    pub usage: Option<ProviderUsage>,
    /// Fehler der letzten Abfrage, falls sie fehlgeschlagen ist.
    pub error: Option<String>,
    /// Zeitpunkt der letzten erfolgreichen Abfrage.
    pub updated_at: Option<DateTime<Utc>>,
    /// Hat der Anbieter ein offizielles Login-Programm, das ManaTray starten kann?
    pub login: bool,
    /// Läuft gerade ein Login für diese Karte?
    pub login_running: bool,
    /// Ist der Anbieter eingerichtet (Login/Token vorhanden)?
    /// `None` = noch nicht geprüft (vor der ersten Abfrage).
    pub configured: Option<bool>,
}

/// Gesamtzustand für das Panel.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub providers: Vec<ProviderSnapshot>,
    pub refresh_minutes: u64,
    pub refreshing: bool,
    pub config_path: String,
    pub config_error: Option<String>,
    /// Sprache, in der die Texte gerade erzeugt werden ("de"/"en").
    pub lang: Lang,
    /// Einstellung dazu: "auto", "de" oder "en" (für die Auswahl im Panel).
    pub language_setting: String,
    /// Version aus Cargo.toml. `env!` liest sie beim Kompilieren ein.
    pub app_version: &'static str,
    /// Windows-Optik (Akzentfarbe, durchscheinender Hintergrund).
    pub look: crate::look::Look,
}

/// Restkontingent als Text, z. B. "83 %" oder "unbekannt".
pub fn format_percent(fraction: Option<f64>) -> String {
    match fraction {
        Some(f) => format!("{:.0} %", f * 100.0),
        None => trs!("unbekannt", "unknown").to_string(),
    }
}

/// Reset als Text, z. B. "Reset in 6 T 22 Std", "Reset in 12 Min",
/// "Reset in < 1 Min" oder "Reset fällig" (Zeitpunkt schon vorbei, Daten noch alt).
pub fn format_reset(until: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let seconds = (until - now).num_seconds();
    if seconds <= 0 {
        return trs!("Reset fällig", "Reset due").to_string();
    }
    let minutes = seconds / 60;
    let (days, hours, mins) = (minutes / 1440, (minutes % 1440) / 60, minutes % 60);
    let rest = if days > 0 {
        tr!("{days} T {hours} Std", "{days} d {hours} h")
    } else if hours > 0 {
        tr!("{hours} Std {mins} Min", "{hours} h {mins} min")
    } else if mins > 0 {
        tr!("{mins} Min", "{mins} min")
    } else {
        trs!("< 1 Min", "< 1 min").to_string()
    };
    format!("Reset in {rest}")
}

/// Reset-Zeitpunkt in lokaler Zeit, z. B. "26.12. 15:28" bzw. "Dec 26, 15:28".
pub fn format_local(at: DateTime<Utc>) -> String {
    let pattern = trs!("%d.%m. %H:%M", "%b %d, %H:%M");
    at.with_timezone(&Local).format(pattern).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn countdown_formats() {
        let now = Utc.with_ymd_and_hms(2026, 12, 19, 16, 0, 0).unwrap();
        let at = |secs: i64| now + chrono::Duration::seconds(secs);
        assert_eq!(format_reset(at(12 * 60), now), "Reset in 12 Min");
        assert_eq!(format_reset(at(195 * 60), now), "Reset in 3 Std 15 Min");
        assert_eq!(format_reset(at(166 * 3600), now), "Reset in 6 T 22 Std");
        assert_eq!(format_reset(at(30), now), "Reset in < 1 Min");
        assert_eq!(format_reset(at(0), now), "Reset fällig");
        assert_eq!(format_reset(at(-300), now), "Reset fällig");
    }
}
