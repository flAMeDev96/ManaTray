//! UI language: German or English.
//!
//! Strings live directly in code as (German, English) pairs, e.g.
//! `tr!("Fehler: {code}", "Error: {code}")`. This keeps every message readable
//! right where it is produced, without keys in a separate file.
//!
//! The active language is stored in a global variable. It applies to all messages
//! created *from now on*; already displayed error messages switch on the next
//! fetch (which is why the app refreshes after changing languages).

use std::sync::atomic::{AtomicU8, Ordering};

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    De,
    En,
}

/// `AtomicU8`: a number that multiple threads can safely read and write
/// concurrently without a Mutex. 0 = German (default, including in tests), 1 = English.
static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn current() -> Lang {
    // `Relaxed` is enough: we only need the value itself, not ordering
    // relative to other memory accesses.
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

/// Normalize the setting to "de", "en", or "auto" (including on typos;
/// case-insensitive).
pub fn normalize(setting: Option<&str>) -> &'static str {
    match setting.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("de") => "de",
        Some("en") => "en",
        _ => "auto",
    }
}

/// Resolve the config setting ("auto", "de", "en") into a language.
/// Anything other than "de"/"en" follows the system.
pub fn resolve(setting: Option<&str>) -> Lang {
    match normalize(setting) {
        "de" => Lang::De,
        "en" => Lang::En,
        _ => system(),
    }
}

/// Display language of the system: German -> German, everything else -> English.
pub fn system() -> Lang {
    match sys_locale::get_locale() {
        Some(locale) if locale.to_ascii_lowercase().starts_with("de") => Lang::De,
        _ => Lang::En,
    }
}

/// Translated text with `format!`-style placeholders; returns a `String`.
///
/// `macro_rules!` generates code at compile time:
/// `tr!("Hallo {name}", "Hello {name}")` expands to a `match` with two `format!` calls.
/// `$crate` refers to this crate so the macro works from anywhere.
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

/// Like `tr!`, but without placeholders: returns `&'static str` (no allocation needed),
/// e.g. for menu items or error types that expect a static string.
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
        // "auto", missing, or invalid: system language (De or En depending on the machine).
        assert_eq!(resolve(Some("auto")), system());
        assert_eq!(resolve(None), system());
    }

    #[test]
    fn macros_pick_language() {
        // Tests run in parallel; only read this global, never mutate it
        // (otherwise other tests would suddenly see English strings).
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
