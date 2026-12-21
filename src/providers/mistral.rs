//! Mistral (Vibe and API): monthly and rolling budget quotas.
//!
//! UNTESTED with a real account – built from the official beta billing docs,
//! OpenAPI specification, and Mistral's own CLI (`mistralai/mistral-vibe`,
//! as of Dec 2026):
//! - https://docs.mistral.ai/api/endpoint/beta/billing
//! - https://github.com/mistralai/mistral-vibe
//!
//! Endpoint (read-only):
//! - `GET https://api.mistral.ai/v1/billing/budget`
//!
//! Authentication & headers:
//! - `Authorization: Bearer <key>`, `Accept: application/json`.
//! - Regular user API key from the Studio console (`console.mistral.ai/api-keys`)
//!   or Vibe key (`chat.mistral.ai/code/extensions`), NOT an Enterprise admin key.
//!
//! Response & fields:
//! - `vibe_budget` (group "Vibe", shown first) and `api_budget` (group "API"),
//!   both optional/nullable. Budgets with missing or `<= 0` `initial_budget`
//!   are skipped just like in Mistral's CLI.
//! - `BudgetDetail`: `usage_percentage` (0–100, used percent, may be > 100),
//!   `initial_budget`, `currency` (optional, e.g. `"EUR"`), `reset_at` (ISO 8601),
//!   optional `payg_enabled` and `windows`.
//! - `BudgetWindow`: `name` (`"5h"`, `"week"`, `"month"`, `"seat_month"`, or others),
//!   `counts_for`, `amount`, `used`, `usage_percentage`, `resets_at` (ISO 8601 or
//!   `null`). Numbers are accepted both as JSON numbers and numeric strings
//!   (the doc examples show strings, the OpenAPI schema shows numbers).
//! - Errors: 401 = key invalid/expired, 403 = no budget visible (seat or
//!   permission missing), 404 = billing API unavailable, 429 = too many requests;
//!   if no budget remains after skipping, a dedicated error message is returned.

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::Value;

use super::common::{
    check_status, load_key, parse_time, remaining_from_used_percent, unreachable, validate_api_key,
};
use super::{Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const HOST: &str = "api.mistral.ai";
const BUDGET_URL: &str = "https://api.mistral.ai/v1/billing/budget";

/// API key entered in the sign-in menu (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "mistral-api-key",
    validate: validate_key,
};

pub struct Mistral {
    http: reqwest::Client,
}

impl Default for Mistral {
    fn default() -> Self {
        Mistral {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for Mistral {
    fn id(&self) -> &str {
        "mistral"
    }

    fn display_name(&self) -> &str {
        "Mistral"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let response = self
            .http
            .get(BUDGET_URL)
            .bearer_auth(&key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(HOST))?;

        check_response_status(response.status())?;

        let body: BudgetResponse = read_json_limited(response).await?;
        body.into_usage()
    }
}

/// Custom messages for 403 and 404; 401, 429, and other codes are handled by `check_status`.
fn check_response_status(status: StatusCode) -> Result<()> {
    match status {
        StatusCode::FORBIDDEN => bail!(tr!(
            "kein Budget sichtbar – Platz (Seat) oder Berechtigung fehlt (403)",
            "no budget visible – seat or permission missing (403)"
        )),
        StatusCode::NOT_FOUND => bail!(tr!(
            "Billing-API nicht verfügbar (404)",
            "billing API not available (404)"
        )),
        s => check_status(s, HOST),
    }
}

// ---------------------------------------------------------------------------
// Response format (per official beta billing docs / OpenAPI)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct BudgetResponse {
    #[serde(default)]
    api_budget: Option<BudgetDetail>,
    #[serde(default)]
    vibe_budget: Option<BudgetDetail>,
}

/// Optional extra fields like `payg_enabled` are skipped by serde automatically.
#[derive(Deserialize)]
struct BudgetDetail {
    /// `serde_json::Value` because the doc examples show numbers as strings
    /// (`"42.5"`), whereas the OpenAPI schema uses real numbers (`42.5`).
    #[serde(default)]
    usage_percentage: Option<Value>,
    #[serde(default)]
    initial_budget: Option<Value>,
    #[serde(default)]
    currency: Option<String>,
    /// On the budget the field is `reset_at` (singular), on windows it is `resets_at`.
    #[serde(default)]
    reset_at: Option<String>,
    /// `Option<Vec<_>>` instead of `Vec<_>` so `"windows": null` deserializes cleanly.
    #[serde(default)]
    windows: Option<Vec<BudgetWindow>>,
}

/// `counts_for` is not displayed and is therefore skipped by serde.
#[derive(Deserialize)]
struct BudgetWindow {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    amount: Option<Value>,
    #[serde(default)]
    used: Option<Value>,
    #[serde(default)]
    usage_percentage: Option<Value>,
    #[serde(default)]
    resets_at: Option<String>,
}

impl BudgetResponse {
    fn into_usage(self) -> Result<ProviderUsage> {
        let mut windows = Vec::new();
        // Fixed order: Vibe first, then API.
        if let Some(vibe) = self.vibe_budget {
            windows.extend(vibe.into_windows("Vibe"));
        }
        if let Some(api) = self.api_budget {
            windows.extend(api.into_windows("API"));
        }

        if windows.is_empty() {
            bail!(tr!(
                "kein Budget verfügbar (Free ohne Kontingent?)",
                "no budget available (free plan without allowance?)"
            ));
        }

        Ok(ProviderUsage {
            extra: None,
            plan: None,
            source: Some("Mistral API".to_string()),
            windows,
        })
    }
}

impl BudgetDetail {
    fn into_windows(self, group: &str) -> Vec<UsageWindow> {
        // Just like Mistral's CLI: budgets without a positive initial allowance are skipped.
        let Some(initial_budget) = parse_number(self.initial_budget.as_ref()).filter(|&v| v > 0.0)
        else {
            return Vec::new();
        };

        let currency = self
            .currency
            .as_deref()
            .map(str::trim)
            // Only valid ISO 4217 codes ("EUR"), no arbitrary server text.
            .filter(|c| c.len() == 3 && c.chars().all(|ch| ch.is_ascii_uppercase()));

        let windows = self.windows.unwrap_or_default();
        if !windows.is_empty() {
            return windows
                .into_iter()
                .map(|w| w.into_window(group, currency))
                .collect();
        }

        // Without individual windows, show the budget itself as a monthly window.
        let detail = format_with_currency(
            tr!("Budget {}", "Budget {}", format_amount(initial_budget)),
            currency,
        );
        vec![UsageWindow {
            group: Some(group.to_string()),
            label: trs!("Monat", "Month").to_string(),
            remaining_fraction: parse_number(self.usage_percentage.as_ref())
                .and_then(remaining_from_used_percent),
            resets_at: self.reset_at.as_deref().and_then(parse_time),
            detail: Some(detail),
            amount: None,
            collapsed: false,
        }]
    }
}

impl BudgetWindow {
    fn into_window(self, group: &str, currency: Option<&str>) -> UsageWindow {
        let used = parse_number(self.used.as_ref()).filter(|&v| v >= 0.0);
        let amount = parse_number(self.amount.as_ref()).filter(|&v| v > 0.0);
        let detail = match (used, amount) {
            (Some(u), Some(a)) => Some(
                format_with_currency(
                    tr!("{} von {}", "{} of {}", format_amount(u), format_amount(a)),
                    currency,
                ) + trs!(" verbraucht", " used"),
            ),
            _ => None,
        };

        UsageWindow {
            group: Some(group.to_string()),
            label: window_label(self.name.as_deref()),
            remaining_fraction: parse_number(self.usage_percentage.as_ref())
                .and_then(remaining_from_used_percent),
            resets_at: self.resets_at.as_deref().and_then(parse_time),
            detail,
            amount: None,
            collapsed: false,
        }
    }
}

/// Parses a finite number from a JSON value – whether a number (`42.5`) or
/// numeric string (`"42.5"`). Unparseable values yield `None` instead of `0.0`.
fn parse_number(value: Option<&Value>) -> Option<f64> {
    let n = match value? {
        Value::Number(num) => num.as_f64()?,
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// Amount with two decimal places: German `"120,00"`, English `"120.00"`.
fn format_amount(value: f64) -> String {
    // Normalize `-0.0` so "-0,00" / "-0.00" never appears.
    let value = if value == 0.0 { 0.0 } else { value };
    let text = format!("{value:.2}");
    match crate::i18n::current() {
        crate::i18n::Lang::De => text.replace('.', ","),
        crate::i18n::Lang::En => text,
    }
}

/// Appends the currency if present (without a trailing space when `None`).
fn format_with_currency(text: String, currency: Option<&str>) -> String {
    match currency {
        Some(curr) => format!("{text} {curr}"),
        None => text,
    }
}

/// Translates known window names; unknown (future) ones become "Quota",
/// so no arbitrary server text ends up as a label in the panel.
fn window_label(name: Option<&str>) -> String {
    let trimmed = name.map(str::trim).unwrap_or("");
    match trimmed.to_ascii_lowercase().as_str() {
        "5h" => trs!("5 Stunden", "5 hours").to_string(),
        "week" => trs!("Woche", "Week").to_string(),
        "month" | "seat_month" => trs!("Monat", "Month").to_string(),
        _ => trs!("Kontingent", "Quota").to_string(),
    }
}

/// Mistral keys (Studio or Vibe) have no fixed prefix; the shared
/// check trims surrounding whitespace and rejects foreign formats.
fn validate_key(key: &str) -> Result<&str> {
    validate_api_key(key, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<ProviderUsage> {
        serde_json::from_str::<BudgetResponse>(json)
            .unwrap()
            .into_usage()
    }

    #[test]
    fn openapi_example() {
        // Example from the official OpenAPI specification.
        let json = r#"{"api_budget":{"usage_percentage":42.5,"initial_budget":300.0,"currency":"EUR","reset_at":"2026-08-01T00:00:00Z","payg_enabled":false,"windows":[{"name":"week","counts_for":"user","amount":300.0,"used":120.0,"usage_percentage":40.0,"resets_at":"2026-12-14T09:00:00Z"}]},"vibe_budget":{"usage_percentage":42.5,"initial_budget":300.0,"currency":"EUR","reset_at":"2026-08-01T00:00:00Z","payg_enabled":false,"windows":[{"name":"week","counts_for":"user","amount":300.0,"used":120.0,"usage_percentage":40.0,"resets_at":"2026-12-14T09:00:00Z"}]}}"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.plan, None);
        assert_eq!(usage.source.as_deref(), Some("Mistral API"));
        assert_eq!(usage.windows.len(), 2);

        // Order: Vibe first, then API.
        let vibe = &usage.windows[0];
        assert_eq!(vibe.group.as_deref(), Some("Vibe"));
        assert_eq!(vibe.label, "Woche");
        assert!((vibe.remaining_fraction.unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(
            vibe.resets_at.unwrap().to_rfc3339(),
            "2026-12-14T09:00:00+00:00"
        );
        assert_eq!(
            vibe.detail.as_deref(),
            Some("120,00 von 300,00 EUR verbraucht")
        );
        assert!(!vibe.collapsed);

        let api = &usage.windows[1];
        assert_eq!(api.group.as_deref(), Some("API"));
        assert_eq!(api.label, "Woche");
        assert!((api.remaining_fraction.unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(
            api.resets_at.unwrap().to_rfc3339(),
            "2026-12-14T09:00:00+00:00"
        );
        assert_eq!(
            api.detail.as_deref(),
            Some("120,00 von 300,00 EUR verbraucht")
        );
        assert!(!api.collapsed);
    }

    #[test]
    fn string_numbers_clamping_and_invalid_values() {
        // Doc examples return numbers as strings; over-quota (> 100%) yields 0.0,
        // unparseable percentages yield `None` ("unknown"), never 0.0.
        let json = r#"{
            "vibe_budget": {
                "usage_percentage": "42.5",
                "initial_budget": "300",
                "currency": "EUR",
                "reset_at": "2026-08-01T00:00:00Z",
                "windows": [
                    {
                        "name": "5h",
                        "amount": "50.5",
                        "used": "60.25",
                        "usage_percentage": "119.3",
                        "resets_at": "2026-12-14T14:00:00Z"
                    },
                    {
                        "name": "month",
                        "amount": "300",
                        "used": null,
                        "usage_percentage": "keine-zahl",
                        "resets_at": null
                    }
                ]
            }
        }"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.windows.len(), 2);

        let five_h = &usage.windows[0];
        assert_eq!(five_h.group.as_deref(), Some("Vibe"));
        assert_eq!(five_h.label, "5 Stunden");
        assert_eq!(five_h.remaining_fraction, Some(0.0));
        assert_eq!(
            five_h.detail.as_deref(),
            Some("60,25 von 50,50 EUR verbraucht")
        );

        let month = &usage.windows[1];
        assert_eq!(month.group.as_deref(), Some("Vibe"));
        assert_eq!(month.label, "Monat");
        assert_eq!(month.remaining_fraction, None);
        assert_eq!(month.detail, None);
        assert!(month.resets_at.is_none());
    }

    #[test]
    fn budget_without_windows() {
        let json = r#"{
            "vibe_budget": {
                "usage_percentage": 42.5,
                "initial_budget": 300.0,
                "currency": "EUR",
                "reset_at": "2026-08-01T00:00:00Z"
            },
            "api_budget": {
                "usage_percentage": "10",
                "initial_budget": "50",
                "currency": null,
                "reset_at": null,
                "windows": []
            }
        }"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.windows.len(), 2);

        let vibe = &usage.windows[0];
        assert_eq!(vibe.group.as_deref(), Some("Vibe"));
        assert_eq!(vibe.label, "Monat");
        assert!((vibe.remaining_fraction.unwrap() - 0.575).abs() < 1e-9);
        assert_eq!(
            vibe.resets_at.unwrap().to_rfc3339(),
            "2026-08-01T00:00:00+00:00"
        );
        assert_eq!(vibe.detail.as_deref(), Some("Budget 300,00 EUR"));

        let api = &usage.windows[1];
        assert_eq!(api.group.as_deref(), Some("API"));
        assert_eq!(api.label, "Monat");
        assert!((api.remaining_fraction.unwrap() - 0.9).abs() < 1e-9);
        assert!(api.resets_at.is_none());
        assert_eq!(api.detail.as_deref(), Some("Budget 50,00"));
    }

    #[test]
    fn skipped_zero_missing_budgets_and_error_envelope() {
        // A budget with initial_budget == 0 is skipped while the other remains visible.
        let partial = parse(
            r#"{
                "vibe_budget": {"usage_percentage": 0, "initial_budget": 0, "currency": "EUR"},
                "api_budget": {"usage_percentage": 25, "initial_budget": 100, "currency": "USD"}
            }"#,
        )
        .unwrap();
        assert_eq!(partial.windows.len(), 1);
        assert_eq!(partial.windows[0].group.as_deref(), Some("API"));
        assert!((partial.windows[0].remaining_fraction.unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(
            partial.windows[0].detail.as_deref(),
            Some("Budget 100,00 USD")
        );

        let expected = "kein Budget verfügbar (Free ohne Kontingent?)";
        assert_eq!(
            parse(
                r#"{
                    "vibe_budget": {"usage_percentage": 0, "initial_budget": 0},
                    "api_budget": {"usage_percentage": 10, "initial_budget": -5}
                }"#,
            )
            .unwrap_err()
            .to_string(),
            expected
        );
        assert_eq!(
            parse(r#"{"vibe_budget": {"usage_percentage": 10}}"#)
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(
            parse(r#"{"api_budget": null, "vibe_budget": null}"#)
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(parse(r#"{}"#).unwrap_err().to_string(), expected);

        // Error envelope from server: server text must never appear in the message.
        let err = parse(r#"{"message": "GEHEIMER_SERVERTEXT", "detail": "internal"}"#)
            .unwrap_err()
            .to_string();
        assert_eq!(err, expected);
        assert!(!err.contains("GEHEIMER_SERVERTEXT"));
    }

    #[test]
    fn null_resets_at_and_window_names() {
        let json = r#"{
            "api_budget": {
                "initial_budget": 200,
                "currency": "EUR",
                "windows": [
                    {
                        "name": "seat_month",
                        "amount": 200,
                        "used": 50,
                        "usage_percentage": 25,
                        "resets_at": null
                    },
                    {
                        "name": "day",
                        "amount": 20,
                        "used": 5,
                        "usage_percentage": 25,
                        "resets_at": "ungültiges-datum"
                    },
                    {
                        "name": "",
                        "usage_percentage": 0,
                        "resets_at": null
                    }
                ]
            }
        }"#;

        let usage = parse(json).unwrap();
        assert_eq!(usage.windows.len(), 3);

        assert_eq!(usage.windows[0].label, "Monat");
        assert!(usage.windows[0].resets_at.is_none());
        assert_eq!(
            usage.windows[0].detail.as_deref(),
            Some("50,00 von 200,00 EUR verbraucht")
        );

        // Unknown window names become "Kontingent" / "Quota" (no server text in the panel).
        assert_eq!(usage.windows[1].label, "Kontingent");
        assert!(usage.windows[1].resets_at.is_none());
        assert_eq!(
            usage.windows[1].detail.as_deref(),
            Some("5,00 von 20,00 EUR verbraucht")
        );

        // Empty name gets a readable fallback instead of a blank label.
        assert_eq!(usage.windows[2].label, "Kontingent");
        assert_eq!(usage.windows[2].remaining_fraction, Some(1.0));
        assert!(usage.windows[2].resets_at.is_none());
        assert_eq!(usage.windows[2].detail, None);
    }

    #[test]
    fn status_mapping() {
        assert!(check_response_status(StatusCode::OK).is_ok());
        assert_eq!(
            check_response_status(StatusCode::FORBIDDEN)
                .unwrap_err()
                .to_string(),
            "kein Budget sichtbar – Platz (Seat) oder Berechtigung fehlt (403)"
        );
        assert_eq!(
            check_response_status(StatusCode::NOT_FOUND)
                .unwrap_err()
                .to_string(),
            "Billing-API nicht verfügbar (404)"
        );
        assert_eq!(
            check_response_status(StatusCode::UNAUTHORIZED)
                .unwrap_err()
                .to_string(),
            "API-Key ungültig oder abgelaufen (401)"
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
                .contains("api.mistral.ai")
        );
    }

    #[test]
    fn key_validation() {
        // Fake values, not real keys.
        assert_eq!(
            validate_key(" abcd1234efgh5678ijkl9012 ").unwrap(),
            "abcd1234efgh5678ijkl9012"
        );
        assert_eq!(
            validate_key("vibe_0123456789abcdef").unwrap(),
            "vibe_0123456789abcdef"
        );

        // Foreign prefixes, too short, or invalid header characters -> rejected.
        assert!(validate_key("hf_abcdefgh12345678").is_err());
        assert!(validate_key("sk-abcdefgh12345678").is_err());
        assert!(validate_key("sk-ant-abcdefgh123456").is_err());
        assert!(validate_key("kurz").is_err());
        assert!(validate_key("abcd 1234 efgh 5678").is_err());
    }
}
