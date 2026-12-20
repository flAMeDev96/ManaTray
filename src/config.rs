//! Konfiguration aus `%APPDATA%\ManaTray\config.toml`.
//!
//! Fehlt die Datei, wird sie mit Standardwerten (und Kommentaren) angelegt,
//! in der Sprache von Windows.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::Deserialize;

/// `#[serde(default)]` heißt: fehlt ein Feld in der TOML-Datei,
/// nimmt serde den Wert aus `Default::default()` (siehe `impl Default` unten).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Sprache: "auto" (wie Windows), "de" oder "en". Fehlt = "auto".
    pub language: Option<String>,
    /// Abfrage-Intervall in Minuten.
    pub refresh_minutes: u64,
    /// Pro Provider-ID ein Abschnitt `[providers.<id>]`.
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Sicherheitsmodus, wenn die Datei kaputt ist: Dann wissen wir nicht, welche
    /// Anbieter bewusst ausgeschaltet waren, und fragen lieber keinen ab.
    /// `#[serde(skip)]`: steht nie in der Datei, wird nur im Programm gesetzt.
    #[serde(skip)]
    pub all_disabled: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ProviderConfig {
    /// `None` = nicht angegeben, dann gilt der Standard des Providers.
    pub enabled: Option<bool>,
    /// Region für Anbieter mit getrennten Servern (z. B. z.ai: "global" oder "china").
    pub region: Option<String>,
    /// Abo-Stufe, wo die API sie nicht selbst meldet (GitHub Copilot: "pro", "pro+", "max").
    pub plan: Option<String>,
    /// Monatliches Kontingent von Hand (überschreibt den Wert aus `plan`).
    pub monthly_limit: Option<f64>,
    /// Nur für ChatGPT: mehrere Konten/Workspaces, eine Karte pro Eintrag
    /// (`[[providers.chatgpt.accounts]]`). Leer = eine Karte aus der normalen
    /// Codex-Anmeldung.
    pub accounts: Vec<ChatGptAccount>,
}

/// Eine ChatGPT-Karte. Enthält keine Geheimnisse: Die Anmeldung liegt in der
/// Codex CLI (`auth.json` im jeweiligen Codex-Ordner).
///
/// `deny_unknown_fields`: Ein Tippfehler wie `workspace = …` statt `workspace_id`
/// macht die Datei ungültig (Fehlermeldung im Panel), statt still ignoriert zu
/// werden – sonst zeigte die Karte unbemerkt einen anderen Workspace.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatGptAccount {
    /// Anzeigename der Karte, z. B. "Firma A".
    pub name: String,
    /// Einzelne Karte abschalten (`enabled = false`). Fehlt = an.
    pub enabled: Option<bool>,
    /// Codex-Ordner dieser Anmeldung (wie `CODEX_HOME`). Leer = Standard
    /// (`%USERPROFILE%\.codex`).
    pub codex_home: Option<std::path::PathBuf>,
    /// Workspace, dessen Kontingent diese Karte zeigt. Leer = der Workspace,
    /// mit dem die Anmeldung erstellt wurde. IDs zeigt
    /// `manatray --list-chatgpt-workspaces`.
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

/// Erlaubter Bereich für das Abfrage-Intervall: 1 Minute bis 1 Tag.
const MIN_MINUTES: u64 = 1;
const MAX_MINUTES: u64 = 24 * 60;

impl Config {
    /// Ist der Provider eingeschaltet? Ohne Eintrag gilt `default`.
    pub fn is_enabled(&self, id: &str, default: bool) -> bool {
        if self.all_disabled {
            return false;
        }
        self.providers
            .get(id)
            .and_then(|p| p.enabled)
            .unwrap_or(default)
    }

    /// Intervall in Minuten, auf den erlaubten Bereich begrenzt
    /// (verhindert auch einen Überlauf bei absurd großen Werten).
    pub fn refresh_minutes(&self) -> u64 {
        self.refresh_minutes.clamp(MIN_MINUTES, MAX_MINUTES)
    }

    pub fn refresh_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.refresh_minutes() * 60)
    }
}

const DEFAULT_CONFIG_DE: &str = r#"# ManaTray – Konfiguration
# Änderungen werden beim nächsten Start übernommen.

# Sprache: "auto" (wie Windows), "de" oder "en" (auch im Panel umschaltbar)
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
# Credits des Abos; API-Key im Anmelde-Menü eintragen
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
# codex_home = 'C:\Users\NAME\.codex-arbeit'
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
# Subscription credits; enter your API key in the panel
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
# codex_home = 'C:\Users\NAME\.codex-work'
# workspace_id = "00000000-0000-0000-0000-000000000000"
"#;

/// Pfad der Konfigurationsdatei.
pub fn config_path() -> PathBuf {
    // `dirs::config_dir()` ist unter Windows %APPDATA% (Roaming).
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ManaTray")
        .join("config.toml")
}

/// Lädt die Konfiguration und stellt die Sprache ein. Bei einem Fehler startet
/// die App trotzdem, aber im Sicherheitsmodus ohne Abfragen – und mit einer
/// Fehlermeldung fürs Panel.
pub fn load() -> (Config, Option<String>) {
    // Erst die Systemsprache, damit schon Ladefehler in der richtigen Sprache entstehen.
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
        // Neue Datei mit Kommentaren in der Sprache von Windows.
        let template = match crate::i18n::system() {
            crate::i18n::Lang::De => DEFAULT_CONFIG_DE,
            crate::i18n::Lang::En => DEFAULT_CONFIG_EN,
        };
        std::fs::write(&path, template)
            .with_context(|| tr!("{} schreiben", "write {}", path.display()))?;
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| tr!("{} lesen", "read {}", path.display()))?;
    // `map_err` ersetzt den Fehler durch unsere eigene Beschreibung (siehe unten).
    toml::from_str(&text).map_err(|err| {
        anyhow::anyhow!(tr!(
            "{} ist ungültig ({})",
            "{} is invalid ({})",
            path.display(),
            describe_toml_error(&err, &text)
        ))
    })
}

/// Fehlerbeschreibung ohne Dateiinhalt: Die normale Meldung von `toml` zitiert
/// die fehlerhafte Zeile – stünde dort versehentlich ein Token, landete es im
/// Panel. Wir nennen nur Zeile/Spalte und die Meldung, falls sie keinen Wert zitiert.
fn describe_toml_error(err: &toml::de::Error, text: &str) -> String {
    let position = err.span().map(|span| {
        // `get(..)` statt `[..]`: kein Absturz, falls die Position nicht passt.
        let before = text.get(..span.start).unwrap_or("");
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        tr!(
            "Zeile {line}, Spalte {column}",
            "line {line}, column {column}"
        )
    });
    // Feldnamen stehen in `…`, Werte in "…": Meldungen mit Werten nicht übernehmen.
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

/// Speichert die Sprache ("auto", "de", "en") in der Konfigurationsdatei.
///
/// `toml_edit` ändert nur diesen einen Wert und lässt Kommentare, Reihenfolge
/// und Formatierung der Datei stehen (anders als `toml`, das alles neu schreiben würde).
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
    // `map_err` statt `with_context`: Die Parser-Meldung zitiert Dateiinhalt.
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|_| anyhow::anyhow!(tr!("{} ist ungültig", "{} is invalid", path.display())))?;
    doc["language"] = toml_edit::value(setting);
    write_atomic(&path, &doc.to_string())
        .with_context(|| tr!("{} schreiben", "write {}", path.display()))
}

/// Schreibt erst in eine Nachbardatei und ersetzt dann das Original in einem
/// Schritt. Bricht etwas ab (Absturz, voller Datenträger), bleibt die alte Datei
/// vollständig – statt einer halb geschriebenen.
pub(crate) fn write_atomic(path: &std::path::Path, content: &str) -> Result<()> {
    use std::io::Write;
    // Temp-Datei neben dem Ziel: "<name>.tmp" (z. B. "config.toml.tmp", "panel.json.tmp").
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(content.as_bytes())?;
    // `sync_all`: wirklich auf die Platte schreiben, bevor wir umbenennen.
    file.sync_all()?;
    drop(file); // Datei schließen, sonst verweigert Windows das Umbenennen.
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses() {
        let cfg: Config = toml::from_str(DEFAULT_CONFIG_DE).unwrap();
        // Beide Vorlagen müssen gültig sein und dasselbe einstellen.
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
        // Ein Abschnitt ohne `enabled` lässt ChatGPT eingeschaltet.
        assert!(cfg.is_enabled("chatgpt", true));

        // Tippfehler im Feldnamen: Datei ungültig statt still ignoriert.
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
        assert!(described.contains('4'), "Zeile fehlt: {described}");
    }

    #[test]
    fn safe_mode_and_interval_limits() {
        // Kaputte Datei -> Sicherheitsmodus: kein Anbieter aktiv.
        let safe = Config {
            all_disabled: true,
            ..Config::default()
        };
        assert!(!safe.is_enabled("antigravity", true));

        // Absurde Intervalle werden begrenzt, kein Überlauf.
        let cfg: Config = toml::from_str("refresh_minutes = 18446744073709551615").unwrap();
        assert_eq!(cfg.refresh_minutes(), MAX_MINUTES);
        let cfg: Config = toml::from_str("refresh_minutes = 0").unwrap();
        assert_eq!(cfg.refresh_interval().as_secs(), 60);
    }
}
