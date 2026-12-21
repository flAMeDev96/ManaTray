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

    // A running ManaTray would write its settings again.
    if is_running() {
        eprintln!(
            "{}",
            trs!(
                "ManaTray läuft noch – bitte zuerst beenden (Rechtsklick auf das Tray-Icon).",
                "ManaTray is still running – please quit it first (right-click the tray icon)."
            )
        );
        return 1;
    }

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

/// Is a ManaTray of this user running? The single-instance plugin holds a named
/// mutex for that: "<identifier from tauri.conf.json>-sim".
#[cfg(windows)]
fn is_running() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let name: Vec<u16> = "io.github.flamedev96.manatray-sim"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: `name` is a valid NUL-terminated string that outlives the call; the
    // handle is closed right away.
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if handle.is_null() {
            return false;
        }
        CloseHandle(handle);
    }
    true
}

#[cfg(not(windows))]
fn is_running() -> bool {
    false
}

/// Files ManaTray creates in its settings folder (".tmp": see `write_atomic`).
const FILES: [&str; 4] = [
    "config.toml",
    "config.toml.tmp",
    "panel.json",
    "panel.json.tmp",
];

/// Deletes ManaTray's files and then the folder. Anything else in there (e.g. a
/// backup the user made) is not ours, so the folder stays in that case.
fn remove_dir(dir: &Path) -> Result<()> {
    // Relative if Windows does not report %APPDATA%: do not delete files in
    // whatever the current folder happens to be.
    if !dir.is_absolute() {
        anyhow::bail!(tr!(
            "Einstellungsordner nicht gefunden",
            "settings folder not found"
        ));
    }
    for file in FILES {
        let path = dir.join(file);
        match std::fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                return Err(err).with_context(|| tr!("{} löschen", "delete {}", path.display()));
            }
            _ => {}
        }
    }
    // Only removes an empty folder; otherwise it simply stays.
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_our_files() {
        // Never the real folder: everything happens below the temp directory.
        let dir = std::env::temp_dir().join(format!("manatray-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "x").unwrap();
        std::fs::write(dir.join("panel.json"), "x").unwrap();
        std::fs::write(dir.join("backup.toml"), "x").unwrap();

        remove_dir(&dir).unwrap();
        assert!(!dir.join("config.toml").exists() && !dir.join("panel.json").exists());
        assert!(dir.join("backup.toml").exists());

        std::fs::remove_file(dir.join("backup.toml")).unwrap();
        remove_dir(&dir).unwrap();
        assert!(!dir.exists());
        assert!(remove_dir(Path::new("ManaTray")).is_err());
        // A second time: nothing left to do is not an error.
        remove_dir(&dir).unwrap();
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
