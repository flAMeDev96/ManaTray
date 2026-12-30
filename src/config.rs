//! Configuration loaded from `config.toml` in the settings folder
//! (`%APPDATA%\ManaTray`, `~/Library/Application Support/ManaTray`, `~/.config/ManaTray`).
//!
//! If the file is missing, it is created with default values (and comments)
//! in the display language of the system.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::Deserialize;

/// `#[serde(default)]` means: if a field is missing in the TOML file,
/// serde takes the value from `Default::default()` (see `impl Default` below).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Language: "auto" (follow the system), "de", or "en". Omitted = "auto".
    pub language: Option<String>,
    /// Refresh interval in minutes.
    pub refresh_minutes: u64,
    /// One `[providers.<id>]` section per provider ID.
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Safe mode when the file is broken: we cannot tell which providers were
    /// intentionally disabled, so we prefer not to query any of them.
    /// `#[serde(skip)]`: never in the file, only set in code.
    #[serde(skip)]
    pub all_disabled: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ProviderConfig {
    /// `None` = not specified, so the provider's default applies.
    pub enabled: Option<bool>,
    /// Region for providers with separate servers (e.g. z.ai: "global" or "china").
    pub region: Option<String>,
    /// Subscription tier where the API does not report it (GitHub Copilot: "pro", "pro+", "max").
    pub plan: Option<String>,
    /// Manual monthly quota (overrides the value derived from `plan`).
    pub monthly_limit: Option<f64>,
    /// ChatGPT only: multiple accounts/workspaces, one card per entry
    /// (`[[providers.chatgpt.accounts]]`). Empty = one card from the regular
    /// Codex login.
    pub accounts: Vec<ChatGptAccount>,
}

/// A ChatGPT card. Contains no secrets: credentials live in the
/// Codex CLI (`auth.json` in the respective Codex directory).
///
/// `deny_unknown_fields`: a typo like `workspace = ...` instead of `workspace_id`
/// invalidates the file (error shown in the panel) instead of being silently
/// ignored – otherwise the card would quietly show a different workspace.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatGptAccount {
    /// Display name of the card, e.g. "Company A".
    pub name: String,
    /// Disable an individual card (`enabled = false`). Omitted = enabled.
    pub enabled: Option<bool>,
    /// Codex directory for this login (like `CODEX_HOME`). Empty = default
    /// (`~/.codex`).
    pub codex_home: Option<std::path::PathBuf>,
    /// Workspace whose quota this card displays. Empty = the workspace
    /// this login was created with. Run `manatray --list-chatgpt-workspaces`
    /// to list IDs.
    pub workspace_id: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            language: None,
            refresh_minutes: 5,
            providers: BTreeMap::new(),
            all_disabled: false,
        }
    }
}

/// Allowed range for the refresh interval: 1 minute to 1 day.
const MIN_MINUTES: u64 = 1;
const MAX_MINUTES: u64 = 24 * 60;

impl Config {
    /// Whether the provider is enabled. Falls back to `default` if unset.
    pub fn is_enabled(&self, id: &str, default: bool) -> bool {
        if self.all_disabled {
            return false;
        }
        self.providers
            .get(id)
            .and_then(|p| p.enabled)
            .unwrap_or(default)
    }

    /// Refresh interval in minutes, clamped to the allowed range
    /// (also prevents overflow for absurdly large values).
    pub fn refresh_minutes(&self) -> u64 {
        self.refresh_minutes.clamp(MIN_MINUTES, MAX_MINUTES)
    }

    pub fn refresh_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.refresh_minutes() * 60)
    }
}

const DEFAULT_CONFIG_DE: &str = r#"# ManaTray – Konfiguration
# Änderungen werden beim nächsten Start übernommen.

# Sprache: "auto" (wie das System), "de" oder "en" (auch im Panel umschaltbar)
language = "auto"

# Abfrage-Intervall in Minuten (mindestens 1)
refresh_minutes = 5

[providers.antigravity]
enabled = true

[providers.claude]
# OAuth aus der Claude-Code-Anmeldung, sonst sessionKey (im Panel eintragen)
enabled = true

[providers.huggingface]
# ZeroGPU-Tageskontingent; Token im Panel eintragen
enabled = true

[providers.magnific]
# Credits des Abos (experimentell); API-Key im Panel eintragen
enabled = true

# Weitere Anbieter: API-Key im Panel unter Einstellungen → Anmeldungen eintragen.
# Experimentell, noch nicht mit echten Konten getestet.
[providers.copilot]
# GitHub Copilot: Abo-Stufe "pro", "pro+" oder "max" (alte Jahresabos:
# "pro-legacy", "pro+-legacy"); monthly_limit überschreibt das Kontingent
enabled = true
# plan = "pro"
# monthly_limit = 1500

[providers.zai]
# z.ai GLM Coding Plan; region = "china" für BigModel
enabled = true

[providers.minimax]
enabled = true

[providers.kimi]
# Kimi Code; region = "global" für internationale Konten
enabled = true

[providers.mistral]
enabled = true

[providers.elevenlabs]
enabled = true

[providers.deepl]
enabled = true

[providers.grok]
# Grok-Abo über die Grok CLI (grok login)
enabled = true

[providers.muse]
# Muse Code über die Muse CLI (muse login)
enabled = true

[providers.opencode]
# OpenCode Go; Key im Panel oder aus der Anmeldung der OpenCode CLI
enabled = true

[providers.openrouter]
enabled = true

[providers.deepseek]
enabled = true

[providers.chatgpt]
# ChatGPT-Abo über die Anmeldung der Codex CLI (codex login)
enabled = true

# Mehrere ChatGPT-Konten/Workspaces: je ein Abschnitt pro Karte. Ohne Abschnitte
# gibt es eine Karte aus der normalen Codex-Anmeldung. Workspace-IDs zeigt
# `manatray --list-chatgpt-workspaces`. Beispiel:
#
# [[providers.chatgpt.accounts]]
# name = "Privat"
#
# [[providers.chatgpt.accounts]]
# name = "Firma A"
# codex_home = '.codex-arbeit'  # Ordner im Benutzerverzeichnis
# workspace_id = "00000000-0000-0000-0000-000000000000"
"#;

const DEFAULT_CONFIG_EN: &str = r#"# ManaTray – configuration
# Changes take effect after restarting ManaTray.

# Language: "auto" (system default), "de" or "en" (can also be switched in the panel)
language = "auto"

# Refresh interval in minutes (at least 1)
refresh_minutes = 5

[providers.antigravity]
enabled = true

[providers.claude]
# OAuth from the Claude Code login, otherwise sessionKey (enter it in the panel)
enabled = true

[providers.huggingface]
# Daily ZeroGPU quota; enter your token in the panel
enabled = true

[providers.magnific]
# Subscription credits (experimental); enter your API key in the panel
enabled = true

# More providers: enter the API key in the panel under Settings → Sign-ins.
# Experimental, not yet tested with real accounts.
[providers.copilot]
# GitHub Copilot: plan "pro", "pro+" or "max" (legacy annual plans:
# "pro-legacy", "pro+-legacy"); monthly_limit overrides the allowance
enabled = true
# plan = "pro"
# monthly_limit = 1500

[providers.zai]
# z.ai GLM Coding Plan; region = "china" for BigModel
enabled = true

[providers.minimax]
enabled = true

[providers.kimi]
# Kimi Code; region = "global" for international accounts
enabled = true

[providers.mistral]
enabled = true

[providers.elevenlabs]
enabled = true

[providers.deepl]
enabled = true

[providers.grok]
# Grok subscription via the Grok CLI (grok login)
enabled = true

[providers.muse]
# Muse Code via the Muse CLI (muse login)
enabled = true

[providers.opencode]
# OpenCode Go; key from the panel or from the OpenCode CLI login
enabled = true

[providers.openrouter]
enabled = true

[providers.deepseek]
enabled = true

[providers.chatgpt]
# ChatGPT subscription via the Codex CLI login (codex login)
enabled = true

# Multiple ChatGPT accounts/workspaces: one section per card. Without sections
# there is one card from the normal Codex login. Workspace IDs are shown by
# `manatray --list-chatgpt-workspaces`. Example:
#
# [[providers.chatgpt.accounts]]
# name = "Personal"
#
# [[providers.chatgpt.accounts]]
# name = "Company A"
# codex_home = '.codex-work'  # folder in your home directory
# workspace_id = "00000000-0000-0000-0000-000000000000"
"#;

/// Path to the configuration file.
pub fn config_path() -> PathBuf {
    // Development builds only: a separate folder, so testing does not touch the
    // settings of an installed ManaTray.
    if cfg!(debug_assertions)
        && let Some(dir) = std::env::var_os("MANATRAY_DEV_CONFIG_DIR")
    {
        return PathBuf::from(dir).join("config.toml");
    }
    // `dirs::config_dir()` returns the usual folder of the system, on Windows %APPDATA%.
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ManaTray")
        .join("config.toml")
}

/// Loads the configuration and sets the language. On error, the app still
/// starts, but in safe mode without making requests – and with an error
/// message for the panel.
pub fn load() -> (Config, Option<String>) {
    // Set the system language first so load errors are already in the right language.
    crate::i18n::set(crate::i18n::system());
    match try_load() {
        Ok(cfg) => {
            crate::i18n::set(crate::i18n::resolve(cfg.language.as_deref()));
            (cfg, None)
        }
        Err(err) => {
            let safe = Config {
                all_disabled: true,
                ..Config::default()
            };
            let message = tr!(
                "{err:#} – keine Abfragen, bis die Datei korrigiert ist",
                "{err:#} – no requests until the file is fixed"
            );
            (safe, Some(message))
        }
    }
}

fn try_load() -> Result<Config> {
    let path = config_path();
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| tr!("Ordner {} anlegen", "create folder {}", dir.display()))?;
        }
        // Create the file with comments in the display language of the system.
        let template = match crate::i18n::system() {
            crate::i18n::Lang::De => DEFAULT_CONFIG_DE,
            crate::i18n::Lang::En => DEFAULT_CONFIG_EN,
        };
        std::fs::write(&path, template)
            .with_context(|| tr!("{} schreiben", "write {}", path.display()))?;
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| tr!("{} lesen", "read {}", path.display()))?;
    // `map_err` replaces the error with our own description (see below).
    toml::from_str(&text).map_err(|err| {
        anyhow::anyhow!(tr!(
            "{} ist ungültig ({})",
            "{} is invalid ({})",
            path.display(),
            describe_toml_error(&err, &text)
        ))
    })
}

/// Error description without file contents: `toml`'s default message quotes
/// the offending line – if a token were accidentally placed there, it would
/// end up in the panel. Report only line/column and the message if it quotes no value.
fn describe_toml_error(err: &toml::de::Error, text: &str) -> String {
    let position = err.span().map(|span| {
        // `get(..)` instead of `[..]`: no panic if the position doesn't match.
        let before = text.get(..span.start).unwrap_or("");
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        tr!(
            "Zeile {line}, Spalte {column}",
            "line {line}, column {column}"
        )
    });
    // Field names are in backticks, values in quotes: omit messages that quote values.
    let message = err.message().trim();
    let message = if message.contains('"') || message.contains('\'') {
        trs!("ungültiger Wert", "invalid value").to_string()
    } else {
        message.to_string()
    };
    match position {
        Some(position) => format!("{position}: {message}"),
        None => message,
    }
}

/// Saves the language setting ("auto", "de", "en") to the configuration file.
///
/// `toml_edit` updates only this single value while preserving comments, key order,
/// and formatting (unlike `toml`, which would rewrite the entire file).
pub fn save_language(setting: &str) -> Result<()> {
    let path = config_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => anyhow::bail!(tr!(
            "{} fehlt – Sprache gilt bis zum Neustart",
            "{} is missing – language applies until restart",
            path.display()
        )),
        Err(err) => {
            return Err(err).with_context(|| tr!("{} lesen", "read {}", path.display()));
        }
    };
    // `map_err` instead of `with_context`: the parser message quotes file contents.
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|_| anyhow::anyhow!(tr!("{} ist ungültig", "{} is invalid", path.display())))?;
    doc["language"] = toml_edit::value(setting);
    write_atomic(&path, &doc.to_string())
        .with_context(|| tr!("{} schreiben", "write {}", path.display()))
}

/// Writes to a sibling temp file first and then replaces the original in one
/// step. If anything fails (crash, full disk), the old file remains intact
/// instead of being left half-written.
pub(crate) fn write_atomic(path: &std::path::Path, content: &str) -> Result<()> {
    use std::io::Write;
    // Temp file next to the target: "<name>.tmp" (e.g. "config.toml.tmp", "panel.json.tmp").
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(content.as_bytes())?;
    // `sync_all`: flush to disk before renaming.
    file.sync_all()?;
    drop(file); // Close the file, otherwise Windows refuses the rename.
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses() {
        let cfg: Config = toml::from_str(DEFAULT_CONFIG_DE).unwrap();
        // Both templates must be valid and configure the same defaults.
        let en: Config = toml::from_str(DEFAULT_CONFIG_EN).unwrap();
        assert_eq!(en.language.as_deref(), Some("auto"));
        assert_eq!(en.providers.len(), cfg.providers.len());
        assert_eq!(cfg.refresh_minutes, 5);
        assert!(cfg.is_enabled("antigravity", false));
        assert!(cfg.is_enabled("claude", false));
        assert!(cfg.is_enabled("chatgpt", false));
        assert!(cfg.is_enabled("unbekannt", true));
    }

    #[test]
    fn chatgpt_accounts_parse() {
        let cfg: Config = toml::from_str(
            r#"
            [[providers.chatgpt.accounts]]
            name = "Privat"

            [[providers.chatgpt.accounts]]
            name = "Firma A"
            codex_home = 'C:\Users\x\.codex-arbeit'
            workspace_id = "0a1b2c3d-0000-4000-8000-0123456789ab"
            "#,
        )
        .unwrap();
        let accounts = &cfg.providers["chatgpt"].accounts;
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].name, "Privat");
        assert!(accounts[0].codex_home.is_none());
        assert_eq!(
            accounts[1].workspace_id.as_deref(),
            Some("0a1b2c3d-0000-4000-8000-0123456789ab")
        );
        // A section without `enabled` keeps ChatGPT enabled.
        assert!(cfg.is_enabled("chatgpt", true));

        // Typo in field name: file is invalid instead of silently ignored.
        let typo = toml::from_str::<Config>(
            r#"
            [[providers.chatgpt.accounts]]
            name = "Firma A"
            workspace = "0a1b2c3d-0000-4000-8000-0123456789ab"
            "#,
        );
        assert!(typo.is_err());
    }

    #[test]
    fn toml_errors_do_not_quote_values() {
        let text =
            "refresh_minutes = 5\nlanguage = \"de\"\n[providers.claude]\nenabled = \"hf_geheim\"\n";
        let err = toml::from_str::<Config>(text).unwrap_err();
        let described = describe_toml_error(&err, text);
        assert!(!described.contains("hf_geheim"), "{described}");
        assert!(described.contains('4'), "line missing: {described}");
    }

    #[test]
    fn safe_mode_and_interval_limits() {
        // Broken file -> safe mode: no provider active.
        let safe = Config {
            all_disabled: true,
            ..Config::default()
        };
        assert!(!safe.is_enabled("antigravity", true));

        // Absurd intervals are clamped with no overflow.
        let cfg: Config = toml::from_str("refresh_minutes = 18446744073709551615").unwrap();
        assert_eq!(cfg.refresh_minutes(), MAX_MINUTES);
        let cfg: Config = toml::from_str("refresh_minutes = 0").unwrap();
        assert_eq!(cfg.refresh_interval().as_secs(), 60);
    }
}
