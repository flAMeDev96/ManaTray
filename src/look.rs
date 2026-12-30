//! Appearance of the system that the panel adapts to: accent color, taskbar
//! color and translucent background. How to find out is different on every
//! system, see `platform::accent_colors` and `platform::taskbar_color`.

use serde::Serialize;

/// What the panel needs to know about the appearance of the system.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Look {
    /// Accent color for dark theme (lighter variant), e.g. "#60cdff".
    pub accent_on_dark: Option<String>,
    /// Accent color for light theme (darker variant), e.g. "#005fb8".
    pub accent_on_light: Option<String>,
    /// Is a translucent background active (wanted by the system and effect applied)?
    pub translucent: bool,
    /// Taskbar color, e.g. "#009faa" (accent color) or "#1c1c1c" (dark).
    /// `None`: unknown (macOS, Linux); the panel then follows light/dark mode.
    pub taskbar_color: Option<String>,
    /// Is the taskbar (or menu bar) light, so that dark text and icons fit?
    pub taskbar_light: bool,
}
