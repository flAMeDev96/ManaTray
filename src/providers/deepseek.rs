//! DeepSeek API: prepaid balance.
//!
//! UNTESTED with a real account – built from the official documentation
//! (https://api-docs.deepseek.com/api/get-user-balance, as of Dec 2026):
//! `GET https://api.deepseek.com/user/balance` with `Authorization: Bearer <key>`.
//!
//! Response: `is_available` (enough for API calls?) and `balance_infos`, one entry
//! per currency with `total_balance`, `granted_balance` (gifted, can expire) and
//! `topped_up_balance` – all as text, e.g. "110.00".

use anyhow::{Result, bail};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

use super::common::{
    check_status, format_money, load_key, number, unreachable, validate_api_key_allowing,
};
use super::{Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const BALANCE_URL: &str = "https://api.deepseek.com/user/balance";
const HOST: &str = "api.deepseek.com";

pub static SECRET: Secret = Secret {
    keyring_user: "deepseek-api-key",
    validate: validate_key,
};

pub struct DeepSeek {
    http: reqwest::Client,
}

impl Default for DeepSeek {
    fn default() -> Self {
        DeepSeek {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for DeepSeek {
    fn id(&self) -> &str {
        "deepseek"
    }

    fn display_name(&self) -> &str {
        "DeepSeek"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let response = self
            .http
            .get(BALANCE_URL)
            .bearer_auth(&key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(HOST))?;
        check_status(response.status(), HOST)?;
        let body: BalanceResponse = read_json_limited(response).await?;
        body.into_usage()
    }
}

#[derive(Deserialize)]
struct BalanceResponse {
    is_available: Option<bool>,
    balance_infos: Option<Vec<Balance>>,
}

#[derive(Deserialize)]
struct Balance {
    currency: Option<String>,
    total_balance: Option<Value>,
    granted_balance: Option<Value>,
}

impl BalanceResponse {
    fn into_usage(self) -> Result<ProviderUsage> {
        // `null` counts like an empty list.
        let balances = self.balance_infos.unwrap_or_default();
        let single = balances.len() == 1;
        // The account cannot be used any more: show it as used up (red).
        let empty = (self.is_available == Some(false)).then_some(0.0);
        let windows: Vec<UsageWindow> = balances
            .into_iter()
            .filter_map(|b| {
                let total = number(b.total_balance.as_ref()?)?;
                let money = |value| format_money(value, b.currency.as_deref());
                let granted = b.granted_balance.as_ref().and_then(number);
                let amount = money(total);
                let label = match amount.rsplit(' ').next() {
                    // Two currencies: name them to tell the lines apart.
                    Some(code) if !single => tr!("Guthaben ({code})", "Balance ({code})"),
                    _ => trs!("Guthaben", "Balance").to_string(),
                };
                Some(UsageWindow {
                    group: None,
                    label,
                    remaining_fraction: empty,
                    resets_at: None,
                    detail: granted
                        .filter(|g| *g > 0.0)
                        .map(|g| tr!("davon geschenkt: {}", "of which granted: {}", money(g))),
                    amount: Some(amount),
                    collapsed: false,
                })
            })
            .collect();
        if windows.is_empty() {
            bail!(tr!("kein Guthaben gemeldet", "no balance reported"));
        }
        Ok(ProviderUsage {
            plan: None,
            source: Some("DeepSeek API".to_string()),
            windows,
            extra: None,
        })
    }
}

/// DeepSeek keys look like "sk-...", but the format is not documented.
fn validate_key(key: &str) -> Result<&str> {
    validate_api_key_allowing(key, &["sk-"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<ProviderUsage> {
        serde_json::from_str::<BalanceResponse>(json)
            .unwrap()
            .into_usage()
    }

    #[test]
    fn documented_example() {
        let usage = parse(
            r#"{"is_available": true, "balance_infos": [{"currency": "CNY",
                "total_balance": "110.00", "granted_balance": "10.00",
                "topped_up_balance": "100.00"}]}"#,
        )
        .unwrap();
        let w = &usage.windows[0];
        assert_eq!(w.label, "Guthaben");
        assert_eq!(w.amount.as_deref(), Some("110,00 CNY"));
        assert_eq!(w.detail.as_deref(), Some("davon geschenkt: 10,00 CNY"));
        // No total, so no percentage.
        assert_eq!(w.remaining_fraction, None);
    }

    #[test]
    fn empty_account_and_two_currencies() {
        let usage = parse(
            r#"{"is_available": false, "balance_infos": [
                {"currency": "USD", "total_balance": "0.00", "granted_balance": "0.00"},
                {"currency": "CNY", "total_balance": 0}, {"currency": "EUR"}]}"#,
        )
        .unwrap();
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[1].label, "Guthaben (CNY)");
        assert_eq!(usage.windows[0].remaining_fraction, Some(0.0));
        assert!(parse(r#"{"is_available": true, "balance_infos": null}"#).is_err());
    }

    #[test]
    fn rejects_other_providers_keys() {
        // Made-up values.
        assert!(validate_key("sk-abcdefgh12345678").is_ok());
        assert!(validate_key("sk-or-v1-abcdefgh1234").is_err());
        assert!(validate_key("sk-kimi-abcdefgh1234").is_err());
    }
}
