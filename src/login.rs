//! Schnelle Anmeldung aus dem Panel heraus.
//!
//! Zwei Wege, je nach Anbieter:
//! - **Offizielles Login-Programm starten** (Claude Code, Codex CLI, agy): ManaTray
//!   startet nur den Befehl des Anbieters in einem eigenen Konsolenfenster; der
//!   Browser öffnet sich, man bestätigt dort. ManaTray sieht dabei keine Zugangsdaten,
//!   es liest danach wie immer nur die Datei, die das Programm selbst schreibt.
//! - **Seite zum Erstellen des API-Keys öffnen** (feste Adressen hier im Code, teils
//!   vorausgefüllt). Den Key fügt man danach wie bisher im Panel ein.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::config::Config;

/// Ein Login-Befehl, wie ihn ein Provider beschreibt (`Provider::login_command`).
#[derive(Debug, Clone)]
pub struct LoginCommand {
    /// Absoluter Pfad zum Programm (nie nur ein Name, damit nichts Fremdes startet).
    pub program: PathBuf,
    pub args: Vec<&'static str>,
    /// Zusätzliche Umgebungsvariablen, z. B. `CODEX_HOME` für ein zweites ChatGPT-Konto.
    pub env: Vec<(&'static str, PathBuf)>,
}

impl LoginCommand {
    /// Schlüssel für "läuft schon ein Login?": gleiches Programm und gleicher
    /// Codex-Ordner = dieselbe Anmeldung, auch wenn zwei Karten sie nutzen.
    pub fn lock_key(&self) -> String {
        format!("{}|{:?}", self.program.display(), self.env).to_lowercase()
    }
}

/// Nur echte, lokale `.exe`-Dateien: absoluter Pfad mit Laufwerksbuchstaben (keine
/// Netzwerkpfade wie `\\server\freigabe`, die Windows sonst über SMB anfragen würde).
pub fn is_local_exe(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let on_local_drive = matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    let is_exe = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    // Erst die reinen Textprüfungen, dann der Dateizugriff (kein Netzwerkzugriff
    // für abgelehnte Pfade).
    on_local_drive && is_exe && path.is_file()
}

/// Sucht ein Programm: erst an den bekannten Installationsorten (`preferred`),
/// dann in den Ordnern des PATH. So gewinnt die echte Installation, nicht ein
/// zufällig gleichnamiges Programm weiter vorn im PATH.
pub fn find_program(exe: &str, preferred: &[PathBuf]) -> Option<PathBuf> {
    let from_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join(exe))
                .collect()
        })
        .unwrap_or_default();
    preferred
        .iter()
        .cloned()
        .chain(from_path)
        .find(|p| is_local_exe(p))
}

/// Fehlertext, wenn das Login-Programm nicht installiert ist.
pub fn not_installed(name: &str) -> anyhow::Error {
    anyhow::anyhow!(tr!(
        "{name} nicht gefunden – bitte zuerst installieren",
        "{name} not found – please install it first"
    ))
}

/// Startet den Login in einem neuen, sichtbaren Konsolenfenster und gibt den
/// laufenden Prozess zurück (zum Warten auf das Ende).
pub fn spawn(cmd: &LoginCommand) -> Result<std::process::Child> {
    let mut command = std::process::Command::new(&cmd.program);
    command.args(&cmd.args);
    for (key, value) in &cmd.env {
        command.env(key, value);
    }
    // Arbeitsordner: das Benutzerverzeichnis statt des (zufälligen) ManaTray-Ordners.
    if let Some(home) = dirs::home_dir() {
        command.current_dir(home);
    }
    #[cfg(windows)]
    {
        // `CommandExt` ergänzt `Command` um Windows-Besonderheiten.
        // CREATE_NEW_CONSOLE: eigenes Fenster, in dem man sieht, was passiert, und
        // falls nötig einen Code einfügen kann. Es schließt sich, sobald der Login endet.
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    command.spawn().with_context(|| {
        tr!(
            "Anmeldung ließ sich nicht starten",
            "Could not start sign-in"
        )
    })
}

/// Seite, auf der man den Key/Token eines Anbieters erstellt. Feste Adressen,
/// teils mit vorausgefüllten Angaben (Name, nötige Berechtigung).
/// Quellen: offizielle Doku der Anbieter (Stand Dez. 2026).
pub fn key_page(kind: &str, config: &Config) -> Option<&'static str> {
    let region = config
        .providers
        .get(kind)
        .and_then(|p| p.region.as_deref())
        .map(|r| r.trim().to_ascii_lowercase());
    let url = match (kind, region.as_deref()) {
        // GitHub: Fine-grained Token mit Name, Beschreibung, 1 Jahr Laufzeit und
        // genau der Kontoberechtigung "Plan: read" vorausgefüllt (`plan=read`).
        ("copilot", _) => {
            "https://github.com/settings/personal-access-tokens/new?name=ManaTray&description=Read%20Copilot%20usage%20for%20ManaTray&expires_in=366&plan=read"
        }
        // Hugging Face: Fine-grained Token, Name und Abrechnungs-Leserecht vorausgefüllt
        // (Bezeichner der Berechtigung nicht offiziell dokumentiert, Hinweis bleibt im Panel).
        ("huggingface", _) => {
            "https://huggingface.co/settings/tokens/new?tokenType=fineGrained&displayName=ManaTray&ownUserPermissions=user.billing.read"
        }
        ("magnific", _) => "https://www.magnific.com/user/api-keys",
        ("zai", Some("china")) => "https://bigmodel.cn/coding-plan/personal/overview",
        ("zai", _) => "https://z.ai/manage-apikey/apikey-list",
        ("minimax", _) => "https://platform.minimax.io/console/plan",
        ("kimi", Some("global")) => "https://www.kimi.ai/code/console",
        ("kimi", _) => "https://www.kimi.com/code/console",
        ("mistral", _) => "https://console.mistral.ai/api-keys",
        ("elevenlabs", _) => "https://elevenlabs.io/app/api/api-keys",
        ("deepl", _) => "https://www.deepl.com/your-account/keys",
        _ => return None,
    };
    Some(url)
}

/// Unterordner der WinGet-Pakete, z. B. für die Codex CLI.
pub fn winget_packages() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("Microsoft").join("WinGet").join("Packages"))
}

/// Alle Dateien `exe` in Unterordnern von `dir`, deren Name mit `prefix` beginnt
/// (z. B. WinGet-Ordner "OpenAI.Codex_…").
pub fn files_in_subdirs(dir: &Path, prefix: &str, exe: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| e.path().join(exe))
        .filter(|p| p.is_file())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_pages_are_fixed_https_urls() {
        let cfg = Config::default();
        for kind in [
            "copilot",
            "huggingface",
            "magnific",
            "zai",
            "minimax",
            "kimi",
            "mistral",
            "elevenlabs",
            "deepl",
        ] {
            let url = key_page(kind, &cfg).unwrap();
            assert!(url.starts_with("https://"), "{kind}: {url}");
        }
        assert!(key_page("claude", &cfg).is_none());
        assert!(key_page("gibtsnicht", &cfg).is_none());
        // Region wählt die passende Konsole.
        let cfg: Config = toml::from_str("[providers.kimi]\nregion = \"global\"").unwrap();
        assert_eq!(
            key_page("kimi", &cfg),
            Some("https://www.kimi.ai/code/console")
        );
        assert!(key_page("copilot", &cfg).unwrap().contains("plan=read"));
    }

    /// Startet ein kurzes cmd-Fenster (blitzt kurz auf), deshalb nur auf Wunsch:
    /// `cargo test -- --ignored spawn`.
    #[test]
    #[ignore]
    fn spawn_runs_with_env_and_reports_exit() {
        let cmd = find_program("cmd.exe", &[]).expect("cmd.exe");
        let ok = LoginCommand {
            program: cmd.clone(),
            // Exit-Code 0 nur, wenn die Umgebungsvariable ankommt.
            args: vec![
                "/c",
                "if \"%CODEX_HOME%\"==\"C:\\x\" (exit 0) else (exit 3)",
            ],
            env: vec![("CODEX_HOME", PathBuf::from(r"C:\x"))],
        };
        assert!(spawn(&ok).unwrap().wait().unwrap().success());
        let fail = LoginCommand {
            program: cmd,
            args: vec!["/c", "exit 3"],
            env: Vec::new(),
        };
        assert!(!spawn(&fail).unwrap().wait().unwrap().success());
    }

    #[test]
    fn missing_program_is_none() {
        assert!(find_program("gibt-es-sicher-nicht-12345.exe", &[]).is_none());
    }

    #[test]
    fn only_local_exe_files() {
        // Netzwerkpfade und Nicht-exe werden abgelehnt (ohne Zugriff auf das Netz:
        // die Prüfung des Präfixes kommt vor `is_file`).
        assert!(!is_local_exe(Path::new(r"\\server\share\codex.exe")));
        assert!(!is_local_exe(Path::new(r"relative\codex.exe")));
        let cmd = find_program("cmd.exe", &[]).expect("cmd.exe im PATH");
        assert!(is_local_exe(&cmd));
        assert!(!is_local_exe(&cmd.with_extension("bat")));
    }
}
