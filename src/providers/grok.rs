//! Grok (SuperGrok / X Premium) via the official Grok Build CLI.
//!
//! UNTESTED with a real account – built from the format described by CodexBar
//! (docs/grok.md, as of Dec 2026): `grok usage --json` prints the plan quota using
//! the CLI's own login and without calling a model.
//!
//! Output: `status` ("ok"; "modelEndpoint" = no plan quota), `plan`, `period`
//! ("weekly" or other), `usedPercent` (0-100), `resetsAt` (ISO 8601),
//! `payAsYouGo` (`mode`, `usedCents`) and `partialFailure` (null = complete).
//!
//! `grok usage` exists since 1.0.14. Older versions are never called with it,
//! because they would treat the words as a prompt.

use std::path::PathBuf;

use anyhow::{Result, bail};
use async_trait::async_trait;
use serde::Deserialize;

use super::cli_tool::{UsageCli, UsageOutput};
use super::common::{format_money, lenient, parse_time, plan_name, remaining_from_used_percent};
use super::{NotConfigured, Provider};
use crate::model::{ExtraUsage, ProviderUsage, UsageWindow};

pub struct Grok {
    cli: UsageCli,
}

impl Default for Grok {
    fn default() -> Self {
        Grok {
            cli: UsageCli::new("grok", (1, 0, 14), locations),
        }
    }
}

/// The official installer (x.ai/cli/install.ps1) uses `~/.grok/bin`.
fn locations() -> Vec<PathBuf> {
    dirs::home_dir()
        .map(|home| {
            home.join(".grok")
                .join("bin")
                .join(crate::platform::exe_name("grok"))
        })
        .into_iter()
        .collect()
}

#[async_trait]
impl Provider for Grok {
    fn id(&self) -> &str {
        "grok"
    }

    fn display_name(&self) -> &str {
        "Grok"
    }

    fn supports_login(&self) -> bool {
        true
    }

    fn login_command(&self) -> Option<Result<crate::login::LoginCommand>> {
        Some(self.cli.login_command())
    }

    fn configured_locally(&self) -> Option<bool> {
        // Not installed: definitely not configured. Otherwise the query decides.
        self.cli.find().is_none().then_some(false)
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        self.cli.usage::<Output>().await?.into_usage()
    }

    fn signed_in(&self) {
        self.cli.breaker.signed_in();
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    status: String,
    plan: Option<String>,
    period: Option<String>,
    used_percent: Option<f64>,
    resets_at: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pay_as_you_go: Option<PayAsYouGo>,
    /// `null` (or `false`) = complete.
    partial_failure: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PayAsYouGo {
    mode: Option<String>,
    used_cents: Option<f64>,
}

impl PayAsYouGo {
    /// Only the mode "unlimited" is known to mean "can be used". For any other
    /// mode nothing is shown rather than something wrong.
    fn into_extra(self) -> Option<ExtraUsage> {
        if self.mode.as_deref() != Some("unlimited") {
            return None;
        }
        let used = self.used_cents.filter(|c| c.is_finite() && *c >= 0.0);
        Some(ExtraUsage {
            active: Some(true),
            remaining_fraction: None,
            detail: match used {
                Some(cents) => tr!("{} genutzt", "{} used", format_money(cents / 100.0, None)),
                None => trs!("eingeschaltet", "switched on").to_string(),
            },
        })
    }
}

impl UsageOutput for Output {
    fn recognized(&self) -> bool {
        self.status == "modelEndpoint" || self.used_percent.is_some() || self.period.is_some()
    }
}

impl Output {
    fn into_usage(self) -> Result<ProviderUsage> {
        if self.status == "modelEndpoint" {
            return Err(NotConfigured(trs!(
                "kein Grok-Abo (CLI nutzt einen API-Zugang)",
                "No Grok subscription (CLI uses an API endpoint)"
            ))
            .into());
        }
        let incomplete = self.partial_failure.is_some_and(|v| v != false);
        if self.status != "ok" || incomplete {
            bail!(tr!(
                "Grok konnte das Kontingent gerade nicht abrufen",
                "Grok could not fetch the quota right now"
            ));
        }
        let label = match self.period.as_deref() {
            Some("weekly") => trs!("Woche", "Week"),
            Some("monthly") => trs!("Monat", "Month"),
            _ => trs!("Kontingent", "Quota"),
        };
        Ok(ProviderUsage {
            plan: self.plan.as_deref().and_then(plan_name),
            source: Some("Grok CLI".to_string()),
            windows: vec![UsageWindow {
                group: None,
                label: label.to_string(),
                remaining_fraction: self.used_percent.and_then(remaining_from_used_percent),
                resets_at: self.resets_at.as_deref().and_then(parse_time),
                detail: None,
                amount: None,
                collapsed: false,
            }],
            extra: self.pay_as_you_go.and_then(PayAsYouGo::into_extra),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<ProviderUsage> {
        serde_json::from_str::<Output>(json).unwrap().into_usage()
    }

    #[test]
    fn weekly_quota() {
        let usage = parse(
            r#"{"status":"ok","plan":"SuperGrok","period":"weekly","usedPercent":68.31,
                "resetsAt":"2026-12-08T01:56:22Z",
                "payAsYouGo":{"mode":"unlimited","usedCents":250},"partialFailure":null}"#,
        )
        .unwrap();
        assert_eq!(usage.plan.as_deref(), Some("SuperGrok"));
        assert_eq!(usage.windows[0].label, "Woche");
        assert_eq!(usage.windows[0].remaining_fraction, Some(0.3169));
        assert!(usage.windows[0].resets_at.is_some());
        assert_eq!(usage.extra.unwrap().detail, "2,50 USD genutzt");
    }

    #[test]
    fn no_plan_and_incomplete_answers() {
        let err = parse(r#"{"status":"modelEndpoint"}"#).unwrap_err();
        assert!(err.is::<NotConfigured>());
        assert!(parse(r#"{"status":"ok","usedPercent":5,"partialFailure":"stale"}"#).is_err());
        // Missing percentage is unknown, not 0 % or 100 %.
        let usage = parse(
            r#"{"status":"ok","payAsYouGo":{"mode":"blocked","usedCents":5},"partialFailure":false}"#,
        )
        .unwrap();
        assert_eq!(usage.windows[0].remaining_fraction, None);
        assert!(usage.extra.is_none());
        // Any other JSON with a status is not taken for quota data.
        let recognized = |json: &str| serde_json::from_str::<Output>(json).unwrap().recognized();
        assert!(recognized(r#"{"status":"modelEndpoint"}"#));
        assert!(recognized(r#"{"status":"ok","usedPercent":5}"#));
        assert!(!recognized(r#"{"status":"ok","text":"Hallo"}"#));
        // Session statistics of older versions have no `status`.
        assert!(serde_json::from_str::<Output>(r#"{"sessions":[]}"#).is_err());
    }
}
