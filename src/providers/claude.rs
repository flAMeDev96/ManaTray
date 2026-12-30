//! Claude subscription (claude.ai): 5-hour window and weekly limits.
//!
//! Two methods, tried in this order:
//! 1. OAuth: token from Claude Code login (credentials file or macOS Keychain),
//!    `GET https://api.anthropic.com/api/oauth/usage`.
//! 2. Web: `sessionKey` cookie from claude.ai (entered once in the panel, stored in
//!    the system key store), `GET https://claude.ai/api/organizations/{org}/usage`.
//!
//! Security: token and cookie are read-only, never logged, and only sent to their
//! respective host. Error messages never include them.
//! We do not refresh the token ourselves (endpoint is undocumented).

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::Utc;
use reqwest::StatusCode;
use serde::Deserialize;

use super::common::{format_money, lenient};
use super::{NotConfigured, Provider, http_client, read_json_limited};
use crate::model::{ExtraUsage, ProviderUsage, UsageWindow};
use crate::platform;
use crate::secrets::{Secret, has_plausible_length, is_header_safe};

const OAUTH_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const WEB_BASE: &str = "https://claude.ai/api";

/// Manually entered sessionKey (key store).
/// `static` (instead of `const`): a single fixed instance in memory to which
/// `providers::secret_for` returns a `&'static` reference.
pub static SECRET: Secret = Secret {
    keyring_user: "claude-session-key",
    validate: validate_session_key,
};

pub struct Claude {
    /// A `reqwest::Client` keeps connections pooled and is reused across requests.
    http: reqwest::Client,
}

impl Default for Claude {
    fn default() -> Self {
        Claude {
            http: http_client(),
        }
    }
}

#[async_trait]
impl Provider for Claude {
    fn id(&self) -> &str {
        "claude"
    }

    fn display_name(&self) -> &str {
        "Claude"
    }

    fn supports_login(&self) -> bool {
        true
    }

    fn login_command(&self) -> Option<Result<crate::login::LoginCommand>> {
        // Claude Code installs into `~/.local/bin`, which is often not on PATH.
        let extra: Vec<_> = dirs::home_dir()
            .map(|h| {
                h.join(".local")
                    .join("bin")
                    .join(platform::exe_name("claude"))
            })
            .into_iter()
            .collect();
        Some(
            crate::login::find_program("claude", &extra)
                .map(|program| crate::login::LoginCommand {
                    program,
                    args: vec!["auth", "login"],
                    env: Vec::new(),
                })
                .ok_or_else(|| crate::login::not_installed("Claude Code")),
        )
    }

    fn configured_locally(&self) -> Option<bool> {
        if claude_credentials_path()?.exists() {
            return Some(true);
        }
        Some(matches!(SECRET.load(), Ok(Some(_))))
    }

    fn signed_in(&self) {
        platform::retry_claude_keychain();
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        // Try OAuth first. Keep its error for context in case the web fallback
        // also fails.
        // File and key store access can block: run on its own thread (see codex.rs).
        let oauth_error = match tokio::task::spawn_blocking(read_oauth_credentials).await? {
            Ok(creds) => match self.fetch_oauth(&creds).await {
                Ok(usage) => return Ok(usage),
                Err(err) => err,
            },
            Err(err) => err,
        };

        let session_key = match tokio::task::spawn_blocking(|| SECRET.load()).await? {
            Ok(key) => key,
            Err(err) => return Err(err.context(format!("OAuth: {oauth_error:#}"))),
        };
        match session_key {
            Some(key) => self.fetch_web(&key).await.with_context(|| {
                tr!(
                    "Web-Weg fehlgeschlagen (OAuth: {oauth_error:#})",
                    "Web fallback failed (OAuth: {oauth_error:#})"
                )
            }),
            // Only suggest signing in again for actual auth issues,
            // not for 429 or network outages.
            None if oauth_error.is::<NeedsLogin>() => Err(oauth_error.context(trs!(
                "Neu anmelden in Claude Code oder sessionKey im Panel eintragen",
                "Sign in again in Claude Code or enter sessionKey in the panel"
            ))),
            // Neither Claude Code login nor sessionKey: provider is not configured
            // (the error is a `NotConfigured` and hides the card).
            None => Err(oauth_error),
        }
    }
}

/// Error type for "login missing or expired". Separate type so `fetch` can
/// distinguish it from other errors via `is::<NeedsLogin>()`.
#[derive(Debug)]
struct NeedsLogin(&'static str);

impl std::fmt::Display for NeedsLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for NeedsLogin {}

// ---------------------------------------------------------------------------
// OAuth (Claude Code)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CredentialsFile {
    claude_ai_oauth: Option<OAuthCredentials>,
}

/// `rename_all = "camelCase"`: the JSON field is named `accessToken`,
/// while idiomatic Rust uses `access_token`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OAuthCredentials {
    #[serde(default)]
    access_token: String,
    /// Milliseconds since 1970 (Unix epoch).
    #[serde(default)]
    expires_at: i64,
    #[serde(default)]
    scopes: Vec<String>,
    subscription_type: Option<String>,
    rate_limit_tier: Option<String>,
}

/// Claude Code config directory: `$CLAUDE_CONFIG_DIR` if set
/// (matching Claude Code itself), otherwise `~/.claude`. Read-only.
/// A set but unusable value (relative or network path) gives `None` instead of
/// silently falling back to the default folder, which may hold another account.
/// The token file is never read over SMB.
fn claude_credentials_path() -> Option<std::path::PathBuf> {
    let dir = match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => std::path::PathBuf::from(dir),
        None => dirs::home_dir()?.join(".claude"),
    };
    if !platform::is_local_path(&dir) {
        return None;
    }
    let path = dir.join(".credentials.json");
    platform::is_local_path(&path).then_some(path)
}

fn read_oauth_credentials() -> Result<OAuthCredentials> {
    let path = claude_credentials_path().with_context(|| {
        tr!(
            "Claude-Code-Ordner nicht gefunden oder auf einem Netzlaufwerk",
            "Claude Code folder not found or on a network drive"
        )
    })?;
    oauth_credentials(
        std::fs::read_to_string(path),
        platform::claude_keychain_login,
    )
}

/// `FnOnce` lets us defer the Keychain lookup until we know the file is missing.
fn oauth_credentials(
    file: std::io::Result<String>,
    keychain: impl FnOnce() -> Result<Option<String>>,
) -> Result<OAuthCredentials> {
    let no_login = || {
        NotConfigured(trs!(
            "nicht angemeldet (keine Claude-Code-Anmeldung)",
            "Not signed in (no Claude Code login)"
        ))
    };
    // Other I/O errors may be transient and must not hide the card.
    let text = match file {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            keychain()?.ok_or_else(no_login)?
        }
        Err(err) => {
            let kind = err.kind();
            bail!(tr!(
                ".credentials.json nicht lesbar ({kind})",
                ".credentials.json not readable ({kind})"
            ));
        }
    };
    // Deliberately discard the inner serde error: it could quote parts of the file
    // (including the token) and leak them into the panel.
    let file: CredentialsFile = serde_json::from_str(&text).map_err(|_| {
        anyhow::anyhow!(tr!(
            ".credentials.json nicht lesbar",
            ".credentials.json not readable"
        ))
    })?;
    let creds = file.claude_ai_oauth.ok_or_else(no_login)?;

    let now = Utc::now().timestamp_millis();
    // expires_at == 0 means "unknown": let the server decide.
    if creds.access_token.is_empty() || (creds.expires_at > 0 && creds.expires_at <= now) {
        return Err(NeedsLogin(trs!(
            "Claude-Code-Anmeldung abgelaufen",
            "Claude Code login expired"
        ))
        .into());
    }
    if !creds.scopes.is_empty() && !creds.scopes.iter().any(|s| s == "user:profile") {
        return Err(NeedsLogin(trs!(
            "Claude-Code-Token ohne Scope user:profile",
            "Claude Code token missing user:profile scope"
        ))
        .into());
    }
    Ok(creds)
}

impl Claude {
    async fn fetch_oauth(&self, creds: &OAuthCredentials) -> Result<ProviderUsage> {
        let response = self
            .http
            .get(OAUTH_USAGE_URL)
            .bearer_auth(&creds.access_token)
            .header("anthropic-beta", "oauth-2025-04-20")
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| {
                anyhow::anyhow!(tr!(
                    "api.anthropic.com nicht erreichbar",
                    "api.anthropic.com unreachable"
                ))
            })?;

        match response.status() {
            s if s.is_success() => {}
            StatusCode::UNAUTHORIZED => {
                return Err(NeedsLogin(trs!(
                    "Claude-Code-Anmeldung abgelaufen (401)",
                    "Claude Code login expired (401)"
                ))
                .into());
            }
            StatusCode::TOO_MANY_REQUESTS => bail!(tr!(
                "zu viele Anfragen (429), später erneut",
                "Too many requests (429), try again later"
            )),
            s => bail!(tr!(
                "OAuth-Abfrage fehlgeschlagen ({s})",
                "OAuth request failed ({s})"
            )),
        }
        let body: UsageResponse = read_json_limited(response).await?;
        let mut usage = body.into_usage()?;
        usage.plan = plan_name(
            creds.subscription_type.as_deref(),
            creds.rate_limit_tier.as_deref(),
        );
        usage.source = Some("OAuth (Claude Code)".to_string());
        Ok(usage)
    }

    // -----------------------------------------------------------------------
    // Web (claude.ai with sessionKey)
    // -----------------------------------------------------------------------

    async fn fetch_web(&self, session_key: &str) -> Result<ProviderUsage> {
        let orgs: Vec<Organization> = self
            .web_get(session_key, &format!("{WEB_BASE}/organizations"))
            .await?;
        // Prefer a chat organization over API-only organizations.
        let org = orgs
            .iter()
            .find(|o| o.capabilities.iter().any(|c| c == "chat"))
            .or(orgs.first())
            .with_context(|| {
                tr!(
                    "keine Organisation im claude.ai-Konto",
                    "No organization in the claude.ai account"
                )
            })?;
        // The ID comes from the server and goes into the URL path: allow only hex digits and '-'.
        if org.uuid.is_empty() || !org.uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            bail!(tr!(
                "unerwartete Organisations-ID von claude.ai",
                "Unexpected organization ID from claude.ai"
            ));
        }

        let body: UsageResponse = self
            .web_get(
                session_key,
                &format!("{WEB_BASE}/organizations/{}/usage", org.uuid),
            )
            .await?;
        let mut usage = body.into_usage()?;
        usage.source = Some("Web (claude.ai)".to_string());
        Ok(usage)
    }

    /// GET request to claude.ai using the cookie. Generic over `T`: the caller
    /// chooses which type the JSON response is deserialized into.
    async fn web_get<T: serde::de::DeserializeOwned>(
        &self,
        session_key: &str,
        url: &str,
    ) -> Result<T> {
        let response = self
            .http
            .get(url)
            .header("Cookie", format!("sessionKey={session_key}"))
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| {
                anyhow::anyhow!(tr!("claude.ai nicht erreichbar", "claude.ai unreachable"))
            })?;

        let status = response.status();
        let is_html = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"));

        if is_html && (status == StatusCode::FORBIDDEN || status.as_u16() == 503) {
            bail!(tr!(
                "Cloudflare blockiert die Anfrage an claude.ai ({status})",
                "Cloudflare blocked the request to claude.ai ({status})"
            ));
        }
        if status.is_redirection() || (status.is_success() && is_html) {
            // Usually a redirect to the login page.
            bail!(tr!(
                "sessionKey ungültig oder abgelaufen ({status})",
                "sessionKey invalid or expired ({status})"
            ));
        }
        if status.is_success() {
            // Deliberately replace raw reqwest errors (which include URLs) with our own.
            return read_json_limited(response).await;
        }
        match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                bail!(tr!(
                    "sessionKey ungültig oder abgelaufen ({status})",
                    "sessionKey invalid or expired ({status})"
                ))
            }
            StatusCode::TOO_MANY_REQUESTS => bail!(tr!(
                "zu viele Anfragen (429), später erneut",
                "Too many requests (429), try again later"
            )),
            s => bail!(tr!(
                "claude.ai-Abfrage fehlgeschlagen ({s})",
                "claude.ai request failed ({s})"
            )),
        }
    }
}

#[derive(Deserialize)]
struct Organization {
    uuid: String,
    #[serde(default)]
    capabilities: Vec<String>,
}

// ---------------------------------------------------------------------------
// Response format (OAuth and web return the same fields)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    five_hour: Option<LimitWindow>,
    seven_day: Option<LimitWindow>,
    seven_day_opus: Option<LimitWindow>,
    seven_day_sonnet: Option<LimitWindow>,
    #[serde(default, deserialize_with = "lenient")]
    extra_usage: Option<ExtraUsageInfo>,
}

/// Paid usage after the included limits ("extra usage" in the Claude settings).
/// Amounts are in the smallest unit (cents); `decimal_places` says how many
/// digits that is. Fields checked against a live response in Dec 2026, but only
/// with extra usage switched off.
#[derive(Deserialize)]
struct ExtraUsageInfo {
    is_enabled: Option<bool>,
    monthly_limit: Option<f64>,
    used_credits: Option<f64>,
    currency: Option<String>,
    decimal_places: Option<u32>,
    spend_limit_reached: Option<bool>,
}

impl ExtraUsageInfo {
    /// `None` if extra usage is switched off: then there is nothing to show.
    fn into_extra(self) -> Option<ExtraUsage> {
        if self.is_enabled != Some(true) {
            return None;
        }
        // 2 decimal places -> divide by 10^2 = 100.
        let unit = 10f64.powi(self.decimal_places.unwrap_or(2).min(4) as i32);
        let amount = |v: Option<f64>| v.filter(|v| v.is_finite() && *v >= 0.0).map(|v| v / unit);
        let (used, limit) = (amount(self.used_credits), amount(self.monthly_limit));
        let money = |value| format_money(value, self.currency.as_deref());

        let remaining_fraction = match (used, limit) {
            (Some(u), Some(l)) if l > 0.0 => super::common::remaining_from_used_ratio(u / l),
            // A limit of 0 allows nothing.
            (_, Some(_)) => Some(0.0),
            _ => None,
        };
        // Compare the amounts, not the rounded share: one cent left is still usable.
        let limit_reached = self.spend_limit_reached == Some(true)
            || limit.is_some_and(|l| used.unwrap_or(0.0) >= l);
        let detail = match (used, limit) {
            (Some(u), Some(l)) => tr!("{} von {} genutzt", "{} of {} used", money(u), money(l)),
            (Some(u), None) => tr!("{} genutzt", "{} used", money(u)),
            _ => trs!("eingeschaltet", "switched on").to_string(),
        };
        Some(ExtraUsage {
            active: Some(!limit_reached),
            remaining_fraction,
            detail,
        })
    }
}

#[derive(Deserialize)]
struct LimitWindow {
    /// Used share in percent (0-100).
    utilization: Option<f64>,
    resets_at: Option<String>,
}

impl UsageResponse {
    fn into_usage(self) -> Result<ProviderUsage> {
        // An array of (label, optional, Option<window>) tuples; like `flatten`,
        // `filter_map` skips any window that was not returned.
        // The bool marks extra windows: some accounts receive them as completely
        // empty objects, which should not show up as "unknown".
        let windows: Vec<UsageWindow> = [
            (trs!("5 Stunden", "5 hours"), false, self.five_hour),
            (trs!("Woche", "Week"), false, self.seven_day),
            (
                trs!("Woche (Opus)", "Week (Opus)"),
                true,
                self.seven_day_opus,
            ),
            (
                trs!("Woche (Sonnet)", "Week (Sonnet)"),
                true,
                self.seven_day_sonnet,
            ),
        ]
        .into_iter()
        .filter_map(|(label, optional, window)| {
            let w = window?;
            if optional && w.utilization.is_none() && w.resets_at.is_none() {
                return None;
            }
            Some(UsageWindow {
                group: None,
                label: label.to_string(),
                // Invalid values (negative, NaN) become "unknown" instead of a full bar.
                remaining_fraction: w
                    .utilization
                    .and_then(super::common::remaining_from_used_percent),
                resets_at: w.resets_at.as_deref().and_then(super::common::parse_time),
                detail: None,
                amount: None,
                collapsed: false,
            })
        })
        .collect();

        if windows.is_empty() {
            bail!(tr!(
                "keine Kontingentdaten (Free-Konto?)",
                "No usage data (free account?)"
            ));
        }
        Ok(ProviderUsage {
            extra: self.extra_usage.and_then(ExtraUsageInfo::into_extra),
            plan: None,
            source: None,
            windows,
        })
    }
}

/// "pro" -> "Pro", "max" + tier "...max_20x" -> "Max 20x"
fn plan_name(subscription: Option<&str>, tier: Option<&str>) -> Option<String> {
    let tier = tier.unwrap_or_default();
    let plan = match subscription? {
        "max" if tier.ends_with("max_20x") => "Max 20x",
        "max" if tier.ends_with("max_5x") => "Max 5x",
        "max" => "Max",
        "pro" => "Pro",
        "team" => "Team",
        "enterprise" => "Enterprise",
        "free" => "Free",
        // Unknown names only if they look harmless (no arbitrary server text).
        other => return super::common::plan_name(other),
    };
    Some(plan.to_string())
}

/// Format check for the sessionKey, returning the trimmed slice. The result borrows
/// from `key` (no new String). Rust infers that it cannot outlive `key`
/// ("lifetime elision"), so no explicit `'a` is needed.
fn validate_session_key(key: &str) -> Result<&str> {
    let key = key.trim();
    if !key.starts_with("sk-ant-") {
        bail!(tr!(
            "Das sieht nicht nach einem sessionKey aus (beginnt mit sk-ant-)",
            "This doesn't look like a sessionKey (starts with sk-ant-)"
        ));
    }
    if !has_plausible_length(key, "sk-ant-") {
        bail!(tr!(
            "Der sessionKey ist zu kurz oder zu lang",
            "The sessionKey is too short or too long"
        ));
    }
    // Value goes into the Cookie header: disallow spaces, control characters, and ';'.
    if !is_header_safe(key) {
        bail!(tr!(
            "Der sessionKey enthält ungültige Zeichen (nur den Wert ohne Leerzeichen einfügen)",
            "The sessionKey contains invalid characters (paste only the value without spaces)"
        ));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_file_uses_keychain() {
        use std::io::ErrorKind;

        let login = r#"{"claudeAiOauth":{"accessToken":"test"}}"#;
        let missing = || Err(ErrorKind::NotFound.into());
        let unexpected = || -> Result<Option<String>> { panic!("unexpected Keychain access") };
        let from_file = oauth_credentials(Ok(login.into()), unexpected).unwrap();
        let from_keychain = oauth_credentials(missing(), || Ok(Some(login.into()))).unwrap();
        assert_eq!(from_file.access_token, from_keychain.access_token);
        let absent = oauth_credentials(missing(), || Ok(None)).err().unwrap();
        assert!(absent.is::<NotConfigured>());
        let denied = oauth_credentials(Err(ErrorKind::PermissionDenied.into()), unexpected)
            .err()
            .unwrap();
        assert!(!denied.is::<NotConfigured>());
    }

    #[test]
    fn both_oauth_sources_validate_and_hide_credentials() {
        let missing = || Err(std::io::ErrorKind::NotFound.into());
        for (json, needs_login) in [
            (
                r#"{"claudeAiOauth":{"accessToken":"secret","expiresAt":1}}"#,
                true,
            ),
            (
                r#"{"claudeAiOauth":{"accessToken":"secret","scopes":["other"]}}"#,
                true,
            ),
            (r#"{"claudeAiOauth":{"expiresAt":"secret"}}"#, false),
        ] {
            let file = oauth_credentials(Ok(json.into()), || panic!("unexpected Keychain access"))
                .err()
                .unwrap();
            let keychain = oauth_credentials(missing(), || Ok(Some(json.into())))
                .err()
                .unwrap();
            assert_eq!(format!("{file:#}"), format!("{keychain:#}"));
            assert!(!format!("{keychain:#}").contains("secret"));
            assert_eq!(keychain.is::<NeedsLogin>(), needs_login);
        }
    }

    #[test]
    fn parses_usage() {
        let json = r#"{
            "five_hour": {"utilization": 37.0, "resets_at": "2026-12-19T21:00:00.123456+00:00"},
            "seven_day": {"utilization": 12.5, "resets_at": "2026-12-24T08:00:00+00:00"},
            "seven_day_opus": null,
            "extra_usage": {"is_enabled": false}
        }"#;
        let usage = serde_json::from_str::<UsageResponse>(json)
            .unwrap()
            .into_usage()
            .unwrap();
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label, "5 Stunden");
        assert!((usage.windows[0].remaining_fraction.unwrap() - 0.63).abs() < 1e-9);
        assert!(usage.windows[0].resets_at.is_some());
        assert_eq!(usage.windows[1].label, "Woche");
    }

    #[test]
    fn empty_extra_windows_are_skipped() {
        let json = r#"{
            "five_hour": {"utilization": 0.0, "resets_at": null},
            "seven_day": {"utilization": 3.0, "resets_at": "2026-12-24T08:00:00Z"},
            "seven_day_sonnet": {"utilization": null, "resets_at": null}
        }"#;
        let usage = serde_json::from_str::<UsageResponse>(json)
            .unwrap()
            .into_usage()
            .unwrap();
        assert_eq!(usage.windows.len(), 2);
    }

    #[test]
    fn session_key_format() {
        // Made-up values, not real keys.
        assert_eq!(
            validate_session_key("  sk-ant-test12345678\n").unwrap(),
            "sk-ant-test12345678"
        );
        assert!(validate_session_key("abc").is_err());
        assert!(validate_session_key("sk-ant-").is_err());
        assert!(validate_session_key("sk-ant-abc; other=1").is_err());
        assert!(validate_session_key("sk-ant-ab c").is_err());
    }

    #[test]
    fn needs_login_is_detectable() {
        let err: anyhow::Error = NeedsLogin("abgelaufen").into();
        assert!(err.is::<NeedsLogin>());
        let other = anyhow::anyhow!("429");
        assert!(!other.is::<NeedsLogin>());
    }

    #[test]
    fn free_account_has_no_windows() {
        let json = r#"{"five_hour": null, "seven_day": null}"#;
        let parsed: UsageResponse = serde_json::from_str(json).unwrap();
        assert!(parsed.into_usage().is_err());
    }

    #[test]
    fn plans() {
        assert_eq!(plan_name(Some("pro"), None).as_deref(), Some("Pro"));
        assert_eq!(
            plan_name(Some("max"), Some("default_claude_max_20x")).as_deref(),
            Some("Max 20x")
        );
        assert_eq!(plan_name(None, None), None);
    }

    #[test]
    fn extra_usage_in_cents() {
        let usage = |extra: &str| {
            let body =
                format!(r#"{{"five_hour": {{"utilization": 100}}, "extra_usage": {extra}}}"#);
            serde_json::from_str::<UsageResponse>(&body)
                .unwrap()
                .into_usage()
                .unwrap()
        };
        let on = usage(
            r#"{"is_enabled": true, "monthly_limit": 5000, "used_credits": 1250,
                "currency": "EUR", "decimal_places": 2, "spend_limit_reached": false}"#,
        );
        assert!(on.runs_on_extra());
        let extra = on.extra.unwrap();
        assert_eq!(extra.remaining_fraction, Some(0.75));
        assert_eq!(extra.detail, "12,50 EUR von 50,00 EUR genutzt");

        // Without a limit: only the amount.
        let open = usage(r#"{"is_enabled": true, "used_credits": 0, "monthly_limit": null}"#);
        let extra = open.extra.unwrap();
        assert!(extra.active == Some(true) && extra.remaining_fraction.is_none());
        assert_eq!(extra.detail, "0,00 USD genutzt");

        // Limit reached: visible, but not usable.
        for (used, limit, usable) in [(5000, 5000, false), (0, 0, false), (49_999, 50_000, true)] {
            let usage = usage(&format!(
                r#"{{"is_enabled": true, "used_credits": {used}, "monthly_limit": {limit}}}"#
            ));
            assert!(usage.extra.is_some());
            assert_eq!(usage.runs_on_extra(), usable, "{used} of {limit}");
        }

        // Switched off, or a changed format: no line, windows unaffected.
        for json in [r#"{"is_enabled": false}"#, r#"{"is_enabled": "ja"}"#, "[]"] {
            assert!(usage(json).extra.is_none(), "{json}");
        }
    }
}
