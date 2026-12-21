//! Kimi Code: quotas for 5-hour, weekly, and monthly windows (total and
//! Kimi Code).
//!
//! UNTESTED with a real account – built from the vendor's Kimi Code CLI
//! (as of Dec 2026, no official REST docs):
//! https://github.com/MoonshotAI/kimi-code (`packages/account/src/managed-usage.ts`)
//!
//! Endpoints (read-only, selected via `[providers.kimi] region` in `config.toml`):
//! - Default (anything other than `"global"`, vendor default):
//!   `GET https://api.kimi.com/coding/v1/usages`
//! - `region = "global"`:
//!   `GET https://api.kimi.ai/coding/v1/usages`
//!
//! Authentication & headers:
//! - `Authorization: Bearer <key>`, `Accept: application/json`.
//! - Important: must be a Kimi Code API key from the Kimi Code console,
//!   NOT a pay-as-you-go key from `platform.moonshot.ai`.
//!
//! Response & fields:
//! - `usages` contains up to four optional windows in fixed order:
//!   - `limit_5h` → 5 hours
//!   - `limit_7d` → Week
//!   - `limit_month_total` → Month (total)
//!   - `limit_month_code` → Month (Kimi Code)
//! - Per window: `used_ratio` = used share (`0.0`–`1.0`, as a number or
//!   numeric string; remaining = `1.0 - used_ratio`, clamped to `0.0..=1.0`) and
//!   `reset_time` (RFC 3339 timestamp, possibly with nanoseconds; unparseable values
//!   are ignored).
//! - Optional `boosterWallet`: bought credit for usage beyond the plan.
//!   `balance` (`type` "BOOSTER") has `amount` and `amountLeft` in millionths of a
//!   cent; the currency is in `monthlyChargeLimit` / `monthlyUsed`.
//! - Errors: 401 = key invalid/expired, 404 = usage not available for this plan,
//!   403/429/others via `check_status`, missing/empty `usages` =
//!   error ("no usage data (Kimi Code plan active?)").

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::Value;

use super::common;
use super::common::{check_status, load_key, parse_time, unreachable, validate_api_key_allowing};
use super::{Provider, http_client, read_json_limited};
use crate::config::Config;
use crate::model::{ExtraUsage, ProviderUsage, UsageWindow};
use crate::secrets::Secret;

/// Kimi Code API key entered in the sign-in menu (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "kimi-code-api-key",
    validate: validate_key,
};

/// Server region from `[providers.kimi] region`.
/// `Copy` allows passing it by value without `.clone()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    /// Vendor default (`api.kimi.com`).
    Default,
    /// International domain (`region = "global"`, `api.kimi.ai`).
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
    /// Reads `[providers.kimi] region` from config (`"global"` →
    /// `api.kimi.ai`, anything else → vendor default `api.kimi.com`).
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

/// Custom message for 404; 401 and all other errors are handled by `check_status`.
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
// Response format (per Kimi Code CLI: packages/account/src/managed-usage.ts)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    #[serde(default)]
    usages: Option<Usages>,
    #[serde(
        default,
        rename = "boosterWallet",
        deserialize_with = "common::lenient"
    )]
    booster_wallet: Option<BoosterWallet>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BoosterWallet {
    balance: Option<BoosterBalance>,
    monthly_charge_limit: Option<Money>,
    monthly_used: Option<Money>,
    monthly_charge_limit_enabled: Option<bool>,
}

/// Numbers may arrive as text, hence `Value`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BoosterBalance {
    /// `type` is a reserved word in Rust, so the field needs another name.
    #[serde(rename = "type")]
    kind: Option<String>,
    amount: Option<Value>,
    amount_left: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Money {
    price_in_cents: Option<Value>,
    currency: Option<String>,
}

impl BoosterWallet {
    fn into_extra(self) -> Option<ExtraUsage> {
        // Millionths of a cent -> whole currency units.
        const UNIT: f64 = 1_000_000.0 * 100.0;
        let balance = self
            .balance
            .filter(|b| b.kind.as_deref() == Some("BOOSTER"))?;
        let total = common::number(balance.amount.as_ref()?).filter(|a| *a > 0.0)?;
        let left = common::number(balance.amount_left.as_ref()?)?.clamp(0.0, total);

        let cents = |money: &Option<Money>| {
            common::number(money.as_ref()?.price_in_cents.as_ref()?).filter(|c| *c >= 0.0)
        };
        let monthly_cap_reached = self.monthly_charge_limit_enabled == Some(true)
            && matches!(
                (cents(&self.monthly_used), cents(&self.monthly_charge_limit)),
                (Some(used), Some(limit)) if used >= limit
            );
        let currency = [&self.monthly_charge_limit, &self.monthly_used]
            .into_iter()
            .flatten()
            .filter_map(|m| m.currency.as_deref())
            .find(|c| !c.is_empty());
        Some(ExtraUsage {
            active: Some(left > 0.0 && !monthly_cap_reached),
            remaining_fraction: common::remaining_from_used_ratio(1.0 - left / total),
            detail: tr!(
                "{} von {} übrig",
                "{} of {} left",
                common::format_money(left / UNIT, currency),
                common::format_money(total / UNIT, currency)
            ),
        })
    }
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
    /// `serde_json::Value` because `used_ratio` can arrive as a number (`0.3`) or a
    /// numeric string (`"0.3"`).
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
            amount: None,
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

        // Fixed display order; `flatten()` drops missing (`None`) windows.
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
            extra: self.booster_wallet.and_then(BoosterWallet::into_extra),
            plan: None,
            source: Some("Kimi Code API".to_string()),
            windows,
        })
    }
}

/// Converts a used share (`0.0`–`1.0`, as a number or numeric string)
/// into the remaining fraction (`1.0 - used`, clamped to `0.0..=1.0`).
/// Missing or unparseable values yield `None` ("unknown"), never `0.0`.
fn remaining_from_used_ratio(value: Option<&Value>) -> Option<f64> {
    let used = match value? {
        Value::Number(n) => n.as_f64()?,
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    common::remaining_from_used_ratio(used)
}

/// Kimi Code keys have no fixed prefix; the shared base check trims
/// surrounding whitespace and rejects foreign formats and invalid characters.
fn validate_key(key: &str) -> Result<&str> {
    validate_api_key_allowing(key, &["sk-kimi-", "sk-"])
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
        // Verbatim example from the Kimi Code CLI tests.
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
        // Negative share makes no sense: unknown instead of 100%.
        assert_eq!(usage.windows[2].remaining_fraction, None);
        // Invalid value becomes `None` ("unknown"), never `0.0`.
        assert_eq!(usage.windows[3].remaining_fraction, None);

        // NaN, Infinity, null, or a missing field also yield `None`.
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
    fn missing_windows_and_unexpected_booster_wallet() {
        // Only two windows present, plus a `boosterWallet` in an unknown format.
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

        // Error envelope from server: server text must never appear in the message.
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
        // Fake values, not real keys.
        assert_eq!(
            validate_key(" kimi_0123456789abcdef ").unwrap(),
            "kimi_0123456789abcdef"
        );
        assert_eq!(
            validate_key("kc-0123456789abcdef").unwrap(),
            "kc-0123456789abcdef"
        );

        // Foreign prefixes, too short, or disallowed header characters -> rejected.
        assert!(validate_key("hf_abcdefgh123456").is_err());
        // "sk-..." is allowed: Kimi Code's key format is undocumented.
        assert!(validate_key("sk-abcdefgh123456").is_ok());
        assert!(validate_key("sk-kimi-abcdefgh123456").is_ok());
        assert!(validate_key("ghp_abcdefgh1234").is_err());
        assert!(validate_key("kurz").is_err());
        assert!(validate_key("kimi 0123456789").is_err());
        assert!(validate_key("kimi;0123456789").is_err());
    }

    #[test]
    fn booster_wallet_as_extra_usage() {
        let usage = |cap: &str| {
            parse(&format!(
                r#"{{"usages": {{"limit_5h": {{"used_ratio": 1}}}}, "boosterWallet": {{
                    "balance": {{"type": "BOOSTER", "amount": "2000000000", "amountLeft": 500000000}},
                    "monthlyChargeLimitEnabled": {cap},
                    "monthlyChargeLimit": {{"priceInCents": "1000", "currency": "CNY"}},
                    "monthlyUsed": {{"priceInCents": 1000, "currency": "CNY"}}}}}}"#
            ))
            .unwrap()
        };
        let open = usage("false");
        assert!(open.runs_on_extra());
        let extra = open.extra.unwrap();
        assert_eq!(extra.remaining_fraction, Some(0.25));
        assert_eq!(extra.detail, "5,00 CNY von 20,00 CNY übrig");
        // Monthly spending cap reached: credit left, but not usable.
        assert!(!usage("true").runs_on_extra());
    }
}
