//! Where the panel is positioned.
//!
//! Two modes:
//! - **Flyout** (default): appears by the tray icon and hides as soon as you
//!   click elsewhere – just like Windows flyouts.
//! - **Widget**: once dragged by the title bar, the panel stays open at that
//!   spot, even on another monitor, and reappears there on the next launch.
//!   The pin button in the panel switches back to flyout mode.
//!
//! Only the position is saved (physical screen coordinates, i.e. real pixels
//! across the combined virtual screen of all monitors) in `%APPDATA%\ManaTray\panel.json`.

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Top-left corner of the panel in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
}

/// Work area of a monitor (excluding the taskbar) in physical pixels, plus
/// its scale factor (1.0 = 100%, 1.5 = 150%, ...).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
}

/// Height of the title bar in logical pixels: it must stay visible, otherwise
/// the panel could neither be grabbed nor unpinned.
pub const HEADER_HEIGHT: f64 = 56.0;

fn path() -> PathBuf {
    crate::config::config_path().with_file_name("panel.json")
}

/// Saved position, if present and readable (otherwise: flyout).
pub fn load() -> Option<Placement> {
    let text = std::fs::read_to_string(path()).ok()?;
    serde_json::from_str(&text).ok()
}

/// Saves the position; `None` deletes it (back to flyout).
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

/// Which of the *currently* connected monitors contains the panel's title bar
/// so it can be grabbed? (Fully within height, at least 120 logical pixels
/// in width.) `None` – e.g. laptop without its second display – means: tray.
///
/// `width` is logical (as configured in the app) and converted to physical
/// pixels using each monitor's scale factor: a 380-pixel-wide panel is
/// 570 real pixels wide on a 150% monitor.
pub fn fits(p: Placement, width: f64, monitors: &[Area]) -> Option<Area> {
    monitors.iter().copied().find(|m| {
        let w = (width * m.scale).round() as i32;
        let header = (HEADER_HEIGHT * m.scale).round() as i32;
        let min_visible = (120.0 * m.scale).round() as i32;
        // Computed in i64: absurd values from the file (e.g. `i32::MIN`) cannot
        // overflow there. `i64::from` widens without loss.
        let (x, y) = (i64::from(p.x), i64::from(p.y));
        let (mx, my) = (i64::from(m.x), i64::from(m.y));
        let visible_w = (x + i64::from(w)).min(mx + i64::from(m.width)) - x.max(mx);
        let header_inside = y >= my && y + i64::from(header) <= my + i64::from(m.height);
        header_inside && visible_w >= i64::from(min_visible)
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
        // Second monitor to the left at 150% (negative coordinates are normal).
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
        // Only a narrow edge visible: does not count.
        assert_eq!(fits(Placement { x: 1880, y: 100 }, 380.0, &[main]), None);
        // Title bar above the screen, only the lower part visible: does not count.
        assert_eq!(fits(Placement { x: 100, y: -400 }, 380.0, &[main]), None);
        // Monitor unplugged: position is in empty space.
        assert_eq!(fits(Placement { x: -2000, y: 300 }, 380.0, &[main]), None);
        // Far left of a monitor that starts right of 0: no overflow either.
        let right = Area { x: 1920, ..main };
        assert_eq!(
            fits(
                Placement {
                    x: i32::MIN,
                    y: 100
                },
                380.0,
                &[right]
            ),
            None
        );
        // Absurd values from the file: no overflow, simply "does not fit".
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
