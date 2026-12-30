//! Quick sign-in from the panel.
//!
//! Two paths, depending on the provider:
//! - **Launch the official login CLI** (Claude Code, Codex CLI, agy): ManaTray
//!   only starts the provider's command in its own console window; the browser
//!   opens and the user confirms there. ManaTray never sees any credentials –
//!   afterward it reads the file written by the CLI as usual.
//! - **Open the API key creation page** (hardcoded URLs here in code, partially
//!   pre-filled). The user then pastes the key into the panel as usual.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::config::Config;
use crate::platform;

/// A login command described by a provider (`Provider::login_command`).
#[derive(Debug, Clone)]
pub struct LoginCommand {
    /// Absolute path to the executable (never a bare name, to avoid launching an unintended binary).
    pub program: PathBuf,
    pub args: Vec<&'static str>,
    /// Extra environment variables, e.g. `CODEX_HOME` for a second ChatGPT account.
    pub env: Vec<(&'static str, PathBuf)>,
}

impl LoginCommand {
    /// Deduplication key for "is a login already running?": same executable and
    /// same Codex directory = same login, even when shared by two cards.
    pub fn lock_key(&self) -> String {
        let mut key = platform::path_key(&self.program);
        for (name, value) in &self.env {
            key.push_str(&format!("|{name}={}", platform::path_key(value)));
        }
        key
    }

    /// The command as the standard library runs it, with arguments and environment.
    /// Working directory: the user's home directory instead of ManaTray's (arbitrary) one.
    /// (Linux hands the parts to a terminal program instead, see platform/linux.rs.)
    #[cfg(not(target_os = "linux"))]
    pub fn to_command(&self) -> std::process::Command {
        let mut command = std::process::Command::new(&self.program);
        command.args(&self.args);
        for (key, value) in &self.env {
            command.env(key, value);
        }
        if let Some(home) = dirs::home_dir() {
            command.current_dir(home);
        }
        command
    }
}

/// Locates a program by its name without ".exe": first in known install locations
/// (`preferred`, complete paths), then in the usual folders of this system, then
/// in PATH. This ensures the real installation wins over an unrelated binary of
/// the same name earlier in PATH.
pub fn find_program(name: &str, preferred: &[PathBuf]) -> Option<PathBuf> {
    program_candidates(name, preferred).next()
}

/// Like `find_program`, but all matches in search order. An iterator is "lazy":
/// it only checks the next file when somebody asks for the next match.
pub fn program_candidates(name: &str, preferred: &[PathBuf]) -> impl Iterator<Item = PathBuf> {
    let exe = platform::exe_name(name);
    let mut dirs = platform::program_dirs();
    if let Some(paths) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&paths));
    }
    let in_dirs = dirs.into_iter().map(move |dir| dir.join(&exe));
    preferred
        .iter()
        .cloned()
        .chain(in_dirs)
        .filter(|path| platform::is_program(path))
}

/// Error message when the login CLI is not installed.
pub fn not_installed(name: &str) -> anyhow::Error {
    anyhow::anyhow!(tr!(
        "{name} nicht gefunden – bitte zuerst installieren",
        "{name} not found – please install it first"
    ))
}

/// Starts the login in a new visible console window and returns the
/// running child process (to wait for completion).
pub fn spawn(cmd: &LoginCommand) -> Result<std::process::Child> {
    platform::spawn_login(cmd).with_context(|| {
        tr!(
            "Anmeldung ließ sich nicht starten",
            "Could not start sign-in"
        )
    })
}

/// Page where the user creates a provider's key/token. Hardcoded URLs,
/// partially pre-filled (name, required permission).
/// Sources: official provider docs (as of Dec 2026).
pub fn key_page(kind: &str, config: &Config) -> Option<&'static str> {
    let region = config
        .providers
        .get(kind)
        .and_then(|p| p.region.as_deref())
        .map(|r| r.trim().to_ascii_lowercase());
    let url = match (kind, region.as_deref()) {
        // GitHub: fine-grained token pre-filled with name, description, 1-year expiry,
        // and the exact account permission "Plan: read" (`plan=read`).
        ("copilot", _) => {
            "https://github.com/settings/personal-access-tokens/new?name=ManaTray&description=Read%20Copilot%20usage%20for%20ManaTray&expires_in=366&plan=read"
        }
        // Hugging Face: fine-grained token pre-filled with name and billing read permission
        // (permission identifier is not officially documented, so the hint remains in the panel).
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
        ("opencode", _) => "https://opencode.ai/auth",
        ("openrouter", _) => "https://openrouter.ai/settings/keys",
        ("deepseek", _) => "https://platform.deepseek.com/api_keys",
        _ => return None,
    };
    Some(url)
}

/// WinGet packages directory (Windows only), e.g. for the Codex CLI.
pub fn winget_packages() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    dirs::data_local_dir().map(|d| d.join("Microsoft").join("WinGet").join("Packages"))
}

/// All `exe` files inside subdirectories of `dir` whose name starts with `prefix`
/// (e.g. WinGet folder "OpenAI.Codex_...").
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
            "opencode",
            "openrouter",
            "deepseek",
        ] {
            let url = key_page(kind, &cfg).unwrap();
            assert!(url.starts_with("https://"), "{kind}: {url}");
        }
        assert!(key_page("claude", &cfg).is_none());
        assert!(key_page("gibtsnicht", &cfg).is_none());
        // Region selects the matching console.
        let cfg: Config = toml::from_str("[providers.kimi]\nregion = \"global\"").unwrap();
        assert_eq!(
            key_page("kimi", &cfg),
            Some("https://www.kimi.ai/code/console")
        );
        assert!(key_page("copilot", &cfg).unwrap().contains("plan=read"));
    }

    #[test]
    fn missing_program_is_none() {
        assert!(find_program("gibt-es-sicher-nicht-12345", &[]).is_none());
    }
}
