//! Claude-Abo (claude.ai): 5-Stunden-Fenster und Wochenlimits.
//!
//! Zwei Wege, in dieser Reihenfolge:
//! 1. OAuth: Token aus der Claude-Code-Anmeldung (`~/.claude/.credentials.json`),
//!    `GET https://api.anthropic.com/api/oauth/usage`.
//! 2. Web: Cookie `sessionKey` von claude.ai (einmal im Panel eingetragen, liegt im
//!    Windows Credential Manager), `GET https://claude.ai/api/organizations/{org}/usage`.
//!
//! Sicherheit: Token und Cookie werden nur gelesen, nie geloggt und nur an den
//! jeweiligen Anbieter geschickt. Fehlermeldungen enthalten sie nie.
//! Den Token erneuern wir nicht selbst (Endpoint undokumentiert).

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::StatusCode;
use serde::Deserialize;

use super::{NotConfigured, Provider, http_client, read_json_limited};
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::{Secret, has_plausible_length, is_header_safe};

const OAUTH_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const WEB_BASE: &str = "https://claude.ai/api";

/// Der manuell eingetragene sessionKey (Credential Manager).
/// `static` (statt `const`): genau eine feste Instanz im Speicher, auf die
/// `providers::secret_for` eine `&'static`-Referenz zurückgibt.
pub static SECRET: Secret = Secret {
    keyring_user: "claude-session-key",
    validate: validate_session_key,
};

pub struct Claude {
    /// Ein `reqwest::Client` hält Verbindungen offen und wird wiederverwendet.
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
        // Claude Code installiert sich nach `%USERPROFILE%\.local\bin`, oft nicht im PATH.
        let extra: Vec<_> = dirs::home_dir()
            .map(|h| h.join(".local").join("bin").join("claude.exe"))
            .into_iter()
            .collect();
        Some(
            crate::login::find_program("claude.exe", &extra)
                .map(|program| crate::login::LoginCommand {
                    program,
                    args: vec!["auth", "login"],
                    env: Vec::new(),
                })
                .ok_or_else(|| crate::login::not_installed("Claude Code")),
        )
    }

    fn configured_locally(&self) -> Option<bool> {
        let login_file = claude_config_dir()?.join(".credentials.json").exists();
        let session_key = matches!(SECRET.load(), Ok(Some(_)));
        Some(login_file || session_key)
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        // Erst OAuth versuchen. Den Fehler merken wir uns für die Meldung,
        // falls auch der Web-Weg nicht geht.
        // Datei- und Credential-Manager-Zugriffe blockieren: eigener Thread (siehe codex.rs).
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
            // Nur bei einem echten Anmeldeproblem zum Neu-Anmelden raten,
            // nicht etwa bei 429 oder fehlendem Netz.
            None if oauth_error.is::<NeedsLogin>() => Err(oauth_error.context(trs!(
                "Neu anmelden in Claude Code oder sessionKey im Panel eintragen",
                "Sign in again in Claude Code or enter sessionKey in the panel"
            ))),
            // Weder Claude-Code-Login noch sessionKey: Anbieter ist nicht eingerichtet
            // (der Fehler ist dann ein `NotConfigured` und blendet die Karte aus).
            None => Err(oauth_error),
        }
    }
}

/// Fehlerart "Anmeldung fehlt oder ist abgelaufen". Eigener Typ, damit `fetch`
/// ihn mit `is::<NeedsLogin>()` von anderen Fehlern unterscheiden kann.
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

/// `rename_all = "camelCase"`: In der Datei heißt das Feld `accessToken`,
/// in Rust schreiben wir es üblicherweise `access_token`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OAuthCredentials {
    #[serde(default)]
    access_token: String,
    /// Millisekunden seit 1970.
    #[serde(default)]
    expires_at: i64,
    #[serde(default)]
    scopes: Vec<String>,
    subscription_type: Option<String>,
    rate_limit_tier: Option<String>,
}

/// Ordner der Claude-Code-Einstellungen: `$CLAUDE_CONFIG_DIR`, falls gesetzt
/// (so macht es Claude Code selbst), sonst `~/.claude`. Nur zum Lesen.
fn claude_config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".claude")))
}

fn read_oauth_credentials() -> Result<OAuthCredentials> {
    let path = claude_config_dir()
        .with_context(|| tr!("Benutzerordner nicht gefunden", "Home directory not found"))?
        .join(".credentials.json");
    // Keine Datei / kein Login-Eintrag: nie angemeldet -> `NotConfigured`.
    // Eintrag vorhanden, aber abgelaufen (siehe unten) -> `NeedsLogin`.
    // Nur "Datei fehlt" heißt "nicht eingerichtet". Andere Dateifehler (z. B. Claude Code
    // schreibt die Datei gerade neu) sind vorübergehend und sollen die Karte nicht ausblenden.
    let text = std::fs::read_to_string(&path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => anyhow::Error::from(NotConfigured(trs!(
            "nicht angemeldet (keine Claude-Code-Anmeldung)",
            "Not signed in (no Claude Code login)"
        ))),
        kind => anyhow::anyhow!(tr!(
            ".credentials.json nicht lesbar ({kind})",
            ".credentials.json not readable ({kind})"
        )),
    })?;
    // Die innere serde-Meldung bewusst verwerfen: Sie könnte Teile der Datei
    // (also des Tokens) zitieren und landete sonst im Panel.
    let file: CredentialsFile = serde_json::from_str(&text).map_err(|_| {
        anyhow::anyhow!(tr!(
            ".credentials.json nicht lesbar",
            ".credentials.json not readable"
        ))
    })?;
    let creds = file.claude_ai_oauth.ok_or(NotConfigured(trs!(
        "nicht angemeldet (keine Claude-Code-Anmeldung)",
        "Not signed in (no Claude Code login)"
    )))?;

    let now = Utc::now().timestamp_millis();
    // expires_at == 0 heißt "unbekannt": dann entscheidet der Server.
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
    // Web (claude.ai mit sessionKey)
    // -----------------------------------------------------------------------

    async fn fetch_web(&self, session_key: &str) -> Result<ProviderUsage> {
        let orgs: Vec<Organization> = self
            .web_get(session_key, &format!("{WEB_BASE}/organizations"))
            .await?;
        // Bevorzugt eine Chat-Organisation (nicht reine API-Organisationen).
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
        // Die ID kommt vom Server und landet im URL-Pfad: nur Hex-Ziffern und '-' zulassen.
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

    /// GET auf claude.ai mit dem Cookie. Generisch über `T`: Der Aufrufer
    /// bestimmt, in welchen Typ die JSON-Antwort umgewandelt wird.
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
            // Meist eine Umleitung zur Login-Seite.
            bail!(tr!(
                "sessionKey ungültig oder abgelaufen ({status})",
                "sessionKey invalid or expired ({status})"
            ));
        }
        if status.is_success() {
            // Rohe reqwest-Meldungen (englisch, mit URL) bewusst durch eigene ersetzen.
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
// Antwortformat (OAuth und Web liefern dieselben Felder)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    five_hour: Option<LimitWindow>,
    seven_day: Option<LimitWindow>,
    seven_day_opus: Option<LimitWindow>,
    seven_day_sonnet: Option<LimitWindow>,
}

#[derive(Deserialize)]
struct LimitWindow {
    /// Verbrauchter Anteil in Prozent (0–100).
    utilization: Option<f64>,
    resets_at: Option<String>,
}

impl UsageResponse {
    fn into_usage(self) -> Result<ProviderUsage> {
        // Ein Array aus (Name, Option<Fenster>)-Paaren; `flatten`-artig
        // überspringt `filter_map` alle Fenster, die nicht geliefert wurden.
        // Der bool sagt, ob es ein Zusatzfenster ist: Die kommen bei manchen
        // Konten als komplett leere Objekte und sollen dann nicht als
        // "unbekannt" auftauchen.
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
                remaining_fraction: w.utilization.map(|u| ((100.0 - u) / 100.0).clamp(0.0, 1.0)),
                resets_at: w
                    .resets_at
                    .as_deref()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&Utc)),
                detail: None,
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
            plan: None,
            source: None,
            windows,
        })
    }
}

/// "pro" -> "Pro", "max" + Tier "…max_20x" -> "Max 20x"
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
        other => return Some(other.to_string()),
    };
    Some(plan.to_string())
}

/// Formatprüfung für den sessionKey, gibt den bereinigten Wert zurück. Das Ergebnis ist ein
/// Ausschnitt aus `key` (kein neuer String). Rust leitet hier selbst ab, dass es
/// nicht länger leben darf als `key` ("lifetime elision"), deshalb steht kein `'a` da.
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
    // Der Wert landet im Cookie-Header: keine Leerzeichen, Steuerzeichen oder ';'.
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
        // Erfundene Werte, keine echten Schlüssel.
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
}
