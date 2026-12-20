//! Windows appearance: accent color and "Transparency effects" from Windows settings.
//!
//! Both live in the registry under HKEY_CURRENT_USER and are read-only.
//! This makes the panel look like Windows 11 flyouts (Quick Settings,
//! Calendar): translucent background, highlights in the accent color.

use serde::Serialize;

/// What the panel needs to know about the Windows appearance.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Look {
    /// Accent color for dark theme (lighter variant), e.g. "#60cdff".
    pub accent_on_dark: Option<String>,
    /// Accent color for light theme (darker variant), e.g. "#005fb8".
    pub accent_on_light: Option<String>,
    /// Is a translucent background active (Windows setting on and effect applied)?
    pub translucent: bool,
    /// Taskbar color, e.g. "#009faa" (accent color) or "#1c1c1c" (dark).
    pub taskbar_color: Option<String>,
    /// Is the taskbar light (so the panel uses dark text)?
    pub taskbar_light: bool,
}

/// Taskbar color and whether it is light.
///
/// - "Show accent color on Start and taskbar" on (`ColorPrevalence = 1`):
///   Windows uses the `StartColorMenu` color (ABGR integer, so bytes in reverse).
///   Windows 11 only applies it in dark mode; the value can stay set after
///   switching to light mode, so it is ignored there. Text color follows the
///   brightness of the accent color (light accents get dark text).
/// - Otherwise the taskbar follows the *Windows* mode (`SystemUsesLightTheme`,
///   not the app mode): light `#eeeeee`, dark `#1c1c1c` (Windows 11 tones).
pub fn taskbar_color() -> (Option<String>, bool) {
    let personalize = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let light = read_dword(personalize, "SystemUsesLightTheme") == Some(1);
    if !light
        && read_dword(personalize, "ColorPrevalence") == Some(1)
        && let Some(abgr) = read_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
            "StartColorMenu",
        )
    {
        // ABGR: lowest byte = red. `& 0xff` masks out one byte, `>>` shifts right.
        let (r, g, b) = (abgr & 0xff, (abgr >> 8) & 0xff, (abgr >> 16) & 0xff);
        return (Some(format!("#{r:02x}{g:02x}{b:02x}")), is_light(r, g, b));
    }
    let color = if light { "#eeeeee" } else { "#1c1c1c" };
    (Some(color.to_string()), light)
}

/// Is a color light enough for dark text? Relative luminance as in WCAG
/// (sRGB channels linearized, then weighted by how bright the eye sees them).
fn is_light(r: u32, g: u32, b: u32) -> bool {
    let linear = |c: u32| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    // Above ~0.18, black text has more contrast than white text.
    luminance > 0.179
}

/// Accent colors from the palette computed by Windows itself.
///
/// `AccentPalette` is 8 colors of 4 bytes each (R, G, B, A):
/// 0 = Light 3, 1 = Light 2, 2 = Light 1, 3 = Base, 4 = Dark 1, 5 = Dark 2, ...
/// Windows uses "Light 2" in dark theme and "Dark 1" in light theme for highlights.
pub fn accent_colors() -> (Option<String>, Option<String>) {
    let Some(bytes) = read_binary(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
        "AccentPalette",
    ) else {
        return (None, None);
    };
    let color = |index: usize| {
        // `get` instead of `[..]`: if the palette is shorter than expected, returns `None` instead of panicking.
        let rgb = bytes.get(index * 4..index * 4 + 3)?;
        Some(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
    };
    (color(1), color(4))
}

/// Are "Transparency effects" enabled in Windows? (Missing value: yes, default.)
pub fn transparency_enabled() -> bool {
    read_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    )
    .is_none_or(|value| value != 0)
}

// ---------------------------------------------------------------------------
// Reading the registry (HKEY_CURRENT_USER only, read-only)
// ---------------------------------------------------------------------------

/// Windows functions expect text as UTF-16 with a trailing null terminator.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn read_binary(key: &str, value: &str) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW,
    };
    let (key, value) = (wide(key), wide(value));
    let mut buffer = [0u8; 64];
    let mut size = buffer.len() as u32;
    // `unsafe`: calling a C function. We pass valid pointers and the actual
    // buffer size; Windows writes at most `size` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    // 0 = ERROR_SUCCESS; `size` now holds the actual length.
    // `get` instead of `[..]`: if Windows reports an unexpected size, return `None` instead of panicking.
    if status != 0 {
        return None;
    }
    buffer.get(..size as usize).map(<[u8]>::to_vec)
}

#[cfg(windows)]
fn read_dword(key: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let (key, value) = (wide(key), wide(value));
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    // Only a full 4-byte value counts (otherwise default: transparency on).
    (status == 0 && size as usize == std::mem::size_of::<u32>()).then_some(data)
}

// Other systems (only for `cargo check` there) do not have a registry.
#[cfg(not(windows))]
fn read_binary(_key: &str, _value: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(not(windows))]
fn read_dword(_key: &str, _value: &str) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_color_follows_accent_brightness() {
        assert!(is_light(255, 220, 0)); // yellow: dark text
        assert!(is_light(0x9f, 0xe8, 0xc8)); // mint: dark text
        assert!(!is_light(0x00, 0x5a, 0x9e)); // Windows blue: light text
        assert!(!is_light(0x1c, 0x1c, 0x1c));
    }

    #[test]
    fn registry_reads_do_not_panic() {
        // Values depend on the machine; all that matters is no panic and valid format.
        let (dark, light) = accent_colors();
        for color in [dark, light].into_iter().flatten() {
            assert!(color.starts_with('#') && color.len() == 7, "{color}");
        }
        let _ = transparency_enabled();
        let (color, _) = taskbar_color();
        let color = color.unwrap();
        assert!(color.starts_with('#') && color.len() == 7, "{color}");
    }
}
