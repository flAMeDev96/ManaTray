//! ElevenLabs: verbrauchte und übrige Credits im aktuellen Abrechnungszeitraum.
//!
//! UNGETESTET mit echtem Konto – gebaut nach der offiziellen Doku (Stand Dez. 2026):
//! https://elevenlabs.io/docs/api-reference/user/subscription/get
//!
//! - Endpunkt: `GET https://api.elevenlabs.io/v1/user/subscription`
//! - Authentifizierung: Header `xi-api-key: <key>`, `Accept: application/json`.
//!   Eingeschränkte Keys brauchen vermutlich das Recht `user_read` (für diesen
//!   Endpunkt nicht verifiziert).
//! - Ob die Abfrage dieses Endpunkts kostenlos ist, ist in der Doku nicht
//!   ausdrücklich festgehalten (sie liest nur den Kontostand und löst keine
//!   Generierung aus).
//! - Antwortfelder: `character_count` (verbraucht), `character_limit` (Kontingent
//!   für den Zeitraum), `next_character_count_reset_unix` (Unix-Sekunden,
//!   optional/null), `tier` (Tarifname) und `status` (`trialing`, `active`,
//!   `incomplete`, `past_due`, `free`, `free_disabled`).
//! - Fehler: 401 = Key ungültig/abgelaufen, 402 = Zahlung erforderlich,
//!   403 = Key ohne Recht `user_read`, 429/sonstige über `check_status`.

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;

use super::common::{
    check_status, format_number, from_secs, load_key, plan_name, unreachable,
    validate_api_key_allowing,
};
use super::{Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const HOST: &str = "api.elevenlabs.io";
const SUBSCRIPTION_URL: &str = "https://api.elevenlabs.io/v1/user/subscription";

/// Der im Anmelde-Menü eingetragene API-Key (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "elevenlabs-api-key",
    validate: validate_key,
};

pub struct ElevenLabs {
    http: reqwest::Client,
}

impl Default for ElevenLabs {
    fn default() -> Self {
        ElevenLabs {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for ElevenLabs {
    fn id(&self) -> &str {
        "elevenlabs"
    }

    fn display_name(&self) -> &str {
        "ElevenLabs"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let response = self
            .http
            .get(SUBSCRIPTION_URL)
            .header("xi-api-key", &key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(HOST))?;

        check_response_status(response.status())?;

        let body: SubscriptionResponse = read_json_limited(response).await?;
        Ok(body.into_usage())
    }
}

/// Eigene Meldungen für 402 und 403; 401, 429 und sonstige Codes übernimmt `check_status`.
fn check_response_status(status: StatusCode) -> Result<()> {
    match status {
        StatusCode::FORBIDDEN => bail!(tr!(
            "Key ohne Recht user_read (403)",
            "Key lacks user_read permission (403)"
        )),
        StatusCode::PAYMENT_REQUIRED => {
            bail!(tr!("Zahlung erforderlich (402)", "payment required (402)"))
        }
        s => check_status(s, HOST),
    }
}

// ---------------------------------------------------------------------------
// Antwortformat (laut offizieller Doku)
// ---------------------------------------------------------------------------

/// Weitere Felder der Antwort (z. B. `billing_period`, `can_extend_character_limit`)
/// überspringt serde automatisch. `#[serde(default)]` macht fehlende Felder zu `None`,
/// sodass die Auswertung auch bei Teilantworten nicht scheitert.
#[derive(Deserialize)]
struct SubscriptionResponse {
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    character_count: Option<f64>,
    #[serde(default)]
    character_limit: Option<f64>,
    #[serde(default)]
    status: Option<String>,
    /// Zeitpunkt des nächsten Resets in Unix-Sekunden (kann `null` sein).
    #[serde(default)]
    next_character_count_reset_unix: Option<i64>,
}

impl SubscriptionResponse {
    fn into_usage(self) -> ProviderUsage {
        // Nur endliche, plausible Zahlen zählen; fehlende oder <= 0 Grenzen bleiben `None`.
        let used = self.character_count.filter(|v| v.is_finite() && *v >= 0.0);
        let limit = self.character_limit.filter(|v| v.is_finite() && *v > 0.0);

        // Ein Anteil nur mit bekanntem Verbrauch *und* positivem Limit; Überziehung -> 0.0.
        let remaining_fraction = match (used, limit) {
            (Some(u), Some(l)) => Some((1.0 - u / l).clamp(0.0, 1.0)),
            _ => None,
        };

        let mut detail = match (used, limit) {
            (Some(u), Some(l)) => tr!(
                "{} von {} übrig",
                "{} of {} left",
                format_number((l - u).max(0.0)),
                format_number(l)
            ),
            _ => trs!("Verbrauch unbekannt", "Usage unknown").to_string(),
        };

        // `is_some_and` prüft den Inhalt eines `Option` ohne eigenes `match`.
        let inactive = self.status.as_deref().map(str::trim).is_some_and(|s| {
            s.eq_ignore_ascii_case("past_due") || s.eq_ignore_ascii_case("free_disabled")
        });
        if inactive {
            detail.push_str(trs!(" (inaktiv)", " (inactive)"));
        }

        // `plan_name` übernimmt nur harmlose, kurze Namen (kein beliebiger Servertext).
        let plan = self.tier.as_deref().and_then(plan_name);

        ProviderUsage {
            plan,
            source: Some("ElevenLabs API".to_string()),
            windows: vec![UsageWindow {
                group: None,
                label: "Credits".to_string(),
                remaining_fraction,
                resets_at: self.next_character_count_reset_unix.and_then(from_secs),
                detail: Some(detail),
                collapsed: false,
            }],
        }
    }
}

/// Neuere ElevenLabs-Keys beginnen mit `sk_`, ältere haben kein festes Präfix.
/// Die gemeinsame Prüfung akzeptiert beide (`sk_` unterscheidet sich von `sk-`),
/// entfernt Rand-Leerzeichen und lehnt fremde Formate wie `hf_` ab.
fn validate_key(key: &str) -> Result<&str> {
    // "sk_" steht in der Liste fremder Präfixe (für die anderen Anbieter); hier ist es erlaubt.
    validate_api_key_allowing(key, &["sk_"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> ProviderUsage {
        serde_json::from_str::<SubscriptionResponse>(json)
            .unwrap()
            .into_usage()
    }

    #[test]
    fn example_from_docs() {
        // Beispiel aus der offiziellen Doku.
        let usage = parse(
            r#"{"tier":"starter","character_count":1000,"character_limit":10000,"max_character_limit_extension":10000,"max_credit_limit_extension":10000,"can_extend_character_limit":true,"allowed_to_extend_character_limit":true,"status":"active","next_character_count_reset_unix":1738356858,"billing_period":"monthly_period","character_refresh_period":"monthly_period"}"#,
        );
        assert_eq!(usage.plan.as_deref(), Some("Starter"));
        assert_eq!(usage.source.as_deref(), Some("ElevenLabs API"));
        assert_eq!(usage.windows.len(), 1);

        let w = &usage.windows[0];
        assert_eq!(w.group, None);
        assert_eq!(w.label, "Credits");
        assert!((w.remaining_fraction.unwrap() - 0.9).abs() < 1e-9);
        assert_eq!(w.detail.as_deref(), Some("9.000 von 10.000 übrig"));
        assert_eq!(
            w.resets_at.unwrap().to_rfc3339(),
            "2025-01-31T20:54:18+00:00"
        );
        assert!(!w.collapsed);
    }

    #[test]
    fn null_or_missing_reset() {
        let usage = parse(
            r#"{"tier":"free","character_count":2500,"character_limit":10000,"status":"free","next_character_count_reset_unix":null}"#,
        );
        let w = &usage.windows[0];
        assert_eq!(usage.plan.as_deref(), Some("Free"));
        assert!((w.remaining_fraction.unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(w.detail.as_deref(), Some("7.500 von 10.000 übrig"));
        assert!(w.resets_at.is_none());

        let zero_reset = parse(
            r#"{"tier":"free","character_count":0,"character_limit":10000,"next_character_count_reset_unix":0}"#,
        );
        assert!(zero_reset.windows[0].resets_at.is_none());
    }

    #[test]
    fn zero_limit_missing_fields_and_invalid_values() {
        let zero =
            parse(r#"{"tier":"free","character_count":0,"character_limit":0,"status":"free"}"#);
        assert_eq!(zero.windows[0].remaining_fraction, None);
        assert_eq!(
            zero.windows[0].detail.as_deref(),
            Some("Verbrauch unbekannt")
        );

        let negative_limit = parse(r#"{"character_count":100,"character_limit":-50}"#);
        assert_eq!(negative_limit.windows[0].remaining_fraction, None);
        assert_eq!(
            negative_limit.windows[0].detail.as_deref(),
            Some("Verbrauch unbekannt")
        );

        let negative_count = parse(r#"{"character_count":-5,"character_limit":1000}"#);
        assert_eq!(negative_count.windows[0].remaining_fraction, None);
        assert_eq!(
            negative_count.windows[0].detail.as_deref(),
            Some("Verbrauch unbekannt")
        );

        // Überziehung wird auf 0 % und "0 von …" begrenzt.
        let over = parse(r#"{"character_count":12500,"character_limit":10000,"status":"active"}"#);
        assert_eq!(over.windows[0].remaining_fraction, Some(0.0));
        assert_eq!(
            over.windows[0].detail.as_deref(),
            Some("0 von 10.000 übrig")
        );

        // Leere Antwort und Fehler-Umschlag: kein Absturz, kein Servertext in Meldungen.
        let empty = parse(r#"{}"#);
        assert_eq!(empty.plan, None);
        assert_eq!(empty.windows[0].remaining_fraction, None);
        assert_eq!(
            empty.windows[0].detail.as_deref(),
            Some("Verbrauch unbekannt")
        );

        let envelope =
            parse(r#"{"detail":{"status":"invalid_api_key","message":"GEHEIMER_SERVERTEXT"}}"#);
        assert_eq!(envelope.plan, None);
        assert_eq!(envelope.windows[0].remaining_fraction, None);
        assert!(
            !envelope.windows[0]
                .detail
                .as_deref()
                .unwrap_or("")
                .contains("GEHEIMER_SERVERTEXT")
        );
    }

    #[test]
    fn past_due_and_free_disabled_mark_inactive() {
        let past_due = parse(
            r#"{"tier":"creator","character_count":1000,"character_limit":10000,"status":"past_due"}"#,
        );
        assert_eq!(past_due.plan.as_deref(), Some("Creator"));
        assert!((past_due.windows[0].remaining_fraction.unwrap() - 0.9).abs() < 1e-9);
        assert_eq!(
            past_due.windows[0].detail.as_deref(),
            Some("9.000 von 10.000 übrig (inaktiv)")
        );

        let disabled = parse(
            r#"{"tier":"free","character_count":0,"character_limit":0,"status":"free_disabled"}"#,
        );
        assert_eq!(disabled.windows[0].remaining_fraction, None);
        assert_eq!(
            disabled.windows[0].detail.as_deref(),
            Some("Verbrauch unbekannt (inaktiv)")
        );

        // Leerer Tarifname wird als `None` behandelt, aktive/andere Status bleiben ohne Zusatz.
        let trialing = parse(
            r#"{"tier":"","character_count":500,"character_limit":1000,"status":"trialing"}"#,
        );
        assert_eq!(trialing.plan, None);
        assert_eq!(
            trialing.windows[0].detail.as_deref(),
            Some("500 von 1.000 übrig")
        );
    }

    #[test]
    fn status_mapping() {
        assert!(check_response_status(StatusCode::OK).is_ok());
        assert_eq!(
            check_response_status(StatusCode::UNAUTHORIZED)
                .unwrap_err()
                .to_string(),
            "API-Key ungültig oder abgelaufen (401)"
        );
        assert_eq!(
            check_response_status(StatusCode::PAYMENT_REQUIRED)
                .unwrap_err()
                .to_string(),
            "Zahlung erforderlich (402)"
        );
        assert_eq!(
            check_response_status(StatusCode::FORBIDDEN)
                .unwrap_err()
                .to_string(),
            "Key ohne Recht user_read (403)"
        );
        assert_eq!(
            check_response_status(StatusCode::TOO_MANY_REQUESTS)
                .unwrap_err()
                .to_string(),
            "zu viele Anfragen (429), später erneut"
        );
        assert!(
            check_response_status(StatusCode::INTERNAL_SERVER_ERROR)
                .unwrap_err()
                .to_string()
                .contains("api.elevenlabs.io")
        );
    }

    #[test]
    fn key_validation() {
        // Erfundene Werte, keine echten Keys.
        assert_eq!(
            validate_key(" sk_0123456789abcdef0123456789abcdef ").unwrap(),
            "sk_0123456789abcdef0123456789abcdef"
        );
        assert_eq!(
            validate_key("0123456789abcdef0123456789abcdef").unwrap(),
            "0123456789abcdef0123456789abcdef"
        );

        // Fremde Präfixe, zu kurz oder ungültige Header-Zeichen -> abgelehnt.
        assert!(validate_key("hf_abcdefgh12345678").is_err());
        assert!(validate_key("sk-abcdefgh12345678").is_err());
        assert!(validate_key("kurz").is_err());
        assert!(validate_key("sk_abc def 123456").is_err());
    }
}
