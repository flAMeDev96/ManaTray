//! OpenRouter: prepaid credits, limit of the API key, free requests per day.
//!
//! UNTESTED with a real account – built from the official documentation
//! (https://openrouter.ai/docs/api-reference/limits, as of Dec 2026).
//!
//! Two read-only requests with `Authorization: Bearer <key>`:
//! - `GET /api/v1/key`: works with every key. `limit`, `limit_remaining`,
//!   `limit_reset` (daily/weekly/monthly/null), `usage` and
//!   `free_model_daily_requests` (`limit`, `remaining`, per UTC day).
//! - `GET /api/v1/credits`: `total_credits` and `total_usage` of the account.
//!   Normal keys may not read this (403); then the balance is left out.
//!
//! All amounts are US dollars.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Days, NaiveTime, Utc};
use reqwest::StatusCode;
use serde::Deserialize;

use super::common::{
    check_status, format_money, format_number, lenient, load_key, remaining_from_used_ratio,
    unreachable, validate_api_key,
};
use super::{Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const KEY_URL: &str = "https://openrouter.ai/api/v1/key";
const CREDITS_URL: &str = "https://openrouter.ai/api/v1/credits";
const HOST: &str = "openrouter.ai";

pub static SECRET: Secret = Secret {
    keyring_user: "openrouter-api-key",
    validate: validate_key,
};

pub struct OpenRouter {
    http: reqwest::Client,
}

impl Default for OpenRouter {
    fn default() -> Self {
        OpenRouter {
            http: http_client(),
        }
    }
}

impl OpenRouter {
    async fn get(&self, url: &str, key: &str) -> Result<reqwest::Response> {
        self.http
            .get(url)
            .bearer_auth(key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(HOST))
    }
}

#[async_trait]
impl Provider for OpenRouter {
    fn id(&self) -> &str {
        "openrouter"
    }

    fn display_name(&self) -> &str {
        "OpenRouter"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let response = self.get(KEY_URL, &key).await?;
        check_status(response.status(), HOST)?;
        let info: Envelope<KeyInfo> = read_json_limited(response).await?;

        let response = self.get(CREDITS_URL, &key).await?;
        let credits = match response.status() {
            // Expected for normal keys: only the account balance is missing. (The key
            // itself is valid, otherwise the first request would have failed.)
            StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED => None,
            status => {
                check_status(status, HOST)?;
                Some(read_json_limited::<Envelope<Credits>>(response).await?.data)
            }
        };
        Ok(into_usage(info.data, credits, Utc::now()))
    }
}

/// Every response is wrapped as `{"data": ...}`. Generic over the content `T`.
#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
}

#[derive(Deserialize)]
struct Credits {
    total_credits: Option<f64>,
    total_usage: Option<f64>,
}

#[derive(Deserialize)]
struct KeyInfo {
    limit: Option<f64>,
    limit_remaining: Option<f64>,
    limit_reset: Option<String>,
    usage: Option<f64>,
    #[serde(default, deserialize_with = "lenient")]
    free_model_daily_requests: Option<FreeRequests>,
}

#[derive(Deserialize)]
struct FreeRequests {
    limit: Option<f64>,
    remaining: Option<f64>,
}

/// Remaining share when the API reports what is *left* (not what is used).
fn share_left(left: f64, limit: f64) -> Option<f64> {
    let used = 1.0 - left / limit;
    // `max` would turn NaN into 0 ("nothing used"), so check first.
    used.is_finite()
        .then(|| remaining_from_used_ratio(used.max(0.0)))
        .flatten()
}

fn into_usage(key: KeyInfo, credits: Option<Credits>, now: DateTime<Utc>) -> ProviderUsage {
    let money = |value| format_money(value, None);
    let window = |label: &str| UsageWindow {
        group: None,
        label: label.to_string(),
        remaining_fraction: None,
        resets_at: None,
        detail: None,
        amount: None,
        collapsed: false,
    };
    let mut windows = Vec::new();

    if let Some(Credits {
        total_credits: Some(total),
        total_usage: Some(used),
    }) = credits
    {
        let left = total - used;
        // `..window(...)`: take all remaining fields from that value.
        windows.push(UsageWindow {
            amount: Some(money(left)),
            // Everything ever bought is no meaningful 100 %, so there is no
            // percentage – except when bought credit is used up. (Never bought
            // any: nothing is used up, the free models still work.)
            remaining_fraction: (total > 0.0 && left <= 0.0).then_some(0.0),
            ..window(trs!("Guthaben", "Balance"))
        });
    }

    if let (Some(limit), Some(left)) = (key.limit.filter(|l| *l > 0.0), key.limit_remaining) {
        let label = match key.limit_reset.as_deref() {
            Some("daily") => trs!("Key-Limit (Tag)", "Key limit (day)"),
            Some("weekly") => trs!("Key-Limit (Woche)", "Key limit (week)"),
            Some("monthly") => trs!("Key-Limit (Monat)", "Key limit (month)"),
            _ => trs!("Key-Limit", "Key limit"),
        };
        windows.push(UsageWindow {
            remaining_fraction: share_left(left, limit),
            detail: Some(tr!(
                "{} von {} übrig",
                "{} of {} left",
                money(left),
                money(limit)
            )),
            ..window(label)
        });
    }

    if let Some(FreeRequests {
        limit: Some(limit),
        remaining: Some(left),
    }) = key.free_model_daily_requests
        && limit > 0.0
    {
        windows.push(UsageWindow {
            remaining_fraction: share_left(left, limit),
            // Counted per UTC day.
            resets_at: (now.date_naive() + Days::new(1))
                .and_time(NaiveTime::MIN)
                .and_local_timezone(Utc)
                .single(),
            detail: Some(tr!(
                "{} von {} Anfragen übrig",
                "{} of {} requests left",
                format_number(left),
                format_number(limit)
            )),
            ..window(trs!("Gratis-Modelle (Tag)", "Free models (day)"))
        });
    }

    // Key without any limit and without access to the balance: at least show
    // what was spent.
    if windows.is_empty() {
        windows.push(UsageWindow {
            amount: key.usage.map(money),
            ..window(trs!("Verbraucht (dieser Key)", "Spent (this key)"))
        });
    }
    ProviderUsage {
        plan: None,
        source: Some("OpenRouter API".to_string()),
        windows,
        extra: None,
    }
}

/// OpenRouter keys start with "sk-or-" (example in the official documentation).
fn validate_key(key: &str) -> Result<&str> {
    validate_api_key(key, &["sk-or-"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn usage(key: &str, credits: Option<&str>) -> ProviderUsage {
        let now = Utc.with_ymd_and_hms(2026, 12, 21, 15, 30, 0).unwrap();
        let key = serde_json::from_str::<Envelope<KeyInfo>>(key).unwrap().data;
        let credits = credits.map(|c| serde_json::from_str::<Envelope<Credits>>(c).unwrap().data);
        into_usage(key, credits, now)
    }

    #[test]
    fn balance_limit_and_free_requests() {
        let usage = usage(
            r#"{"data": {"limit": 20, "limit_remaining": 5, "limit_reset": "weekly", "usage": 40,
                "free_model_daily_requests": {"used": 10, "limit": 50, "remaining": 40}}}"#,
            Some(r#"{"data": {"total_credits": 100.5, "total_usage": 25.75}}"#),
        );
        let [balance, limit, free] = &usage.windows[..] else {
            panic!("three windows expected");
        };
        assert_eq!(balance.amount.as_deref(), Some("74,75 USD"));
        assert_eq!(balance.remaining_fraction, None);
        assert_eq!(limit.label, "Key-Limit (Woche)");
        assert_eq!(limit.remaining_fraction, Some(0.25));
        assert_eq!(free.remaining_fraction, Some(0.8));
        assert_eq!(
            free.resets_at.unwrap().to_rfc3339(),
            "2026-12-22T00:00:00+00:00"
        );
    }

    #[test]
    fn unlimited_key_and_empty_balance() {
        let unlimited = r#"{"data": {"limit": null, "limit_remaining": null, "usage": 3.5}}"#;
        let only_spent = usage(unlimited, None);
        assert_eq!(only_spent.windows.len(), 1);
        assert_eq!(only_spent.windows[0].amount.as_deref(), Some("3,50 USD"));

        let empty = usage(
            unlimited,
            Some(r#"{"data": {"total_credits": 10, "total_usage": 10}}"#),
        );
        assert_eq!(empty.windows[0].remaining_fraction, Some(0.0));

        let never_bought = usage(
            unlimited,
            Some(r#"{"data": {"total_credits": 0, "total_usage": 0}}"#),
        );
        assert_eq!(never_bought.windows[0].remaining_fraction, None);
        assert_eq!(share_left(f64::NAN, 10.0), None);
        assert_eq!(share_left(12.0, 10.0), Some(1.0));
    }

    #[test]
    fn key_format() {
        // Made-up values.
        assert!(validate_key("sk-or-v1-abcdefgh1234").is_ok());
        assert!(validate_key("sk-abcdefgh12345678").is_err());
    }
}
