//! Windows-Optik: Akzentfarbe und "Transparenzeffekte" aus den Windows-Einstellungen.
//!
//! Beides steht in der Registry unter HKEY_CURRENT_USER und wird nur gelesen.
//! So sieht das Panel aus wie die Flyouts von Windows 11 (Schnelleinstellungen,
//! Kalender): durchscheinender Hintergrund, Hervorhebungen in der Akzentfarbe.

use serde::Serialize;

/// Was das Panel über die Windows-Optik wissen muss.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Look {
    /// Akzentfarbe für dunkles Design (hellere Variante), z. B. "#60cdff".
    pub accent_on_dark: Option<String>,
    /// Akzentfarbe für helles Design (dunklere Variante), z. B. "#005fb8".
    pub accent_on_light: Option<String>,
    /// Durchscheinender Hintergrund aktiv (Windows-Einstellung an und Effekt gesetzt)?
    pub translucent: bool,
    /// Farbe der Taskleiste, z. B. "#009faa" (Akzentfarbe) oder "#1c1c1c" (dunkel).
    pub taskbar_color: Option<String>,
    /// Ist die Taskleiste hell (dann dunkle Schrift im Panel)?
    pub taskbar_light: bool,
}

/// Farbe der Taskleiste und ob sie hell ist.
///
/// - "Akzentfarbe auf Start und Taskleiste anzeigen" an (`ColorPrevalence = 1`):
///   Windows nimmt die Farbe `StartColorMenu` (ABGR-Zahl, also Bytes rückwärts).
///   Das geht in Windows 11 nur im dunklen Modus, die Schrift bleibt also hell.
/// - Sonst folgt die Taskleiste dem *Windows*-Modus (`SystemUsesLightTheme`,
///   nicht dem App-Modus): hell `#eeeeee`, dunkel `#1c1c1c` (Windows-11-Töne).
pub fn taskbar_color() -> (Option<String>, bool) {
    let personalize = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let light = read_dword(personalize, "SystemUsesLightTheme") == Some(1);
    if read_dword(personalize, "ColorPrevalence") == Some(1)
        && let Some(abgr) = read_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
            "StartColorMenu",
        )
    {
        // ABGR: unterstes Byte = Rot. `& 0xff` schneidet ein Byte heraus, `>>` verschiebt.
        let (r, g, b) = (abgr & 0xff, (abgr >> 8) & 0xff, (abgr >> 16) & 0xff);
        return (Some(format!("#{r:02x}{g:02x}{b:02x}")), false);
    }
    let color = if light { "#eeeeee" } else { "#1c1c1c" };
    (Some(color.to_string()), light)
}

/// Akzentfarben aus der Palette, die Windows selbst berechnet.
///
/// `AccentPalette` sind 8 Farben à 4 Bytes (R, G, B, A):
/// 0 = Hell 3, 1 = Hell 2, 2 = Hell 1, 3 = Basis, 4 = Dunkel 1, 5 = Dunkel 2, …
/// Windows nutzt im dunklen Design "Hell 2", im hellen "Dunkel 1" für Hervorhebungen.
pub fn accent_colors() -> (Option<String>, Option<String>) {
    let Some(bytes) = read_binary(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
        "AccentPalette",
    ) else {
        return (None, None);
    };
    let color = |index: usize| {
        // `get` statt `[..]`: Ist die Palette kürzer als erwartet, gibt es `None` statt Absturz.
        let rgb = bytes.get(index * 4..index * 4 + 3)?;
        Some(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
    };
    (color(1), color(4))
}

/// Ist in Windows "Transparenzeffekte" eingeschaltet? (Fehlt der Wert: ja, Standard.)
pub fn transparency_enabled() -> bool {
    read_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    )
    .is_none_or(|value| value != 0)
}

// ---------------------------------------------------------------------------
// Registry lesen (nur HKEY_CURRENT_USER, nur lesend)
// ---------------------------------------------------------------------------

/// Windows-Funktionen erwarten Text als UTF-16 mit abschließender 0.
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
    // `unsafe`: Aufruf einer C-Funktion. Wir geben gültige Zeiger und die echte
    // Puffergröße mit; Windows schreibt höchstens `size` Bytes.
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
    // 0 = ERROR_SUCCESS; `size` enthält danach die tatsächliche Länge.
    // `get` statt `[..]`: Meldet Windows eine unerwartete Größe, gibt es `None` statt Absturz.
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
    // Nur ein vollständiger 4-Byte-Wert zählt (sonst Standard: Transparenz an).
    (status == 0 && size as usize == std::mem::size_of::<u32>()).then_some(data)
}

// Auf anderen Systemen (nur für `cargo check` dort) gibt es keine Registry.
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
    fn registry_reads_do_not_panic() {
        // Werte hängen vom Rechner ab; wichtig ist nur: kein Absturz, sinnvolles Format.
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
