//! MiniMax M Plan: 5-hour window and weekly quota.
//!
//! UNTESTED with a real account – built from the official MiniMax docs (as of Dec 2026):
//! https://platform.minimax.io/docs/m-plan/usage-rules
//!
//! Endpoint (read-only, international only – a China endpoint is unverified
//! and therefore not included):
//! - `GET https://api.minimax.io/backend/account/token_plan/remains_percent`
//!
//! Authentication & headers:
//! - `Authorization: Bearer <key>` with an M Plan key (`sk-cp-…`).
//!   Pay-as-you-go keys (`sk-api-…`) do not work on this endpoint.
//! - `Accept: application/json`.
//!
//! Response & fields:
//! - `model_remains`: list of quota entries; uses the entry with
//!   `model_name == "general"`, otherwise the first one.
//! - 5-hour window: `current_interval_used_percent`, `current_interval_status`,
//!   `end_time` (Unix time in milliseconds).
//! - Weekly quota: `current_weekly_used_percent`, `current_weekly_status`,
//!   `weekly_end_time` (Unix time in milliseconds).
//! - `*_used_percent` is a used share as a string like `"8%"` (numbers are
//!   also accepted). `*_status`: `1` = active, `2` = exhausted (0% remaining),
//!   `3` = no limit (window is omitted).
//! - Errors: even with HTTP 200, `base_resp.status_code != 0` can report an error:
//!   `1016` / `2049` = invalid key, `2057` = not an M Plan key, `2062` = no active
//!   M Plan subscription, `1003` = key not allowed, others = generic error message with
//!   code (`status_msg` from the server is never displayed). Plus HTTP errors
//!   (401/403/429 etc.).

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

/// Status values for `current_interval_status` and `current_weekly_status`.
const STATUS_ACTIVE: i64 = 1;
const STATUS_EXHAUSTED: i64 = 2;
const STATUS_NO_LIMIT: i64 = 3;

/// M Plan key entered in the sign-in menu (Credential Manager).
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
// Response format (per official MiniMax docs)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    /// `Option<Vec<_>>` instead of `Vec<_>` so `"model_remains": null` deserializes cleanly.
    #[serde(default)]
    model_remains: Option<Vec<ModelRemains>>,
    #[serde(default)]
    base_resp: Option<BaseResp>,
}

/// Intentionally omit `status_msg`: server text is never displayed.
#[derive(Deserialize)]
struct BaseResp {
    #[serde(default)]
    status_code: Option<i64>,
}

#[derive(Deserialize)]
struct ModelRemains {
    #[serde(default)]
    model_name: Option<String>,
    /// `serde_json::Value` because the API returns `"8%"` as a string, while we also
    /// accept plain numbers like `8` tolerantly.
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
        // MiniMax can report application-level errors via `base_resp.status_code` despite HTTP 200.
        if let Some(code) = self
            .base_resp
            .as_ref()
            .and_then(|resp| resp.status_code)
            .filter(|&code| code != 0)
        {
            bail!("{}", api_error_message(code));
        }

        let entries = self.model_remains.unwrap_or_default();
        // Prefer the "general" entry; if missing, fall back to the first entry.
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

        // `flatten()` drops omitted windows (`None`, e.g. status 3 = no limit).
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

        // No window left: only show "no limit" if MiniMax explicitly reports status 3;
        // if the fields are simply missing, treat it as an error.
        // `remaining_fraction: None` = unknown, so it does not tint the tray icon.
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
                amount: None,
                collapsed: false,
            }]
        } else {
            windows
        };

        Ok(ProviderUsage {
            extra: None,
            plan: None,
            source: Some("MiniMax API".to_string()),
            windows,
        })
    }
}

/// Builds a single quota window. Returns `None` if no limit is active
/// (status 3) or the response contains no fields for this window at all.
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
        // Unknown status code: prefer "unknown" over showing a misleading bar.
        Some(_) => None,
    };

    Some(UsageWindow {
        group: None,
        label: label.to_string(),
        remaining_fraction,
        resets_at: end_time.and_then(from_millis),
        detail: None,
        amount: None,
        collapsed: false,
    })
}

/// Parses a used percentage from a string like `"8%"` or a
/// plain number like `8` / `12.5`. Invalid or negative values yield `None`.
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

/// Fixed local error messages for `base_resp.status_code != 0`.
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

/// MiniMax M Plan expects a Coding/M Plan key (`sk-cp-…`).
/// Pay-as-you-go keys (`sk-api-…`) receive a targeted hint.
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
        // Verbatim example from the official MiniMax docs.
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
        // Status 3 on the weekly window -> only the 5-hour window is shown.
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

        // Status 3 on both windows -> both are omitted.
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

        // Entry with no fields at all: error, not "no limit".
        assert!(parse(r#"{"model_remains":[{}],"base_resp":{"status_code":0}}"#).is_err());
    }

    #[test]
    fn status_two_is_exhausted() {
        // Status 2 = exhausted -> always 0.0, even if the percent is missing or < 100%.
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
        // Plain numbers (integers and floats) are accepted just like `"8%"`.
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

        // Invalid or missing value -> `None` ("unknown"), never `0.0`.
        // Over-quota (> 100%) -> clamped to `0.0`.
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
        // "general" is preferred even when it is not the first entry.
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

        // If "general" is missing, the first entry is used.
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

        // Missing or empty list -> error.
        assert!(parse(r#"{"base_resp": {"status_code": 0}}"#).is_err());
        assert!(parse(r#"{"model_remains": null, "base_resp": {"status_code": 0}}"#).is_err());
        assert!(parse(r#"{"model_remains": [], "base_resp": {"status_code": 0}}"#).is_err());
    }

    #[test]
    fn key_validation() {
        // Fake values, not real keys.
        assert_eq!(
            validate_key(" sk-cp-abcdefgh1234 ").unwrap(),
            "sk-cp-abcdefgh1234"
        );
        assert_eq!(
            validate_key("sk-cp-0123456789abcdef").unwrap(),
            "sk-cp-0123456789abcdef"
        );

        // Pay-as-you-go key (sk-api-...) gets its own error message.
        let payg_err = validate_key(" sk-api-abcdefgh1234 ")
            .unwrap_err()
            .to_string();
        assert_eq!(
            payg_err,
            "Das ist ein Pay-as-you-go-Key – nötig ist der M-Plan-Key (sk-cp-…)"
        );

        // Foreign prefixes, whitespace, or too short -> rejected.
        assert!(validate_key("hf_abcdefgh123456").is_err());
        assert!(validate_key("sk-proj-abcdefgh1234").is_err());
        assert!(validate_key("sk-cp-1").is_err());
        assert!(validate_key("sk-cp-abc def 1234").is_err());
    }
}
