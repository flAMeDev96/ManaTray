//! Hugging Face: ZeroGPU-Tageskontingent.
//!
//! Offizielle, dokumentierte Hub-API (seit 2026, steht in
//! https://huggingface.co/.well-known/openapi.json):
//! `GET https://huggingface.co/api/spaces/zero-gpu/quota`, rein lesend.
//!
//! Antwort: `base` = Gesamtkontingent in GPU-Sekunden (Free 300, PRO 2400 –
//! kommt vom Server, ein bezahltes Konto zeigt also automatisch mehr),
//! `current` = verbleibende Sekunden, `resetsAt` = Reset 24 h nach der ersten
//! Nutzung (`null`, solange nichts verbraucht ist), optional `overquotaUsed`
//! (bezahlte Sekunden über das Kontingent hinaus) und `runs` (Ausführungslimit).
//!
//! Token: Fine-grained Token mit dem Recht
//! "Billing > Read billing usage and payment method status", im Panel eingetragen.

use anyhow::{Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::StatusCode;
use serde::Deserialize;

use super::{NotConfigured, Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::{Secret, has_plausible_length, is_header_safe};

const QUOTA_URL: &str = "https://huggingface.co/api/spaces/zero-gpu/quota";

/// Der im Panel eingetragene Token (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "huggingface-token",
    validate: validate_token,
};

pub struct HuggingFace {
    http: reqwest::Client,
}

impl Default for HuggingFace {
    fn default() -> Self {
        HuggingFace {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for HuggingFace {
    fn id(&self) -> &str {
        "huggingface"
    }

    fn display_name(&self) -> &str {
        "Hugging Face"
    }

    fn configured_locally(&self) -> Option<bool> {
        // `.ok()` macht aus Result ein Option (Fehler -> None = "weiß nicht"),
        // `.map(...)` prüft dann, ob ein Token da ist.
        SECRET.load().ok().map(|token| token.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        // Credential Manager blockiert kurz: eigener Thread (siehe codex.rs).
        let Some(token) = tokio::task::spawn_blocking(|| SECRET.load()).await?? else {
            return Err(NotConfigured(trs!(
                "nicht angemeldet (kein Token eingetragen)",
                "Not signed in (no token entered)"
            ))
            .into());
        };

        let response = self
            .http
            .get(QUOTA_URL)
            .bearer_auth(&token)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| {
                anyhow::anyhow!(tr!(
                    "huggingface.co nicht erreichbar",
                    "Could not reach huggingface.co"
                ))
            })?;

        match response.status() {
            s if s.is_success() => {}
            StatusCode::UNAUTHORIZED => bail!(tr!(
                "Token ungültig oder abgelaufen (401)",
                "Invalid or expired token (401)"
            )),
            StatusCode::FORBIDDEN => {
                bail!(tr!(
                    "Token ohne Recht „Billing > Read billing usage and payment method status“ (403)",
                    "Token lacks permission “Billing > Read billing usage and payment method status” (403)"
                ))
            }
            StatusCode::TOO_MANY_REQUESTS => bail!(tr!(
                "zu viele Anfragen (429), später erneut",
                "Too many requests (429), try again later"
            )),
            s => bail!(tr!(
                "ZeroGPU-Abfrage fehlgeschlagen ({s})",
                "ZeroGPU request failed ({s})"
            )),
        }
        let body: QuotaResponse = read_json_limited(response).await?;
        Ok(body.into_usage())
    }
}

// ---------------------------------------------------------------------------
// Antwortformat (laut OpenAPI-Spezifikation des Hubs)
// ---------------------------------------------------------------------------

/// `rename_all = "camelCase"`: JSON `resetsAt` -> Rust `resets_at`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuotaResponse {
    base: f64,
    current: f64,
    resets_at: Option<String>,
    overquota_used: Option<f64>,
    runs: Option<RunsInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunsInfo {
    limit: f64,
    remaining: f64,
    resets_at: Option<String>,
}

fn parse_time(text: Option<&str>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text?)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// Anteil `rest / gesamt`, abgesichert gegen Division durch 0.
/// `is_finite` schließt NaN/Unendlich aus (`clamp` würde NaN unverändert lassen).
fn fraction(remaining: f64, total: f64) -> Option<f64> {
    (remaining.is_finite() && total.is_finite() && total > 0.0)
        .then(|| (remaining / total).clamp(0.0, 1.0))
}

/// Für die Anzeige: keine negativen Werte (auch kein "-0").
fn non_negative(value: f64) -> f64 {
    if value > 0.0 { value } else { 0.0 }
}

/// "180 von 300 s übrig" – oder `None`, wenn es kein sinnvolles Gesamtkontingent gibt.
fn amount_text(remaining: f64, total: f64, unit: &str) -> Option<String> {
    (total > 0.0).then(|| {
        tr!(
            "{:.0} von {:.0}{unit} übrig",
            "{:.0} of {:.0}{unit} left",
            non_negative(remaining),
            total
        )
    })
}

impl QuotaResponse {
    /// Kann nicht fehlschlagen, deshalb direkt `ProviderUsage` statt `Result`.
    fn into_usage(self) -> ProviderUsage {
        let mut detail = amount_text(self.current, self.base, " s");
        if let Some(text) = detail.as_mut() {
            // Erst ab einer halben Sekunde, sonst stünde dort "0 s über Credits".
            if let Some(extra) = self.overquota_used.filter(|s| *s >= 0.5) {
                text.push_str(&tr!(
                    " · {extra:.0} s über Credits",
                    " · {extra:.0} s via credits"
                ));
            }
            if self.resets_at.is_none() && self.current >= self.base {
                text.push_str(trs!(" · noch nicht genutzt", " · not used yet"));
            }
        }

        let mut windows = vec![UsageWindow {
            group: None,
            label: "ZeroGPU (24 h)".to_string(),
            remaining_fraction: fraction(self.current, self.base),
            resets_at: parse_time(self.resets_at.as_deref()),
            detail,
            collapsed: false,
        }];

        if let Some(runs) = self.runs {
            windows.push(UsageWindow {
                group: None,
                label: trs!("Ausführungen", "Runs").to_string(),
                remaining_fraction: fraction(runs.remaining, runs.limit),
                resets_at: parse_time(runs.resets_at.as_deref()),
                detail: amount_text(runs.remaining, runs.limit, ""),
                collapsed: false,
            });
        }

        // Planname nur als Hinweis aus den dokumentierten Kontingenten (Stand Dez. 2026);
        // die Zahlen selbst kommen immer vom Server. Unbekannte Werte: kein Planname.
        let plan = match self.base.round() as i64 {
            300 => Some("Free"),
            2400 => Some("PRO/Team"),
            3600 => Some("Enterprise"),
            _ => None,
        };
        ProviderUsage {
            plan: plan.map(str::to_string),
            source: Some(trs!("Hub-API", "Hub API").to_string()),
            windows,
        }
    }
}

/// Hugging-Face-Token beginnen mit "hf_".
fn validate_token(token: &str) -> Result<&str> {
    let token = token.trim();
    if !token.starts_with("hf_") {
        bail!(tr!(
            "Das sieht nicht nach einem Hugging-Face-Token aus (beginnt mit hf_)",
            "This doesn't look like a Hugging Face token (starts with hf_)"
        ));
    }
    if !has_plausible_length(token, "hf_") {
        bail!(tr!(
            "Der Token ist zu kurz oder zu lang",
            "Token is too short or too long"
        ));
    }
    if !is_header_safe(token) {
        bail!(tr!(
            "Der Token enthält ungültige Zeichen (nur den Wert ohne Leerzeichen einfügen)",
            "Token contains invalid characters (paste only the value without spaces)"
        ));
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_used_quota() {
        let json = r#"{"base": 300, "current": 180, "resetsAt": "2026-12-20T14:00:00Z", "overquotaUsed": 0}"#;
        let usage = serde_json::from_str::<QuotaResponse>(json)
            .unwrap()
            .into_usage();
        assert_eq!(usage.windows.len(), 1);
        let w = &usage.windows[0];
        assert!((w.remaining_fraction.unwrap() - 0.6).abs() < 1e-9);
        assert!(w.resets_at.is_some());
        assert_eq!(w.detail.as_deref(), Some("180 von 300 s übrig"));
        assert_eq!(usage.plan.as_deref(), Some("Free"));
    }

    #[test]
    fn unused_quota_and_runs() {
        let json = r#"{"base": 2400, "current": 2400, "resetsAt": null,
            "runs": {"used": 1, "limit": 20, "remaining": 19, "resetsAt": null}}"#;
        let usage = serde_json::from_str::<QuotaResponse>(json)
            .unwrap()
            .into_usage();
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].remaining_fraction, Some(1.0));
        assert!(usage.windows[0].resets_at.is_none());
        assert!(
            usage.windows[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("noch nicht genutzt")
        );
        assert_eq!(usage.windows[1].detail.as_deref(), Some("19 von 20 übrig"));
        assert_eq!(usage.plan.as_deref(), Some("PRO/Team"));
    }

    #[test]
    fn overquota_shown() {
        let json = r#"{"base": 2400, "current": 0, "resetsAt": "2026-12-20T14:00:00Z", "overquotaUsed": 120}"#;
        let usage = serde_json::from_str::<QuotaResponse>(json)
            .unwrap()
            .into_usage();
        assert!(
            usage.windows[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("120 s über Credits")
        );
    }

    #[test]
    fn token_format() {
        // Erfundene Werte, keine echten Token.
        assert_eq!(
            validate_token(" hf_test12345678 ").unwrap(),
            "hf_test12345678"
        );
        assert!(validate_token("hf_").is_err());
        assert!(validate_token("abc").is_err());
        assert!(validate_token("hf_a b").is_err());
    }

    #[test]
    fn odd_values_are_shown_sanely() {
        // Leicht negativ (Überzug) -> 0 statt "-5", kein "noch nicht genutzt".
        let json = r#"{"base": 300, "current": -5, "resetsAt": null}"#;
        let usage = serde_json::from_str::<QuotaResponse>(json)
            .unwrap()
            .into_usage();
        assert_eq!(usage.windows[0].remaining_fraction, Some(0.0));
        assert_eq!(
            usage.windows[0].detail.as_deref(),
            Some("0 von 300 s übrig")
        );

        // Kein Gesamtkontingent -> "unbekannt" und kein "0 von 0".
        let json = r#"{"base": 0, "current": 0, "resetsAt": null}"#;
        let usage = serde_json::from_str::<QuotaResponse>(json)
            .unwrap()
            .into_usage();
        assert_eq!(usage.windows[0].remaining_fraction, None);
        assert_eq!(usage.windows[0].detail, None);
    }
}
