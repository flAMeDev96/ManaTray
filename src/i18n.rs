//! Sprache der Oberfläche: Deutsch oder Englisch.
//!
//! Texte stehen direkt im Code als Paar (Deutsch, Englisch), z. B.
//! `tr!("Fehler: {code}", "Error: {code}")`. So bleibt jede Meldung an der
//! Stelle lesbar, an der sie entsteht, ohne Schlüssel in einer Extra-Datei.
//!
//! Die aktuelle Sprache liegt in einer globalen Variablen. Sie gilt für alle
//! Meldungen, die *ab jetzt* entstehen; schon angezeigte Fehlertexte wechseln
//! erst mit der nächsten Abfrage (deshalb aktualisiert die App nach dem Umschalten).

use std::sync::atomic::{AtomicU8, Ordering};

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    De,
    En,
}

/// `AtomicU8`: eine Zahl, die mehrere Threads gleichzeitig sicher lesen und
/// schreiben können, ohne Mutex. 0 = Deutsch (Standard, auch in Tests), 1 = Englisch.
static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn current() -> Lang {
    // `Relaxed` reicht: Wir brauchen nur den Wert selbst, keine Reihenfolge
    // gegenüber anderen Speicherzugriffen.
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::En,
        _ => Lang::De,
    }
}

pub fn set(lang: Lang) {
    let value = match lang {
        Lang::De => 0,
        Lang::En => 1,
    };
    CURRENT.store(value, Ordering::Relaxed);
}

/// Einstellung bereinigen: "de", "en" oder sonst "auto" (auch bei Tippfehlern,
/// Groß-/Kleinschreibung egal).
pub fn normalize(setting: Option<&str>) -> &'static str {
    match setting.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("de") => "de",
        Some("en") => "en",
        _ => "auto",
    }
}

/// Einstellung aus der Konfiguration ("auto", "de", "en") in eine Sprache übersetzen.
/// Alles außer "de"/"en" heißt: wie Windows.
pub fn resolve(setting: Option<&str>) -> Lang {
    match normalize(setting) {
        "de" => Lang::De,
        "en" => Lang::En,
        _ => system(),
    }
}

/// Anzeigesprache von Windows: Deutsch → Deutsch, alles andere → Englisch.
pub fn system() -> Lang {
    match sys_locale::get_locale() {
        Some(locale) if locale.to_ascii_lowercase().starts_with("de") => Lang::De,
        _ => Lang::En,
    }
}

/// Übersetzter Text mit Platzhaltern wie bei `format!`, ergibt einen `String`.
///
/// `macro_rules!` erzeugt Code beim Kompilieren: Aus
/// `tr!("Hallo {name}", "Hello {name}")` wird ein `match` mit zwei `format!`.
/// `$crate` zeigt auf dieses Crate, damit das Makro überall funktioniert.
#[macro_export]
macro_rules! tr {
    ($de:literal, $en:literal $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::De => format!($de),
            $crate::i18n::Lang::En => format!($en),
        }
    };
    ($de:literal, $en:literal, $($arg:tt)+) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::De => format!($de, $($arg)+),
            $crate::i18n::Lang::En => format!($en, $($arg)+),
        }
    };
}

/// Wie `tr!`, aber ohne Platzhalter: ergibt `&'static str` (kein neuer String nötig),
/// z. B. für Menüeinträge oder Fehlertypen, die einen festen Text erwarten.
#[macro_export]
macro_rules! trs {
    ($de:literal, $en:literal $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::De => $de,
            $crate::i18n::Lang::En => $en,
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_setting() {
        assert_eq!(resolve(Some("de")), Lang::De);
        assert_eq!(resolve(Some(" EN ")), Lang::En);
        // "auto", fehlend oder Unsinn: Systemsprache (je nach Rechner De oder En).
        assert_eq!(resolve(Some("auto")), system());
        assert_eq!(resolve(None), system());
    }

    #[test]
    fn macros_pick_language() {
        // Tests laufen parallel; diese Variable nur lesen, nicht umstellen
        // (sonst würden andere Tests plötzlich englische Texte sehen).
        let n = 3;
        let text = tr!("{n} Fenster", "{n} windows");
        let expected = match current() {
            Lang::De => "3 Fenster",
            Lang::En => "3 windows",
        };
        assert_eq!(text, expected);
        assert!(tr!("{} %", "{} percent", 5).starts_with('5'));
        let fixed: &'static str = trs!("Beenden", "Quit");
        assert!(!fixed.is_empty());
    }
}
