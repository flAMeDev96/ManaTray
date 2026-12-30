//! Muse Code (Meta) via the official Muse CLI.
//!
//! UNTESTED with a real account – built from sample output in the tests of the
//! open-source tool "usage" (github.com/aqua5230/usage, as of Dec 2026):
//! `muse usage --json` (Muse 1.4.13+) reports the allowance using the CLI's own
//! login and without a model call.
//!
//! Output: `allowance` with `tier`, `window` (5 hours) and `weekly`, each with
//! `usedPercent` and `resetsAtMs` (Unix milliseconds). Without an allowance,
//! `reason` says why: "no_allowance", "api_key", "server_sent_no_usage".
//!
//! The web endpoint used by other tools is deliberately avoided: it creates an
//! API key with every request, and ManaTray only reads.

use std::path::PathBuf;

use anyhow::{Result, bail};
use async_trait::async_trait;
use serde::Deserialize;

use super::cli_tool::{UsageCli, UsageOutput};
use super::common::{from_millis, plan_name, remaining_from_used_percent};
use super::{NotConfigured, Provider};
use crate::model::{ProviderUsage, UsageWindow};

pub struct Muse {
    cli: UsageCli,
}

impl Default for Muse {
    fn default() -> Self {
        Muse {
            cli: UsageCli::new("muse", (1, 4, 13), locations),
        }
    }
}

/// The official installer (dev.meta.ai/install.ps1) puts a `muse.cmd` into
/// `%LOCALAPPDATA%\Programs\muse`, which starts the real program next to it:
/// `muse-bin-<version>.exe`. Newest first, because old versions can remain.
#[cfg(windows)]
fn locations() -> Vec<PathBuf> {
    use std::time::SystemTime;

    let Some(dir) = dirs::data_local_dir()
        .map(|d| d.join("Programs").join("muse"))
        .filter(|dir| crate::platform::is_local_path(dir))
    else {
        return Vec::new();
    };
    let mut found: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("muse-bin-") && crate::platform::is_program(&entry.path())
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    found.into_iter().map(|(_, path)| path).collect()
}

#[cfg(unix)]
fn locations() -> Vec<PathBuf> {
    Vec::new()
}

#[async_trait]
impl Provider for Muse {
    fn id(&self) -> &str {
        "muse"
    }

    fn display_name(&self) -> &str {
        "Muse Code"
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
struct Output {
    allowance: Option<Allowance>,
    reason: Option<String>,
}

#[derive(Deserialize)]
struct Allowance {
    tier: Option<String>,
    window: Option<Limit>,
    weekly: Option<Limit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limit {
    used_percent: Option<f64>,
    resets_at_ms: Option<f64>,
}

impl Limit {
    fn into_window(self, label: &str) -> UsageWindow {
        UsageWindow {
            group: None,
            label: label.to_string(),
            remaining_fraction: self.used_percent.and_then(remaining_from_used_percent),
            // `as` turns out-of-range floats into the nearest limit; `from_millis`
            // then rejects implausible dates.
            resets_at: self.resets_at_ms.and_then(|ms| from_millis(ms as i64)),
            detail: None,
            amount: None,
            collapsed: false,
        }
    }
}

fn no_data() -> anyhow::Error {
    anyhow::anyhow!(tr!(
        "Muse meldet gerade keine Kontingentdaten",
        "Muse reports no quota data right now"
    ))
}

impl UsageOutput for Output {
    /// Every field is optional, so any JSON object would parse.
    fn recognized(&self) -> bool {
        let has_window = |a: &Allowance| a.window.is_some() || a.weekly.is_some();
        self.allowance.as_ref().is_some_and(has_window)
            || matches!(
                self.reason.as_deref(),
                Some("no_allowance" | "api_key" | "server_sent_no_usage")
            )
    }
}

impl Output {
    fn into_usage(self) -> Result<ProviderUsage> {
        let Some(allowance) = self.allowance else {
            let not_configured = match self.reason.as_deref() {
                Some("no_allowance") => {
                    trs!(
                        "kein aktives Muse-Code-Abo",
                        "No active Muse Code subscription"
                    )
                }
                Some("api_key") => trs!(
                    "Muse nutzt einen API-Key statt eines Abos",
                    "Muse uses an API key instead of a subscription"
                ),
                _ => bail!(no_data()),
            };
            return Err(NotConfigured(not_configured).into());
        };
        let windows: Vec<UsageWindow> = [
            allowance
                .window
                .map(|w| w.into_window(trs!("5 Stunden", "5 hours"))),
            allowance
                .weekly
                .map(|w| w.into_window(trs!("Woche", "Week"))),
        ]
        .into_iter()
        .flatten()
        .collect();
        if windows.is_empty() {
            bail!(no_data());
        }
        // "Muse Code Everyday Usage" -> "Everyday"
        let plan = allowance.tier.as_deref().and_then(|tier| {
            let name = tier.trim();
            let name = name.strip_prefix("Muse Code ").unwrap_or(name);
            plan_name(name.strip_suffix(" Usage").unwrap_or(name))
        });
        Ok(ProviderUsage {
            plan,
            source: Some("Muse CLI".to_string()),
            windows,
            extra: None,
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
    fn both_windows() {
        let usage = parse(
            r#"{"schemaVersion":1,"allowance":{"tier":"Muse Code Everyday Usage",
                "window":{"usedPercent":25,"resetsAtMs":1798000000000},
                "weekly":{"usedPercent":104,"resetsAtMs":1798400000000},
                "asOfMs":1797990000000,"source":"mint"},"reason":null,"hint":null}"#,
        )
        .unwrap();
        assert_eq!(usage.plan.as_deref(), Some("Everyday"));
        assert_eq!(usage.windows[0].remaining_fraction, Some(0.75));
        assert!(usage.windows[0].resets_at.is_some());
        // An exhausted window can report more than 100 %.
        assert_eq!(usage.windows[1].remaining_fraction, Some(0.0));
    }

    #[test]
    fn missing_allowance() {
        let none = |reason: &str| {
            parse(&format!(r#"{{"allowance":null,"reason":"{reason}"}}"#)).unwrap_err()
        };
        assert!(none("no_allowance").is::<NotConfigured>());
        assert!(none("api_key").is::<NotConfigured>());
        assert!(!none("server_sent_no_usage").is::<NotConfigured>());
        assert!(parse(r#"{"allowance":{}}"#).is_err());

        let recognized = |json: &str| serde_json::from_str::<Output>(json).unwrap().recognized();
        assert!(recognized(r#"{"allowance":null,"reason":"no_allowance"}"#));
        assert!(!recognized(r#"{"response":"Hallo"}"#));
        assert!(!recognized(r#"{"reason":"stop"}"#));
    }
}
