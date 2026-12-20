//! Manuell eingetragene Geheimnisse (Claude-sessionKey, Hugging-Face-Token,
//! Magnific-API-Key) im Windows Credential Manager ("Generische Anmeldeinformationen").
//!
//! Jeder Provider, der so ein Geheimnis braucht, beschreibt es mit einer
//! `Secret`-Konstante. Speichern, Lesen und Löschen laufen dann hier zentral.

use anyhow::{Context, Result};

/// Dienstname im Credential Manager.
const KEYRING_SERVICE: &str = "ManaTray";

/// Beschreibung eines Geheimnisses.
///
/// `validate` ist ein Funktionszeiger (`fn(...) -> ...`): Jeder Provider gibt
/// seine eigene Formatprüfung mit, ohne dass `secrets.rs` sie kennen muss.
pub struct Secret {
    /// Name des Eintrags im Credential Manager.
    pub keyring_user: &'static str,
    /// Prüft das Format und gibt den bereinigten Wert zurück.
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

    /// Gespeicherter Wert, `None` wenn keiner (oder nur ein leerer) eingetragen ist.
    ///
    /// Der Wert wird erneut geprüft, denn man kann ihn in der Windows-
    /// Anmeldeinformationsverwaltung auch von Hand ändern.
    pub fn load(&self) -> Result<Option<String>> {
        let value = match self.entry()?.get_password() {
            Ok(value) => value,
            Err(keyring::Error::NoEntry) => return Ok(None),
            // `{e:#}` (Display) ist hier sicher; `{e:?}` (Debug) könnte bei
            // `BadEncoding` die gespeicherten Bytes zeigen – nie so ausgeben.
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

    /// Prüft das Format und speichert. Die Gültigkeit beim Anbieter zeigt erst die nächste Abfrage.
    pub fn store(&self, value: &str) -> Result<()> {
        let value = (self.validate)(value)?;
        self.entry()?.set_password(value).with_context(|| {
            tr!(
                "Wert im Credential Manager speichern",
                "Failed to save value in Credential Manager"
            )
        })
    }

    /// Entfernt den Wert (kein Fehler, wenn keiner gespeichert war).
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

/// Gemeinsame Regel für Werte, die in einem HTTP-Header landen:
/// nur sichtbare ASCII-Zeichen, keine Leerzeichen, kein ';'.
pub fn is_header_safe(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_graphic() && c != ';')
}

/// Plausible Länge: deutlich mehr als nur das Präfix, aber nicht absurd lang.
/// (Windows begrenzt Einträge im Credential Manager auf 2560 Bytes = 1280 UTF-16-Zeichen.)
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
