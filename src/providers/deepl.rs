//! DeepL API (Free and Pro): characters used in the current billing period.
//!
//! UNTESTED with a real account -- built from the official docs (as of Dec 2026):
//! https://developers.deepl.com/api-reference/usage-and-quota/check-usage-and-limits
//!
//! - `GET https://api-free.deepl.com/v2/usage` for Free keys (ending in `:fx`),
//!   otherwise `GET https://api.deepl.com/v2/usage`.
//! - Header `Authorization: DeepL-Auth-Key <key>`; scoped keys need `usage:read`.
//! - Response: `character_count`, `character_limit`; Pro also includes `end_time`
//!   (end of billing period, ISO-8601). `character_limit = 1000000000000` means "no limit".
//! - Errors: 403 = invalid key / missing permission, 429/529 = too many requests.
//! - This query translates nothing and consumes no characters (DeepL recommends
//!   it for monitoring).

use anyhow::Result;
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;

use super::common::{
    check_status, format_number, load_key, parse_time, remaining_from_used_ratio, unreachable,
    validate_api_key,
};
use super::{Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

/// The API key entered in the sign-in menu (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "deepl-api-key",
    validate: validate_key,
};

/// How DeepL signals "no limit configured".
const NO_LIMIT: f64 = 1_000_000_000_000.0;

pub struct DeepL {
    http: reqwest::Client,
}

impl Default for DeepL {
    fn default() -> Self {
        DeepL {
            http: http_client(),
        }
    }
}

/// Free keys end with ":fx" and belong to a separate server.
fn usage_url(key: &str) -> &'static str {
    if key.ends_with(":fx") {
        "https://api-free.deepl.com/v2/usage"
    } else {
        "https://api.deepl.com/v2/usage"
    }
}

#[async_trait]
impl Provider for DeepL {
    fn id(&self) -> &str {
        "deepl"
    }

    fn display_name(&self) -> &str {
        "DeepL"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let url = usage_url(&key);
        let host = if key.ends_with(":fx") {
            "api-free.deepl.com"
        } else {
            "api.deepl.com"
        };
        let response = self
            .http
            .get(url)
            .header("Authorization", format!("DeepL-Auth-Key {key}"))
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(host))?;

        // DeepL reports an invalid key with 403 (not 401); 529 = overloaded.
        match response.status() {
            StatusCode::FORBIDDEN => anyhow::bail!(tr!(
                "API-Key ungültig oder ohne Recht usage:read (403)",
                "API key invalid or missing usage:read permission (403)"
            )),
            s if s.as_u16() == 529 => anyhow::bail!(tr!(
                "zu viele Anfragen (529), später erneut",
                "Too many requests (529), try again later"
            )),
            s => check_status(s, host)?,
        }

        let body: UsageResponse = read_json_limited(response).await?;
        Ok(body.into_usage(key.ends_with(":fx")))
    }
}

// ---------------------------------------------------------------------------
// Response format (per docs)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    character_count: Option<f64>,
    character_limit: Option<f64>,
    /// Pro only: end of the current billing period.
    end_time: Option<String>,
    /// Pro only: usage and separate limit for *this* key (cost control).
    api_key_character_count: Option<f64>,
    api_key_character_limit: Option<f64>,
}

impl UsageResponse {
    fn into_usage(self, free: bool) -> ProviderUsage {
        let used = self.character_count.filter(|v| v.is_finite() && *v >= 0.0);
        let limit = self.character_limit.filter(|v| v.is_finite() && *v > 0.0);
        let unlimited = limit.is_some_and(|l| l >= NO_LIMIT);

        // Only compute a fraction when both usage *and* a real limit are known.
        let remaining_fraction = match (used, limit) {
            (Some(u), Some(l)) if !unlimited => remaining_from_used_ratio(u / l),
            _ => None,
        };
        let detail = match (used, limit) {
            (Some(u), _) if unlimited => tr!(
                "{} Zeichen verbraucht · kein Limit",
                "{} characters used · no limit",
                format_number(u)
            ),
            (Some(u), Some(l)) => tr!(
                "{} von {} Zeichen übrig",
                "{} of {} characters left",
                format_number((l - u).max(0.0)),
                format_number(l)
            ),
            _ => trs!("Verbrauch unbekannt", "Usage unknown").to_string(),
        };

        let resets_at = self.end_time.as_deref().and_then(parse_time);
        let mut windows = vec![UsageWindow {
            group: None,
            label: trs!("Zeichen", "Characters").to_string(),
            remaining_fraction,
            // Free does not report a date; don't guess (the period starts on the signup date).
            resets_at,
            detail: Some(detail),
            amount: None,
            collapsed: false,
        }];

        // An unlimited account can still have a key with its own limit that is
        // already exhausted: show a second window just for this key.
        let key_used = self
            .api_key_character_count
            .filter(|v| v.is_finite() && *v >= 0.0);
        let key_limit = self
            .api_key_character_limit
            .filter(|v| v.is_finite() && *v > 0.0 && *v < NO_LIMIT);
        if let (Some(u), Some(l)) = (key_used, key_limit) {
            windows.push(UsageWindow {
                group: None,
                label: trs!("Zeichen (dieser Key)", "Characters (this key)").to_string(),
                remaining_fraction: remaining_from_used_ratio(u / l),
                resets_at,
                detail: Some(tr!(
                    "{} von {} übrig",
                    "{} of {} left",
                    format_number((l - u).max(0.0)),
                    format_number(l)
                )),
                amount: None,
                collapsed: false,
            });
        }

        ProviderUsage {
            extra: None,
            plan: Some(if free { "Free" } else { "Pro" }.to_string()),
            source: Some("DeepL API".to_string()),
            windows,
        }
    }
}

/// DeepL keys are UUIDs, with Free keys ending in ":fx". No fixed prefix.
fn validate_key(key: &str) -> Result<&str> {
    let key = key.trim();
    // The shared check rejects ":fx" as a DeepL key pasted into another
    // provider's field, so check the part before the suffix here.
    let base = key.strip_suffix(":fx").unwrap_or(key);
    // The shared check trims; the part before ":fx" must not have spaces at all.
    if validate_api_key(base, &[])?.len() != base.len() {
        anyhow::bail!(tr!(
            "Der Key enthält ungültige Zeichen (nur den Wert ohne Leerzeichen einfügen)",
            "The key contains invalid characters (paste only the value without spaces)"
        ));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str, free: bool) -> ProviderUsage {
        serde_json::from_str::<UsageResponse>(json)
            .unwrap()
            .into_usage(free)
    }

    #[test]
    fn free_example_from_docs() {
        // Example from the official docs.
        let usage = parse(
            r#"{"character_count": 180118, "character_limit": 1250000}"#,
            true,
        );
        let w = &usage.windows[0];
        assert_eq!(usage.plan.as_deref(), Some("Free"));
        assert!((w.remaining_fraction.unwrap() - (1.0 - 180118.0 / 1250000.0)).abs() < 1e-4);
        assert_eq!(
            w.detail.as_deref(),
            Some("1.069.882 von 1.250.000 Zeichen übrig")
        );
        assert!(w.resets_at.is_none());
    }

    #[test]
    fn pro_without_limit_has_end_time() {
        // Shortened Pro example from the official OpenAPI file.
        let usage = parse(
            r#"{"character_count": 5947223, "character_limit": 1000000000000,
                "api_key_character_count": 636, "api_key_character_limit": 1000000000000,
                "start_time": "2025-05-13T09:18:42Z", "end_time": "2025-06-13T09:18:42Z"}"#,
            false,
        );
        let w = &usage.windows[0];
        assert_eq!(w.remaining_fraction, None);
        assert_eq!(
            w.detail.as_deref(),
            Some("5.947.223 Zeichen verbraucht · kein Limit")
        );
        assert_eq!(
            w.resets_at.unwrap().to_rfc3339(),
            "2025-06-13T09:18:42+00:00"
        );
    }

    #[test]
    fn key_limit_gets_own_window() {
        let usage = parse(
            r#"{"character_count": 100, "character_limit": 1000000000000,
                "api_key_character_count": 900, "api_key_character_limit": 1000}"#,
            false,
        );
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[1].label, "Zeichen (dieser Key)");
        assert!((usage.windows[1].remaining_fraction.unwrap() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn endpoint_and_key() {
        assert_eq!(
            usage_url("0000-1111:fx"),
            "https://api-free.deepl.com/v2/usage"
        );
        assert_eq!(usage_url("0000-1111"), "https://api.deepl.com/v2/usage");
        // Fabricated values.
        assert!(validate_key("01234567-89ab-cdef-0123-456789abcdef:fx").is_ok());
        assert!(validate_key("hf_abcdefgh12345678").is_err());
    }
}
