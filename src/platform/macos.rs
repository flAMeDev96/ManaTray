//! macOS: menu bar, Terminal logins and the login Keychain.

use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use tauri::{App, Theme, WebviewWindow};

use super::unix::{self, shell_quote};
use crate::login::LoginCommand;

pub const NAME: &str = "macos";
pub const SECRET_STORE: &str = "macOS Keychain";

pub fn setup(app: &mut App) {
    // An accessory app can show windows without taking a place in the Dock.
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

// ---------------------------------------------------------------------------
// Paths and programs
// ---------------------------------------------------------------------------

pub fn is_local_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Some(ancestor) = unix::existing_ancestor(path) else {
        return false;
    };
    let Ok(name) = CString::new(ancestor.as_os_str().as_bytes()) else {
        return false;
    };
    // statfs asks the volume containing this file or directory about its mount flags.
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: name is NUL-terminated and info has space for one statfs.
    if unsafe { libc::statfs(name.as_ptr(), info.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: statfs initialized the structure on success.
    let flags = unsafe { info.assume_init() }.f_flags;
    flags & libc::MNT_LOCAL as u32 != 0
}

pub fn is_program(path: &Path) -> bool {
    unix::is_program(path)
}

pub fn exe_name(name: &str) -> String {
    name.to_owned()
}

pub fn program_dirs() -> Vec<PathBuf> {
    // Apps launched from Finder often lack Homebrew's directories in PATH.
    let mut dirs = unix::home_program_dirs();
    dirs.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    dirs
}

pub fn path_key(path: &Path) -> String {
    unix::path_key(path)
}

pub fn codex_login_hint(home: &Path) -> String {
    unix::codex_login_hint(home)
}

pub fn open_in_editor(path: &Path) -> Result<()> {
    // open returns as soon as the editor has been asked to open the file.
    let status = Command::new("/usr/bin/open").arg("-t").arg(path).status()?;
    ensure!(status.success(), "open -t: {status}");
    Ok(())
}

// ---------------------------------------------------------------------------
// Visible sign-in
// ---------------------------------------------------------------------------

/// mkdtemp replaces the six Xs and creates the directory in one step (0700).
fn login_dir() -> io::Result<PathBuf> {
    let path = std::path::absolute(std::env::temp_dir())?.join("manatray-XXXXXX");
    let mut template = CString::new(path.as_os_str().as_bytes())?.into_bytes_with_nul();
    // SAFETY: the writable buffer includes the suffix and the terminating NUL.
    if unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) }.is_null() {
        return Err(io::Error::last_os_error());
    }
    template.pop(); // Remove the C string terminator.
    Ok(PathBuf::from(OsString::from_vec(template)))
}

fn shell_text(value: &OsStr) -> Result<&str> {
    // A lossy conversion could turn a path into the name of a different file.
    value
        .to_str()
        .filter(|s| !s.contains('\0'))
        .context("login.command: UTF-8")
}

fn login_script(cmd: &LoginCommand, dir: &Path) -> Result<String> {
    let command = cmd.to_command();
    let home = command.get_current_dir().context("HOME")?;
    let home = shell_quote(shell_text(home.as_os_str())?);
    let dir = shell_quote(shell_text(dir.as_os_str())?);

    // "NAME='value' program" sets a variable for this one program. The names are
    // fixed in our code, values and paths are quoted.
    let mut words = Vec::new();
    for (name, value) in command.get_envs() {
        let name = shell_text(name)?;
        let value = shell_text(value.context("login.command: env")?)?;
        words.push(format!("{name}={}", shell_quote(value)));
    }
    words.push(shell_quote(shell_text(command.get_program())?));
    for arg in command.get_args() {
        words.push(shell_quote(shell_text(arg)?));
    }
    let args = words.join(" ");

    // $? is the exit code of the last command. The EXIT trap also runs when the
    // user closes the Terminal window (signal HUP). Renaming within one directory
    // publishes the complete line at once, even if the waiter is already polling.
    Ok(format!(
        r#"#!/bin/sh
dir={dir}
code=1
finish() {{
    printf '%s\n' "$code" > "$dir/status.tmp" && /bin/mv "$dir/status.tmp" "$dir/status"
}}
trap finish EXIT
trap 'exit 1' HUP INT TERM
cd {home} && {args}
code=$?
exit "$code"
"#
    ))
}

// Terminal runs the login independently. This shell is the child ManaTray waits
// for. Its first argument ($1) is data, never part of the shell source.
const WAIT_FOR_LOGIN: &str = r#"
dir=$1
trap '/bin/rm -rf "$dir"' EXIT
trap 'exit 1' HUP INT TERM
/usr/bin/open -a Terminal "$dir/login.command" || exit 1
remaining=900
while [ ! -f "$dir/status" ]; do
    [ "$remaining" -gt 0 ] || exit 124
    /bin/sleep 1 || exit 1
    remaining=$((remaining - 1))
done
read -r code < "$dir/status" || exit 1
exit "$code"
"#;

fn start_waiter(cmd: &LoginCommand, dir: &Path) -> Result<Child> {
    let script = login_script(cmd, dir)?;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(dir.join("login.command"))?
        .write_all(script.as_bytes())?;
    Ok(Command::new("/bin/sh")
        .args(["-c", WAIT_FOR_LOGIN, "manatray-login"])
        .arg(dir)
        .spawn()?)
}

pub fn spawn_login(cmd: &LoginCommand) -> Result<Child> {
    let dir = login_dir()?;
    // The shell takes over cleanup only if we managed to start it.
    start_waiter(cmd, &dir).inspect_err(|_| {
        let _ = fs::remove_dir_all(&dir);
    })
}

// ---------------------------------------------------------------------------
// Single instance and launch at login
// ---------------------------------------------------------------------------

pub fn is_already_running() -> bool {
    // single-instance 2.5.5 replaces dots and hyphens in the bundle ID with '_'.
    let Ok(mut stream) = UnixStream::connect("/tmp/io_github_flamedev96_manatray_si.sock") else {
        return false;
    };
    // Even an empty message passes the plugin's read_to_string and opens the
    // panel. One invalid UTF-8 byte makes it skip the callback instead.
    let _ = stream.write_all(&[0xff]);
    true
}

pub fn autostart_entry() -> Option<auto_launch::AutoLaunch> {
    // launchd runs the first ProgramArguments entry directly, so it needs
    // the executable inside ManaTray.app/Contents/MacOS.
    let exe = std::env::current_exe().ok()?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name("ManaTray")
        .set_app_path(exe.to_str()?)
        .set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent)
        .build()
        .ok()
}

pub fn autostart_label() -> &'static str {
    trs!("Beim Anmelden starten", "Start at login")
}

pub fn autostart_error() -> &'static str {
    trs!(
        "Autostart ließ sich nicht ändern – bitte unter Systemeinstellungen → Allgemein → Anmeldeobjekte prüfen",
        "Could not change autostart – please check System Settings → General → Login Items"
    )
}

// ---------------------------------------------------------------------------
// Mouse, window and appearance
// ---------------------------------------------------------------------------

pub fn can_place_windows() -> bool {
    true
}

pub fn has_tray() -> bool {
    true
}

pub const PANEL_AT_TOP: bool = true;

pub fn mouse_button_down() -> Option<bool> {
    // Each pressed button sets a bit. This AppKit query needs no MainThreadMarker,
    // so the thread watching a drag can call it directly.
    Some(objc2_app_kit::NSEvent::pressedMouseButtons() != 0)
}

pub fn is_active_window(window: &WebviewWindow) -> bool {
    window.is_focused().unwrap_or(false)
}

// Relaxed is enough because only this one bit is shared between threads.
static LIGHT: AtomicBool = AtomicBool::new(true);

pub fn remember_theme(theme: Theme) {
    LIGHT.store(theme == Theme::Light, Ordering::Relaxed);
}

pub fn taskbar_color() -> (Option<String>, bool) {
    (None, LIGHT.load(Ordering::Relaxed))
}

pub fn accent_colors() -> (Option<String>, Option<String>) {
    (None, None)
}

pub fn wants_translucency() -> bool {
    // Hold the lock during the read so simultaneous refreshes share one process.
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((when, enabled)) = *cache
        && when.elapsed() < Duration::from_secs(30)
    {
        return enabled;
    }
    let reduced = Command::new("/usr/bin/defaults")
        .args(["read", "com.apple.universalaccess", "reduceTransparency"])
        .output()
        .is_ok_and(|out| out.status.success() && out.stdout.trim_ascii() == b"1");
    *cache = Some((Instant::now(), !reduced));
    !reduced
}

pub const TRANSLUCENT_EFFECT: tauri::window::Effect = tauri::window::Effect::Popover;

// ---------------------------------------------------------------------------
// Claude Code (read-only)
// ---------------------------------------------------------------------------

fn claude_service(config_dir: &OsStr) -> Option<String> {
    let service = "Claude Code-credentials";
    if config_dir.is_empty() {
        return Some(service.to_owned());
    }

    // Claude hashes the literal directory string, including any trailing slash.
    // Taking stdin closes the pipe after write_all, with no extra newline.
    let mut hash = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let written = hash.stdin.take()?.write_all(config_dir.as_bytes());
    let output = hash.wait_with_output().ok()?;
    written.ok()?;
    let prefix = output.stdout.get(..8)?;
    if !output.status.success() || !prefix.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    Some(format!("{service}-{}", std::str::from_utf8(prefix).ok()?))
}

fn keychain_error() -> anyhow::Error {
    anyhow::anyhow!(trs!(
        "Claude-Code-Anmeldung im macOS-Schlüsselbund nicht lesbar",
        "Could not read the Claude Code login from macOS Keychain"
    ))
}

fn keychain_paused() -> anyhow::Error {
    anyhow::anyhow!(trs!(
        "Schlüsselbundzugriff fehlgeschlagen oder Zeitlimit erreicht – ManaTray pausiert weitere Anfragen für sechs Stunden",
        "Keychain access failed or timed out – ManaTray pauses further requests for six hours"
    ))
}

/// A password prompt can keep security running indefinitely. Apply the same
/// deadline to the pipe in case another process inherited its writing end.
fn wait_for_security(
    child: &mut Child,
    reader: &std::thread::JoinHandle<io::Result<String>>,
    limit: Duration,
) -> io::Result<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()?
            && (!status.success() || reader.is_finished())
        {
            return Ok(status);
        }
        let remaining = limit.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

fn read_login(mut child: Child, limit: Duration) -> Result<Option<String>> {
    let result = read_security_output(&mut child, limit);
    if result.is_err() {
        // Reap the child even if the prompt timed out or the reader failed.
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn read_security_output(child: &mut Child, limit: Duration) -> Result<Option<String>> {
    // Drain stdout while waiting. A large JSON document could fill the pipe
    // and block the child before it can exit. Never put its bytes in an error.
    let stdout = child.stdout.take().ok_or_else(keychain_error)?;
    let reader = std::thread::Builder::new()
        .spawn(move || io::read_to_string(stdout))
        .map_err(|_| keychain_error())?;
    let status = wait_for_security(child, &reader, limit).map_err(|_| keychain_paused())?;
    match status.code() {
        Some(44) => Ok(None), // errSecItemNotFound
        Some(0) => {
            let mut text = reader
                .join()
                .map_err(|_| keychain_error())?
                .map_err(|_| keychain_error())?;
            text.truncate(text.trim_end().len());
            Ok(Some(text))
        }
        // Treat an unrecognized failure like a denial to avoid repeated dialogs.
        _ => Err(keychain_paused()),
    }
}

static LAST_FAILURE: Mutex<Option<Instant>> = Mutex::new(None);

/// After a new sign-in: ask for the Claude Code login again.
pub fn retry_claude_keychain() {
    *LAST_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn claude_keychain_login() -> Result<Option<String>> {
    // Only one request at a time, so two refreshes cannot open two dialogs.
    static ASKING: Mutex<()> = Mutex::new(());
    let Ok(_asking) = ASKING.try_lock() else {
        return Err(keychain_error());
    };
    let failure = *LAST_FAILURE.lock().unwrap_or_else(|e| e.into_inner());
    if failure.is_some_and(|when| when.elapsed() < Duration::from_secs(6 * 3600)) {
        return Err(keychain_paused());
    }

    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").unwrap_or_default();
    let service = claude_service(&dir).ok_or_else(keychain_error)?;
    let child = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", &service, "-w"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| keychain_error())?;
    // Shorter than the time limit for a whole refresh (see `fetch_all`).
    let result = read_login(child, Duration::from_secs(30));
    *LAST_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = result.is_err().then(Instant::now);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_volume_of_a_future_file() {
        assert!(!is_local_path(Path::new("relative/path")));
        assert!(!is_local_path(Path::new("/tmp/bad\0name")));
        assert!(is_local_path(Path::new("/tmp/manatray-test/missing/file")));
    }

    #[test]
    fn service_uses_the_literal_config_dir() {
        for dir in ["", "abc"] {
            let expected = if dir.is_empty() {
                "Claude Code-credentials"
            } else {
                "Claude Code-credentials-ba7816bf"
            };
            assert_eq!(claude_service(OsStr::new(dir)).as_deref(), Some(expected));
        }
    }

    #[test]
    fn keychain_status_and_timeout_do_not_expose_output() -> Result<()> {
        // Stand in for security so these tests cannot prompt for a password.
        let run = |script: &str, limit| -> Result<_> {
            let child = Command::new("/bin/sh")
                .args(["-c", script])
                .stdout(Stdio::piped())
                .spawn()?;
            read_login(child, limit)
        };
        let limit = Duration::from_secs(5);
        assert_eq!(run("echo '{}'", limit)?.as_deref(), Some("{}"));
        assert_eq!(run("exit 44", limit)?, None);
        let denied = run("echo private; exit 1", limit).expect_err("denied");
        assert!(!format!("{denied:?}").contains("private"));
        assert!(run("exec /bin/sleep 5", Duration::ZERO).is_err());
        Ok(())
    }

    #[test]
    fn login_preserves_arguments_and_reports_exit_without_terminal() -> Result<()> {
        let cmd = LoginCommand {
            program: "/bin/sh".into(),
            args: vec![
                "-c",
                r#"[ "$PWD" = "$HOME" ] && [ "$CODEX_HOME" = "$1" ] && exit 37; exit 1"#,
                "test",
                "O'Brien $(false) $HOME",
            ],
            env: vec![("CODEX_HOME", "O'Brien $(false) $HOME".into())],
        };
        let dir = login_dir()?;
        let script = login_script(&cmd, &dir)?;
        let status = Command::new("/bin/sh").args(["-c", &script]).status()?;
        let code = fs::read_to_string(dir.join("status"));
        fs::remove_dir_all(dir)?;
        assert_eq!(status.code(), Some(37));
        assert_eq!(code?, "37\n");
        Ok(())
    }
}
