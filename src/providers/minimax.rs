//! MiniMax M Plan: 5-Stunden-Fenster und Wochenkontingent.
//!
//! UNGETESTET mit echtem Konto – gebaut nach der offiziellen MiniMax-Doku (Stand Dez. 2026):
//! https://platform.minimax.io/docs/m-plan/usage-rules
//!
//! Endpunkt (rein lesend, nur international – ein China-Endpunkt ist nicht verifiziert
//! und daher nicht eingebaut):
//! - `GET https://api.minimax.io/backend/account/token_plan/remains_percent`
//!
//! Authentifizierung & Header:
//! - `Authorization: Bearer <key>` mit einem M-Plan-Key (`sk-cp-…`).
//!   Pay-as-you-go-Keys (`sk-api-…`) funktionieren an diesem Endpunkt nicht.
//! - `Accept: application/json`.
//!
//! Antwort & Felder:
//! - `model_remains`: Liste von Kontingent-Einträgen; verwendet wird der Eintrag mit
//!   `model_name == "general"`, sonst der erste.
//! - 5-Stunden-Fenster: `current_interval_used_percent`, `current_interval_status`,
//!   `end_time` (Unix-Zeit in Millisekunden).
//! - Wochenkontingent: `current_weekly_used_percent`, `current_weekly_status`,
//!   `weekly_end_time` (Unix-Zeit in Millisekunden).
//! - `*_used_percent` ist ein verbrauchter Anteil als String wie `"8%"` (Zahlen werden
//!   ebenfalls akzeptiert). `*_status`: `1` = aktiv, `2` = erschöpft (Rest 0 %),
//!   `3` = kein Limit (Fenster wird ausgelassen).
//! - Fehler: Auch bei HTTP 200 kann `base_resp.status_code != 0` einen Fehler melden:
//!   `1016` / `2049` = Key ungültig, `2057` = kein M-Plan-Key, `2062` = kein aktives
//!   M-Plan-Abo, `1003` = Key nicht berechtigt, sonstige = generische Fehlermeldung mit
//!   Code (`status_msg` vom Server wird nie angezeigt). Zusätzlich HTTP-Fehler
//!   (401/403/429 usw.).

use anyhow::{Result, bail};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

use super::common::{
    check_status, from_millis, load_key, remaining_from_used_percent, unreachable, validate_api_key,
};
use super::{Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const HOST: &str = "api.minimax.io";
const USAGE_URL: &str = "https://api.minimax.io/backend/account/token_plan/remains_percent";

/// Statuswerte für `current_interval_status` und `current_weekly_status`.
const STATUS_ACTIVE: i64 = 1;
const STATUS_EXHAUSTED: i64 = 2;
const STATUS_NO_LIMIT: i64 = 3;

/// Der im Anmelde-Menü eingetragene M-Plan-Key (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "minimax-api-key",
    validate: validate_key,
};

pub struct MiniMax {
    http: reqwest::Client,
}

impl Default for MiniMax {
    fn default() -> Self {
        MiniMax {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for MiniMax {
    fn id(&self) -> &str {
        "minimax"
    }

    fn display_name(&self) -> &str {
        "MiniMax"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let response = self
            .http
            .get(USAGE_URL)
            .bearer_auth(&key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(HOST))?;

        check_status(response.status(), HOST)?;

        let body: UsageResponse = read_json_limited(response).await?;
        body.into_usage()
    }
}

// ---------------------------------------------------------------------------
// Antwortformat (laut offizieller MiniMax-Doku)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    /// `Option<Vec<_>>` statt `Vec<_>`, damit auch `"model_remains": null` sauber landet.
    #[serde(default)]
    model_remains: Option<Vec<ModelRemains>>,
    #[serde(default)]
    base_resp: Option<BaseResp>,
}

/// `status_msg` lesen wir bewusst nicht ein: Servertexte zeigen wir nie an.
#[derive(Deserialize)]
struct BaseResp {
    #[serde(default)]
    status_code: Option<i64>,
}

#[derive(Deserialize)]
struct ModelRemains {
    #[serde(default)]
    model_name: Option<String>,
    /// `serde_json::Value`, weil die API `"8%"` als String liefert, wir aber auch
    /// reine Zahlen wie `8` tolerant akzeptieren.
    #[serde(default)]
    current_interval_used_percent: Option<Value>,
    #[serde(default)]
    current_interval_status: Option<i64>,
    #[serde(default)]
    end_time: Option<i64>,
    #[serde(default)]
    current_weekly_used_percent: Option<Value>,
    #[serde(default)]
    current_weekly_status: Option<i64>,
    #[serde(default)]
    weekly_end_time: Option<i64>,
}

impl UsageResponse {
    fn into_usage(self) -> Result<ProviderUsage> {
        // MiniMax kann fachliche Fehler trotz HTTP 200 über `base_resp.status_code` melden.
        if let Some(code) = self
            .base_resp
            .as_ref()
            .and_then(|resp| resp.status_code)
            .filter(|&code| code != 0)
        {
            bail!("{}", api_error_message(code));
        }

        let entries = self.model_remains.unwrap_or_default();
        // Bevorzugt den Eintrag "general"; fehlt er, nehmen wir den ersten Eintrag.
        let entry = entries
            .iter()
            .find(|item| {
                item.model_name
                    .as_deref()
                    .is_some_and(|name| name.trim().eq_ignore_ascii_case("general"))
            })
            .or_else(|| entries.first());
        let Some(entry) = entry else {
            bail!(tr!(
                "MiniMax liefert keine Kontingentdaten",
                "MiniMax returned no quota data"
            ));
        };

        // `flatten()` wirft ausgelassene Fenster (`None`, z. B. Status 3 = kein Limit) heraus.
        let windows: Vec<UsageWindow> = [
            build_window(
                trs!("5 Stunden", "5 hours"),
                entry.current_interval_status,
                entry.current_interval_used_percent.as_ref(),
                entry.end_time,
            ),
            build_window(
                trs!("Woche", "Week"),
                entry.current_weekly_status,
                entry.current_weekly_used_percent.as_ref(),
                entry.weekly_end_time,
            ),
        ]
        .into_iter()
        .flatten()
        .collect();

        // Kein Fenster übrig: Nur wenn MiniMax ausdrücklich "kein Limit" (Status 3)
        // meldet, zeigen wir das; fehlen die Felder einfach, ist es ein Fehler.
        // `remaining_fraction: None` = unbekannt, färbt das Tray-Icon also nicht.
        let no_limit = [entry.current_interval_status, entry.current_weekly_status]
            .contains(&Some(STATUS_NO_LIMIT));
        if windows.is_empty() && !no_limit {
            bail!(tr!(
                "MiniMax liefert keine Kontingentdaten",
                "MiniMax returned no quota data"
            ));
        }
        let windows = if windows.is_empty() {
            vec![UsageWindow {
                group: None,
                label: trs!("Kontingent", "Quota").to_string(),
                remaining_fraction: None,
                resets_at: None,
                detail: Some(trs!("kein Limit", "no limit").to_string()),
                collapsed: false,
            }]
        } else {
            windows
        };

        Ok(ProviderUsage {
            plan: None,
            source: Some("MiniMax API".to_string()),
            windows,
        })
    }
}

/// Baut ein einzelnes Kontingent-Fenster. Gibt `None` zurück, wenn kein Limit aktiv ist
/// (Status 3) oder die Antwort gar keine Felder für dieses Fenster enthält.
fn build_window(
    label: &str,
    status: Option<i64>,
    used_percent: Option<&Value>,
    end_time: Option<i64>,
) -> Option<UsageWindow> {
    if status == Some(STATUS_NO_LIMIT) {
        return None;
    }
    let has_percent = used_percent.is_some_and(|v| !v.is_null());
    if status.is_none() && !has_percent && end_time.is_none() {
        return None;
    }

    let remaining_fraction = match status {
        Some(STATUS_EXHAUSTED) => Some(0.0),
        Some(STATUS_ACTIVE) | None => {
            parse_percent(used_percent).and_then(remaining_from_used_percent)
        }
        // Unbekannter Status-Code: lieber "unbekannt" als einen falschen Balken zeigen.
        Some(_) => None,
    };

    Some(UsageWindow {
        group: None,
        label: label.to_string(),
        remaining_fraction,
        resets_at: end_time.and_then(from_millis),
        detail: None,
        collapsed: false,
    })
}

/// Liest einen verbrauchten Prozentwert aus einem String wie `"8%"` oder einer
/// direkten Zahl wie `8` / `12.5`. Ungültige oder negative Werte ergeben `None`.
fn parse_percent(value: Option<&Value>) -> Option<f64> {
    let raw = match value? {
        Value::Number(n) => n.as_f64()?,
        Value::String(text) => {
            let trimmed = text.trim();
            let without_symbol = trimmed.strip_suffix('%').unwrap_or(trimmed).trim();
            without_symbol.parse::<f64>().ok()?
        }
        _ => return None,
    };
    (raw.is_finite() && raw >= 0.0).then_some(raw)
}

/// Eigene, feste Fehlertexte für `base_resp.status_code != 0`.
fn api_error_message(code: i64) -> String {
    match code {
        1016 | 2049 => tr!("API-Key ungültig", "Invalid API key"),
        2057 => tr!("kein M-Plan-Key (sk-cp-…)", "not an M Plan key (sk-cp-…)"),
        2062 => tr!("kein aktives M-Plan-Abo", "no active M Plan subscription"),
        1003 => tr!("Key nicht berechtigt", "key not allowed"),
        other => tr!(
            "MiniMax meldet Fehler {other}",
            "MiniMax reports error {other}"
        ),
    }
}

/// MiniMax M Plan erwartet einen Coding-/M-Plan-Key (`sk-cp-…`).
/// Pay-as-you-go-Keys (`sk-api-…`) bekommen einen gezielten Hinweis.
fn validate_key(key: &str) -> Result<&str> {
    let trimmed = key.trim();
    if trimmed.starts_with("sk-api-") {
        bail!(tr!(
            "Das ist ein Pay-as-you-go-Key – nötig ist der M-Plan-Key (sk-cp-…)",
            "This is a pay-as-you-go key – the M Plan key (sk-cp-…) is required"
        ));
    }
    validate_api_key(trimmed, &["sk-cp-"])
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
    fn docs_example() {
        // Wörtliches Beispiel aus der offiziellen MiniMax-Doku.
        let json = r#"{"model_remains":[{"model_name":"general","current_interval_used_percent":"8%","current_interval_total_percent":"100%","current_interval_status":1,"end_time":1796731215319,"remains_time":1553506,"current_weekly_used_percent":"19%","current_weekly_total_percent":"100%","current_weekly_status":1,"weekly_end_time":1797274352477,"weekly_remains_time":544690664}],"base_resp":{"status_code":0,"status_msg":"success"}}"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.plan, None);
        assert_eq!(usage.source.as_deref(), Some("MiniMax API"));
        assert_eq!(usage.windows.len(), 2);

        let five_h = &usage.windows[0];
        assert_eq!(five_h.label, "5 Stunden");
        assert!((five_h.remaining_fraction.unwrap() - 0.92).abs() < 1e-9);
        assert_eq!(
            five_h.resets_at.unwrap().to_rfc3339(),
            "2026-12-08T12:00:15.319+00:00"
        );
        assert_eq!(five_h.detail, None);

        let week = &usage.windows[1];
        assert_eq!(week.label, "Woche");
        assert!((week.remaining_fraction.unwrap() - 0.81).abs() < 1e-9);
        assert_eq!(
            week.resets_at.unwrap().to_rfc3339(),
            "2026-12-14T18:52:32.477+00:00"
        );
        assert_eq!(week.detail, None);
    }

    #[test]
    fn status_three_skips_window() {
        // Status 3 im Wochenfenster -> nur das 5-Stunden-Fenster erscheint.
        let weekly_unlimited = parse(
            r#"{
                "model_remains": [{
                    "model_name": "general",
                    "current_interval_used_percent": "25%",
                    "current_interval_status": 1,
                    "end_time": 1796731215319,
                    "current_weekly_used_percent": "0%",
                    "current_weekly_status": 3,
                    "weekly_end_time": 1797274352477
                }],
                "base_resp": {"status_code": 0}
            }"#,
        )
        .unwrap();
        assert_eq!(weekly_unlimited.windows.len(), 1);
        assert_eq!(weekly_unlimited.windows[0].label, "5 Stunden");
        assert!((weekly_unlimited.windows[0].remaining_fraction.unwrap() - 0.75).abs() < 1e-9);

        // Status 3 in beiden Fenstern -> beide werden ausgelassen.
        let both_unlimited = parse(
            r#"{
                "model_remains": [{
                    "model_name": "general",
                    "current_interval_status": 3,
                    "current_weekly_status": 3
                }],
                "base_resp": {"status_code": 0}
            }"#,
        )
        .unwrap();
        assert_eq!(both_unlimited.windows.len(), 1);
        assert_eq!(
            both_unlimited.windows[0].detail.as_deref(),
            Some("kein Limit")
        );
        assert_eq!(both_unlimited.windows[0].remaining_fraction, None);

        // Eintrag ganz ohne Felder: Fehler, nicht "kein Limit".
        assert!(parse(r#"{"model_remains":[{}],"base_resp":{"status_code":0}}"#).is_err());
    }

    #[test]
    fn status_two_is_exhausted() {
        // Status 2 = erschöpft -> immer 0.0, selbst wenn der Prozentwert fehlt oder < 100 % ist.
        let usage = parse(
            r#"{
                "model_remains": [{
                    "model_name": "general",
                    "current_interval_used_percent": "98%",
                    "current_interval_status": 2,
                    "end_time": 1796731215319,
                    "current_weekly_status": 2,
                    "weekly_end_time": 1797274352477
                }],
                "base_resp": {"status_code": 0}
            }"#,
        )
        .unwrap();
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label, "5 Stunden");
        assert_eq!(usage.windows[0].remaining_fraction, Some(0.0));
        assert!(usage.windows[0].resets_at.is_some());
        assert_eq!(usage.windows[1].label, "Woche");
        assert_eq!(usage.windows[1].remaining_fraction, Some(0.0));
        assert!(usage.windows[1].resets_at.is_some());
    }

    #[test]
    fn error_codes_in_base_resp() {
        let err_2057 = parse(
            r#"{"model_remains": [], "base_resp": {"status_code": 2057, "status_msg": "GEHEIMER_SERVERTEXT"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert_eq!(err_2057, "kein M-Plan-Key (sk-cp-…)");
        assert!(!err_2057.contains("GEHEIMER_SERVERTEXT"));

        let err_2062 = parse(r#"{"base_resp": {"status_code": 2062, "status_msg": "no sub"}}"#)
            .unwrap_err()
            .to_string();
        assert_eq!(err_2062, "kein aktives M-Plan-Abo");

        assert_eq!(
            parse(r#"{"base_resp": {"status_code": 1016}}"#)
                .unwrap_err()
                .to_string(),
            "API-Key ungültig"
        );
        assert_eq!(
            parse(r#"{"base_resp": {"status_code": 2049}}"#)
                .unwrap_err()
                .to_string(),
            "API-Key ungültig"
        );
        assert_eq!(
            parse(r#"{"base_resp": {"status_code": 1003}}"#)
                .unwrap_err()
                .to_string(),
            "Key nicht berechtigt"
        );

        let err_other = parse(
            r#"{"base_resp": {"status_code": 9999, "status_msg": "internal backend trace"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert_eq!(err_other, "MiniMax meldet Fehler 9999");
        assert!(!err_other.contains("internal backend trace"));
    }

    #[test]
    fn numeric_and_invalid_percents() {
        // Reine Zahlen (Ganz- und Kommazahl) werden genauso akzeptiert wie `"8%"`.
        let numeric = parse(
            r#"{
                "model_remains": [{
                    "model_name": "general",
                    "current_interval_used_percent": 25,
                    "current_interval_status": 1,
                    "current_weekly_used_percent": 12.5,
                    "current_weekly_status": 1
                }],
                "base_resp": {"status_code": 0}
            }"#,
        )
        .unwrap();
        assert!((numeric.windows[0].remaining_fraction.unwrap() - 0.75).abs() < 1e-9);
        assert!((numeric.windows[1].remaining_fraction.unwrap() - 0.875).abs() < 1e-9);

        // Ungültiger oder fehlender Wert -> `None` ("unbekannt"), niemals `0.0`.
        // Überziehung (> 100 %) -> auf `0.0` begrenzt.
        let edge = parse(
            r#"{
                "model_remains": [{
                    "model_name": "general",
                    "current_interval_used_percent": "keine-zahl%",
                    "current_interval_status": 1,
                    "current_weekly_used_percent": "120%",
                    "current_weekly_status": 1
                }],
                "base_resp": {"status_code": 0}
            }"#,
        )
        .unwrap();
        assert_eq!(edge.windows[0].remaining_fraction, None);
        assert_eq!(edge.windows[1].remaining_fraction, Some(0.0));
    }

    #[test]
    fn model_selection_and_missing_entries() {
        // "general" wird bevorzugt, auch wenn es nicht an erster Stelle steht.
        let picks_general = parse(
            r#"{
                "model_remains": [
                    {"model_name": "other-model", "current_interval_used_percent": "90%", "current_interval_status": 1},
                    {"model_name": "general", "current_interval_used_percent": "10%", "current_interval_status": 1}
                ],
                "base_resp": {"status_code": 0}
            }"#,
        )
        .unwrap();
        assert!((picks_general.windows[0].remaining_fraction.unwrap() - 0.9).abs() < 1e-9);

        // Fehlt "general", wird der erste Eintrag genutzt.
        let fallback_first = parse(
            r#"{
                "model_remains": [
                    {"model_name": "MiniMax-M2", "current_interval_used_percent": "40%", "current_interval_status": 1}
                ],
                "base_resp": {"status_code": 0}
            }"#,
        )
        .unwrap();
        assert!((fallback_first.windows[0].remaining_fraction.unwrap() - 0.6).abs() < 1e-9);

        // Fehlende oder leere Liste -> Fehler.
        assert!(parse(r#"{"base_resp": {"status_code": 0}}"#).is_err());
        assert!(parse(r#"{"model_remains": null, "base_resp": {"status_code": 0}}"#).is_err());
        assert!(parse(r#"{"model_remains": [], "base_resp": {"status_code": 0}}"#).is_err());
    }

    #[test]
    fn key_validation() {
        // Erfundene Werte, keine echten Keys.
        assert_eq!(
            validate_key(" sk-cp-abcdefgh1234 ").unwrap(),
            "sk-cp-abcdefgh1234"
        );
        assert_eq!(
            validate_key("sk-cp-0123456789abcdef").unwrap(),
            "sk-cp-0123456789abcdef"
        );

        // Pay-as-you-go-Key (sk-api-…) bekommt die eigene Fehlermeldung.
        let payg_err = validate_key(" sk-api-abcdefgh1234 ")
            .unwrap_err()
            .to_string();
        assert_eq!(
            payg_err,
            "Das ist ein Pay-as-you-go-Key – nötig ist der M-Plan-Key (sk-cp-…)"
        );

        // Fremde Präfixe, Leerzeichen oder zu kurz -> abgelehnt.
        assert!(validate_key("hf_abcdefgh123456").is_err());
        assert!(validate_key("sk-proj-abcdefgh1234").is_err());
        assert!(validate_key("sk-cp-1").is_err());
        assert!(validate_key("sk-cp-abc def 1234").is_err());
    }
}
