//! `manatray --remove-all-data`: deletes everything ManaTray stored for this user.
//!
//! Called by the uninstaller if the user ticks "also delete settings and saved
//! keys" (packaging/nsis/hooks.nsh), before the program file is removed. The
//! uninstaller itself takes care of the autostart entry and the WebView data.
//!
//! Only ManaTray's own data: the logins of Claude Code, Codex, agy, Grok, Muse
//! and OpenCode belong to those programs and are never touched.

use std::path::Path;

use anyhow::{Context, Result};

/// Returns the exit code: 0 = everything removed, 1 = something is left.
pub fn run() -> i32 {
    crate::cli::attach_parent_console();
    // Do not use `config::load()` here: it would create a missing config file.
    crate::i18n::set(crate::i18n::system());

    // Try everything even if one step fails, then report what is left.
    let mut errors: Vec<String> = Vec::new();
    for (kind, secret) in crate::providers::SECRETS {
        if let Err(err) = secret.delete() {
            errors.push(format!("{kind}: {err:#}"));
        }
    }
    if let Some(dir) = crate::config::config_path().parent()
        && let Err(err) = remove_dir(dir)
    {
        errors.push(format!("{err:#}"));
    }

    for error in &errors {
        eprintln!("{error}");
    }
    if errors.is_empty() {
        println!(
            "{}",
            trs!(
                "Einstellungen und gespeicherte Schlüssel von ManaTray gelöscht.",
                "Removed ManaTray's settings and saved keys."
            )
        );
        0
    } else {
        1
    }
}

/// Deletes the settings folder; a missing one is fine. The name check guards
/// against ever deleting a different folder if the path logic changes.
fn remove_dir(dir: &Path) -> Result<()> {
    if !dir.is_absolute() || dir.file_name().is_none_or(|name| name != "ManaTray") {
        anyhow::bail!(tr!(
            "unerwarteter Ordner: {}",
            "unexpected folder: {}",
            dir.display()
        ));
    }
    match std::fs::remove_dir_all(dir) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            Err(err).with_context(|| tr!("{} löschen", "delete {}", dir.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_the_settings_folder() {
        // Never the real folder: everything happens below the temp directory.
        let base = std::env::temp_dir().join(format!("manatray-test-{}", std::process::id()));
        let dir = base.join("ManaTray");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "x").unwrap();
        std::fs::write(base.join("other.txt"), "x").unwrap();

        remove_dir(&dir).unwrap();
        assert!(!dir.exists());
        assert!(base.join("other.txt").exists());
        // A second time: nothing left to do is not an error.
        remove_dir(&dir).unwrap();
        // Any other folder is refused.
        assert!(remove_dir(&base).is_err());
        assert!(remove_dir(Path::new("ManaTray")).is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn every_secret_has_its_own_entry() {
        let mut names: Vec<_> = crate::providers::SECRETS
            .iter()
            .map(|(_, secret)| secret.keyring_user)
            .collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), crate::providers::SECRETS.len());
    }
}
