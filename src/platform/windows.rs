//! Windows: registry, Notepad, console windows, mouse state.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tauri::{App, Theme, WebviewWindow};

use crate::login::LoginCommand;

/// Sent to the panel, which adapts its texts to the system.
pub const NAME: &str = "windows";

/// Where manually entered keys are stored, for messages.
pub const SECRET_STORE: &str = "Windows Credential Manager";

/// Runs once while the app starts.
pub fn setup(_app: &mut App) {}

// ---------------------------------------------------------------------------
// Paths and programs
// ---------------------------------------------------------------------------

/// Absolute path on a local drive letter: no network paths like `\\server\share`
/// (Windows would otherwise probe them over SMB), no mapped network drives and
/// no drive-relative paths like `C:agy.exe` (resolved against the drive's
/// current directory). Links are followed and must also end on a local drive.
pub fn is_local_path(path: &Path) -> bool {
    links_stay_local(path, 16)
}

/// Checks the path from the drive downwards and stops at the first link, so
/// nothing behind a link to a network share is ever touched. `depth` limits
/// links that point to links (or to themselves).
fn links_stay_local(path: &Path, depth: u8) -> bool {
    if depth == 0 || !is_on_local_drive(path) {
        return false;
    }
    let parts: Vec<&Path> = path.ancestors().collect();
    for part in parts.into_iter().rev() {
        // `symlink_metadata` looks at the link itself, not at its target.
        // Missing files are fine: nothing can be read there.
        let is_link = part
            .symlink_metadata()
            .is_ok_and(|info| info.file_type().is_symlink());
        if !is_link {
            continue;
        }
        let Ok(target) = std::fs::read_link(part) else {
            return false;
        };
        // `join` replaces the folder if the target is absolute.
        let folder = part.parent().unwrap_or(part);
        let rest = path.strip_prefix(part).unwrap_or(Path::new(""));
        return links_stay_local(&folder.join(target).join(rest), depth - 1);
    }
    true
}

/// Only looks at the text of the path and the type of the drive.
fn is_on_local_drive(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    // `match` with a guard: only `C:` or `\\?\C:` prefixes yield a drive letter.
    let drive = match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
            _ => return false,
        },
        _ => return false,
    };
    path.is_absolute() && !is_network_drive(drive)
}

/// Whether a drive letter is mapped to a network share (e.g. `Z:` -> `\\nas\data`).
fn is_network_drive(letter: u8) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    // Return value for network drives (documented constant, see GetDriveTypeW).
    const DRIVE_REMOTE: u32 = 4;
    let root = wide(&format!("{}:\\", letter as char));
    // SAFETY: `root` is a valid NUL-terminated string that outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

/// Only real, local `.exe` files (see `is_local_path`).
pub fn is_program(path: &Path) -> bool {
    let is_exe = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    // Pure path checks first, filesystem access last (no network access for
    // rejected paths).
    is_exe && is_local_path(path) && path.is_file()
}

/// File name of a program: "agy" -> "agy.exe".
pub fn exe_name(name: &str) -> String {
    format!("{name}.exe")
}

/// Folders where command line tools are usually installed, searched before PATH.
/// Windows has no common ones: each provider names its own (`preferred`).
pub fn program_dirs() -> Vec<PathBuf> {
    Vec::new()
}

/// Two spellings of the same path must give the same text: Windows ignores
/// upper and lower case.
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Command for the user to sign in with another Codex folder (PowerShell).
/// Inside single quotes, `'` is written as `''`.
pub fn codex_login_hint(home: &Path) -> String {
    format!(
        "$env:CODEX_HOME='{}'; codex login",
        home.display().to_string().replace('\'', "''")
    )
}

/// Claude Code only uses a system key store on macOS.
pub fn claude_keychain_login() -> Result<Option<String>> {
    Ok(None)
}

/// After a new sign-in: ask for the Claude Code login again (macOS only).
pub fn retry_claude_keychain() {}

/// Opens a text file in Notepad without waiting for it to close. Full path from
/// the Windows folder, so no other "notepad.exe" (e.g. in the working directory)
/// can start.
pub fn open_in_editor(path: &Path) -> Result<()> {
    let notepad = std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32").join("notepad.exe"))
        .filter(|p| is_program(p))
        .context("notepad.exe")?;
    std::process::Command::new(notepad).arg(path).spawn()?;
    Ok(())
}

/// Starts a sign-in program in its own console window. The returned process ends
/// with the program, and its exit code tells whether the sign-in worked.
pub fn spawn_login(cmd: &LoginCommand) -> Result<std::process::Child> {
    // `CommandExt` extends `Command` with Windows-specific options.
    // CREATE_NEW_CONSOLE: separate window where the user can see progress and
    // paste a code if needed. It closes automatically once the login exits.
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let mut command = cmd.to_command();
    command.creation_flags(CREATE_NEW_CONSOLE);
    Ok(command.spawn()?)
}

/// Is a ManaTray of this user running? The single-instance plugin holds a named
/// mutex for that: "<identifier from tauri.conf.json>-sim".
pub fn is_already_running() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let name = wide("io.github.flamedev96.manatray-sim");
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

/// "Start with Windows": the value "ManaTray" under HKCU\...\Run. `CurrentUser`
/// also when ManaTray runs as administrator – otherwise the entry would apply to
/// all users, and the uninstaller would not find it.
pub fn autostart_entry() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name("ManaTray")
        .set_app_path(&exe.display().to_string())
        .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
        .build()
        .ok()
}

pub fn autostart_label() -> &'static str {
    trs!("Mit Windows starten", "Start with Windows")
}

pub fn autostart_error() -> &'static str {
    trs!(
        "Autostart ließ sich nicht ändern – bitte in den Windows-Einstellungen unter Apps → Autostart prüfen",
        "Could not change autostart – please check Windows Settings under Apps → Startup"
    )
}

// ---------------------------------------------------------------------------
// Mouse and window
// ---------------------------------------------------------------------------

/// May the app choose where its window appears? (Not on Linux with Wayland.)
pub fn can_place_windows() -> bool {
    true
}

/// Does the desktop show tray icons at all? (Not every Linux desktop does.)
pub fn has_tray() -> bool {
    true
}

/// Without a click position: open the panel at the top (macOS menu bar) instead
/// of the bottom of the screen (Windows taskbar)?
pub const PANEL_AT_TOP: bool = false;

/// Is a mouse button held down right now (the user is still dragging)?
/// `None` = this system does not tell (Linux).
pub fn mouse_button_down() -> Option<bool> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
    };
    // The highest bit (negative value) means "currently pressed". Both buttons,
    // because users with swapped mouse buttons drag with the right one.
    // SAFETY: plain query without pointers.
    Some(unsafe {
        GetAsyncKeyState(VK_LBUTTON.into()) < 0 || GetAsyncKeyState(VK_RBUTTON.into()) < 0
    })
}

/// Is the panel the window the user is working with (foreground window)?
pub fn is_active_window(window: &WebviewWindow) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: plain query without pointers; the handles are only compared.
    window
        .hwnd()
        .is_ok_and(|own| std::ptr::eq(own.0, unsafe { GetForegroundWindow() }))
}

// ---------------------------------------------------------------------------
// Appearance (registry under HKEY_CURRENT_USER, read-only)
// ---------------------------------------------------------------------------

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";

/// Light or dark mode as reported by the window. Windows does not need it: the
/// registry also knows the mode of the taskbar.
pub fn remember_theme(_theme: Theme) {}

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
    let light = read_dword(PERSONALIZE, "SystemUsesLightTheme") == Some(1);
    if !light
        && read_dword(PERSONALIZE, "ColorPrevalence") == Some(1)
        && let Some(abgr) = read_dword(ACCENT, "StartColorMenu")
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

/// Accent colors (for the dark and for the light theme) from the palette
/// computed by Windows itself.
///
/// `AccentPalette` is 8 colors of 4 bytes each (R, G, B, A):
/// 0 = Light 3, 1 = Light 2, 2 = Light 1, 3 = Base, 4 = Dark 1, 5 = Dark 2, ...
/// Windows uses "Light 2" in dark theme and "Dark 1" in light theme for highlights.
pub fn accent_colors() -> (Option<String>, Option<String>) {
    let Some(bytes) = read_binary(ACCENT, "AccentPalette") else {
        return (None, None);
    };
    let color = |index: usize| {
        // `get` instead of `[..]`: if the palette is shorter than expected, returns `None` instead of panicking.
        let rgb = bytes.get(index * 4..index * 4 + 3)?;
        Some(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
    };
    (color(1), color(4))
}

/// Should the panel be translucent? Follows "Transparency effects" in the
/// Windows settings. (Missing value: yes, default.)
pub fn wants_translucency() -> bool {
    read_dword(PERSONALIZE, "EnableTransparency").is_none_or(|value| value != 0)
}

/// Translucent background like Windows 11 flyouts (Acrylic).
pub const TRANSLUCENT_EFFECT: tauri::window::Effect = tauri::window::Effect::Acrylic;

/// Windows functions expect text as UTF-16 with a trailing null terminator.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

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

fn read_dword(key: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let (key, value) = (wide(key), wide(value));
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: valid pointers and the real size of `data`.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login::find_program;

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
        let _ = wants_translucency();
        let (color, _) = taskbar_color();
        let color = color.unwrap();
        assert!(color.starts_with('#') && color.len() == 7, "{color}");
    }

    #[test]
    fn only_local_exe_files() {
        // Network paths and non-exe files are rejected (without touching the network:
        // the prefix check runs before `is_file`).
        assert!(!is_program(Path::new(r"\\server\share\codex.exe")));
        assert!(!is_program(Path::new(r"relative\codex.exe")));
        let cmd = find_program("cmd", &[]).expect("cmd.exe in PATH");
        assert!(is_program(&cmd));
        assert!(!is_program(&cmd.with_extension("bat")));
    }

    #[test]
    fn links_are_followed_on_local_drives() {
        let dir = std::env::temp_dir().join(format!("manatray-link-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("real")).unwrap();
        // A junction is a link between folders that needs no administrator rights.
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(dir.join("link"))
            .arg(dir.join("real"))
            .output()
            .unwrap();
        let inside = is_local_path(&dir.join("link").join("auth.json"));
        let link = dir.join("link").symlink_metadata();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(made.status.success());
        assert!(link.unwrap().file_type().is_symlink());
        assert!(inside);
        assert!(!is_local_path(Path::new(r"\\server\share\auth.json")));
        assert!(!is_local_path(Path::new(r"C:auth.json")));
    }

    #[test]
    fn login_hint_escapes_quotes() {
        assert_eq!(
            codex_login_hint(Path::new(r"C:\Users\O'Brien\.codex")),
            r"$env:CODEX_HOME='C:\Users\O''Brien\.codex'; codex login"
        );
    }

    /// Launches a brief cmd window (flashes briefly), so only run on request:
    /// `cargo test -- --ignored spawn`.
    #[test]
    #[ignore]
    fn spawn_runs_with_env_and_reports_exit() {
        let cmd = find_program("cmd", &[]).expect("cmd.exe");
        let ok = LoginCommand {
            program: cmd.clone(),
            // Exit code 0 only if the environment variable is passed through.
            args: vec![
                "/c",
                "if \"%CODEX_HOME%\"==\"C:\\x\" (exit 0) else (exit 3)",
            ],
            env: vec![("CODEX_HOME", PathBuf::from(r"C:\x"))],
        };
        assert!(spawn_login(&ok).unwrap().wait().unwrap().success());
        let fail = LoginCommand {
            program: cmd,
            args: vec!["/c", "exit 3"],
            env: Vec::new(),
        };
        assert!(!spawn_login(&fail).unwrap().wait().unwrap().success());
    }
}
