//! GitHub Copilot: monatlicher Verbrauch an AI-Credits (bzw. Premium Requests
//! bei Legacy-Plänen).
//!
//! UNGETESTET mit echtem Konto – gebaut nach der offiziellen GitHub-Doku (Stand Dez. 2026):
//! - https://docs.github.com/en/rest/users/users#get-the-authenticated-user
//! - https://docs.github.com/en/rest/billing/usage
//!
//! Ablauf in zwei Schritten (beide rein lesend):
//! 1. `GET https://api.github.com/user` liefert den Benutzernamen (`login`).
//! 2. `GET https://api.github.com/users/{login}/settings/billing/{kind}/usage?year=YYYY&month=M`
//!    (aktuelles UTC-Jahr und aktueller UTC-Monat). `kind` ist normalerweise
//!    `ai_credit`; für Legacy-Pläne (`pro-legacy`, `pro+-legacy`) stattdessen
//!    `premium_request`.
//!
//! Authentifizierung & Header:
//! - `Authorization: Bearer <token>` (`github_pat_…` oder `ghp_…`),
//!   `Accept: application/vnd.github+json`, `X-GitHub-Api-Version: 2026-03-10`.
//! - Ein Fine-grained Personal Access Token braucht das Konto-Recht „Plan“
//!   (read-only / nur lesend).
//! - Wichtig: Über eine Organisation oder ein Enterprise bezahlte Copilot-Sitze
//!   werden von dieser persönlichen User-Billing-API nicht abgedeckt – sie liefert
//!   nur Daten für selbst bezahlte Einzelabos.
//!
//! Antwort & Kontingent:
//! - `usageItems`: Liste mit `grossQuantity` und `unitType` (`ai-credits` bzw.
//!   `requests`). Verbrauchte Menge = Summe von `grossQuantity` aller passenden
//!   Einträge.
//! - Enthaltene Monatskontingente (Einstellung in `config.toml` unter
//!   `[providers.copilot]` über `plan` bzw. `monthly_limit` als Überschreibung):
//!   `pro` = 1.500, `pro+` = 7.000, `max` = 20.000 AI-Credits; Legacy:
//!   `pro-legacy` = 300, `pro+-legacy` = 1.500 Premium Requests; `free` = unbekannt.
//! - Reset jeweils am 1. des Folgemonats um 00:00:00 UTC.
//! - Fehler: 401 = Token ungültig/abgelaufen, 403 = Recht „Plan: read“ fehlt,
//!   404 = keine Abrechnungsdaten (nur für selbst bezahlte Copilot-Abos),
//!   429 = zu viele Anfragen.

use anyhow::{Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Datelike, TimeZone, Utc};
use reqwest::StatusCode;
use serde::Deserialize;

use super::common::{check_status, format_number, load_key, unreachable, validate_api_key};
use super::{Provider, http_client, read_json_limited};
use crate::config::Config;
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const HOST: &str = "api.github.com";
const USER_URL: &str = "https://api.github.com/user";
const API_VERSION: &str = "2026-03-10";

/// Der im Anmelde-Menü eingetragene GitHub-Token (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "github-copilot-token",
    validate: validate_token,
};

/// Bekannte Copilot-Pläne aus der Konfiguration (`[providers.copilot] plan = …`).
/// `Copy` erlaubt das einfache Weitergeben als Wert ohne `.clone()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    Pro,
    ProPlus,
    Max,
    ProLegacy,
    ProPlusLegacy,
    Free,
}

impl Plan {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pro" => Some(Self::Pro),
            "pro+" | "pro-plus" | "pro_plus" | "pro plus" => Some(Self::ProPlus),
            "max" => Some(Self::Max),
            "pro-legacy" | "pro_legacy" | "pro legacy" => Some(Self::ProLegacy),
            "pro+-legacy" | "pro+_legacy" | "pro+ legacy" | "pro-plus-legacy" => {
                Some(Self::ProPlusLegacy)
            }
            "free" => Some(Self::Free),
            _ => None,
        }
    }

    fn is_legacy(self) -> bool {
        matches!(self, Self::ProLegacy | Self::ProPlusLegacy)
    }

    fn display_name(self) -> &'static str {
        match self {
            Self::Pro => "Pro",
            Self::ProPlus => "Pro+",
            Self::Max => "Max",
            Self::ProLegacy => "Pro (Legacy)",
            Self::ProPlusLegacy => "Pro+ (Legacy)",
            Self::Free => "Free",
        }
    }

    /// Offiziell enthaltenes Monatskontingent (AI-Credits bzw. Premium Requests).
    fn included_limit(self) -> Option<f64> {
        match self {
            Self::Pro => Some(1_500.0),
            Self::ProPlus => Some(7_000.0),
            Self::Max => Some(20_000.0),
            Self::ProLegacy => Some(300.0),
            Self::ProPlusLegacy => Some(1_500.0),
            Self::Free => None,
        }
    }
}

pub struct Copilot {
    http: reqwest::Client,
    plan: Option<Plan>,
    monthly_limit: Option<f64>,
}

impl Copilot {
    /// Liest `[providers.copilot]` (`plan` und `monthly_limit`) aus der Konfiguration.
    pub fn from_config(config: &Config) -> Self {
        let cfg = config.providers.get("copilot");
        let plan = cfg.and_then(|p| p.plan.as_deref()).and_then(Plan::parse);
        let monthly_limit = cfg
            .and_then(|p| p.monthly_limit)
            .filter(|limit| limit.is_finite() && *limit > 0.0);
        Copilot {
            http: http_client(),
            plan,
            monthly_limit,
        }
    }

    fn effective_limit(&self) -> Option<f64> {
        self.monthly_limit
            .or_else(|| self.plan.and_then(Plan::included_limit))
    }

    fn is_legacy(&self) -> bool {
        self.plan.is_some_and(Plan::is_legacy)
    }

    async fn get_github(&self, url: &str, token: &str) -> Result<reqwest::Response> {
        self.http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .send()
            .await
            .map_err(|_| unreachable(HOST))
    }
}

#[async_trait]
impl Provider for Copilot {
    fn id(&self) -> &str {
        "copilot"
    }

    fn display_name(&self) -> &str {
        "GitHub Copilot"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let token = load_key(&SECRET).await?;

        // Schritt 1: Benutzernamen des angemeldeten Kontos abfragen.
        let user_response = self.get_github(USER_URL, &token).await?;
        check_response_status(user_response.status(), false)?;
        let user: UserResponse = read_json_limited(user_response).await?;
        // Vor dem Einsetzen in den URL-Pfad streng prüfen (keine Pfad-Manipulation).
        let login = validate_login(user.login.as_deref().unwrap_or(""))?;

        // Schritt 2: Monatsverbrauch über die User-Billing-API laden.
        let now = Utc::now();
        let legacy = self.is_legacy();
        let url = usage_url(login, legacy, now);
        let usage_response = self.get_github(&url, &token).await?;
        check_response_status(usage_response.status(), true)?;
        let body: UsageResponse = read_json_limited(usage_response).await?;

        Ok(body.into_usage(self.plan, self.effective_limit(), now))
    }
}

/// GitHub-Fehlercodes auf eigene, feste Meldungen abbilden (nie Servertext anzeigen).
fn check_response_status(status: StatusCode, billing_endpoint: bool) -> Result<()> {
    match status {
        StatusCode::UNAUTHORIZED => bail!(tr!(
            "Token ungültig oder abgelaufen (401)",
            "Token invalid or expired (401)"
        )),
        StatusCode::FORBIDDEN => bail!(tr!(
            "Token ohne Recht „Plan: read“ (403)",
            "Token lacks “Plan: read” permission (403)"
        )),
        StatusCode::NOT_FOUND if billing_endpoint => bail!(tr!(
            "keine Abrechnungsdaten – nur für selbst bezahlte Copilot-Abos (404)",
            "no billing data – only for personally paid Copilot plans (404)"
        )),
        s => check_status(s, HOST),
    }
}

/// Prüft den Benutzernamen aus `/user`: 1 bis 39 Zeichen aus `[A-Za-z0-9-]`.
fn validate_login(login: &str) -> Result<&str> {
    let valid = !login.is_empty()
        && login.len() <= 39
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !valid {
        bail!(tr!(
            "Ungültiger GitHub-Benutzername in der Antwort",
            "Invalid GitHub username in response"
        ));
    }
    Ok(login)
}

fn usage_url(login: &str, legacy: bool, now: DateTime<Utc>) -> String {
    let kind = if legacy {
        "premium_request"
    } else {
        "ai_credit"
    };
    format!(
        "https://api.github.com/users/{login}/settings/billing/{kind}/usage?year={}&month={}",
        now.year(),
        now.month()
    )
}

/// Erster Tag des nächsten Monats um 00:00:00 UTC (monatlicher Reset).
fn next_month_start(now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let (year, month) = if now.month() == 12 {
        (now.year().checked_add(1)?, 1)
    } else {
        (now.year(), now.month() + 1)
    };
    // `.single()` wandelt das `chrono`-Ergebnis in `Option` (UTC hat keine Zeitumstellung).
    Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0).single()
}

/// Passt `unitType` zum erwarteten Einheitentyp? Fehlt `unitType`, zählt der Eintrag mit.
fn matches_unit(unit_type: Option<&str>, expected: &str) -> bool {
    match unit_type.map(str::trim).filter(|u| !u.is_empty()) {
        Some(unit) => unit.eq_ignore_ascii_case(expected),
        None => true,
    }
}

// ---------------------------------------------------------------------------
// Antwortformate (laut offizieller GitHub-Doku)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UserResponse {
    login: Option<String>,
}

/// `rename_all = "camelCase"` übersetzt JSON-Namen wie `usageItems` auf Rust-`snake_case`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageResponse {
    #[serde(default)]
    usage_items: Option<Vec<UsageItem>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageItem {
    #[serde(default)]
    unit_type: Option<String>,
    #[serde(default)]
    gross_quantity: Option<f64>,
}

impl UsageResponse {
    fn into_usage(
        self,
        plan: Option<Plan>,
        limit: Option<f64>,
        now: DateTime<Utc>,
    ) -> ProviderUsage {
        let legacy = plan.is_some_and(Plan::is_legacy);
        let expected_unit = if legacy { "requests" } else { "ai-credits" };
        // Fehlt `usageItems` ganz, ist der Verbrauch unbekannt (nicht 0). Eine leere
        // Liste heißt "noch nichts verbraucht". Hat ein passender Eintrag keine gültige
        // Menge, ist die Summe nicht verlässlich: dann ebenfalls unbekannt.
        // `collect::<Option<Vec<_>>>()` ergibt `None`, sobald ein Element `None` ist.
        let used: Option<f64> = self.usage_items.and_then(|items| {
            items
                .into_iter()
                .filter(|item| matches_unit(item.unit_type.as_deref(), expected_unit))
                .map(|item| item.gross_quantity.filter(|q| q.is_finite() && *q >= 0.0))
                .collect::<Option<Vec<f64>>>()
                .map(|quantities| quantities.iter().sum::<f64>())
                .filter(|sum| sum.is_finite())
        });

        let limit = limit.filter(|l| l.is_finite() && *l > 0.0);
        let remaining_fraction = match (used, limit) {
            (Some(u), Some(l)) => Some((1.0 - u / l).clamp(0.0, 1.0)),
            _ => None,
        };

        let detail = match (used, limit) {
            (Some(u), Some(l)) => tr!(
                "{} von {} verbraucht",
                "{} of {} used",
                format_number(u),
                format_number(l)
            ),
            (Some(u), None) if plan == Some(Plan::Free) => {
                tr!("{} verbraucht", "{} used", format_number(u))
            }
            (Some(u), None) => tr!(
                "{} verbraucht – Plan in der Konfiguration angeben",
                "{} used – set your plan in the configuration",
                format_number(u)
            ),
            (None, _) => trs!("Verbrauch unbekannt", "Usage unknown").to_string(),
        };

        let label = if legacy {
            trs!("Premium Requests (Monat)", "Premium requests (month)")
        } else {
            trs!("AI-Credits (Monat)", "AI credits (month)")
        };

        ProviderUsage {
            plan: plan.map(|p| p.display_name().to_string()),
            source: Some("GitHub Billing API".to_string()),
            windows: vec![UsageWindow {
                group: None,
                label: label.to_string(),
                remaining_fraction,
                resets_at: next_month_start(now),
                detail: Some(detail),
                collapsed: false,
            }],
        }
    }
}

/// GitHub-Tokens beginnen mit `github_pat_` (fine-grained) oder `ghp_` (klassisch).
fn validate_token(key: &str) -> Result<&str> {
    validate_api_key(key, &["github_pat_", "ghp_"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(
        json: &str,
        plan: Option<Plan>,
        limit: Option<f64>,
        now: DateTime<Utc>,
    ) -> ProviderUsage {
        serde_json::from_str::<UsageResponse>(json)
            .unwrap()
            .into_usage(plan, limit, now)
    }

    #[test]
    fn ai_credits_example_sum_and_year_boundary_reset() {
        // Beispiel an der offiziellen GitHub-Doku orientiert; Dezember -> Januar.
        let now = Utc.with_ymd_and_hms(2026, 12, 20, 15, 0, 0).unwrap();
        let json = r#"{
            "timePeriod": {"year": 2026, "month": 12},
            "user": "octocat",
            "usageItems": [
                {
                    "product": "Copilot AI Credits",
                    "sku": "AI Credit",
                    "model": "GPT-5",
                    "unitType": "ai-credits",
                    "pricePerUnit": 0.01,
                    "grossQuantity": 100,
                    "grossAmount": 1,
                    "discountQuantity": 0,
                    "discountAmount": 0,
                    "netQuantity": 100,
                    "netAmount": 1
                },
                {
                    "product": "Copilot AI Credits",
                    "unitType": "ai-credits",
                    "grossQuantity": 20.4
                },
                {
                    "product": "Actions",
                    "unitType": "minutes",
                    "grossQuantity": 999
                },
                {
                    "grossQuantity": 3
                }
            ]
        }"#;

        let usage = parse(json, Some(Plan::Pro), Plan::Pro.included_limit(), now);
        assert_eq!(usage.plan.as_deref(), Some("Pro"));
        assert_eq!(usage.source.as_deref(), Some("GitHub Billing API"));
        let w = &usage.windows[0];
        assert_eq!(w.label, "AI-Credits (Monat)");
        assert!((w.remaining_fraction.unwrap() - (1.0 - 123.4 / 1500.0)).abs() < 1e-9);
        assert_eq!(w.detail.as_deref(), Some("123 von 1.500 verbraucht"));
        assert_eq!(
            w.resets_at.unwrap().to_rfc3339(),
            "2027-01-01T00:00:00+00:00"
        );
    }

    #[test]
    fn legacy_premium_requests_example() {
        let now = Utc.with_ymd_and_hms(2026, 3, 15, 10, 0, 0).unwrap();
        let json = r#"{
            "timePeriod": {"year": 2026, "month": 3},
            "user": "octocat",
            "usageItems": [
                {
                    "product": "Copilot",
                    "unitType": "requests",
                    "grossQuantity": 75
                },
                {
                    "product": "Copilot AI Credits",
                    "unitType": "ai-credits",
                    "grossQuantity": 500
                }
            ]
        }"#;

        let usage = parse(
            json,
            Some(Plan::ProLegacy),
            Plan::ProLegacy.included_limit(),
            now,
        );
        assert_eq!(usage.plan.as_deref(), Some("Pro (Legacy)"));
        let w = &usage.windows[0];
        assert_eq!(w.label, "Premium Requests (Monat)");
        assert!((w.remaining_fraction.unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(w.detail.as_deref(), Some("75 von 300 verbraucht"));
        assert_eq!(
            w.resets_at.unwrap().to_rfc3339(),
            "2026-04-01T00:00:00+00:00"
        );
    }

    #[test]
    fn no_plan_free_and_limit_override() {
        let now = Utc.with_ymd_and_hms(2026, 5, 10, 12, 0, 0).unwrap();
        let json = r#"{"usageItems": [{"unitType": "ai-credits", "grossQuantity": 123}]}"#;

        // Kein Plan konfiguriert -> kein Anteil, Hinweis auf Konfiguration.
        let no_plan = parse(json, None, None, now);
        assert_eq!(no_plan.plan, None);
        assert_eq!(no_plan.windows[0].remaining_fraction, None);
        assert_eq!(
            no_plan.windows[0].detail.as_deref(),
            Some("123 verbraucht – Plan in der Konfiguration angeben")
        );

        // Free -> Limit unbekannt, aber kein Hinweis mehr, einen Plan einzutragen.
        let free = parse(json, Some(Plan::Free), None, now);
        assert_eq!(free.plan.as_deref(), Some("Free"));
        assert_eq!(free.windows[0].remaining_fraction, None);
        assert_eq!(free.windows[0].detail.as_deref(), Some("123 verbraucht"));

        // Überziehung -> auf 0.0 begrenzt.
        let over = parse(
            r#"{"usageItems": [{"unitType": "ai-credits", "grossQuantity": 2000}]}"#,
            Some(Plan::Pro),
            Plan::Pro.included_limit(),
            now,
        );
        assert_eq!(over.windows[0].remaining_fraction, Some(0.0));
        assert_eq!(
            over.windows[0].detail.as_deref(),
            Some("2.000 von 1.500 verbraucht")
        );

        // `monthly_limit` aus der Konfiguration überschreibt das Plankontingent.
        let cfg: Config = toml::from_str(
            r#"
            [providers.copilot]
            plan = "pro"
            monthly_limit = 2500.0
            "#,
        )
        .unwrap();
        let provider = Copilot::from_config(&cfg);
        assert_eq!(provider.plan, Some(Plan::Pro));
        assert_eq!(provider.effective_limit(), Some(2500.0));
    }

    #[test]
    fn empty_missing_and_invalid_values() {
        let now = Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap();

        // Leere Liste zu Monatsbeginn = 0 verbraucht (100 % übrig).
        let empty = parse(
            r#"{"usageItems": []}"#,
            Some(Plan::Pro),
            Plan::Pro.included_limit(),
            now,
        );
        assert_eq!(empty.windows[0].remaining_fraction, Some(1.0));
        assert_eq!(
            empty.windows[0].detail.as_deref(),
            Some("0 von 1.500 verbraucht")
        );

        // Fehlendes `usageItems` (z. B. Fehler-Envelope) -> unbekannt, nicht 0 %.
        let missing = parse(
            r#"{"message": "Not Found"}"#,
            Some(Plan::Pro),
            Plan::Pro.included_limit(),
            now,
        );
        assert_eq!(missing.windows[0].remaining_fraction, None);
        assert_eq!(
            missing.windows[0].detail.as_deref(),
            Some("Verbrauch unbekannt")
        );

        // Ungültige (negative/fehlende) Einzelwerte: Summe nicht verlässlich -> unbekannt
        // (vorher wurden sie ignoriert und ergaben fälschlich 100 % Rest).
        let negative = parse(
            r#"{"usageItems": [{"unitType": "ai-credits", "grossQuantity": -50}, {"unitType": "ai-credits"}]}"#,
            Some(Plan::Pro),
            Plan::Pro.included_limit(),
            now,
        );
        assert_eq!(negative.windows[0].remaining_fraction, None);
        assert_eq!(
            negative.windows[0].detail.as_deref(),
            Some("Verbrauch unbekannt")
        );
    }

    #[test]
    fn error_status_mapping() {
        assert!(check_response_status(StatusCode::OK, true).is_ok());
        assert_eq!(
            check_response_status(StatusCode::UNAUTHORIZED, true)
                .unwrap_err()
                .to_string(),
            "Token ungültig oder abgelaufen (401)"
        );
        assert_eq!(
            check_response_status(StatusCode::FORBIDDEN, true)
                .unwrap_err()
                .to_string(),
            "Token ohne Recht „Plan: read“ (403)"
        );
        assert_eq!(
            check_response_status(StatusCode::NOT_FOUND, true)
                .unwrap_err()
                .to_string(),
            "keine Abrechnungsdaten – nur für selbst bezahlte Copilot-Abos (404)"
        );
        assert!(
            check_response_status(StatusCode::NOT_FOUND, false)
                .unwrap_err()
                .to_string()
                .contains("api.github.com")
        );
    }

    #[test]
    fn plan_parsing_and_urls() {
        assert_eq!(Plan::parse("pro"), Some(Plan::Pro));
        assert_eq!(Plan::parse(" Pro+ "), Some(Plan::ProPlus));
        assert_eq!(Plan::parse("MAX"), Some(Plan::Max));
        assert_eq!(Plan::parse("pro-legacy"), Some(Plan::ProLegacy));
        assert_eq!(Plan::parse("pro+-legacy"), Some(Plan::ProPlusLegacy));
        assert_eq!(Plan::parse("free"), Some(Plan::Free));
        assert_eq!(Plan::parse("enterprise"), None);
        assert_eq!(Plan::parse(""), None);

        assert_eq!(Plan::Pro.included_limit(), Some(1_500.0));
        assert_eq!(Plan::ProPlus.included_limit(), Some(7_000.0));
        assert_eq!(Plan::Max.included_limit(), Some(20_000.0));
        assert_eq!(Plan::ProLegacy.included_limit(), Some(300.0));
        assert_eq!(Plan::ProPlusLegacy.included_limit(), Some(1_500.0));
        assert_eq!(Plan::Free.included_limit(), None);

        assert_eq!(Plan::Pro.display_name(), "Pro");
        assert_eq!(Plan::ProPlus.display_name(), "Pro+");
        assert_eq!(Plan::Max.display_name(), "Max");
        assert_eq!(Plan::ProLegacy.display_name(), "Pro (Legacy)");
        assert_eq!(Plan::ProPlusLegacy.display_name(), "Pro+ (Legacy)");

        let date = Utc.with_ymd_and_hms(2026, 3, 5, 8, 0, 0).unwrap();
        assert_eq!(
            usage_url("octocat", false, date),
            "https://api.github.com/users/octocat/settings/billing/ai_credit/usage?year=2026&month=3"
        );
        assert_eq!(
            usage_url("octocat", true, date),
            "https://api.github.com/users/octocat/settings/billing/premium_request/usage?year=2026&month=3"
        );
    }

    #[test]
    fn login_validation() {
        assert_eq!(validate_login("octocat").unwrap(), "octocat");
        assert_eq!(validate_login("a").unwrap(), "a");
        assert_eq!(validate_login("User-123").unwrap(), "User-123");
        let max_len = "a".repeat(39);
        assert_eq!(validate_login(&max_len).unwrap(), max_len.as_str());

        assert!(validate_login("").is_err());
        assert!(validate_login(&"a".repeat(40)).is_err());
        assert!(validate_login("foo/bar").is_err());
        assert!(validate_login("../admin").is_err());
        assert!(validate_login("foo?bar=1").is_err());
        assert!(validate_login("foo bar").is_err());
        assert!(validate_login("user_name").is_err());
        assert!(validate_login("üser").is_err());
    }

    #[test]
    fn token_validation() {
        // Erfundene Werte, keine echten Tokens.
        assert_eq!(
            validate_token(" github_pat_1234567890abcdef ").unwrap(),
            "github_pat_1234567890abcdef"
        );
        assert_eq!(
            validate_token("ghp_1234567890abcdef").unwrap(),
            "ghp_1234567890abcdef"
        );
        assert!(validate_token("gho_1234567890abcdef").is_err());
        assert!(validate_token("hf_1234567890abcdef").is_err());
        assert!(validate_token("sk-1234567890abcdef").is_err());
        assert!(validate_token("ghp_").is_err());
        assert!(validate_token("github_pat_foo bar").is_err());
    }
}
