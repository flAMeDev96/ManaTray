//! Wo das Panel steht.
//!
//! Zwei Arten:
//! - **Flyout** (Standard): erscheint am Tray-Icon und versteckt sich, sobald man
//!   woanders hinklickt – wie die Flyouts von Windows.
//! - **Widget**: Hat man das Panel an der Titelzeile verschoben, bleibt es an dieser
//!   Stelle offen, auch auf einem anderen Bildschirm, und erscheint beim nächsten
//!   Start wieder dort. Die Stecknadel im Panel schaltet zurück auf Flyout.
//!
//! Gespeichert wird nur die Position (physische Bildschirmkoordinaten, also echte
//! Pixel im Gesamtbild aller Monitore) in `%APPDATA%\ManaTray\panel.json`.

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Obere linke Ecke des Panels in physischen Pixeln.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
}

/// Arbeitsbereich eines Monitors (ohne Taskleiste) in physischen Pixeln, dazu
/// seine Skalierung (1.0 = 100 %, 1.5 = 150 % …).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
}

/// Höhe der Titelzeile in logischen Pixeln: Sie muss sichtbar bleiben, sonst
/// ließe sich das Panel weder greifen noch die Stecknadel lösen.
pub const HEADER_HEIGHT: f64 = 56.0;

fn path() -> PathBuf {
    crate::config::config_path().with_file_name("panel.json")
}

/// Gespeicherte Position, falls vorhanden und lesbar (sonst: Flyout).
pub fn load() -> Option<Placement> {
    let text = std::fs::read_to_string(path()).ok()?;
    serde_json::from_str(&text).ok()
}

/// Speichert die Position; `None` löscht sie (zurück zum Flyout).
pub fn save(placement: Option<Placement>) -> Result<()> {
    match placement {
        Some(p) => {
            if let Some(dir) = path().parent() {
                std::fs::create_dir_all(dir)?;
            }
            crate::config::write_atomic(&path(), &serde_json::to_string(&p)?)
        }
        None => match std::fs::remove_file(path()) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        },
    }
}

/// Auf welchem der *jetzt* angeschlossenen Monitore liegt die Titelzeile des Panels
/// so, dass man sie greifen kann? (Ganz in der Höhe, mindestens 120 logische Pixel
/// in der Breite.) `None` – z. B. Laptop ohne den zweiten Bildschirm – heißt: Tray.
///
/// `width` ist logisch (wie in der App eingestellt) und wird mit der Skalierung des
/// jeweiligen Monitors in physische Pixel umgerechnet: Ein 380 Pixel breites Panel
/// ist auf einem 150-%-Monitor 570 echte Pixel breit.
pub fn fits(p: Placement, width: f64, monitors: &[Area]) -> Option<Area> {
    monitors.iter().copied().find(|m| {
        let w = (width * m.scale).round() as i32;
        let header = (HEADER_HEIGHT * m.scale).round() as i32;
        let min_visible = (120.0 * m.scale).round() as i32;
        // `saturating_add`: kein Überlauf bei absurden Werten aus der Datei.
        let visible_w = p.x.saturating_add(w).min(m.x + m.width) - p.x.max(m.x);
        let header_inside = p.y >= m.y && p.y.saturating_add(header) <= m.y + m.height;
        header_inside && visible_w >= min_visible
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_requires_grabbable_title_bar() {
        let main = Area {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
            scale: 1.0,
        };
        // Zweiter Monitor links daneben mit 150 % (negative Koordinaten sind normal).
        let left = Area {
            x: -2560,
            y: 0,
            width: 2560,
            height: 1400,
            scale: 1.5,
        };
        let monitors = [main, left];
        assert_eq!(
            fits(Placement { x: 100, y: 100 }, 380.0, &monitors),
            Some(main)
        );
        assert_eq!(
            fits(Placement { x: -2000, y: 300 }, 380.0, &monitors),
            Some(left)
        );
        // Nur ein schmaler Rand sichtbar: zählt nicht.
        assert_eq!(fits(Placement { x: 1880, y: 100 }, 380.0, &[main]), None);
        // Titelzeile oberhalb des Bildschirms, nur der untere Teil sichtbar: zählt nicht.
        assert_eq!(fits(Placement { x: 100, y: -400 }, 380.0, &[main]), None);
        // Monitor abgesteckt: Position liegt im Nichts.
        assert_eq!(fits(Placement { x: -2000, y: 300 }, 380.0, &[main]), None);
        // Absurde Werte aus der Datei: kein Überlauf, einfach "passt nicht".
        assert_eq!(
            fits(
                Placement {
                    x: i32::MAX,
                    y: i32::MAX
                },
                380.0,
                &monitors
            ),
            None
        );
    }
    #[test]
    fn placement_roundtrips_as_json() {
        let p = Placement { x: -1500, y: 42 };
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Placement>(&text).unwrap(), p);
    }
}
