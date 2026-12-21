//! Shared building blocks for providers whose API key is entered in the panel
//! and stored in Windows Credential Manager (Magnific, DeepL, ElevenLabs, ...).
//!
//! Each such provider does essentially the same thing: load the key, send a GET
//! request, check HTTP status, parse JSON, and convert to windows. The recurring
//! parts live here so provider files stay short and uniform.

use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use reqwest::StatusCode;

use super::NotConfigured;
use crate::secrets::{Secret, has_plausible_length, is_header_safe};

/// Loads the stored key. If missing: `NotConfigured` (the card stays hidden
/// from the main panel and the sign-in menu shows "Not signed in").
pub async fn load_key(secret: &'static Secret) -> Result<String> {
    // Credential Manager blocks briefly: run on its own thread. `??` = thread error, then load error.
    match tokio::task::spawn_blocking(|| secret.load()).await?? {
        Some(key) => Ok(key),
        None => Err(NotConfigured(trs!(
            "nicht angemeldet (kein API-Key eingetragen)",
            "Not signed in (no API key set)"
        ))
        .into()),
    }
}

/// Consistent error messages for common HTTP errors. `host` appears in the
/// message ("api.deepl.com unreachable", etc.); server response bodies never do.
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

/// Error message when the server cannot be reached.
pub fn unreachable(host: &str) -> anyhow::Error {
    anyhow::anyhow!(tr!("{host} nicht erreichbar", "{host} unreachable"))
}

/// Unix timestamp in milliseconds -> `DateTime` (`None` for 0 or invalid values).
pub fn from_millis(ms: i64) -> Option<DateTime<Utc>> {
    (ms > 0)
        .then(|| DateTime::from_timestamp_millis(ms))
        .flatten()
        .filter(plausible)
}

/// Unix timestamp in seconds -> `DateTime`.
pub fn from_secs(secs: i64) -> Option<DateTime<Utc>> {
    (secs > 0)
        .then(|| DateTime::from_timestamp(secs, 0))
        .flatten()
        .filter(plausible)
}

/// ISO-8601/RFC-3339 timestamp ("2026-12-14T09:00:00Z", nanoseconds supported) -> `DateTime`.
pub fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|t| t.with_timezone(&Utc))
        .filter(plausible)
}

/// Reset times outside 2000-2100 are garbage (e.g. milliseconds sent where
/// seconds were expected -> year 50000) and are shown as "unknown". This also
/// keeps the panel's date formatting from failing on out-of-range dates.
fn plausible(time: &DateTime<Utc>) -> bool {
    use chrono::Datelike;
    (2000..=2100).contains(&time.year())
}

/// "Percent used" (0-100) -> remaining fraction (0.0-1.0). Values above 100 (overage)
/// clamp to 0; invalid values (NaN, negative) return `None` instead of a wrong bar.
pub fn remaining_from_used_percent(used: f64) -> Option<f64> {
    remaining_from_used_ratio(used / 100.0)
}

/// Same as above, but taking a 0.0-1.0 ratio (e.g. Kimi `used_ratio`).
pub fn remaining_from_used_ratio(used: f64) -> Option<f64> {
    if !used.is_finite() || used < 0.0 {
        return None;
    }
    // Round to 4 decimal places: in floating point `1 - 0.8` is `0.19999...`, which
    // would fall just below the 20% warning threshold (wrong yellow color).
    Some(((1.0 - used) * 10_000.0).round().clamp(0.0, 10_000.0) / 10_000.0)
}

/// Accept a plan/tier name from the server only if it looks benign (short,
/// only letters, digits, spaces, '-', '+', '_'). Otherwise `None` - prevents
/// a tampered response from injecting arbitrary text into the panel.
pub fn plan_name(raw: &str) -> Option<String> {
    let text = raw.trim();
    let harmless = !text.is_empty()
        && text.len() <= 32
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '+' | '_'));
    harmless.then(|| capitalize(&text.replace('_', " ")))
}

/// Accept a label from a server (e.g. a model group name) only if it is short
/// and made of letters, digits, spaces and simple punctuation. Otherwise `None`,
/// so the caller uses its own fixed text instead.
pub fn safe_label(raw: &str) -> Option<String> {
    let text = raw.trim();
    let harmless = !text.is_empty()
        && text.chars().count() <= 40
        && text.chars().all(|c| {
            c.is_alphanumeric() || matches!(c, ' ' | '-' | '+' | '&' | '.' | '(' | ')' | '/' | ':')
        });
    harmless.then(|| text.to_string())
}

/// "premium" -> "Premium"
pub fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Integer with thousands separators: German "1.450", English "1,450"; negative -> "0".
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
    // Group digits in threes from the right: insert a separator before each group except the first.
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(separator);
        }
        out.push(ch);
    }
    out
}

/// Amount of money, e.g. "4,20 USD" (German) or "4.20 USD". The currency comes
/// from the server: only a plain three-letter code is accepted, otherwise USD.
pub fn format_money(value: f64, currency: Option<&str>) -> String {
    let code = currency
        .map(str::trim)
        .filter(|c| c.len() == 3 && c.chars().all(|ch| ch.is_ascii_alphabetic()))
        .map_or_else(|| "USD".to_string(), str::to_ascii_uppercase);
    // Tiny negative values would otherwise be printed as "-0.00".
    let value = if value.abs() < 0.005 { 0.0 } else { value };
    let mut text = format!("{value:.2}");
    if crate::i18n::current() == crate::i18n::Lang::De {
        text = text.replace('.', ",");
    }
    format!("{text} {code}")
}

/// A number that may arrive as a JSON number or as text ("110.00").
pub fn number(value: &serde_json::Value) -> Option<f64> {
    let n = match value {
        serde_json::Value::Number(n) => n.as_f64()?,
        serde_json::Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };
    // `is_finite` also sorts out the texts "NaN" and "inf", which Rust would accept.
    Some(n).filter(|n: &f64| n.is_finite())
}

/// For optional extras in a response: if the field has an unexpected format it
/// counts as missing instead of making the whole response unreadable.
/// Used as `#[serde(default, deserialize_with = "lenient")]`.
pub fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    use serde::Deserialize;
    // Read as untyped JSON first (always works), then try the real type.
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

/// Credential prefixes belonging to other providers. If pasted into the wrong
/// field by mistake, they would otherwise be sent to the wrong server.
const FOREIGN_PREFIXES: [&str; 15] = [
    "hf_",      // Hugging Face
    "sk-ant-",  // Anthropic / claude.ai
    "sk-cp-",   // MiniMax M Plan
    "sk-api-",  // MiniMax Pay-as-you-go
    "sk-proj-", // OpenAI project keys
    "sk-or-",   // OpenRouter
    "sk-kimi-", // Kimi Code
    "sk-",      // OpenAI and others
    "sk_",      // ElevenLabs
    "ghp_",     // GitHub (classic)
    "github_pat_",
    "gho_",
    "AIza", // Google
    "xai-", // xAI
    "csk-", // Cerebras
];

/// Validates a pasted API key: trims surrounding whitespace, requires one of
/// the provider's own prefixes (if given), rejects known formats of other
/// providers, and checks length and characters (the key goes in an HTTP header).
pub fn validate_api_key<'a>(key: &'a str, own_prefixes: &[&str]) -> Result<&'a str> {
    check_key(key, own_prefixes, true)
}

/// Like `validate_api_key`, but the prefixes are *allowed* rather than required:
/// for providers whose key format is undocumented (e.g. Kimi, possibly "sk-...").
pub fn validate_api_key_allowing<'a>(key: &'a str, allowed_prefixes: &[&str]) -> Result<&'a str> {
    check_key(key, allowed_prefixes, false)
}

fn check_key<'a>(key: &'a str, own_prefixes: &[&str], required: bool) -> Result<&'a str> {
    let key = key.trim();
    if key.is_empty() {
        bail!(tr!("Kein Key eingegeben", "No key entered"));
    }
    // `copied()` turns `&&str` into `&str`; `find` returns the first matching prefix.
    let matched_own = own_prefixes.iter().copied().find(|p| key.starts_with(p));
    let own = matched_own.is_some();
    if required && !own_prefixes.is_empty() && !own {
        bail!(tr!(
            "Das sieht nicht nach dem richtigen Key aus (erwartet: beginnt mit {})",
            "This doesn't look like the right key (expected to start with {})",
            own_prefixes.join(" / ")
        ));
    }
    // A foreign prefix is only ignored when our own matched prefix is at least as
    // specific: Kimi allows "sk-", yet "sk-ant-..." (Claude) still counts as foreign.
    // ":fx" at the end marks a DeepL Free key (DeepL itself checks the part
    // before it, see deepl.rs).
    let foreign = key.ends_with(":fx")
        || FOREIGN_PREFIXES
            .iter()
            .any(|f| key.starts_with(f) && !matched_own.is_some_and(|o| o.starts_with(f)));
    if foreign {
        bail!(tr!(
            "Das ist ein Zugang eines anderen Anbieters",
            "This is a credential for another provider"
        ));
    }
    // Check length excluding our own prefix ("github_pat_" alone is not a key).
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
    fn money_and_lenient_fields() {
        assert_eq!(format_money(4.2, Some("usd")), "4,20 USD");
        assert_eq!(format_money(-0.001, None), "0,00 USD");
        assert_eq!(format_money(1.0, Some("<b>")), "1,00 USD");
        assert_eq!(number(&serde_json::json!("110.50")), Some(110.5));
        assert_eq!(number(&serde_json::json!(3)), Some(3.0));
        assert_eq!(number(&serde_json::json!("NaN")), None);

        #[derive(serde::Deserialize)]
        struct Outer {
            #[serde(default, deserialize_with = "lenient")]
            inner: Option<Vec<u32>>,
        }
        let parse = |json: &str| serde_json::from_str::<Outer>(json).unwrap().inner;
        assert_eq!(parse(r#"{"inner": [1, 2]}"#), Some(vec![1, 2]));
        assert_eq!(parse(r#"{"inner": {"changed": true}}"#), None);
        assert_eq!(parse(r#"{"inner": null}"#), None);
        assert_eq!(parse("{}"), None);
    }

    #[test]
    fn numbers() {
        assert_eq!(format_number(1450.4), "1.450");
        assert_eq!(format_number(1234567.0), "1.234.567");
        assert_eq!(format_number(-3.0), "0");
    }

    #[test]
    fn key_checks() {
        // Made-up values, not real keys.
        assert_eq!(
            validate_api_key(" abcdef123456 ", &[]).unwrap(),
            "abcdef123456"
        );
        assert!(validate_api_key("hf_abcdefgh12345678", &[]).is_err());
        // DeepL Free key pasted into another provider's field.
        assert!(validate_api_key("01234567-89ab-cdef-0123-456789abcdef:fx", &[]).is_err());
        assert!(validate_api_key("sk-cp-abcdefgh1234", &["sk-cp-"]).is_ok());
        assert!(validate_api_key("sk-api-abcdefgh1234", &["sk-cp-"]).is_err());
        assert!(validate_api_key("github_pat_abcdefgh1234", &["github_pat_", "ghp_"]).is_ok());
        assert!(validate_api_key("abc def 123456", &[]).is_err());
        assert!(validate_api_key("kurz", &[]).is_err());
        assert!(validate_api_key("", &[]).is_err());
        // The prefix alone is not a key.
        assert!(validate_api_key("github_pat_", &["github_pat_"]).is_err());
        // Kimi allows "sk-", but Claude, MiniMax, and OpenAI project keys still count as foreign.
        assert!(validate_api_key_allowing("sk-abcdefgh12345", &["sk-"]).is_ok());
        assert!(validate_api_key_allowing("sk-ant-abcdefgh1234", &["sk-"]).is_err());
        assert!(validate_api_key_allowing("sk-cp-abcdefgh1234", &["sk-"]).is_err());
        assert!(validate_api_key_allowing("sk-proj-abcdefgh1234", &["sk-"]).is_err());
        // ElevenLabs keys are rejected for DeepL/Mistral.
        assert!(validate_api_key("sk_abcdefgh12345678", &[]).is_err());
        assert!(validate_api_key_allowing("sk_abcdefgh12345678", &["sk_"]).is_ok());
    }

    #[test]
    fn rounding_and_plan_names() {
        // 80% used = exactly 20% remaining (not 19.999...).
        assert_eq!(remaining_from_used_percent(80.0), Some(0.2));
        assert_eq!(remaining_from_used_percent(-1.0), None);
        assert_eq!(remaining_from_used_ratio(0.3), Some(0.7));
        assert_eq!(plan_name("starter"), Some("Starter".to_string()));
        assert_eq!(plan_name("pro_plus"), Some("Pro plus".to_string()));
        assert_eq!(plan_name("<b>x</b>"), None);
        assert_eq!(plan_name("a\u{1b}[31m"), None);
        assert_eq!(plan_name(&"x".repeat(40)), None);
        assert_eq!(
            safe_label("Gemini Models").as_deref(),
            Some("Gemini Models")
        );
        assert_eq!(safe_label("<img src=x>"), None);
        assert_eq!(safe_label("a\u{1b}[31m"), None);
    }

    #[test]
    fn implausible_times_are_unknown() {
        // Milliseconds where seconds were expected: year ~57000 -> unknown.
        assert_eq!(from_secs(1_765_000_000_000), None);
        assert!(from_secs(1_765_000_000).is_some());
        assert!(from_millis(1_765_000_000_000).is_some());
        assert_eq!(parse_time("9999-01-01T00:00:00Z"), None);
    }
}
