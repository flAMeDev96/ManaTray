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
        format!("{}|{:?}", self.program.display(), self.env).to_lowercase()
    }
}

/// Absolute path on a local drive letter: no network paths like `\\server\share`
/// (Windows would otherwise probe them over SMB), no mapped network drives and
/// no drive-relative paths like `C:agy.exe` (resolved against the drive's
/// current directory). Does not touch the file system.
pub fn is_local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    // `match` with a guard: only `C:` or `\\?\C:` prefixes yield a drive letter.
    let drive = match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
            _ => return false,
        },
        _ => return false,
    };
    path.is_absolute() && !is_network_drive(drive)
}

/// Whether a drive letter is mapped to a network share (e.g. `Z:` -> `\\nas\data`).
#[cfg(windows)]
fn is_network_drive(letter: u8) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    // Return value for network drives (documented constant, see GetDriveTypeW).
    const DRIVE_REMOTE: u32 = 4;
    // Win32 expects a NUL-terminated UTF-16 string ("Z:\\\0").
    let root: Vec<u16> = format!("{}:\\", letter as char)
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: `root` is a valid NUL-terminated string that outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

#[cfg(not(windows))]
fn is_network_drive(_letter: u8) -> bool {
    false
}

/// Only real, local `.exe` files (see `is_local_path`).
pub fn is_local_exe(path: &Path) -> bool {
    let is_exe = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    // Pure path checks first, filesystem access last (no network access for
    // rejected paths).
    is_exe && is_local_path(path) && path.is_file()
}

/// Locates an executable: first in known install locations (`preferred`), then
/// in PATH directories. This ensures the real installation wins over an
/// unrelated binary of the same name earlier in PATH.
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
    let mut command = std::process::Command::new(&cmd.program);
    command.args(&cmd.args);
    for (key, value) in &cmd.env {
        command.env(key, value);
    }
    // Working directory: the user's home directory instead of ManaTray's (arbitrary) directory.
    if let Some(home) = dirs::home_dir() {
        command.current_dir(home);
    }
    #[cfg(windows)]
    {
        // `CommandExt` extends `Command` with Windows-specific options.
        // CREATE_NEW_CONSOLE: separate window where the user can see progress and
        // paste a code if needed. It closes automatically once the login exits.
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

/// WinGet packages directory, e.g. for the Codex CLI.
pub fn winget_packages() -> Option<PathBuf> {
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

    /// Launches a brief cmd window (flashes briefly), so only run on request:
    /// `cargo test -- --ignored spawn`.
    #[test]
    #[ignore]
    fn spawn_runs_with_env_and_reports_exit() {
        let cmd = find_program("cmd.exe", &[]).expect("cmd.exe");
        let ok = LoginCommand {
            program: cmd.clone(),
            // Exit code 0 only if the environment variable is passed through.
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
        // Network paths and non-exe files are rejected (without touching the network:
        // the prefix check runs before `is_file`).
        assert!(!is_local_exe(Path::new(r"\\server\share\codex.exe")));
        assert!(!is_local_exe(Path::new(r"relative\codex.exe")));
        let cmd = find_program("cmd.exe", &[]).expect("cmd.exe in PATH");
        assert!(is_local_exe(&cmd));
        assert!(!is_local_exe(&cmd.with_extension("bat")));
    }
}
