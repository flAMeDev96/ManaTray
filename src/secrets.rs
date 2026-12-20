//! Manually entered secrets (Claude sessionKey, Hugging Face token,
//! Magnific API key) stored in Windows Credential Manager ("Generic Credentials").
//!
//! Each provider that needs such a secret defines a `Secret` constant.
//! Saving, reading, and deleting are handled centrally here.

use anyhow::{Context, Result};

/// Service name in Credential Manager.
const KEYRING_SERVICE: &str = "ManaTray";

/// Description of a secret.
///
/// `validate` is a function pointer (`fn(...) -> ...`): each provider supplies
/// its own format check without `secrets.rs` needing to know about it.
pub struct Secret {
    /// Entry name in Credential Manager.
    pub keyring_user: &'static str,
    /// Validates the format and returns the sanitized value.
    pub validate: fn(&str) -> Result<&str>,
}

impl Secret {
    fn entry(&self) -> Result<keyring::Entry> {
        keyring::Entry::new(KEYRING_SERVICE, self.keyring_user).with_context(|| {
            tr!(
                "Credential Manager öffnen",
                "Failed to open Credential Manager"
            )
        })
    }

    /// Stored value, or `None` if none (or only whitespace) is saved.
    ///
    /// Re-validated on load because users can also edit entries manually in
    /// Windows Credential Manager.
    pub fn load(&self) -> Result<Option<String>> {
        let value = match self.entry()?.get_password() {
            Ok(value) => value,
            Err(keyring::Error::NoEntry) => return Ok(None),
            // `{e:#}` (Display) is safe here; `{e:?}` (Debug) could expose the raw
            // stored bytes on `BadEncoding` – never format it with Debug.
            Err(err) => {
                return Err(err).with_context(|| {
                    tr!(
                        "Wert aus dem Credential Manager lesen",
                        "Failed to read value from Credential Manager"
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
        self.entry()?.set_password(value).with_context(|| {
            tr!(
                "Wert im Credential Manager speichern",
                "Failed to save value in Credential Manager"
            )
        })
    }

    /// Deletes the value (not an error if none was stored).
    pub fn delete(&self) -> Result<()> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err).with_context(|| {
                tr!(
                    "Wert aus dem Credential Manager entfernen",
                    "Failed to remove value from Credential Manager"
                )
            }),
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
