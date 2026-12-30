//! ChatGPT subscription (Plus/Pro/Business) via Codex CLI login.
//!
//! Same source as CodexBar (docs/codex.md): `GET https://chatgpt.com/backend-api/wham/usage`
//! using the OAuth token from `auth.json` in the Codex folder (`~/.codex`,
//! `$CODEX_HOME`, or configured per card). Unofficial, may change.
//! Read-only, consumes no quota.
//!
//! Multiple cards: each entry in `[[providers.chatgpt.accounts]]` becomes its
//! own `Codex` instance with its own Codex folder and optional pinned workspace ID.
//! The response includes the workspace ID; if it does not match the requested one,
//! the card shows an error instead of potentially wrong numbers.
//!
//! Response: `plan_type` and `rate_limit.primary_window` / `secondary_window` with
//! `used_percent` (0-100), `limit_window_seconds` (18000 = 5 h, 604800 = week),
//! and `reset_at` (Unix seconds). We identify each window by its duration, not its
//! position.
//!
//! Only the Codex CLI refreshes the token; we never write to `.codex`.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use async_trait::async_trait;
use reqwest::StatusCode;
use serde::Deserialize;

use super::{NotConfigured, Provider, http_client, read_json_limited};
use crate::config::Config;
use crate::model::{ExtraUsage, ProviderUsage, UsageWindow};
use crate::platform;
use crate::secrets::is_header_safe;

const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
/// List of workspaces for a login (used by Codex CLI itself; read-only).
const ACCOUNTS_URL: &str = "https://chatgpt.com/backend-api/wham/accounts/check";

pub struct Codex {
    http: reqwest::Client,
    /// Unique card ID, e.g. "chatgpt" or "chatgpt-company-a".
    id: String,
    display_name: String,
    /// `auth.json` of this login (`None` if the home directory cannot be found).
    auth_path: Option<PathBuf>,
    /// Effective Codex directory if not the default (from config or
    /// `$CODEX_HOME`). Used for hints and launching the CLI.
    codex_home: Option<PathBuf>,
    /// Whether the directory was explicitly set in config. If so, a missing login
    /// is shown as an error ("sign in here") instead of silently hiding the card.
    explicit_home: bool,
    /// Pinned workspace; `None` = the login's own workspace.
    workspace_id: Option<String>,
}

impl Codex {
    /// One card per configured (and enabled) account, otherwise a single card
    /// from the default login.
    pub fn from_config(config: &Config) -> Vec<Codex> {
        let accounts = config
            .providers
            .get("chatgpt")
            .map(|p| p.accounts.as_slice())
            .unwrap_or_default();
        // One HTTP client for all cards: `clone()` shares the underlying
        // connection pool, so nothing expensive is copied.
        let http = http_client();

        if accounts.is_empty() {
            return vec![Codex::new(
                http,
                "chatgpt".into(),
                "ChatGPT".into(),
                None,
                None,
            )];
        }

        let mut used_ids = Vec::new();
        accounts
            .iter()
            // Disableable per account (`enabled = false`); the ID is still assigned
            // so the IDs of other cards do not shift.
            .filter_map(|account| {
                let id = unique_id(&account.name, &mut used_ids);
                if account.enabled == Some(false) {
                    return None;
                }
                let name = account.name.trim();
                let name = if name.is_empty() {
                    trs!("Konto", "Account")
                } else {
                    name
                };
                Some(Codex::new(
                    http.clone(),
                    id,
                    format!("ChatGPT · {name}"),
                    non_empty_path(account.codex_home.as_ref()),
                    account
                        .workspace_id
                        .as_ref()
                        .map(|w| w.trim().to_string())
                        .filter(|w| !w.is_empty()),
                ))
            })
            .collect()
    }

    fn new(
        http: reqwest::Client,
        id: String,
        display_name: String,
        configured_home: Option<PathBuf>,
        workspace_id: Option<String>,
    ) -> Codex {
        let explicit_home = configured_home.is_some();
        // When unset, match Codex CLI: `$CODEX_HOME`, otherwise `~/.codex`.
        let codex_home = configured_home.map(resolve_home).or_else(env_codex_home);
        // Never read login files over the network (UNC paths, mapped network
        // drives): `auth_path` stays `None` and the card shows an error.
        let auth_path = codex_home
            .clone()
            .or_else(|| dirs::home_dir().map(|home| home.join(".codex")))
            .filter(|home| platform::is_local_path(home))
            .map(|home| home.join("auth.json"));
        Codex {
            http,
            id,
            display_name,
            auth_path,
            codex_home,
            explicit_home,
            workspace_id,
        }
    }

    /// Command to sign in again, matching this card's Codex directory.
    fn login_hint(&self) -> String {
        match &self.codex_home {
            Some(home) => platform::codex_login_hint(home),
            None => "codex login".to_string(),
        }
    }
}

/// `$CODEX_HOME`, if set and non-empty.
fn env_codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|dir| !dir.is_empty())
        .map(|dir| resolve_home(PathBuf::from(dir)))
}

/// Relative Codex folders resolve against the home directory - matching the
/// login window's working directory, so login and fetch read the same folder.
fn resolve_home(home: PathBuf) -> PathBuf {
    match dirs::home_dir() {
        Some(user) if home.is_relative() => user.join(home),
        _ => home,
    }
}

/// An empty path (`codex_home = ""`) counts as unset - otherwise `auth.json`
/// would be looked up in the current working directory.
fn non_empty_path(path: Option<&PathBuf>) -> Option<PathBuf> {
    path.filter(|p| !p.as_os_str().is_empty()).cloned()
}

/// Stable card ID derived from the name ("Company A" -> "chatgpt-company-a").
/// The ID depends only on the name so saved card ordering survives restarts.
fn unique_id(name: &str, used: &mut Vec<String>) -> String {
    // Transliterate German umlauts cleanly ("Persönlich" -> "persoenlich"), rest -> '-'.
    let slug: String = name
        .trim()
        .to_lowercase()
        .replace('ä', "ae")
        .replace('ö', "oe")
        .replace('ü', "ue")
        .replace('ß', "ss")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // Collapse repeated hyphens and strip leading/trailing ones.
    let slug = slug
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = format!("chatgpt-{}", if slug.is_empty() { "konto" } else { &slug });
    let mut id = base.clone();
    let mut n = 2;
    while used.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    used.push(id.clone());
    id
}

#[async_trait]
impl Provider for Codex {
    fn id(&self) -> &str {
        &self.id
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn kind(&self) -> &str {
        // Intentionally not "codex": older configs still contain
        // `[providers.codex] enabled = false` from the placeholder era.
        "chatgpt"
    }

    fn supports_login(&self) -> bool {
        true
    }

    fn login_command(&self) -> Option<Result<crate::login::LoginCommand>> {
        use crate::login::{LoginCommand, files_in_subdirs, find_program, not_installed};
        // Same rule as for reading: no login into a folder on a network drive
        // (ManaTray would refuse to read the result anyway).
        // Checked again here: the folder may have become a network drive since the start.
        let local = |path: &PathBuf| platform::is_local_path(path);
        if !self.auth_path.as_ref().is_some_and(local) {
            return Some(Err(anyhow::anyhow!(tr!(
                "Codex-Ordner nicht gefunden oder auf einem Netzlaufwerk – bitte einen lokalen Ordner verwenden",
                "Codex folder not found or on a network drive – please use a local folder"
            ))));
        }
        // Prefer CODEX_BIN, then WinGet, before the usual program folders and PATH.
        let mut extra: Vec<PathBuf> = std::env::var_os("CODEX_BIN")
            .map(PathBuf::from)
            .into_iter()
            .collect();
        if let Some(packages) = crate::login::winget_packages()
            && platform::is_local_path(&packages)
        {
            for name in ["codex-x86_64-pc-windows-msvc", "codex"] {
                extra.extend(files_in_subdirs(
                    &packages,
                    "OpenAI.Codex_",
                    &platform::exe_name(name),
                ));
            }
        }
        Some(
            find_program("codex", &extra)
                .map(|program| LoginCommand {
                    program,
                    args: vec!["login"],
                    // This card's own Codex folder (second account) - otherwise the default.
                    env: self
                        .codex_home
                        .iter()
                        .map(|home| ("CODEX_HOME", home.clone()))
                        .collect(),
                })
                .ok_or_else(|| not_installed("Codex CLI")),
        )
    }

    fn configured_locally(&self) -> Option<bool> {
        // Always show explicitly configured cards (with "sign in here" if needed).
        if self.explicit_home {
            return Some(true);
        }
        // `as_ref()` borrows the path instead of moving it out of `self`;
        // `?` returns `None` from the function if the Option is `None`.
        let path = self.auth_path.as_ref()?;
        if !platform::is_local_path(path) {
            return None;
        }
        Some(path.exists())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let path = self.auth_path.clone().ok_or_else(|| {
            anyhow::anyhow!(tr!(
                "Codex-Ordner nicht gefunden oder auf einem Netzlaufwerk",
                "Codex folder not found or on a network drive"
            ))
        })?;
        // File I/O is blocking: run on its own thread so it does not stall other
        // providers. `??` unwraps the thread join error, then our error.
        // `move` transfers owned copies of path and hint into the closure.
        let hint = self.login_hint();
        let explicit = self.explicit_home;
        let tokens =
            tokio::task::spawn_blocking(move || read_tokens(&path, &hint, explicit)).await??;

        // Which workspace? The configured one, otherwise the login's workspace.
        let requested = match &self.workspace_id {
            Some(id) if !is_valid_account_id(id) => {
                bail!(tr!(
                    "workspace_id in der Konfiguration ist keine gültige Workspace-ID",
                    "workspace_id in config is not a valid workspace ID"
                ))
            }
            Some(id) => Some(id.clone()),
            None => tokens.account_id.clone(),
        };

        let mut request = self
            .http
            .get(USAGE_URL)
            .bearer_auth(&tokens.access_token)
            .header("Accept", "application/json");
        if let Some(account) = requested.as_deref() {
            request = request.header("ChatGPT-Account-Id", account);
        }
        let response = request.send().await.map_err(|_| {
            anyhow::anyhow!(tr!(
                "chatgpt.com nicht erreichbar",
                "Cannot reach chatgpt.com"
            ))
        })?;

        let status = response.status();
        let is_html = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"));
        match status {
            s if s.is_success() && !is_html => {}
            StatusCode::UNAUTHORIZED => bail!(tr!(
                "Codex-Anmeldung abgelaufen – im Terminal `{}` ausführen (401)",
                "Codex login expired – run `{}` in a terminal (401)",
                self.login_hint()
            )),
            StatusCode::FORBIDDEN if is_html => {
                bail!(tr!(
                    "Cloudflare blockiert die Anfrage an chatgpt.com (403)",
                    "Cloudflare is blocking the request to chatgpt.com (403)"
                ))
            }
            StatusCode::FORBIDDEN => bail!(tr!(
                "kein Zugriff auf diesen Workspace mit dieser Anmeldung (403) – \
                 eigene Codex-Anmeldung für den Workspace nötig",
                "No access to this workspace with this login (403) – \
                 separate Codex login required for this workspace"
            )),
            StatusCode::TOO_MANY_REQUESTS => bail!(tr!(
                "zu viele Anfragen (429), später erneut",
                "Too many requests (429), try again later"
            )),
            s => bail!(tr!(
                "ChatGPT-Abfrage fehlgeschlagen ({s})",
                "ChatGPT request failed ({s})"
            )),
        }

        let body: UsageResponse = read_json_limited(response).await?;
        verify_workspace(
            requested.as_deref(),
            self.workspace_id.is_some(),
            tokens.account_id.as_deref(),
            body.account_id.as_deref(),
        )?;
        body.into_usage()
    }
}

/// Ensures the returned data belongs to the requested workspace.
///
/// | Response names ...      | Result                                                |
/// |-------------------------|-------------------------------------------------------|
/// | the requested workspace | ok                                                    |
/// | a different workspace   | error                                                 |
/// | no workspace            | ok only without a pinned `workspace_id` and when the  |
/// |                         | login's own workspace was requested; otherwise error  |
///
/// (Verified live: the response normally includes `account_id`.)
fn verify_workspace(
    requested: Option<&str>,
    explicit_workspace: bool,
    token_account: Option<&str>,
    response_account: Option<&str>,
) -> Result<()> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let not_confirmed = || {
        anyhow::anyhow!(tr!(
            "Workspace nicht bestätigt – eigene Codex-Anmeldung für diesen Workspace nötig",
            "Workspace not confirmed – separate Codex login required for this workspace"
        ))
    };

    match (requested, response_account) {
        (Some(req), Some(resp)) if same(req, resp) => Ok(()),
        (Some(_), Some(_)) => bail!(tr!(
            "Antwort gehört zu einem anderen Workspace – eigene Codex-Anmeldung für \
             diesen Workspace nötig",
            "Response belongs to a different workspace – separate Codex login required for \
             this workspace"
        )),
        // A pinned workspace must always be confirmed.
        (Some(_), None) if explicit_workspace => Err(not_confirmed()),
        // Without confirmation, allow only if it is the login's own workspace.
        (Some(req), None) if token_account.is_some_and(|t| same(t, req)) => Ok(()),
        (Some(_), None) => Err(not_confirmed()),
        // No ID known at all (legacy login): nothing to verify.
        (None, _) => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Codex CLI login (read-only)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct AuthFile {
    tokens: Option<Tokens>,
}

#[derive(Deserialize)]
struct Tokens {
    #[serde(default)]
    access_token: String,
    account_id: Option<String>,
}

/// Serde ignores other settings. Never show TOML errors, which can quote secrets.
fn missing_login(config: &str, hint: &str, explicit_home: bool) -> anyhow::Error {
    #[derive(Deserialize)]
    struct CodexConfig {
        cli_auth_credentials_store: Option<String>,
    }

    let store = toml::from_str::<CodexConfig>(config)
        .ok()
        .and_then(|cfg| cfg.cli_auth_credentials_store);
    if matches!(store.as_deref(), Some("keyring" | "auto")) {
        return anyhow::anyhow!(tr!(
            "ManaTray benötigt `cli_auth_credentials_store = \"file\"` in der config.toml dieses Codex-Ordners. Danach mit `{hint}` neu anmelden.",
            "ManaTray needs `cli_auth_credentials_store = \"file\"` in this Codex folder's config.toml. Then sign in again with `{hint}`."
        ));
    }
    if explicit_home {
        return anyhow::anyhow!(tr!(
            "keine Codex-Anmeldung in diesem Ordner – `{hint}` ausführen",
            "No Codex login in this folder – run `{hint}`"
        ));
    }
    NotConfigured(trs!(
        "nicht angemeldet (keine Codex-Anmeldung)",
        "Not signed in (no Codex login)"
    ))
    .into()
}

/// Check the file itself too. A link can point outside the local folder.
fn read_tokens(path: &Path, hint: &str, explicit_home: bool) -> Result<Tokens> {
    if !platform::is_local_path(path) {
        bail!(tr!(
            "Codex-Anmeldung nicht lokal verfügbar",
            "Codex login is not available locally"
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => {
            let config = path.with_file_name("config.toml");
            let text = if platform::is_local_path(&config) {
                std::fs::read_to_string(config).unwrap_or_default()
            } else {
                String::new()
            };
            missing_login(&text, hint, explicit_home)
        }
        kind => anyhow::anyhow!(tr!(
            "auth.json nicht lesbar ({kind})",
            "Cannot read auth.json ({kind})"
        )),
    })?;
    // Discard the inner serde error: it could quote parts of the file (token).
    let file: AuthFile = serde_json::from_str(&text)
        .map_err(|_| anyhow::anyhow!(tr!("auth.json nicht lesbar", "Cannot read auth.json")))?;
    // Without `tokens`, the CLI is authenticated via API key: no subscription quotas exist.
    let tokens = file.tokens.ok_or(NotConfigured(trs!(
        "nicht mit ChatGPT angemeldet (Codex nutzt einen API-Key)",
        "Not signed in with ChatGPT (Codex uses an API key)"
    )))?;
    if tokens.access_token.is_empty() || !is_header_safe(&tokens.access_token) {
        bail!(tr!(
            "Codex-Anmeldung unvollständig – `{hint}` erneut ausführen",
            "Codex login incomplete – run `{hint}` again"
        ));
    }
    // Do not silently drop a present but invalid workspace ID: the server might
    // return quota for a *different* workspace.
    if let Some(account) = &tokens.account_id
        && !is_valid_account_id(account)
    {
        bail!(tr!(
            "Workspace-ID in der Codex-Anmeldung ungültig – `{hint}` erneut ausführen",
            "Invalid workspace ID in Codex login – run `{hint}` again"
        ));
    }
    Ok(tokens)
}

/// Workspace IDs are UUIDs (hex digits and hyphens).
fn is_valid_account_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

// ---------------------------------------------------------------------------
// List workspaces (for `manatray --list-chatgpt-workspaces`, read-only)
// ---------------------------------------------------------------------------

/// A workspace as reported by `wham/accounts/check`.
pub struct WorkspaceInfo {
    pub id: String,
    pub name: Option<String>,
    pub plan: Option<String>,
    pub personal: bool,
    pub deactivated: bool,
    /// Whether this is the workspace this login was created with.
    pub current: bool,
}

/// Result for a single Codex login (one Codex directory).
pub struct LoginWorkspaces {
    pub codex_home: Option<PathBuf>,
    pub result: Result<Vec<WorkspaceInfo>>,
}

/// Fetches workspaces for each configured login (once per Codex directory).
pub async fn list_workspaces(config: &Config) -> Vec<LoginWorkspaces> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for card in Codex::from_config(config) {
        let key = card.auth_path.as_deref().map(platform::path_key);
        if seen.contains(&key) {
            continue; // multiple cards, same login
        }
        seen.push(key);
        let result = workspaces_of(&card).await;
        out.push(LoginWorkspaces {
            codex_home: card.codex_home.clone(),
            result,
        });
    }
    out
}

async fn workspaces_of(card: &Codex) -> Result<Vec<WorkspaceInfo>> {
    let path = card.auth_path.clone().ok_or_else(|| {
        anyhow::anyhow!(tr!(
            "Codex-Ordner nicht gefunden oder auf einem Netzlaufwerk",
            "Codex folder not found or on a network drive"
        ))
    })?;
    let hint = card.login_hint();
    let explicit = card.explicit_home;
    let tokens = tokio::task::spawn_blocking(move || read_tokens(&path, &hint, explicit)).await??;

    let mut request = card
        .http
        .get(ACCOUNTS_URL)
        .bearer_auth(&tokens.access_token)
        .header("Accept", "application/json");
    if let Some(account) = tokens.account_id.as_deref() {
        request = request.header("ChatGPT-Account-Id", account);
    }
    let response = request.send().await.map_err(|_| {
        anyhow::anyhow!(tr!(
            "chatgpt.com nicht erreichbar",
            "Cannot reach chatgpt.com"
        ))
    })?;
    match response.status() {
        s if s.is_success() => {}
        StatusCode::UNAUTHORIZED => bail!(tr!(
            "Codex-Anmeldung abgelaufen – `{}` ausführen (401)",
            "Codex login expired – run `{}` (401)",
            card.login_hint()
        )),
        s => bail!(tr!(
            "Workspace-Liste nicht abrufbar ({s})",
            "Failed to fetch workspace list ({s})"
        )),
    }
    let value: serde_json::Value = read_json_limited(response).await?;
    Ok(parse_workspaces(&value, tokens.account_id.as_deref()))
}

/// Parses both known formats of `wham/accounts/check`: `accounts` as an array
/// or (older) as an object `{ "<id>": { "account": {...} } }`. Unknown entries
/// are skipped instead of failing the entire parse.
fn parse_workspaces(value: &serde_json::Value, current: Option<&str>) -> Vec<WorkspaceInfo> {
    use serde_json::Value;
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);

    // For each entry, pair the actual account object with the key ID (if any).
    let entries: Vec<(&Value, Option<&str>)> = match value.get("accounts") {
        Some(Value::Array(items)) => items.iter().map(|item| (item, None)).collect(),
        Some(Value::Object(map)) => map
            .iter()
            .filter(|(key, _)| key.as_str() != "default")
            .map(|(key, entry)| (entry.get("account").unwrap_or(entry), Some(key.as_str())))
            .collect(),
        _ => Vec::new(),
    };

    let mut list: Vec<WorkspaceInfo> = Vec::new();
    for (account, key) in entries {
        // First *valid* candidate (an empty "account_id" must not shadow "id").
        // `let ... else`: if the pattern does not match, run the `else` branch.
        let Some(id) = [
            text(account, "account_id"),
            text(account, "id"),
            key.map(str::to_string),
        ]
        .into_iter()
        .flatten()
        .find(|id| is_valid_account_id(id)) else {
            continue;
        };
        if list.iter().any(|w| w.id.eq_ignore_ascii_case(&id)) {
            continue;
        }
        list.push(WorkspaceInfo {
            current: current.is_some_and(|c| c.eq_ignore_ascii_case(&id)),
            name: text(account, "name"),
            plan: text(account, "plan_type"),
            personal: text(account, "structure").as_deref() == Some("personal"),
            deactivated: account
                .get("is_deactivated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            id,
        });
    }

    // Preserve ChatGPT's ordering if provided.
    if let Some(order) = value.get("account_ordering").and_then(Value::as_array) {
        let rank = |id: &str| {
            order
                .iter()
                .position(|o| o.as_str().is_some_and(|o| o.eq_ignore_ascii_case(id)))
                .unwrap_or(usize::MAX)
        };
        list.sort_by_key(|w| rank(&w.id));
    }
    list
}
// ---------------------------------------------------------------------------
// Response format
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    /// Workspace these values belong to (verified by `verify_workspace`).
    account_id: Option<String>,
    plan_type: Option<String>,
    rate_limit: Option<RateLimit>,
    #[serde(default, deserialize_with = "super::common::lenient")]
    credits: Option<Credits>,
    #[serde(default, deserialize_with = "super::common::lenient")]
    spend_control: Option<SpendControl>,
}

/// Spending limit set by the user or the workspace.
#[derive(Deserialize)]
struct SpendControl {
    reached: Option<bool>,
}

/// Bought credits that take over once the included limits are used up.
/// Format verified with a live response in Dec 2026 (`balance` is text, "0").
#[derive(Deserialize)]
struct Credits {
    has_credits: Option<bool>,
    unlimited: Option<bool>,
    balance: Option<serde_json::Value>,
    overage_limit_reached: Option<bool>,
}

impl Credits {
    /// `None` without credits: then there is nothing to show.
    fn into_extra(self, spend_limit_reached: bool) -> Option<ExtraUsage> {
        let unlimited = self.unlimited == Some(true);
        if self.has_credits == Some(false) && !unlimited {
            return None;
        }
        let balance = self
            .balance
            .as_ref()
            .and_then(super::common::number)
            .filter(|b| *b > 0.0);
        let detail = match balance {
            _ if unlimited => trs!("Credits unbegrenzt", "unlimited credits").to_string(),
            // Less than one credit would be rounded to "0".
            Some(b) if b < 1.0 => trs!("< 1 Credit übrig", "< 1 credit left").to_string(),
            Some(b) => tr!(
                "{} Credits übrig",
                "{} credits left",
                super::common::format_number(b)
            ),
            None => return None,
        };
        Some(ExtraUsage {
            active: Some(self.overage_limit_reached != Some(true) && !spend_limit_reached),
            remaining_fraction: None,
            detail,
        })
    }
}

#[derive(Deserialize)]
struct RateLimit {
    primary_window: Option<Window>,
    secondary_window: Option<Window>,
}

#[derive(Deserialize)]
struct Window {
    used_percent: Option<f64>,
    limit_window_seconds: Option<i64>,
    reset_at: Option<i64>,
}

impl UsageResponse {
    fn into_usage(self) -> Result<ProviderUsage> {
        let mut windows: Vec<(i64, UsageWindow)> = self
            .rate_limit
            .into_iter()
            .flat_map(|r| [r.primary_window, r.secondary_window])
            // `flatten` drops `None` entries (missing windows).
            .flatten()
            // Skip empty placeholder windows (no fields populated).
            .filter(|w| {
                w.used_percent.is_some() || w.limit_window_seconds.is_some() || w.reset_at.is_some()
            })
            .map(|w| {
                let seconds = w.limit_window_seconds.unwrap_or(0);
                let window = UsageWindow {
                    group: None,
                    label: window_label(seconds),
                    // Invalid values (negative, NaN) become "unknown".
                    remaining_fraction: w
                        .used_percent
                        .and_then(super::common::remaining_from_used_percent),
                    resets_at: w.reset_at.and_then(super::common::from_secs),
                    detail: None,
                    amount: None,
                    collapsed: false,
                };
                (seconds, window)
            })
            .collect();

        if windows.is_empty() {
            bail!(tr!(
                "keine Kontingentdaten (kein ChatGPT-Abo mit Codex-Zugang?)",
                "No usage data (no ChatGPT subscription with Codex access?)"
            ));
        }
        let spend_limit_reached = self.spend_control.and_then(|s| s.reached) == Some(true);
        // Shorter window first (5 hours before week); unknown durations last.
        windows.sort_by_key(|(seconds, _)| if *seconds > 0 { *seconds } else { i64::MAX });

        Ok(ProviderUsage {
            extra: self
                .credits
                .and_then(|credits| credits.into_extra(spend_limit_reached)),
            plan: self.plan_type.as_deref().and_then(plan_name),
            source: Some(trs!("Codex-Anmeldung", "Codex login").to_string()),
            windows: windows.into_iter().map(|(_, w)| w).collect(),
        })
    }
}

/// Label based on window duration: 5 hours, week, 30 days, or "N h".
fn window_label(seconds: i64) -> String {
    match seconds {
        18_000 => trs!("5 Stunden", "5 hours").to_string(),
        604_800 => trs!("Woche", "Week").to_string(),
        2_592_000 => trs!("30 Tage", "30 days").to_string(),
        86_400 => trs!("1 Tag", "1 day").to_string(),
        s if s >= 2 * 86_400 => tr!("{} Tage", "{} days", s / 86_400),
        s if s >= 86_400 => trs!("1 Tag", "1 day").to_string(),
        // Under an hour: minutes, otherwise "0 h" would appear.
        s if s > 0 && s < 3600 => tr!("{} Min", "{} min", (s + 59) / 60),
        s if s > 0 => tr!("{} Std", "{} h", (s + 1799) / 3600),
        _ => trs!("Kontingent", "Quota").to_string(),
    }
}

/// "plus" -> "Plus", "team" -> "Business" (the plan's current name).
fn plan_name(plan: &str) -> Option<String> {
    let known = match plan {
        "plus" => "Plus",
        "pro" => "Pro",
        "team" | "business" => "Business",
        "enterprise" => "Enterprise",
        "edu" => "Edu",
        "free" => "Free",
        // Unknown names only if they look harmless (no arbitrary server text).
        other => return super::common::plan_name(other),
    };
    Some(known.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<ProviderUsage> {
        serde_json::from_str::<UsageResponse>(json)
            .unwrap()
            .into_usage()
    }

    #[test]
    fn plus_plan_with_two_windows() {
        // Weekly window intentionally first: sorting is by duration.
        let usage = parse(
            r#"{"plan_type": "plus", "rate_limit": {
                "primary_window": {"used_percent": 12.0, "limit_window_seconds": 604800, "reset_at": 1798000000},
                "secondary_window": {"used_percent": 40.0, "limit_window_seconds": 18000, "reset_at": 1797720000}
            }, "credits": {"has_credits": false}}"#,
        )
        .unwrap();
        assert_eq!(usage.plan.as_deref(), Some("Plus"));
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label, "5 Stunden");
        assert!((usage.windows[0].remaining_fraction.unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(usage.windows[1].label, "Woche");
        assert!(usage.windows[1].resets_at.is_some());
    }

    #[test]
    fn pro_only_weekly_and_placeholder_skipped() {
        let usage = parse(
            r#"{"plan_type": "pro", "rate_limit": {
                "primary_window": {"used_percent": 5, "limit_window_seconds": 604800, "reset_at": 1798000000},
                "secondary_window": {}
            }}"#,
        )
        .unwrap();
        assert_eq!(usage.windows.len(), 1);
        assert_eq!(usage.windows[0].label, "Woche");
    }

    #[test]
    fn no_windows_is_error() {
        assert!(parse(r#"{"plan_type": "free", "rate_limit": null}"#).is_err());
    }

    #[test]
    fn ninety_percent_used_is_exactly_ten_percent_left() {
        // `1.0 - 90.0 / 100.0` produces 0.09999..., which would already be "red" (< 0.1).
        let usage = parse(
            r#"{"plan_type": "plus", "rate_limit": {
                "primary_window": {"used_percent": 90, "limit_window_seconds": 18000, "reset_at": 1797720000}
            }}"#,
        )
        .unwrap();
        assert!(usage.windows[0].remaining_fraction.unwrap() >= 0.1);
    }

    const A: &str = "0a1b2c3d-0000-4000-8000-00000000000a";
    const B: &str = "0a1b2c3d-0000-4000-8000-00000000000b";

    #[test]
    fn workspace_check() {
        // Arguments: requested, pinned?, login workspace, response.
        // Own workspace, response confirms it: ok.
        assert!(verify_workspace(Some(A), false, Some(A), Some(A)).is_ok());
        // Response without ID, requested own workspace (not pinned): ok.
        assert!(verify_workspace(Some(A), false, Some(A), None).is_ok());
        // Pinned (even if own): response must confirm it.
        assert!(verify_workspace(Some(A), true, Some(A), None).is_err());
        assert!(verify_workspace(Some(A), true, Some(A), Some(A)).is_ok());
        // Response belongs to a different workspace: error.
        assert!(verify_workspace(Some(B), true, Some(A), Some(A)).is_err());
        // Foreign workspace, response confirms it: ok (one login is enough).
        assert!(verify_workspace(Some(B), true, Some(A), Some(B)).is_ok());
        // Foreign workspace, response without ID: error.
        assert!(verify_workspace(Some(B), true, Some(A), None).is_err());
        // Login without its own ID, pinned, response confirms it: ok.
        assert!(verify_workspace(Some(B), true, None, Some(B)).is_ok());
        // No ID known at all: nothing to check.
        assert!(verify_workspace(None, false, None, None).is_ok());
        // Case-insensitive comparison.
        assert!(verify_workspace(Some(A), true, None, Some(&A.to_uppercase())).is_ok());
    }

    #[test]
    fn missing_login_explains_non_file_storage() {
        for store in ["keyring", "auto"] {
            let config = format!("cli_auth_credentials_store = '{store}'\nother = 'secret'");
            for explicit in [false, true] {
                let err = missing_login(&config, "custom codex login", explicit);
                assert!(!err.is::<NotConfigured>());
                let message = format!("{err:#}");
                assert!(message.contains(r#"cli_auth_credentials_store = "file""#));
                assert!(message.contains("custom codex login"));
                assert!(!message.contains("secret"));
            }
        }
    }

    #[test]
    fn missing_login_ignores_unrelated_or_invalid_settings() {
        for config in [
            "",
            "cli_auth_credentials_store = 'file'",
            "# cli_auth_credentials_store = 'keyring'",
            "[profile]\ncli_auth_credentials_store = 'auto'",
            "cli_auth_credentials_store = 'secret",
            "cli_auth_credentials_store = 42",
        ] {
            let err = missing_login(config, "codex login", false);
            assert!(err.is::<NotConfigured>());
            assert!(!format!("{err:#}").contains("secret"));
        }
        // Explicit cards keep the sign-in hint even without a config file.
        let err = missing_login("", "custom codex login", true);
        assert!(err.to_string().contains("custom codex login"));
    }

    #[test]
    fn explicit_home_and_empty_values() {
        #[cfg(windows)]
        let home = r"C:\\Users\\O'Brien\\.codex-x";
        #[cfg(unix)]
        let home = "/home/O'Brien/.codex-x";
        let cfg: Config = toml::from_str(&format!(
            r#"
            [[providers.chatgpt.accounts]]
            name = "   "
            codex_home = ""
            workspace_id = " "

            [[providers.chatgpt.accounts]]
            name = "Aus"
            enabled = false

            [[providers.chatgpt.accounts]]
            name = "O'Brien"
            codex_home = "{home}"
            "#
        ))
        .unwrap();
        let cards = Codex::from_config(&cfg);
        // "Aus" is disabled; the other two remain.
        assert_eq!(cards.len(), 2);
        // Empty values count as unset.
        assert_eq!(cards[0].display_name(), "ChatGPT · Konto");
        assert!(!cards[0].explicit_home);
        assert!(cards[0].workspace_id.is_none());
        // Configured folder: card always visible, escape apostrophes for the shell.
        assert!(cards[1].explicit_home);
        assert_eq!(cards[1].configured_locally(), Some(true));
        #[cfg(windows)]
        assert!(cards[1].login_hint().contains("O''Brien"));
        #[cfg(unix)]
        assert!(cards[1].login_hint().contains(r"O'\''Brien"));
    }

    #[test]
    fn card_ids_are_stable_and_unique() {
        let mut used = Vec::new();
        assert_eq!(unique_id("Firma A", &mut used), "chatgpt-firma-a");
        assert_eq!(unique_id("  Firma   A ", &mut used), "chatgpt-firma-a-2");
        assert_eq!(unique_id("Persönlich", &mut used), "chatgpt-persoenlich");
        assert_eq!(unique_id("!!!", &mut used), "chatgpt-konto");
    }

    #[test]
    fn workspace_list_both_formats() {
        // New format: list.
        let list = serde_json::json!({
            "accounts": [
                {"id": A, "name": "Firma A", "plan_type": "team", "structure": "workspace"},
                {"id": B, "name": null, "plan_type": "free", "structure": "personal"},
                {"id": "keine-uuid!", "name": "kaputt"}
            ],
            "account_ordering": [B, A]
        });
        let ws = parse_workspaces(&list, Some(A));
        assert_eq!(ws.len(), 2); // invalid ID skipped
        assert_eq!(ws[0].id, B); // order from account_ordering
        assert!(ws[0].personal);
        assert!(ws[1].current);
        assert_eq!(ws[1].name.as_deref(), Some("Firma A"));

        // Older format: object with "default" duplicate.
        let map = serde_json::json!({
            "accounts": {
                "default": {"account": {"account_id": A}},
                A: {"account": {"account_id": A, "name": "Firma A", "plan_type": "team"}}
            }
        });
        let ws = parse_workspaces(&map, None);
        assert_eq!(ws.len(), 1);
        assert_eq!(ws[0].plan.as_deref(), Some("team"));
    }

    #[test]
    fn from_config_builds_one_card_per_account() {
        #[cfg(windows)]
        let home = r"C:\x\.codex-arbeit";
        #[cfg(unix)]
        let home = "/home/x/.codex-arbeit";
        let cfg: Config = toml::from_str(&format!(
            r#"
            [[providers.chatgpt.accounts]]
            name = "Privat"
            [[providers.chatgpt.accounts]]
            name = "Firma A"
            codex_home = '{home}'
            "#
        ))
        .unwrap();
        let cards = Codex::from_config(&cfg);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[1].id(), "chatgpt-firma-a");
        assert_eq!(cards[1].display_name(), "ChatGPT · Firma A");
        assert_eq!(cards[1].kind(), "chatgpt");
        assert!(cards[1].login_hint().contains(".codex-arbeit"));

        // Without entries: a single card as before.
        let cards = Codex::from_config(&Config::default());
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id(), "chatgpt");
    }

    #[test]
    fn account_ids() {
        assert!(is_valid_account_id("0a1b2c3d-0000-4000-8000-0123456789ab"));
        assert!(!is_valid_account_id(""));
        assert!(!is_valid_account_id("abc def"));
        assert!(!is_valid_account_id("acc_123"));
    }

    #[test]
    fn labels() {
        assert_eq!(window_label(18_000), "5 Stunden");
        assert_eq!(window_label(604_800), "Woche");
        assert_eq!(window_label(2_592_000), "30 Tage");
        assert_eq!(window_label(10_800), "3 Std");
        assert_eq!(window_label(0), "Kontingent");
        assert_eq!(window_label(1_800), "30 Min");
        assert_eq!(window_label(90_000), "1 Tag");
        assert_eq!(window_label(172_800), "2 Tage");
        assert_eq!(plan_name("team").as_deref(), Some("Business"));
    }

    #[test]
    fn credits_after_the_included_limits() {
        let usage = |credits: &str| {
            parse(&format!(
                r#"{{"rate_limit": {{"primary_window": {{"used_percent": 100, "limit_window_seconds": 18000}}}},
                    "credits": {credits}}}"#
            ))
            .unwrap()
        };
        let some = usage(r#"{"has_credits": true, "unlimited": false, "balance": "1250.4"}"#);
        assert!(some.runs_on_extra());
        assert_eq!(some.extra.unwrap().detail, "1.250 Credits übrig");
        assert!(usage(r#"{"unlimited": true, "balance": null}"#).runs_on_extra());
        for blocked in [
            r#"{"balance": 5, "overage_limit_reached": true, "unlimited": null}"#,
            r#"{"balance": 5}, "spend_control": {"reached": true}"#,
        ] {
            let blocked = usage(blocked);
            assert!(!blocked.runs_on_extra() && blocked.extra.is_some());
        }
        // Live response of an account without credits; changed format.
        let none = usage(r#"{"balance": "0", "has_credits": false, "unlimited": false}"#);
        assert!(none.extra.is_none());
        assert!(usage(r#""neu""#).extra.is_none());
    }
}
