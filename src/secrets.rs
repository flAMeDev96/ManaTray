//! Manually entered secrets (Claude sessionKey, Hugging Face token,
//! Magnific API key) stored in the key store of the system: Windows
//! Credential Manager, macOS Keychain or the Secret Service of the Linux desktop.
//!
//! Each provider that needs such a secret defines a `Secret` constant.
//! Saving, reading, and deleting are handled centrally here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::platform::SECRET_STORE;

/// Service name in the key store.
const KEYRING_SERVICE: &str = "ManaTray";

/// How long to leave the key store alone after it refused, so that a cancelled
/// password dialog does not come back with every refresh.
const PAUSE: Duration = Duration::from_secs(3600);

/// Which entries are paused, and since when (never used on Windows).
static PAUSES: Mutex<Vec<(&'static str, Instant)>> = Mutex::new(Vec::new());

/// Has reading a saved key worked since the start? Then a later refusal is news.
static OPENED: AtomicBool = AtomicBool::new(false);

/// Whoever holds this lock talks to the key store. One at a time: macOS and Linux
/// may show a password dialog, and all providers ask at once.
static TURN: Mutex<()> = Mutex::new(());

/// Waits until nobody else uses the key store, but not forever: a dialog can stay
/// open for hours. `None` = gave up.
fn wait_for_turn() -> Option<MutexGuard<'static, ()>> {
    let started = Instant::now();
    // Windows never shows a dialog, so waiting is short there and needs no limit.
    let limit = Duration::from_secs(if cfg!(windows) { u64::MAX } else { 30 });
    loop {
        match TURN.try_lock() {
            Ok(turn) => return Some(turn),
            // Another thread panicked while holding it; `()` cannot be damaged.
            Err(TryLockError::Poisoned(err)) => return Some(err.into_inner()),
            Err(TryLockError::WouldBlock) => {}
        }
        if started.elapsed() > limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn busy() -> anyhow::Error {
    anyhow::anyhow!(tr!(
        "Schlüsselspeicher ({SECRET_STORE}) ist beschäftigt – ist noch ein Passwortdialog offen?",
        "The key store ({SECRET_STORE}) is busy – is a password dialog still open?"
    ))
}

/// Description of a secret.
///
/// `validate` is a function pointer (`fn(...) -> ...`): each provider supplies
/// its own format check without `secrets.rs` needing to know about it.
pub struct Secret {
    /// Entry name in the key store.
    pub keyring_user: &'static str,
    /// Validates the format and returns the sanitized value.
    pub validate: fn(&str) -> Result<&str>,
}

impl Secret {
    fn entry(&self) -> Result<keyring::Entry> {
        keyring::Entry::new(KEYRING_SERVICE, self.keyring_user).with_context(|| {
            tr!(
                "Schlüsselspeicher öffnen ({SECRET_STORE})",
                "Failed to open the key store ({SECRET_STORE})"
            )
        })
    }

    /// Linux locks all entries together, macOS asks for each one.
    fn pause_name(&self) -> &'static str {
        if cfg!(target_os = "linux") {
            "all"
        } else {
            self.keyring_user
        }
    }

    /// Has the key store refused recently?
    pub fn is_paused(&self) -> bool {
        PAUSES
            .lock()
            .unwrap()
            .iter()
            .any(|(name, at)| *name == self.pause_name() && at.elapsed() < PAUSE)
    }

    fn end_pause(&self) {
        PAUSES
            .lock()
            .unwrap()
            .retain(|(name, _)| *name != self.pause_name());
    }

    /// Starts a pause if the error means "access refused" or "no key store".
    fn pause_if_refused(&self, err: &keyring::Error) -> bool {
        use keyring::Error::{NoStorageAccess, PlatformFailure};
        if cfg!(windows) || !matches!(err, NoStorageAccess(_) | PlatformFailure(_)) {
            return false;
        }
        self.end_pause();
        PAUSES
            .lock()
            .unwrap()
            .push((self.pause_name(), Instant::now()));
        true
    }

    /// The key store refused (dialog cancelled) or does not exist. macOS only asks
    /// about entries that are there, so that is worth an error. Linux cannot tell
    /// whether there is an entry at all: an error would then show up for every
    /// provider, so it counts as "nothing saved" (unless it was open before).
    fn unavailable(&self) -> Result<Option<String>> {
        if cfg!(target_os = "linux") && !OPENED.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Err(self.no_access())
    }

    pub fn no_access(&self) -> anyhow::Error {
        anyhow::anyhow!(tr!(
            "kein Zugriff auf den Schlüsselspeicher ({SECRET_STORE}) – nächster Versuch spätestens in einer Stunde oder nach dem Neustart",
            "no access to the key store ({SECRET_STORE}) – next attempt within an hour or after a restart"
        ))
    }

    /// Stored value, or `None` if none (or only whitespace) is saved.
    ///
    /// Re-validated on load because users can also edit entries manually in
    /// the key store.
    pub fn load(&self) -> Result<Option<String>> {
        if self.is_paused() {
            return self.unavailable();
        }
        let Some(_turn) = wait_for_turn() else {
            return self.unavailable();
        };
        // Another provider may have been refused while this one was waiting.
        if self.is_paused() {
            return self.unavailable();
        }
        let result = self.entry()?.get_password();
        if let Err(err) = &result
            && self.pause_if_refused(err)
        {
            return self.unavailable();
        }
        let value = match result {
            Ok(value) => {
                OPENED.store(true, Ordering::Relaxed);
                value
            }
            Err(keyring::Error::NoEntry) => return Ok(None),
            // `{e:#}` (Display) is safe here; `{e:?}` (Debug) could expose the raw
            // stored bytes on `BadEncoding` – never format it with Debug.
            Err(err) => {
                return Err(err).with_context(|| {
                    tr!(
                        "Wert aus dem Schlüsselspeicher ({SECRET_STORE}) lesen",
                        "Failed to read value from the key store ({SECRET_STORE})"
                    )
                });
            }
        };
        if value.trim().is_empty() {
            return Ok(None);
        }
        let clean = (self.validate)(&value).with_context(|| {
            tr!(
                "gespeicherter Wert ist ungültig, bitte neu eintragen",
                "Saved value is invalid, please re-enter"
            )
        })?;
        Ok(Some(clean.to_string()))
    }

    /// Validates the format and saves the value. Whether the provider accepts it is checked on the next fetch.
    pub fn store(&self, value: &str) -> Result<()> {
        let value = (self.validate)(value)?;
        // The user is here right now, so asking again is fine.
        let _turn = wait_for_turn().ok_or_else(busy)?;
        self.end_pause();
        self.entry()?.set_password(value).with_context(|| {
            tr!(
                "Wert im Schlüsselspeicher ({SECRET_STORE}) speichern",
                "Failed to save value in the key store ({SECRET_STORE})"
            )
        })
    }

    /// Deletes the value (not an error if none was stored).
    pub fn delete(&self) -> Result<()> {
        let _turn = wait_for_turn().ok_or_else(busy)?;
        self.end_pause();
        let entry = self.entry()?;
        let failed = || {
            tr!(
                "Wert aus dem Schlüsselspeicher ({SECRET_STORE}) entfernen",
                "Failed to remove value from the key store ({SECRET_STORE})"
            )
        };
        match entry.delete_credential() {
            // The macOS library reports success even if the Keychain refused, so
            // look whether the entry is really gone.
            Ok(()) if cfg!(target_os = "macos") => match entry.get_password() {
                Err(keyring::Error::NoEntry) => Ok(()),
                _ => Err(anyhow::anyhow!(failed())),
            },
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => {
                self.pause_if_refused(&err);
                Err(err).with_context(failed)
            }
        }
    }
}

/// Common rule for values placed in an HTTP header:
/// visible ASCII characters only, no whitespace, no ';'.
pub fn is_header_safe(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_graphic() && c != ';')
}

/// Plausible length: clearly longer than just the prefix, but not absurdly long.
/// (Windows limits Credential Manager entries to 2560 bytes = 1280 UTF-16 characters.)
pub fn has_plausible_length(value: &str, prefix: &str) -> bool {
    value.len() >= prefix.len() + 8 && value.len() <= 1024
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_safety() {
        assert!(is_header_safe("hf_abc123"));
        assert!(!is_header_safe(""));
        assert!(!is_header_safe("a b"));
        assert!(!is_header_safe("a;b"));
        assert!(!is_header_safe("ä"));
    }

    #[test]
    fn plausible_length() {
        assert!(!has_plausible_length("hf_", "hf_"));
        assert!(has_plausible_length("hf_12345678", "hf_"));
        assert!(!has_plausible_length(&"x".repeat(2000), "hf_"));
    }
}
