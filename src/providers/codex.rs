//! ChatGPT-Abo (Plus/Pro/Business) über die Anmeldung der Codex CLI.
//!
//! Quelle wie bei CodexBar (docs/codex.md): `GET https://chatgpt.com/backend-api/wham/usage`
//! mit dem OAuth-Token aus `auth.json` im Codex-Ordner (`%USERPROFILE%\.codex`,
//! `$CODEX_HOME` oder pro Karte konfiguriert). Inoffiziell, kann sich ändern.
//! Rein lesend, verbraucht kein Kontingent.
//!
//! Mehrere Karten: Jeder Eintrag in `[[providers.chatgpt.accounts]]` ist eine
//! eigene `Codex`-Instanz mit eigenem Codex-Ordner und optional fester Workspace-ID.
//! Die Antwort enthält die Workspace-ID; passt sie nicht zur angefragten, zeigt
//! die Karte einen Fehler statt womöglich falscher Werte.
//!
//! Antwort: `plan_type` und `rate_limit.primary_window` / `secondary_window` mit
//! `used_percent` (0–100), `limit_window_seconds` (18000 = 5 Std, 604800 = Woche)
//! und `reset_at` (Unix-Sekunden). Welches Fenster welches ist, erkennen wir an der
//! Dauer, nicht an der Reihenfolge.
//!
//! Den Token erneuert nur die Codex CLI selbst; wir schreiben nie in `.codex`.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use reqwest::StatusCode;
use serde::Deserialize;

use super::{NotConfigured, Provider, http_client, read_json_limited};
use crate::config::Config;
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::is_header_safe;

const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
/// Liste der Workspaces einer Anmeldung (nutzt die Codex CLI selbst; nur lesend).
const ACCOUNTS_URL: &str = "https://chatgpt.com/backend-api/wham/accounts/check";

pub struct Codex {
    http: reqwest::Client,
    /// Eindeutige Karten-ID, z. B. "chatgpt" oder "chatgpt-firma-a".
    id: String,
    display_name: String,
    /// `auth.json` dieser Anmeldung (`None`, wenn der Benutzerordner fehlt).
    auth_path: Option<PathBuf>,
    /// Tatsächlich verwendeter Codex-Ordner, falls nicht der Standard
    /// (aus der Konfiguration oder `$env:CODEX_HOME`). Für Hinweise und die CLI.
    codex_home: Option<PathBuf>,
    /// Ordner ausdrücklich in der Konfiguration angegeben? Dann ist eine fehlende
    /// Anmeldung ein sichtbarer Fehler ("hier anmelden"), kein stilles Ausblenden.
    explicit_home: bool,
    /// Fest gewünschter Workspace; `None` = der Workspace der Anmeldung.
    workspace_id: Option<String>,
}

impl Codex {
    /// Eine Karte pro konfiguriertem (und eingeschaltetem) Konto, sonst genau
    /// eine aus der normalen Anmeldung.
    pub fn from_config(config: &Config) -> Vec<Codex> {
        let accounts = config
            .providers
            .get("chatgpt")
            .map(|p| p.accounts.as_slice())
            .unwrap_or_default();
        // Ein HTTP-Client für alle Karten: `clone()` teilt intern denselben
        // Verbindungspool, kopiert also nichts Teures.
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
            // Pro Konto abschaltbar (`enabled = false`); die ID wird trotzdem
            // vergeben, damit sich die IDs der anderen Karten nicht verschieben.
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
        // Ohne Angabe gilt wie bei der Codex CLI: `$env:CODEX_HOME`, sonst `~\.codex`.
        // Relative Angaben beziehen sich auf das Benutzerverzeichnis – genauso wie
        // beim Login-Fenster, das dort startet. Sonst läsen Login und Abfrage
        // verschiedene Ordner.
        let configured_home = configured_home.map(|home| match dirs::home_dir() {
            Some(user) if home.is_relative() => user.join(home),
            _ => home,
        });
        let codex_home = configured_home.or_else(env_codex_home);
        let auth_path = match &codex_home {
            Some(home) => Some(home.join("auth.json")),
            None => dirs::home_dir().map(|h| h.join(".codex").join("auth.json")),
        };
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

    /// Befehl zum Neu-Anmelden, passend zum Codex-Ordner dieser Karte.
    fn login_hint(&self) -> String {
        match &self.codex_home {
            // In PowerShell-Strings mit '…' wird ein ' als '' geschrieben.
            Some(home) => format!(
                "$env:CODEX_HOME='{}'; codex login",
                home.display().to_string().replace('\'', "''")
            ),
            None => "codex login".to_string(),
        }
    }
}

/// `$env:CODEX_HOME`, falls gesetzt und nicht leer.
fn env_codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

/// Leere Pfadangabe (`codex_home = ""`) zählt wie keine – sonst würde
/// `auth.json` im aktuellen Arbeitsverzeichnis gesucht.
fn non_empty_path(path: Option<&PathBuf>) -> Option<PathBuf> {
    path.filter(|p| !p.as_os_str().is_empty()).cloned()
}

/// Stabile Karten-ID aus dem Namen ("Firma A" -> "chatgpt-firma-a"). Die ID hängt
/// nur am Namen, damit gespeicherte Reihenfolgen einen Neustart überstehen.
fn unique_id(name: &str, used: &mut Vec<String>) -> String {
    // Umlaute lesbar umschreiben ("Persönlich" -> "persoenlich"), Rest -> '-'.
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
    // Mehrfache und äußere Bindestriche entfernen.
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
        // Bewusst nicht "codex": Ältere Konfigurationen enthalten noch
        // `[providers.codex] enabled = false` aus der Platzhalter-Zeit.
        "chatgpt"
    }

    fn supports_login(&self) -> bool {
        true
    }

    fn login_command(&self) -> Option<Result<crate::login::LoginCommand>> {
        use crate::login::{LoginCommand, files_in_subdirs, find_program, not_installed};
        // Wo die Codex CLI liegen kann: $CODEX_BIN, PATH, WinGet-Paketordner.
        let mut extra: Vec<PathBuf> = std::env::var_os("CODEX_BIN")
            .map(PathBuf::from)
            .into_iter()
            .collect();
        if let Some(packages) = crate::login::winget_packages() {
            extra.extend(files_in_subdirs(
                &packages,
                "OpenAI.Codex_",
                "codex-x86_64-pc-windows-msvc.exe",
            ));
            extra.extend(files_in_subdirs(&packages, "OpenAI.Codex_", "codex.exe"));
        }
        Some(
            find_program("codex.exe", &extra)
                .map(|program| LoginCommand {
                    program,
                    args: vec!["login"],
                    // Eigener Codex-Ordner dieser Karte (zweites Konto) – sonst der Standard.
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
        // Ausdrücklich konfigurierte Karten immer zeigen (ggf. mit "hier anmelden").
        if self.explicit_home {
            return Some(true);
        }
        // `as_ref()` leiht den Pfad nur aus (sonst würde er aus `self` herausbewegt);
        // `?` beendet bei `None` die Funktion mit `None`.
        Some(self.auth_path.as_ref()?.exists())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let path = self.auth_path.clone().ok_or_else(|| {
            anyhow::anyhow!(tr!(
                "Benutzerordner nicht gefunden",
                "Home folder not found"
            ))
        })?;
        // Dateizugriff ist blockierend: in einem eigenen Thread, damit er die
        // anderen Provider nicht aufhält. `??`: erst der Thread-, dann unser Fehler.
        // `move` gibt der Closure eigene Kopien von Pfad und Hinweis mit.
        let hint = self.login_hint();
        let explicit = self.explicit_home;
        let tokens =
            tokio::task::spawn_blocking(move || read_tokens(&path, &hint, explicit)).await??;

        // Welcher Workspace? Der konfigurierte, sonst der der Anmeldung.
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

/// Stellt sicher, dass die Werte zum angefragten Workspace gehören.
///
/// | Antwort nennt …          | Ergebnis                                              |
/// |--------------------------|-------------------------------------------------------|
/// | den angefragten Workspace| ok                                                    |
/// | einen anderen Workspace  | Fehler                                                |
/// | keinen Workspace         | ok nur ohne feste `workspace_id` und wenn der Workspace |
/// |                          | der Anmeldung angefragt war; sonst Fehler             |
///
/// (Live geprüft: Die Antwort enthält normalerweise `account_id`.)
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
        // Fest konfigurierter Workspace muss immer bestätigt werden.
        (Some(_), None) if explicit_workspace => Err(not_confirmed()),
        // Ohne Bestätigung nur, wenn es der Workspace der Anmeldung selbst ist.
        (Some(req), None) if token_account.is_some_and(|t| same(t, req)) => Ok(()),
        (Some(_), None) => Err(not_confirmed()),
        // Gar keine ID bekannt (alte Anmeldung): wie bisher, nichts zu prüfen.
        (None, _) => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Anmeldung der Codex CLI (nur lesen)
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

/// Liest die Anmeldung. `hint` ist der passende Befehl zum Neu-Anmelden;
/// `explicit_home`: Ordner stand in der Konfiguration (dann ist "fehlt" ein Fehler).
fn read_tokens(path: &Path, hint: &str, explicit_home: bool) -> Result<Tokens> {
    let text = std::fs::read_to_string(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound if explicit_home => {
            anyhow::anyhow!(tr!(
                "keine Codex-Anmeldung in diesem Ordner – `{hint}` ausführen",
                "No Codex login in this folder – run `{hint}`"
            ))
        }
        std::io::ErrorKind::NotFound => anyhow::Error::from(NotConfigured(trs!(
            "nicht angemeldet (keine Codex-Anmeldung)",
            "Not signed in (no Codex login)"
        ))),
        kind => anyhow::anyhow!(tr!(
            "auth.json nicht lesbar ({kind})",
            "Cannot read auth.json ({kind})"
        )),
    })?;
    // Innere serde-Meldung verwerfen: Sie könnte Teile der Datei (Token) zitieren.
    let file: AuthFile = serde_json::from_str(&text)
        .map_err(|_| anyhow::anyhow!(tr!("auth.json nicht lesbar", "Cannot read auth.json")))?;
    // Ohne `tokens` ist die CLI per API-Key angemeldet: Dafür gibt es keine Abo-Kontingente.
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
    // Eine vorhandene, aber ungültige Workspace-ID nicht einfach weglassen: Dann
    // käme womöglich das Kontingent eines *anderen* Workspaces zurück.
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

/// Workspace-IDs sind UUIDs (Hex-Ziffern und Bindestriche).
fn is_valid_account_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

// ---------------------------------------------------------------------------
// Workspaces auflisten (für `manatray --list-chatgpt-workspaces`, nur lesend)
// ---------------------------------------------------------------------------

/// Ein Workspace, wie ihn `wham/accounts/check` meldet.
pub struct WorkspaceInfo {
    pub id: String,
    pub name: Option<String>,
    pub plan: Option<String>,
    pub personal: bool,
    pub deactivated: bool,
    /// Ist das der Workspace, mit dem diese Anmeldung erstellt wurde?
    pub current: bool,
}

/// Ergebnis für eine Codex-Anmeldung (einen Codex-Ordner).
pub struct LoginWorkspaces {
    pub codex_home: Option<PathBuf>,
    pub result: Result<Vec<WorkspaceInfo>>,
}

/// Fragt für jede konfigurierte Anmeldung (jeden Codex-Ordner einmal) die
/// Workspaces ab.
pub async fn list_workspaces(config: &Config) -> Vec<LoginWorkspaces> {
    // Windows unterscheidet bei Pfaden nicht zwischen Groß- und Kleinschreibung,
    // also vergleichen wir in Kleinbuchstaben.
    let key = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().to_lowercase());
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for card in Codex::from_config(config) {
        if seen.contains(&key(&card.auth_path)) {
            continue; // mehrere Karten, dieselbe Anmeldung
        }
        seen.push(key(&card.auth_path));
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
            "Benutzerordner nicht gefunden",
            "Home folder not found"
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

/// Liest beide bekannten Formate von `wham/accounts/check`: `accounts` als Liste
/// oder (älter) als Objekt `{ "<id>": { "account": {...} } }`. Unbekanntes wird
/// übersprungen statt das Ganze scheitern zu lassen.
fn parse_workspaces(value: &serde_json::Value, current: Option<&str>) -> Vec<WorkspaceInfo> {
    use serde_json::Value;
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);

    // Pro Eintrag das eigentliche Konto-Objekt und (falls vorhanden) die ID aus dem Schlüssel.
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
        // Erster *gültiger* Kandidat (ein leeres "account_id" soll "id" nicht verdecken).
        // `let … else`: Passt das Muster nicht, wird der `else`-Zweig ausgeführt.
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

    // Reihenfolge wie bei ChatGPT, falls angegeben.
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
// Antwortformat
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsageResponse {
    /// Workspace, zu dem die Werte gehören (zur Kontrolle, siehe `verify_workspace`).
    account_id: Option<String>,
    plan_type: Option<String>,
    rate_limit: Option<RateLimit>,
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
            // `flatten` entfernt die `None`-Einträge (fehlende Fenster).
            .flatten()
            // Leere Platzhalter-Fenster (ohne jede Angabe) überspringen.
            .filter(|w| {
                w.used_percent.is_some() || w.limit_window_seconds.is_some() || w.reset_at.is_some()
            })
            .map(|w| {
                let seconds = w.limit_window_seconds.unwrap_or(0);
                let window = UsageWindow {
                    group: None,
                    label: window_label(seconds),
                    remaining_fraction: w
                        .used_percent
                        .filter(|u| u.is_finite())
                        .map(|u| ((100.0 - u) / 100.0).clamp(0.0, 1.0)),
                    resets_at: w.reset_at.and_then(|ts| Utc.timestamp_opt(ts, 0).single()),
                    detail: None,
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
        // Kürzeres Fenster zuerst (5 Stunden vor Woche); unbekannte Dauer ans Ende.
        windows.sort_by_key(|(seconds, _)| if *seconds > 0 { *seconds } else { i64::MAX });

        Ok(ProviderUsage {
            plan: self.plan_type.as_deref().map(plan_name),
            source: Some(trs!("Codex-Anmeldung", "Codex login").to_string()),
            windows: windows.into_iter().map(|(_, w)| w).collect(),
        })
    }
}

/// Bezeichnung nach Fensterlänge: 5 Stunden, Woche, 30 Tage oder "N Std".
fn window_label(seconds: i64) -> String {
    match seconds {
        18_000 => trs!("5 Stunden", "5 hours").to_string(),
        604_800 => trs!("Woche", "Week").to_string(),
        2_592_000 => trs!("30 Tage", "30 days").to_string(),
        86_400 => trs!("1 Tag", "1 day").to_string(),
        s if s >= 86_400 => tr!("{} Tage", "{} days", s / 86_400),
        s if s > 0 => tr!("{} Std", "{} h", (s + 1799) / 3600),
        _ => trs!("Kontingent", "Quota").to_string(),
    }
}

/// "plus" -> "Plus", "team" -> "Business" (so heißt der Plan inzwischen).
fn plan_name(plan: &str) -> String {
    match plan {
        "plus" => "Plus".to_string(),
        "pro" => "Pro".to_string(),
        "team" | "business" => "Business".to_string(),
        "enterprise" => "Enterprise".to_string(),
        "edu" => "Edu".to_string(),
        "free" => "Free".to_string(),
        other => other.to_string(),
    }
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
        // Wochenfenster absichtlich zuerst: Die Sortierung erfolgt nach Dauer.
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
        // `1.0 - 90.0 / 100.0` ergibt 0.09999…, das wäre schon "rot" (< 0.1).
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
        // Argumente: angefragt, fest konfiguriert?, Workspace der Anmeldung, Antwort.
        // Eigener Workspace, Antwort bestätigt ihn: ok.
        assert!(verify_workspace(Some(A), false, Some(A), Some(A)).is_ok());
        // Antwort ohne ID, angefragt war der eigene (nicht fest konfiguriert): ok.
        assert!(verify_workspace(Some(A), false, Some(A), None).is_ok());
        // Fest konfiguriert (auch = eigener): Antwort muss ihn bestätigen.
        assert!(verify_workspace(Some(A), true, Some(A), None).is_err());
        assert!(verify_workspace(Some(A), true, Some(A), Some(A)).is_ok());
        // Antwort gehört zu einem anderen Workspace: Fehler.
        assert!(verify_workspace(Some(B), true, Some(A), Some(A)).is_err());
        // Fremder Workspace, Antwort bestätigt ihn: ok (eine Anmeldung reicht).
        assert!(verify_workspace(Some(B), true, Some(A), Some(B)).is_ok());
        // Fremder Workspace, Antwort ohne ID: Fehler.
        assert!(verify_workspace(Some(B), true, Some(A), None).is_err());
        // Anmeldung ohne eigene ID, fest konfiguriert, Antwort bestätigt: ok.
        assert!(verify_workspace(Some(B), true, None, Some(B)).is_ok());
        // Gar keine ID bekannt: nichts zu prüfen.
        assert!(verify_workspace(None, false, None, None).is_ok());
        // Groß-/Kleinschreibung egal.
        assert!(verify_workspace(Some(A), true, None, Some(&A.to_uppercase())).is_ok());
    }

    #[test]
    fn explicit_home_and_empty_values() {
        let cfg: Config = toml::from_str(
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
            codex_home = "C:\\Users\\O'Brien\\.codex-x"
            "#,
        )
        .unwrap();
        let cards = Codex::from_config(&cfg);
        // "Aus" ist abgeschaltet, die anderen beiden bleiben.
        assert_eq!(cards.len(), 2);
        // Leere Werte zählen wie nicht gesetzt.
        assert_eq!(cards[0].display_name(), "ChatGPT · Konto");
        assert!(!cards[0].explicit_home);
        assert!(cards[0].workspace_id.is_none());
        // Konfigurierter Ordner: Karte immer sichtbar, Hinweis mit PowerShell-Escaping.
        assert!(cards[1].explicit_home);
        assert_eq!(cards[1].configured_locally(), Some(true));
        assert!(cards[1].login_hint().contains("O''Brien"));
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
        // Neues Format: Liste.
        let list = serde_json::json!({
            "accounts": [
                {"id": A, "name": "Firma A", "plan_type": "team", "structure": "workspace"},
                {"id": B, "name": null, "plan_type": "free", "structure": "personal"},
                {"id": "keine-uuid!", "name": "kaputt"}
            ],
            "account_ordering": [B, A]
        });
        let ws = parse_workspaces(&list, Some(A));
        assert_eq!(ws.len(), 2); // ungültige ID übersprungen
        assert_eq!(ws[0].id, B); // Reihenfolge aus account_ordering
        assert!(ws[0].personal);
        assert!(ws[1].current);
        assert_eq!(ws[1].name.as_deref(), Some("Firma A"));

        // Älteres Format: Objekt mit "default"-Duplikat.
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
        let cfg: Config = toml::from_str(
            r#"
            [[providers.chatgpt.accounts]]
            name = "Privat"
            [[providers.chatgpt.accounts]]
            name = "Firma A"
            codex_home = 'C:\x\.codex-arbeit'
            "#,
        )
        .unwrap();
        let cards = Codex::from_config(&cfg);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[1].id(), "chatgpt-firma-a");
        assert_eq!(cards[1].display_name(), "ChatGPT · Firma A");
        assert_eq!(cards[1].kind(), "chatgpt");
        assert!(cards[1].login_hint().contains(".codex-arbeit"));

        // Ohne Einträge: genau eine Karte wie bisher.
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
        assert_eq!(plan_name("team"), "Business");
    }
}
