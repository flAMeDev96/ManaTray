//! Where the panel is positioned, how large it is, and which view it uses.
//!
//! Two modes:
//! - **Flyout** (default): appears by the tray icon and hides as soon as you
//!   click elsewhere – just like Windows flyouts.
//! - **Widget**: once dragged by the title bar, the panel stays open at that
//!   spot, even on another monitor, and reappears there on the next launch.
//!   The pin button in the panel switches back to flyout mode.
//!
//! Saved in `panel.json` next to `config.toml`: the position in physical screen
//! coordinates (real pixels across the combined virtual screen of all monitors)
//! and the size in logical pixels (independent of the display scale), separately
//! for the normal and the compact view.

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Top-left corner of the visible panel in physical pixels (macOS: logical points,
/// see `to_placement` in app.rs; without the
/// invisible frame Windows adds for resizing).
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

/// Panel size in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// Default sizes; the normal one matches tauri.conf.json.
const NORMAL: Size = Size {
    width: 380.0,
    height: 600.0,
};
const COMPACT: Size = Size {
    width: 340.0,
    height: 380.0,
};
/// Smallest size (as in tauri.conf.json) and a sane upper limit for the file.
const MIN: Size = Size {
    width: 260.0,
    height: 160.0,
};
const MAX: f64 = 4000.0;

impl Size {
    /// Keep within the limits; `None` for values that are not numbers.
    fn checked(self) -> Option<Size> {
        (self.width.is_finite() && self.height.is_finite()).then(|| Size {
            width: self.width.clamp(MIN.width, MAX),
            height: self.height.clamp(MIN.height, MAX),
        })
    }

    /// Shrink to the available work area (also logical pixels), but never
    /// below the minimum size.
    pub fn fit_into(self, width: f64, height: f64) -> Size {
        Size {
            width: self.width.min(width).max(MIN.width),
            height: self.height.min(height).max(MIN.height),
        }
    }
}

/// Everything stored in `panel.json`.
///
/// `flatten` puts `x` and `y` directly into the outer object, exactly like in
/// version 0.1.0, so existing files keep working.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Widget position; `None` = flyout at the tray.
    #[serde(flatten)]
    pub position: Option<Placement>,
    /// Compact view (one line per quota)?
    pub compact: bool,
    pub size: Option<Size>,
    pub compact_size: Option<Size>,
}

impl Saved {
    /// Size for the current view: chosen by the user or the default.
    pub fn current_size(&self) -> Size {
        let (saved, default) = if self.compact {
            (self.compact_size, COMPACT)
        } else {
            (self.size, NORMAL)
        };
        saved.and_then(Size::checked).unwrap_or(default)
    }

    /// Remember a size chosen by the user for the current view.
    pub fn set_current_size(&mut self, size: Size) {
        if self.compact {
            self.compact_size = size.checked();
        } else {
            self.size = size.checked();
        }
    }
}

/// Saved state; defaults if the file is missing or unreadable.
pub fn load() -> Saved {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(saved: &Saved) -> Result<()> {
    if let Some(dir) = path().parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::config::write_atomic(&path(), &serde_json::to_string(saved)?)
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
    fn file_format() {
        // File from version 0.1.0: position only.
        let old: Saved = serde_json::from_str(r#"{"x":-1500,"y":42}"#).unwrap();
        assert_eq!(old.position, Some(Placement { x: -1500, y: 42 }));
        assert_eq!(old.current_size(), NORMAL);

        // Flyout with its own compact size, there and back.
        let mut saved = Saved {
            compact: true,
            ..Saved::default()
        };
        assert_eq!(saved.current_size(), COMPACT);
        let size = Size {
            width: 300.0,
            height: 250.5,
        };
        saved.set_current_size(size);
        let text = serde_json::to_string(&saved).unwrap();
        let back: Saved = serde_json::from_str(&text).unwrap();
        assert_eq!(back, saved);
        assert_eq!(back.position, None);
        assert_eq!(back.current_size(), size);
        // The normal view keeps its own size.
        assert_eq!(
            Saved {
                compact: false,
                ..back
            }
            .current_size(),
            NORMAL
        );
    }

    #[test]
    fn sizes_stay_within_limits() {
        let mut saved = Saved::default();
        saved.set_current_size(Size {
            width: 1.0,
            height: 1e9,
        });
        assert_eq!(
            saved.current_size(),
            Size {
                width: MIN.width,
                height: MAX
            }
        );
        // Small screen: shrink, but stay usable.
        assert_eq!(
            NORMAL.fit_into(1000.0, 500.0),
            Size {
                width: 380.0,
                height: 500.0
            }
        );
        assert_eq!(NORMAL.fit_into(10.0, 10.0), MIN);
    }
}
