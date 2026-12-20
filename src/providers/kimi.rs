//! Kimi Code: Kontingente für 5-Stunden-, Wochen- und Monatsfenster (gesamt und
//! Kimi Code).
//!
//! UNGETESTET mit echtem Konto – gebaut nach der herstellereigenen Kimi-Code-CLI
//! (Stand Dez. 2026, keine offizielle REST-Doku):
//! https://github.com/MoonshotAI/kimi-code (`packages/account/src/managed-usage.ts`)
//!
//! Endpunkte (rein lesend, Auswahl über `[providers.kimi] region` in `config.toml`):
//! - Standard (alles außer `"global"`, Hersteller-Standard):
//!   `GET https://api.kimi.com/coding/v1/usages`
//! - `region = "global"`:
//!   `GET https://api.kimi.ai/coding/v1/usages`
//!
//! Authentifizierung & Header:
//! - `Authorization: Bearer <key>`, `Accept: application/json`.
//! - Wichtig: Es muss ein Kimi-Code-API-Key aus der Kimi-Code-Konsole sein,
//!   KEIN Pay-as-you-go-Key von `platform.moonshot.ai`.
//!
//! Antwort & Felder:
//! - `usages` enthält bis zu vier optionale Fenster in fester Reihenfolge:
//!   - `limit_5h` → 5 Stunden
//!   - `limit_7d` → Woche
//!   - `limit_month_total` → Monat (gesamt)
//!   - `limit_month_code` → Monat (Kimi Code)
//! - Pro Fenster: `used_ratio` = verbrauchter Anteil (`0.0`–`1.0`, als Zahl oder
//!   Zahlen-String; Rest = `1.0 - used_ratio`, auf `0.0..=1.0` begrenzt) und
//!   `reset_time` (RFC-3339-Zeitstempel, ggf. mit Nanosekunden; unlesbare Werte
//!   werden ignoriert).
//! - Ein optionales `boosterWallet`-Objekt (sowie `goods_version`) wird bewusst
//!   ignoriert.
//! - Fehler: 401 = Key ungültig/abgelaufen, 404 = Nutzung für diesen Plan nicht
//!   abrufbar, 403/429/sonstige über `check_status`, fehlende/leere `usages` =
//!   Fehler („keine Nutzungsdaten (Kimi-Code-Abo aktiv?)“).

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::Value;

use super::common;
use super::common::{check_status, load_key, parse_time, unreachable, validate_api_key_allowing};
use super::{Provider, http_client, read_json_limited};
use crate::config::Config;
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

/// Der im Anmelde-Menü eingetragene Kimi-Code-API-Key (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "kimi-code-api-key",
    validate: validate_key,
};

/// Server-Region aus `[providers.kimi] region`.
/// `Copy` erlaubt das einfache Weitergeben als Wert ohne `.clone()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    /// Hersteller-Standard (`api.kimi.com`).
    Default,
    /// Internationale Domain (`region = "global"`, `api.kimi.ai`).
    Global,
}

impl Region {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("global") => Self::Global,
            _ => Self::Default,
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::Default => "https://api.kimi.com/coding/v1/usages",
            Self::Global => "https://api.kimi.ai/coding/v1/usages",
        }
    }

    fn host(self) -> &'static str {
        match self {
            Self::Default => "api.kimi.com",
            Self::Global => "api.kimi.ai",
        }
    }
}

pub struct Kimi {
    http: reqwest::Client,
    region: Region,
}

impl Kimi {
    /// Liest `[providers.kimi] region` aus der Konfiguration (`"global"` →
    /// `api.kimi.ai`, alles andere → Hersteller-Standard `api.kimi.com`).
    pub fn from_config(config: &Config) -> Kimi {
        let region = config
            .providers
            .get("kimi")
            .and_then(|p| p.region.as_deref());
        Kimi {
            http: http_client(),
            region: Region::parse(region),
        }
    }
}

#[async_trait]
impl Provider for Kimi {
    fn id(&self) -> &str {
        "kimi"
    }

    fn display_name(&self) -> &str {
        "Kimi Code"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let host = self.region.host();
        let response = self
            .http
            .get(self.region.url())
            .bearer_auth(&key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(host))?;

        check_response_status(response.status(), host)?;

        let body: UsageResponse = read_json_limited(response).await?;
        body.into_usage()
    }
}

/// Eigene Meldung für 404; 401 und alle übrigen Fehler übernimmt `check_status`.
fn check_response_status(status: StatusCode, host: &str) -> Result<()> {
    match status {
        StatusCode::NOT_FOUND => bail!(tr!(
            "Nutzung für diesen Plan nicht abrufbar (404)",
            "usage not available for this plan (404)"
        )),
        s => check_status(s, host),
    }
}

// ---------------------------------------------------------------------------
// Antwortformat (laut Kimi-Code-CLI: packages/account/src/managed-usage.ts)
// ---------------------------------------------------------------------------

/// Ein optionales `boosterWallet`-Objekt (sowie `goods_version`) existiert in
/// der Antwort, wird hier aber bewusst ignoriert – serde überspringt nicht
/// aufgeführte Felder automatisch.
#[derive(Deserialize)]
struct UsageResponse {
    #[serde(default)]
    usages: Option<Usages>,
}

#[derive(Deserialize)]
struct Usages {
    #[serde(default)]
    limit_5h: Option<LimitWindow>,
    #[serde(default)]
    limit_7d: Option<LimitWindow>,
    #[serde(default)]
    limit_month_total: Option<LimitWindow>,
    #[serde(default)]
    limit_month_code: Option<LimitWindow>,
}

#[derive(Deserialize)]
struct LimitWindow {
    /// `serde_json::Value`, weil `used_ratio` als Zahl (`0.3`) oder als
    /// Zahlen-String (`"0.3"`) ankommen kann.
    #[serde(default)]
    used_ratio: Option<Value>,
    #[serde(default)]
    reset_time: Option<String>,
}

impl LimitWindow {
    fn into_window(self, label: &str) -> UsageWindow {
        UsageWindow {
            group: None,
            label: label.to_string(),
            remaining_fraction: remaining_from_used_ratio(self.used_ratio.as_ref()),
            resets_at: self.reset_time.as_deref().and_then(parse_time),
            detail: None,
            collapsed: false,
        }
    }
}

impl UsageResponse {
    fn into_usage(self) -> Result<ProviderUsage> {
        let Some(usages) = self.usages else {
            bail!(tr!(
                "keine Nutzungsdaten (Kimi-Code-Abo aktiv?)",
                "no usage data (Kimi Code plan active?)"
            ));
        };

        // Feste Anzeigereihenfolge; `flatten()` wirft fehlende (`None`) Fenster heraus.
        let windows: Vec<UsageWindow> = [
            usages
                .limit_5h
                .map(|w| w.into_window(trs!("5 Stunden", "5 hours"))),
            usages
                .limit_7d
                .map(|w| w.into_window(trs!("Woche", "Week"))),
            usages
                .limit_month_total
                .map(|w| w.into_window(trs!("Monat (gesamt)", "Month (total)"))),
            usages
                .limit_month_code
                .map(|w| w.into_window(trs!("Monat (Kimi Code)", "Month (Kimi Code)"))),
        ]
        .into_iter()
        .flatten()
        .collect();

        if windows.is_empty() {
            bail!(tr!(
                "keine Nutzungsdaten (Kimi-Code-Abo aktiv?)",
                "no usage data (Kimi Code plan active?)"
            ));
        }

        Ok(ProviderUsage {
            plan: None,
            source: Some("Kimi Code API".to_string()),
            windows,
        })
    }
}

/// Rechnet einen verbrauchten Anteil (`0.0`–`1.0`, als Zahl oder Zahlen-String)
/// in den Restanteil um (`1.0 - used`, auf `0.0..=1.0` begrenzt).
/// Fehlende oder unlesbare Werte ergeben `None` ("unbekannt"), niemals `0.0`.
fn remaining_from_used_ratio(value: Option<&Value>) -> Option<f64> {
    let used = match value? {
        Value::Number(n) => n.as_f64()?,
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    common::remaining_from_used_ratio(used)
}

/// Kimi-Code-Keys haben kein festes Präfix; die gemeinsame Basisprüfung entfernt
/// Rand-Leerzeichen und lehnt fremde Formate sowie ungültige Zeichen ab.
fn validate_key(key: &str) -> Result<&str> {
    validate_api_key_allowing(key, &["sk-"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<ProviderUsage> {
        serde_json::from_str::<UsageResponse>(json)
            .unwrap()
            .into_usage()
    }

    #[test]
    fn vendor_example() {
        // Wörtliches Beispiel aus den Tests der Kimi-Code-CLI.
        let json = r#"{"goods_version":2,"usages":{"limit_5h":{"used_ratio":0.3,"reset_time":"2026-09-11T18:00:00Z"},"limit_7d":{"used_ratio":0.2,"reset_time":"2026-09-17T00:00:00Z"},"limit_month_total":{"used_ratio":0.4,"reset_time":"2026-10-01T00:00:00Z"},"limit_month_code":{"used_ratio":0.25,"reset_time":"2026-10-01T00:00:00Z"}}}"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.plan, None);
        assert_eq!(usage.source.as_deref(), Some("Kimi Code API"));
        assert_eq!(usage.windows.len(), 4);

        let five_h = &usage.windows[0];
        assert_eq!(five_h.label, "5 Stunden");
        assert!((five_h.remaining_fraction.unwrap() - 0.7).abs() < 1e-9);
        assert_eq!(
            five_h.resets_at.unwrap().to_rfc3339(),
            "2026-09-11T18:00:00+00:00"
        );
        assert_eq!(five_h.detail, None);

        let week = &usage.windows[1];
        assert_eq!(week.label, "Woche");
        assert!((week.remaining_fraction.unwrap() - 0.8).abs() < 1e-9);
        assert_eq!(
            week.resets_at.unwrap().to_rfc3339(),
            "2026-09-17T00:00:00+00:00"
        );

        let month_total = &usage.windows[2];
        assert_eq!(month_total.label, "Monat (gesamt)");
        assert!((month_total.remaining_fraction.unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(
            month_total.resets_at.unwrap().to_rfc3339(),
            "2026-10-01T00:00:00+00:00"
        );

        let month_code = &usage.windows[3];
        assert_eq!(month_code.label, "Monat (Kimi Code)");
        assert!((month_code.remaining_fraction.unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(
            month_code.resets_at.unwrap().to_rfc3339(),
            "2026-10-01T00:00:00+00:00"
        );
    }

    #[test]
    fn used_ratio_as_string_clamping_and_invalid_values() {
        let json = r#"{
            "usages": {
                "limit_5h": {"used_ratio": "0.3", "reset_time": "2026-09-11T18:00:00Z"},
                "limit_7d": {"used_ratio": "1.25"},
                "limit_month_total": {"used_ratio": -0.1},
                "limit_month_code": {"used_ratio": "keine-zahl"}
            }
        }"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.windows.len(), 4);
        assert!((usage.windows[0].remaining_fraction.unwrap() - 0.7).abs() < 1e-9);
        assert_eq!(usage.windows[1].remaining_fraction, Some(0.0));
        // Negativer Anteil ist unsinnig: unbekannt statt 100 %.
        assert_eq!(usage.windows[2].remaining_fraction, None);
        // Ungültiger Wert wird `None` ("unbekannt"), niemals `0.0`.
        assert_eq!(usage.windows[3].remaining_fraction, None);

        // Auch NaN, Infinity, null oder fehlendes Feld ergeben `None`.
        let unknown = parse(
            r#"{
                "usages": {
                    "limit_5h": {"used_ratio": "NaN"},
                    "limit_7d": {"used_ratio": null},
                    "limit_month_total": {}
                }
            }"#,
        )
        .unwrap();
        assert_eq!(unknown.windows[0].remaining_fraction, None);
        assert_eq!(unknown.windows[1].remaining_fraction, None);
        assert_eq!(unknown.windows[2].remaining_fraction, None);
    }

    #[test]
    fn missing_windows_and_booster_wallet_ignored() {
        // Nur zwei Fenster vorhanden, plus optionales `boosterWallet`-Objekt.
        let json = r#"{
            "goods_version": 2,
            "boosterWallet": {"balance": 500, "currency": "CNY"},
            "usages": {
                "limit_month_code": {"used_ratio": 0.1},
                "limit_5h": {"used_ratio": 0.5}
            }
        }"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label, "5 Stunden");
        assert!((usage.windows[0].remaining_fraction.unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(usage.windows[1].label, "Monat (Kimi Code)");
        assert!((usage.windows[1].remaining_fraction.unwrap() - 0.9).abs() < 1e-9);
    }

    #[test]
    fn bad_and_nanosecond_reset_time() {
        let json = r#"{
            "usages": {
                "limit_5h": {"used_ratio": 0.3, "reset_time": "nicht-lesbar"},
                "limit_7d": {"used_ratio": 0.2, "reset_time": "2026-09-17T00:00:00.123456789Z"}
            }
        }"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.windows.len(), 2);
        assert!((usage.windows[0].remaining_fraction.unwrap() - 0.7).abs() < 1e-9);
        assert!(usage.windows[0].resets_at.is_none());
        assert_eq!(
            usage.windows[1].resets_at.unwrap().to_rfc3339(),
            "2026-09-17T00:00:00.123456789+00:00"
        );
    }

    #[test]
    fn empty_or_missing_usages_return_error() {
        let expected = "keine Nutzungsdaten (Kimi-Code-Abo aktiv?)";

        assert_eq!(
            parse(r#"{"usages": {}}"#).unwrap_err().to_string(),
            expected
        );
        assert_eq!(
            parse(r#"{"usages": null}"#).unwrap_err().to_string(),
            expected
        );
        assert_eq!(parse(r#"{}"#).unwrap_err().to_string(), expected);

        // Fehler-Umschlag vom Server: Servertext darf nie in der Meldung erscheinen.
        let err = parse(r#"{"error": {"message": "GEHEIMER_SERVERTEXT"}}"#)
            .unwrap_err()
            .to_string();
        assert_eq!(err, expected);
        assert!(!err.contains("GEHEIMER_SERVERTEXT"));
    }

    #[test]
    fn region_from_config_and_status_mapping() {
        let default_provider = Kimi::from_config(&Config::default());
        assert_eq!(default_provider.region, Region::Default);
        assert_eq!(
            default_provider.region.url(),
            "https://api.kimi.com/coding/v1/usages"
        );
        assert_eq!(default_provider.region.host(), "api.kimi.com");

        let global_cfg: Config = toml::from_str(
            r#"
            [providers.kimi]
            region = " Global "
            "#,
        )
        .unwrap();
        let global_provider = Kimi::from_config(&global_cfg);
        assert_eq!(global_provider.region, Region::Global);
        assert_eq!(
            global_provider.region.url(),
            "https://api.kimi.ai/coding/v1/usages"
        );
        assert_eq!(global_provider.region.host(), "api.kimi.ai");

        let other_cfg: Config = toml::from_str(
            r#"
            [providers.kimi]
            region = "cn"
            "#,
        )
        .unwrap();
        assert_eq!(Kimi::from_config(&other_cfg).region, Region::Default);

        assert!(check_response_status(StatusCode::OK, "api.kimi.com").is_ok());
        assert_eq!(
            check_response_status(StatusCode::UNAUTHORIZED, "api.kimi.com")
                .unwrap_err()
                .to_string(),
            "API-Key ungültig oder abgelaufen (401)"
        );
        assert_eq!(
            check_response_status(StatusCode::NOT_FOUND, "api.kimi.com")
                .unwrap_err()
                .to_string(),
            "Nutzung für diesen Plan nicht abrufbar (404)"
        );
        assert!(
            check_response_status(StatusCode::INTERNAL_SERVER_ERROR, "api.kimi.ai")
                .unwrap_err()
                .to_string()
                .contains("api.kimi.ai")
        );
    }

    #[test]
    fn key_validation() {
        // Erfundene Werte, keine echten Keys.
        assert_eq!(
            validate_key(" kimi_0123456789abcdef ").unwrap(),
            "kimi_0123456789abcdef"
        );
        assert_eq!(
            validate_key("kc-0123456789abcdef").unwrap(),
            "kc-0123456789abcdef"
        );

        // Fremde Präfixe, zu kurz oder unerlaubte Header-Zeichen -> abgelehnt.
        assert!(validate_key("hf_abcdefgh123456").is_err());
        // "sk-…" ist erlaubt: Das Key-Format von Kimi Code ist nicht dokumentiert.
        assert!(validate_key("sk-abcdefgh123456").is_ok());
        assert!(validate_key("ghp_abcdefgh1234").is_err());
        assert!(validate_key("kurz").is_err());
        assert!(validate_key("kimi 0123456789").is_err());
        assert!(validate_key("kimi;0123456789").is_err());
    }
}
