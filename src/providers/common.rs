//! Gemeinsame Bausteine für Anbieter, deren API-Key im Panel eingetragen und im
//! Windows Credential Manager gespeichert wird (Magnific, DeepL, ElevenLabs, …).
//!
//! Jeder solche Provider macht im Kern dasselbe: Key laden, eine GET-Anfrage,
//! HTTP-Status prüfen, JSON lesen, in Fenster umrechnen. Die wiederkehrenden
//! Teile stehen hier, damit die Provider-Dateien kurz und gleich aufgebaut bleiben.

use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use reqwest::StatusCode;

use super::NotConfigured;
use crate::secrets::{Secret, has_plausible_length, is_header_safe};

/// Lädt den gespeicherten Key. Ohne Key: `NotConfigured` (Karte bleibt aus dem
/// Hauptpanel draußen, das Anmelde-Menü zeigt "nicht angemeldet").
pub async fn load_key(secret: &'static Secret) -> Result<String> {
    // Credential Manager blockiert kurz: eigener Thread. `??` = erst Thread-, dann Lesefehler.
    match tokio::task::spawn_blocking(|| secret.load()).await?? {
        Some(key) => Ok(key),
        None => Err(NotConfigured(trs!(
            "nicht angemeldet (kein API-Key eingetragen)",
            "Not signed in (no API key set)"
        ))
        .into()),
    }
}

/// Einheitliche Meldungen für die üblichen HTTP-Fehler. `host` erscheint in der
/// Meldung ("api.deepl.com nicht erreichbar" usw.); Antworttexte des Servers nie.
pub fn check_status(status: StatusCode, host: &str) -> Result<()> {
    match status {
        s if s.is_success() => Ok(()),
        StatusCode::UNAUTHORIZED => bail!(tr!(
            "API-Key ungültig oder abgelaufen (401)",
            "API key invalid or expired (401)"
        )),
        StatusCode::FORBIDDEN => bail!(tr!(
            "Zugriff verweigert – Key und seine Berechtigungen prüfen (403)",
            "Access denied – check the key and its permissions (403)"
        )),
        StatusCode::TOO_MANY_REQUESTS => bail!(tr!(
            "zu viele Anfragen (429), später erneut",
            "Too many requests (429), try again later"
        )),
        s => bail!(tr!(
            "{host}: Abfrage fehlgeschlagen ({s})",
            "{host}: request failed ({s})"
        )),
    }
}

/// Fehlertext, wenn der Server nicht erreichbar ist.
pub fn unreachable(host: &str) -> anyhow::Error {
    anyhow::anyhow!(tr!("{host} nicht erreichbar", "{host} unreachable"))
}

/// Unix-Zeit in Millisekunden -> Zeitpunkt (`None` bei 0/unsinnigen Werten).
pub fn from_millis(ms: i64) -> Option<DateTime<Utc>> {
    (ms > 0)
        .then(|| DateTime::from_timestamp_millis(ms))
        .flatten()
}

/// Unix-Zeit in Sekunden -> Zeitpunkt.
pub fn from_secs(secs: i64) -> Option<DateTime<Utc>> {
    (secs > 0)
        .then(|| DateTime::from_timestamp(secs, 0))
        .flatten()
}

/// ISO-8601/RFC-3339-Zeit ("2026-12-14T09:00:00Z", auch mit Nanosekunden) -> Zeitpunkt.
pub fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// "Prozent verbraucht" (0–100) -> Restanteil (0.0–1.0). Werte über 100 (Überziehung)
/// ergeben 0; unsinnige Werte (NaN, negativ) `None` statt eines falschen Balkens.
pub fn remaining_from_used_percent(used: f64) -> Option<f64> {
    remaining_from_used_ratio(used / 100.0)
}

/// Wie oben, aber als Anteil 0.0–1.0 (z. B. Kimi `used_ratio`).
pub fn remaining_from_used_ratio(used: f64) -> Option<f64> {
    if !used.is_finite() || used < 0.0 {
        return None;
    }
    // Auf 4 Nachkommastellen runden: 1 - 0.8 ergibt in Gleitkomma 0.19999…, und
    // das läge knapp unter der 20-%-Warnschwelle (falsche gelbe Farbe).
    Some(((1.0 - used) * 10_000.0).round().clamp(0.0, 10_000.0) / 10_000.0)
}

/// Plan-/Tarifname vom Server nur übernehmen, wenn er harmlos aussieht (kurz,
/// nur Buchstaben, Ziffern, Leerzeichen, '-', '+', '_'). Sonst `None` – so kann
/// keine manipulierte Antwort beliebigen Text ins Panel schreiben.
pub fn plan_name(raw: &str) -> Option<String> {
    let text = raw.trim();
    let harmless = !text.is_empty()
        && text.len() <= 32
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '+' | '_'));
    harmless.then(|| capitalize(&text.replace('_', " ")))
}

/// "premium" -> "Premium"
pub fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Ganze Zahl mit Tausendertrennzeichen: Deutsch "1.450", Englisch "1,450"; negativ -> "0".
pub fn format_number(value: f64) -> String {
    let n = if value.is_finite() && value > 0.0 {
        value.round() as u64
    } else {
        0
    };
    let digits = n.to_string();
    let separator = match crate::i18n::current() {
        crate::i18n::Lang::De => '.',
        crate::i18n::Lang::En => ',',
    };
    let mut out = String::new();
    // Von rechts in Dreiergruppen: vor jede Gruppe (außer der ersten) ein Trennzeichen.
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(separator);
        }
        out.push(ch);
    }
    out
}

/// Präfixe von Zugangsdaten anderer Anbieter. Landet so etwas versehentlich im
/// falschen Feld, würde es sonst an den falschen Server geschickt.
const FOREIGN_PREFIXES: [&str; 13] = [
    "hf_",      // Hugging Face
    "sk-ant-",  // Anthropic / claude.ai
    "sk-cp-",   // MiniMax M Plan
    "sk-api-",  // MiniMax Pay-as-you-go
    "sk-proj-", // OpenAI-Projekt-Keys
    "sk-",      // OpenAI und andere
    "sk_",      // ElevenLabs
    "ghp_",     // GitHub (klassisch)
    "github_pat_",
    "gho_",
    "AIza", // Google
    "xai-", // xAI
    "csk-", // Cerebras
];

/// Prüft einen eingefügten API-Key: entfernt Leerzeichen am Rand, verlangt
/// (falls angegeben) eines der eigenen Präfixe, lehnt bekannte Formate anderer
/// Anbieter ab und prüft Länge und Zeichen (der Key landet in einem HTTP-Header).
pub fn validate_api_key<'a>(key: &'a str, own_prefixes: &[&str]) -> Result<&'a str> {
    check_key(key, own_prefixes, true)
}

/// Wie `validate_api_key`, aber die Präfixe sind nur *erlaubt*, nicht Pflicht:
/// für Anbieter, deren Key-Format nicht dokumentiert ist (z. B. Kimi, evtl. "sk-…").
pub fn validate_api_key_allowing<'a>(key: &'a str, allowed_prefixes: &[&str]) -> Result<&'a str> {
    check_key(key, allowed_prefixes, false)
}

fn check_key<'a>(key: &'a str, own_prefixes: &[&str], required: bool) -> Result<&'a str> {
    let key = key.trim();
    if key.is_empty() {
        bail!(tr!("Kein Key eingegeben", "No key entered"));
    }
    // `copied()` macht aus `&&str` ein `&str`; `find` liefert das erste passende Präfix.
    let matched_own = own_prefixes.iter().copied().find(|p| key.starts_with(p));
    let own = matched_own.is_some();
    if required && !own_prefixes.is_empty() && !own {
        bail!(tr!(
            "Das sieht nicht nach dem richtigen Key aus (erwartet: beginnt mit {})",
            "This doesn't look like the right key (expected to start with {})",
            own_prefixes.join(" / ")
        ));
    }
    // Ein fremdes Präfix zählt nur dann nicht, wenn das eigene mindestens genauso
    // genau ist: Kimi erlaubt "sk-", aber "sk-ant-…" (Claude) bleibt trotzdem fremd.
    let foreign = FOREIGN_PREFIXES
        .iter()
        .any(|f| key.starts_with(f) && !matched_own.is_some_and(|o| o.starts_with(f)));
    if foreign {
        bail!(tr!(
            "Das ist ein Zugang eines anderen Anbieters",
            "This is a credential for another provider"
        ));
    }
    // Länge ohne das eigene Präfix prüfen ("github_pat_" allein ist kein Key).
    if !has_plausible_length(key, matched_own.unwrap_or("")) {
        bail!(tr!(
            "Der Key ist zu kurz oder zu lang",
            "The key is too short or too long"
        ));
    }
    if !is_header_safe(key) {
        bail!(tr!(
            "Der Key enthält ungültige Zeichen (nur den Wert ohne Leerzeichen einfügen)",
            "The key contains invalid characters (paste only the value without spaces)"
        ));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(
            from_millis(1_778_753_640_304).unwrap().to_rfc3339(),
            "2026-05-14T10:14:00.304+00:00"
        );
        assert!(from_millis(0).is_none());
        assert_eq!(
            from_secs(1_738_356_858).unwrap().to_rfc3339(),
            "2025-01-31T20:54:18+00:00"
        );
        assert!(parse_time("2025-12-23T05:24:18.443553353Z").is_some());
        assert!(parse_time("gestern").is_none());
    }

    #[test]
    fn percent() {
        assert_eq!(remaining_from_used_percent(8.0), Some(0.92));
        assert_eq!(remaining_from_used_percent(130.0), Some(0.0));
        assert_eq!(remaining_from_used_percent(f64::NAN), None);
    }

    #[test]
    fn numbers() {
        assert_eq!(format_number(1450.4), "1.450");
        assert_eq!(format_number(1234567.0), "1.234.567");
        assert_eq!(format_number(-3.0), "0");
    }

    #[test]
    fn key_checks() {
        // Erfundene Werte, keine echten Keys.
        assert_eq!(
            validate_api_key(" abcdef123456 ", &[]).unwrap(),
            "abcdef123456"
        );
        assert!(validate_api_key("hf_abcdefgh12345678", &[]).is_err());
        assert!(validate_api_key("sk-cp-abcdefgh1234", &["sk-cp-"]).is_ok());
        assert!(validate_api_key("sk-api-abcdefgh1234", &["sk-cp-"]).is_err());
        assert!(validate_api_key("github_pat_abcdefgh1234", &["github_pat_", "ghp_"]).is_ok());
        assert!(validate_api_key("abc def 123456", &[]).is_err());
        assert!(validate_api_key("kurz", &[]).is_err());
        assert!(validate_api_key("", &[]).is_err());
        // Nur das Präfix ist kein Key.
        assert!(validate_api_key("github_pat_", &["github_pat_"]).is_err());
        // Kimi erlaubt "sk-", aber Claude-, MiniMax- und OpenAI-Projekt-Keys bleiben fremd.
        assert!(validate_api_key_allowing("sk-abcdefgh12345", &["sk-"]).is_ok());
        assert!(validate_api_key_allowing("sk-ant-abcdefgh1234", &["sk-"]).is_err());
        assert!(validate_api_key_allowing("sk-cp-abcdefgh1234", &["sk-"]).is_err());
        assert!(validate_api_key_allowing("sk-proj-abcdefgh1234", &["sk-"]).is_err());
        // ElevenLabs-Keys landen nicht bei DeepL/Mistral.
        assert!(validate_api_key("sk_abcdefgh12345678", &[]).is_err());
        assert!(validate_api_key_allowing("sk_abcdefgh12345678", &["sk_"]).is_ok());
    }

    #[test]
    fn rounding_and_plan_names() {
        // 80 % verbraucht = genau 20 % Rest (nicht 19,999…).
        assert_eq!(remaining_from_used_percent(80.0), Some(0.2));
        assert_eq!(remaining_from_used_percent(-1.0), None);
        assert_eq!(remaining_from_used_ratio(0.3), Some(0.7));
        assert_eq!(plan_name("starter"), Some("Starter".to_string()));
        assert_eq!(plan_name("pro_plus"), Some("Pro plus".to_string()));
        assert_eq!(plan_name("<b>x</b>"), None);
        assert_eq!(plan_name("a\u{1b}[31m"), None);
        assert_eq!(plan_name(&"x".repeat(40)), None);
    }
}
