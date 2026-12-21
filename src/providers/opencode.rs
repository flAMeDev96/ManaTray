//! OpenCode Go (subscription): 5-hour, weekly and monthly limits.
//!
//! UNTESTED with a real account – built from the official documentation
//! (https://opencode.ai/docs/go/#usage, as of Dec 2026):
//! `GET https://opencode.ai/inference/go/v1/usage` with `Authorization: Bearer <key>`.
//!
//! Key: entered in the panel, otherwise the one the OpenCode CLI stored for Go
//! (`auth.json`, entry "opencode-go", read-only).
//!
//! Response: `usage.rolling` (5 hours), `usage.weekly`, `usage.monthly`, each with
//! `status`, `percent` (used, 0-100) and `resetsAt` (ISO 8601).
//! 401 = invalid key, 403 = key without an active Go subscription.

use std::path::PathBuf;

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;

use super::common::{
    check_status, parse_time, remaining_from_used_percent, unreachable, validate_api_key_allowing,
};
use super::{NotConfigured, Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

const USAGE_URL: &str = "https://opencode.ai/inference/go/v1/usage";
const HOST: &str = "opencode.ai";

pub static SECRET: Secret = Secret {
    keyring_user: "opencode-go-api-key",
    validate: validate_key,
};

pub struct OpenCode {
    http: reqwest::Client,
}

impl Default for OpenCode {
    fn default() -> Self {
        OpenCode {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for OpenCode {
    fn id(&self) -> &str {
        "opencode"
    }

    fn display_name(&self) -> &str {
        "OpenCode Go"
    }

    fn configured_locally(&self) -> Option<bool> {
        Some(find_key().ok()?.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        // Credential Manager and files block briefly: run on their own thread.
        let Some((key, source)) = tokio::task::spawn_blocking(find_key).await?? else {
            return Err(NotConfigured(trs!(
                "nicht angemeldet (kein API-Key eingetragen)",
                "Not signed in (no API key set)"
            ))
            .into());
        };
        let response = self
            .http
            .get(USAGE_URL)
            .bearer_auth(&key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unreachable(HOST))?;
        if response.status() == StatusCode::FORBIDDEN {
            bail!(tr!(
                "kein aktives OpenCode-Go-Abo für diesen Key (403)",
                "no active OpenCode Go subscription for this key (403)"
            ));
        }
        check_status(response.status(), HOST)?;
        let body: UsageResponse = read_json_limited(response).await?;
        body.into_usage(source)
    }
}

/// Key and where it came from (shown on the card).
fn find_key() -> Result<Option<(String, &'static str)>> {
    if let Some(key) = SECRET.load()? {
        return Ok(Some((key, "OpenCode API")));
    }
    Ok(cli_key().map(|key| (key, trs!("OpenCode-Anmeldung", "OpenCode login"))))
}

/// The Go key stored by the OpenCode CLI. Anything unexpected (missing file,
/// other format) simply means "no key": the user can still enter one.
fn cli_key() -> Option<String> {
    // OpenCode uses the same layout on every system: ~/.local/share/opencode.
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".local").join("share")))?;
    let path = data.join("opencode").join("auth.json");
    // Never read credentials over the network.
    if !crate::login::is_local_path(&path) {
        return None;
    }
    key_from_auth_file(&std::fs::read_to_string(path).ok()?)
}

fn key_from_auth_file(text: &str) -> Option<String> {
    let file: serde_json::Value = serde_json::from_str(text).ok()?;
    let entry = file.get("opencode-go")?;
    if entry.get("type")?.as_str()? != "api" {
        return None;
    }
    // Same check as for typed keys: never send another provider's key.
    validate_key(entry.get("key")?.as_str()?)
        .ok()
        .map(str::to_string)
}

#[derive(Deserialize)]
struct UsageResponse {
    usage: Option<Meters>,
}

#[derive(Deserialize)]
struct Meters {
    rolling: Option<Meter>,
    weekly: Option<Meter>,
    monthly: Option<Meter>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meter {
    percent: Option<f64>,
    resets_at: Option<String>,
}

impl UsageResponse {
    fn into_usage(self, source: &str) -> Result<ProviderUsage> {
        let windows: Vec<UsageWindow> = self
            .usage
            .into_iter()
            .flat_map(|m| {
                [
                    (trs!("5 Stunden", "5 hours"), m.rolling),
                    (trs!("Woche", "Week"), m.weekly),
                    (trs!("Monat", "Month"), m.monthly),
                ]
            })
            .filter_map(|(label, meter)| {
                let meter = meter?;
                Some(UsageWindow {
                    group: None,
                    label: label.to_string(),
                    remaining_fraction: meter.percent.and_then(remaining_from_used_percent),
                    resets_at: meter.resets_at.as_deref().and_then(parse_time),
                    detail: None,
                    amount: None,
                    collapsed: false,
                })
            })
            .collect();
        if windows.is_empty() {
            bail!(tr!(
                "keine Kontingentdaten (OpenCode-Go-Abo aktiv?)",
                "no usage data (OpenCode Go plan active?)"
            ));
        }
        Ok(ProviderUsage {
            plan: None,
            source: Some(source.to_string()),
            windows,
            extra: None,
        })
    }
}

/// The key format is not documented; "sk-..." is possible.
fn validate_key(key: &str) -> Result<&str> {
    validate_api_key_allowing(key, &["sk-"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_example() {
        let parse = |json: &str| {
            serde_json::from_str::<UsageResponse>(json)
                .unwrap()
                .into_usage("Test")
        };
        let usage = parse(
            r#"{"usage": {
                "rolling": {"status": "ok", "percent": 30, "resetsAt": "2026-11-21T15:00:00.000Z"},
                "weekly": {"status": "rate-limited", "percent": 100, "resetsAt": "2026-11-23T00:00:00.000Z"},
                "monthly": {"status": "ok", "percent": 50, "resetsAt": "2026-12-01T00:00:00.000Z"}
            }}"#,
        )
        .unwrap();
        let left: Vec<_> = usage.windows.iter().map(|w| w.remaining_fraction).collect();
        assert_eq!(left, [Some(0.7), Some(0.0), Some(0.5)]);
        assert!(usage.windows.iter().all(|w| w.resets_at.is_some()));
        assert!(parse(r#"{"usage": null}"#).is_err());
    }

    #[test]
    fn key_from_the_cli_login() {
        // Made-up values.
        assert_eq!(
            key_from_auth_file(r#"{"opencode-go": {"type": "api", "key": "sk-abcdef1234"}}"#)
                .as_deref(),
            Some("sk-abcdef1234")
        );
        // Other providers' logins in the same file are never used.
        let other = r#"{"anthropic": {"type": "api", "key": "sk-ant-1"}}"#;
        assert_eq!(key_from_auth_file(other), None);
        let wrong = r#"{"opencode-go": {"type": "api", "key": "sk-ant-abcdef1234"}}"#;
        assert_eq!(key_from_auth_file(wrong), None);
        assert_eq!(
            key_from_auth_file(r#"{"opencode-go": {"type": "oauth"}}"#),
            None
        );
        assert_eq!(key_from_auth_file("kaputt"), None);
    }
}
