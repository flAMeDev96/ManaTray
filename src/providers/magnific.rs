//! Magnific (formerly Freepik/magnific.ai): subscription credits.
//!
//! UNTESTED with a real account -- built from the official OpenAPI specification.
//!
//! Official API v2 (OpenAPI: https://api.magnific.com/v2/openapi.json):
//! `GET https://api.magnific.com/v2/account`, header `x-magnific-api-key`.
//! Free according to the docs (0 credits), intended for checking the balance.
//!
//! Response (`data.credits`): `available` (currently available), `total_plan`
//! (period allowance), `spent`, `has_extra_credits`, `scope`
//! (`personal`, `shared_pool`, or `project_budget`, which also includes `assigned`).
//! This endpoint does not return a reset date.
//!
//! API keys require a paid subscription (Magnific dashboard -> API).

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;

use super::common::plan_name;
use super::{NotConfigured, Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const ACCOUNT_URL: &str = "https://api.magnific.com/v2/account";

/// The API key entered in the sign-in menu (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "magnific-api-key",
    validate: validate_key,
};

pub struct Magnific {
    http: reqwest::Client,
}

impl Default for Magnific {
    fn default() -> Self {
        Magnific {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for Magnific {
    fn id(&self) -> &str {
        "magnific"
    }

    fn display_name(&self) -> &str {
        "Magnific"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        // Credential Manager blocks briefly: run on its own thread (see codex.rs).
        let Some(key) = tokio::task::spawn_blocking(|| SECRET.load()).await?? else {
            return Err(NotConfigured(trs!(
                "nicht angemeldet (kein API-Key eingetragen)",
                "Not signed in (no API key set)"
            ))
            .into());
        };

        let response = self
            .http
            .get(ACCOUNT_URL)
            .header("x-magnific-api-key", &key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| {
                anyhow::anyhow!(tr!(
                    "api.magnific.com nicht erreichbar",
                    "api.magnific.com unreachable"
                ))
            })?;

        let status = response.status();
        match status {
            s if s.is_success() => {}
            StatusCode::UNAUTHORIZED => bail!(tr!(
                "API-Key ungültig oder abgelaufen (401)",
                "API key invalid or expired (401)"
            )),
            StatusCode::TOO_MANY_REQUESTS => bail!(tr!(
                "zu viele Anfragen (429), später erneut",
                "Too many requests (429), try again later"
            )),
            StatusCode::FORBIDDEN => {
                // Only here is it worth reading the error body: its stable `code`
                // tells us *why* access was denied. Only our own text is displayed.
                let code = read_json_limited::<ErrorBody>(response)
                    .await
                    .ok()
                    .map(|body| body.code);
                bail!("{} (403)", forbidden_reason(code.as_deref()))
            }
            s => bail!(tr!(
                "Magnific-Abfrage fehlgeschlagen ({s})",
                "Magnific request failed ({s})"
            )),
        }

        let body: AccountResponse = read_json_limited(response).await?;
        Ok(body.data.into_usage())
    }
}

/// Our own fixed messages for documented 403 codes (no server text in the panel).
fn forbidden_reason(code: Option<&str>) -> &'static str {
    match code {
        Some("subscription_required") => trs!(
            "bezahltes Magnific-Abo erforderlich",
            "Paid Magnific subscription required"
        ),
        Some("insufficient_scope") => trs!(
            "API-Key ohne nötige Berechtigung",
            "API key lacks required permission"
        ),
        _ => trs!("kein Zugriff auf das Konto", "No access to account"),
    }
}

// ---------------------------------------------------------------------------
// Response format (per OpenAPI specification)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ErrorBody {
    code: String,
}

#[derive(Deserialize)]
struct AccountResponse {
    data: AccountData,
}

/// We intentionally do not deserialize the profile (name, email): it is not needed.
#[derive(Deserialize)]
struct AccountData {
    plan: Plan,
    credits: Credits,
}

#[derive(Deserialize)]
struct Plan {
    #[serde(default)]
    tier: String,
    product_name: Option<String>,
}

/// Numbers as `Option<f64>`: required per spec, but if the server ever sends
/// `null`, the whole response shouldn't fail because of it.
#[derive(Deserialize)]
struct Credits {
    available: Option<f64>,
    total_plan: Option<f64>,
    #[serde(default)]
    has_extra_credits: bool,
    #[serde(default)]
    scope: String,
    /// Only for `scope == "project_budget"`: size of the budget.
    assigned: Option<f64>,
}

impl AccountData {
    fn into_usage(self) -> ProviderUsage {
        let c = &self.credits;
        // If balance is missing, it is *unknown* -- not 0 (otherwise the tray icon would turn red).
        let available = c.available.filter(|a| a.is_finite());
        // For a project budget, the budget is the reference total; otherwise the plan allowance.
        let (total, label) = match c.scope.as_str() {
            "project_budget" => (
                c.assigned.unwrap_or(0.0),
                trs!("Credits (Projektbudget)", "Credits (project budget)"),
            ),
            "shared_pool" => (
                c.total_plan.unwrap_or(0.0),
                trs!("Credits (Team-Pool)", "Credits (team pool)"),
            ),
            _ => (c.total_plan.unwrap_or(0.0), "Credits"),
        };
        let has_total = total.is_finite() && total > 0.0;

        // `match` on a tuple: all combinations of "balance known?" and
        // "reference total present?" handled in one place.
        let mut detail = match (available, has_total) {
            (Some(a), true) if a > total => {
                // With extra credits, the balance exceeds the plan.
                tr!(
                    "{} übrig (Plan: {})",
                    "{} left (plan: {})",
                    format_number(a),
                    format_number(total)
                )
            }
            (Some(a), true) => tr!(
                "{} von {} übrig",
                "{} of {} left",
                format_number(a),
                format_number(total)
            ),
            // Without a reference total (e.g. subscription ended with leftover credits), at least show the balance.
            (Some(a), false) => tr!("{} übrig", "{} left", format_number(a)),
            (None, true) => tr!(
                "Guthaben unbekannt (Plan: {})",
                "Balance unknown (plan: {})",
                format_number(total)
            ),
            (None, false) => trs!("Guthaben unbekannt", "Balance unknown").to_string(),
        };
        if c.has_extra_credits {
            detail.push_str(trs!(" · inkl. Extra-Credits", " · incl. extra credits"));
        }

        let window = UsageWindow {
            group: None,
            label: label.to_string(),
            // Only compute a fraction when both balance *and* reference total are known.
            // Balances above the plan (extra credits) are capped at 100%.
            remaining_fraction: match (available, has_total) {
                (Some(a), true) => Some((a / total).clamp(0.0, 1.0)),
                _ => None,
            },
            // The endpoint does not provide a date for the next credit grant.
            resets_at: None,
            detail: Some(detail),
            amount: None,
            collapsed: false,
        };

        // Empty names (e.g. "") count as missing.
        let product = self
            .plan
            .product_name
            .as_deref()
            .map(str::trim)
            // Only harmless-looking names (no arbitrary server text in the panel).
            .and_then(plan_name);
        let plan = product.or_else(|| plan_name(&self.plan.tier));

        ProviderUsage {
            extra: None,
            plan,
            source: Some("Magnific API".to_string()),
            windows: vec![window],
        }
    }
}

/// Whole number formatted with thousands separator (e.g. 14500.0 -> "14.500"); negative -> "0".
fn format_number(value: f64) -> String {
    let n = if value.is_finite() && value > 0.0 {
        value.round() as u64
    } else {
        0
    };
    let digits = n.to_string();
    let mut out = String::new();
    // Thousands separator: German "1.450", English "1,450".
    let separator = match crate::i18n::current() {
        crate::i18n::Lang::De => '.',
        crate::i18n::Lang::En => ',',
    };
    // Groups of three from the right: insert a separator before each group except the first.
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(separator);
        }
        out.push(ch);
    }
    out
}

/// Magnific keys have no fixed prefix: use the shared check (characters, length,
/// reject known formats from other providers), see `common::validate_api_key`.
fn validate_key(key: &str) -> Result<&str> {
    super::common::validate_api_key(key, &[])
}
#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> ProviderUsage {
        serde_json::from_str::<AccountResponse>(json)
            .unwrap()
            .data
            .into_usage()
    }

    #[test]
    fn personal_plan() {
        let usage = parse(
            r#"{"data": {
                "plan": {"tier": "premium", "is_paid_plan": true, "product_name": "Premium+"},
                "credits": {"available": 1450, "total_plan": 4000, "spent": 2550,
                            "has_extra_credits": false, "scope": "personal"},
                "profile": {"email": "x@example.com"}, "granted_permissions": []
            }}"#,
        );
        assert_eq!(usage.plan.as_deref(), Some("Premium+"));
        let w = &usage.windows[0];
        assert_eq!(w.label, "Credits");
        assert!((w.remaining_fraction.unwrap() - 0.3625).abs() < 1e-9);
        assert_eq!(w.detail.as_deref(), Some("1.450 von 4.000 übrig"));
        assert!(w.resets_at.is_none());
    }

    #[test]
    fn extra_credits_and_pool() {
        let usage = parse(
            r#"{"data": {
                "plan": {"tier": "business", "is_paid_plan": true},
                "credits": {"available": 120000, "total_plan": 100000, "spent": 0,
                            "has_extra_credits": true, "scope": "shared_pool"},
                "profile": {}, "granted_permissions": []
            }}"#,
        );
        assert_eq!(usage.plan.as_deref(), Some("Business"));
        let w = &usage.windows[0];
        assert_eq!(w.label, "Credits (Team-Pool)");
        assert_eq!(w.remaining_fraction, Some(1.0));
        assert_eq!(
            w.detail.as_deref(),
            Some("120.000 übrig (Plan: 100.000) · inkl. Extra-Credits")
        );
    }

    #[test]
    fn project_budget_uses_assigned() {
        let usage = parse(
            r#"{"data": {
                "plan": {"tier": "enterprise", "is_paid_plan": true},
                "credits": {"available": 250, "total_plan": 0, "spent": 0, "assigned": 1000,
                            "consumed": 750, "has_extra_credits": false, "scope": "project_budget"},
                "profile": {}, "granted_permissions": []
            }}"#,
        );
        let w = &usage.windows[0];
        assert_eq!(w.label, "Credits (Projektbudget)");
        assert!((w.remaining_fraction.unwrap() - 0.25).abs() < 1e-9);
    }

    #[test]
    fn zero_plan_is_unknown() {
        let usage = parse(
            r#"{"data": {
                "plan": {"tier": "free", "is_paid_plan": false},
                "credits": {"available": 0, "total_plan": 0, "spent": 0,
                            "has_extra_credits": false, "scope": "personal"},
                "profile": {}, "granted_permissions": []
            }}"#,
        );
        assert_eq!(usage.windows[0].remaining_fraction, None);
        assert_eq!(usage.windows[0].detail.as_deref(), Some("0 übrig"));
    }

    #[test]
    fn leftover_credits_without_plan_and_nulls() {
        // Subscription ended, leftover credits present, total_plan is null: no crash, balance shown.
        let usage = parse(
            r#"{"data": {
                "plan": {"tier": "free", "is_paid_plan": false, "product_name": ""},
                "credits": {"available": 5000, "total_plan": null, "spent": 0,
                            "has_extra_credits": true, "scope": "personal"},
                "profile": {}, "granted_permissions": []
            }}"#,
        );
        assert_eq!(usage.plan.as_deref(), Some("Free"));
        assert_eq!(usage.windows[0].remaining_fraction, None);
        assert_eq!(
            usage.windows[0].detail.as_deref(),
            Some("5.000 übrig · inkl. Extra-Credits")
        );
    }

    #[test]
    fn missing_balance_is_unknown_not_zero() {
        // `available: null` must not appear as 0% (red).
        let usage = parse(
            r#"{"data": {
                "plan": {"tier": "premium", "is_paid_plan": true},
                "credits": {"available": null, "total_plan": 4000, "spent": 0,
                            "has_extra_credits": false, "scope": "personal"},
                "profile": {}, "granted_permissions": []
            }}"#,
        );
        assert_eq!(usage.windows[0].remaining_fraction, None);
        assert_eq!(
            usage.windows[0].detail.as_deref(),
            Some("Guthaben unbekannt (Plan: 4.000)")
        );
    }

    #[test]
    fn project_budget_without_assigned() {
        let usage = parse(
            r#"{"data": {
                "plan": {"tier": "enterprise", "is_paid_plan": true},
                "credits": {"available": 300, "total_plan": 100000, "spent": 0,
                            "has_extra_credits": false, "scope": "project_budget"},
                "profile": {}, "granted_permissions": []
            }}"#,
        );
        // Label stays "project budget", do not fall back to the team pool as reference total.
        assert_eq!(usage.windows[0].label, "Credits (Projektbudget)");
        assert_eq!(usage.windows[0].remaining_fraction, None);
    }

    #[test]
    fn numbers_and_codes() {
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(999.0), "999");
        assert_eq!(format_number(1450.4), "1.450");
        assert_eq!(format_number(1234567.0), "1.234.567");
        assert_eq!(format_number(-3.0), "0");
        assert_eq!(
            forbidden_reason(Some("subscription_required")),
            "bezahltes Magnific-Abo erforderlich"
        );
        assert_eq!(
            forbidden_reason(Some("<script>")),
            "kein Zugriff auf das Konto"
        );
        assert_eq!(forbidden_reason(None), "kein Zugriff auf das Konto");
    }

    #[test]
    fn key_format() {
        // Fabricated value, not a real key.
        assert_eq!(validate_key("  abcdef123456 ").unwrap(), "abcdef123456");
        assert!(validate_key("kurz").is_err());
        assert!(validate_key("abc def 123456").is_err());
        // Fabricated credentials from other providers are rejected.
        assert!(validate_key("hf_abcdefgh12345678").is_err());
        assert!(validate_key("sk-ant-sid01-abcdefgh").is_err());
        assert!(validate_key("sk-proj-abcdefgh1234").is_err());
    }
}
