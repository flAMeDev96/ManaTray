//! Linux: mount points, terminal windows, D-Bus and the desktop session.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use tauri::{App, Theme, WebviewWindow};

use super::unix;
use crate::login::LoginCommand;

pub const NAME: &str = "linux";
pub const SECRET_STORE: &str = "Secret Service (GNOME Keyring / KWallet)";

pub fn setup(_app: &mut App) {}

// ---------------------------------------------------------------------------
// Paths and programs
// ---------------------------------------------------------------------------

pub fn is_local_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Some(resolved) = unix::existing_ancestor(path) else {
        return false;
    };
    // "self" gives us the mounts visible to this process, even in a container.
    fs::read("/proc/self/mountinfo").is_ok_and(|data| local_mount(&resolved, &data))
}

fn local_mount(path: &Path, data: &[u8]) -> bool {
    let mut best = None;
    for line in data.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        let Some((point, kind)) = parse_mount(line) else {
            return false;
        };
        // Path::starts_with compares whole components, so /mnt/a misses /mnt/abc.
        if path.starts_with(&point) {
            let len = point.as_os_str().len();
            if best.is_none_or(|(previous, _)| len >= previous) {
                best = Some((len, kind));
            }
        }
    }
    best.is_some_and(|(_, kind)| !network_fs(kind))
}

fn parse_mount(line: &[u8]) -> Option<(PathBuf, &str)> {
    // Field five is the mount point. Optional fields end at a lone dash.
    let mut fields = line.split(|&b| b == b' ');
    let point = decode_mount_point(fields.nth(4)?)?;
    fields.next()?; // mount options
    fields.find(|field| *field == b"-")?;
    let kind = std::str::from_utf8(fields.next()?).ok()?;
    (point.is_absolute() && !kind.is_empty()).then_some((point, kind))
}

fn decode_mount_point(mut bytes: &[u8]) -> Option<PathBuf> {
    // Linux escapes spaces as \040, backslashes as \134, etc. File names
    // can contain arbitrary bytes, so decode before converting to a path.
    let mut decoded = Vec::with_capacity(bytes.len());
    while let Some((&byte, rest)) = bytes.split_first() {
        bytes = rest;
        if byte == b'\\' {
            let digits = std::str::from_utf8(bytes.get(..3)?).ok()?;
            decoded.push(u8::from_str_radix(digits, 8).ok()?);
            bytes = &bytes[3..];
        } else {
            decoded.push(byte);
        }
    }
    Some(OsString::from_vec(decoded).into())
}

fn network_fs(kind: &str) -> bool {
    // FUSE drivers often report a subtype, e.g. "fuse.sshfs".
    let kind = kind.strip_prefix("fuse.").unwrap_or(kind);
    matches!(
        kind,
        "nfs"
            | "nfs4"
            | "cifs"
            | "smb3"
            | "smbfs"
            | "smb"
            | "9p"
            | "afs"
            | "openafs"
            | "ceph"
            | "ceph-fuse"
            | "sshfs"
            | "rclone"
            | "davfs"
            | "davfs2"
            | "webdav"
            | "curlftpfs"
            | "ftpfs"
            | "s3fs"
            | "gcsfuse"
            | "glusterfs"
            | "lustre"
            | "ncpfs"
            | "coda"
            | "orangefs"
            | "pvfs2"
            | "gvfsd-fuse"
            | "kio-fuse"
    )
}

pub fn is_program(path: &Path) -> bool {
    unix::is_program(path)
}

pub fn exe_name(name: &str) -> String {
    name.to_owned()
}

pub fn program_dirs() -> Vec<PathBuf> {
    let mut dirs = unix::home_program_dirs();
    dirs.extend(["/usr/local/bin", "/usr/bin", "/snap/bin"].map(PathBuf::from));
    dirs
}

pub fn path_key(path: &Path) -> String {
    unix::path_key(path)
}

pub fn codex_login_hint(home: &Path) -> String {
    unix::codex_login_hint(home)
}

pub fn claude_keychain_login() -> Result<Option<String>> {
    Ok(None)
}

/// After a new sign-in: ask for the Claude Code login again (macOS only).
pub fn retry_claude_keychain() {}

pub fn open_in_editor(path: &Path) -> Result<()> {
    let opener = desktop_program("xdg-open").context("xdg-open")?;
    Command::new(opener).arg(path).spawn()?;
    Ok(())
}

fn desktop_program(name: &str) -> Option<PathBuf> {
    // Prefer system tools, then allow e.g. a terminal installed in ~/.local/bin.
    let paths = env::var_os("PATH").unwrap_or_default();
    ["/usr/bin", "/usr/local/bin", "/bin"]
        .map(PathBuf::from)
        .into_iter()
        .chain(env::split_paths(&paths))
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file() && is_program(path))
}

// ---------------------------------------------------------------------------
// Sign-in
// ---------------------------------------------------------------------------

fn terminal() -> Option<(PathBuf, &'static str)> {
    // Each terminal has its own way to say "run the following command".
    [
        ("xdg-terminal-exec", "--"),
        ("ptyxis", "--"),
        ("gnome-terminal", "--wait --"),
        ("konsole", "--nofork -e"),
        ("xfce4-terminal", "--disable-server -x"),
        ("kitty", ""),
        ("alacritty", "-e"),
        ("foot", ""),
        ("x-terminal-emulator", "-e"),
        ("xterm", "-e"),
    ]
    .into_iter()
    .find_map(|(name, flags)| desktop_program(name).map(|path| (path, flags)))
}

fn manual_login(cmd: &LoginCommand) -> String {
    let mut words = Vec::new();
    for (name, value) in &cmd.env {
        words.push(format!(
            "{name}={}",
            unix::shell_quote(&value.to_string_lossy())
        ));
    }
    words.push(unix::shell_quote(&cmd.program.to_string_lossy()));
    words.extend(cmd.args.iter().map(|arg| unix::shell_quote(arg)));
    let line = words.join(" ");
    tr!(
        "Kein Terminal gefunden. Bitte diesen Befehl manuell ausführen: {line}",
        "No terminal found. Please run this command manually: {line}"
    )
}

// A terminal may forward the request to a server and exit immediately.
// Track the inner shell as well, allowing five seconds for it to start.
// Only the fixed flags above undergo word splitting. "$@" keeps each
// argument separate, including paths with spaces or shell punctuation.
const WAIT_FOR_LOGIN: &str = r#"
PATH=/usr/bin:/bin:$PATH
terminal=$1
flags=$2
inner=$3
shift 3
dir=$(umask 077 && mktemp -d /tmp/manatray.XXXXXXXXXX) || exit 1
trap 'rm -rf "$dir"' EXIT
trap 'exit 1' HUP INT TERM

# "kill -0" would also find an ended launcher that nobody waited for (a "zombie"),
# so the launcher leaves a file behind when it ends.
( "$terminal" $flags /bin/sh -c "$inner" manatray "$dir" "$@"
  : > "$dir/done" ) 2>/dev/null &
remaining=900
grace=5
while [ ! -f "$dir/status" ]; do
    [ "$remaining" -gt 0 ] || exit 1
    if [ ! -f "$dir/done" ] ||
       { [ -f "$dir/pid" ] && read -r pid < "$dir/pid" && kill -0 "$pid" 2>/dev/null; }; then
        grace=5
    else
        [ "$grace" -gt 0 ] || exit 1
        grace=$((grace - 1))
    fi
    sleep 1 || exit 1
    remaining=$((remaining - 1))
done
read -r code < "$dir/status" || exit 1
exit "$code"
"#;

// Keep the shell in the private directory, but run the CLI from home.
// Renaming on the same file system publishes the entire exit code at once.
const RUN_LOGIN: &str = r#"
cd "$1" || exit 1
shift
# A terminal server has its own environment: NAME=VALUE arguments up to "--".
while [ "$1" != -- ]; do
    export "$1"
    shift
done
shift
printf '%s\n' "$$" > pid || exit 1
(cd "$HOME" && "$@")
code=$?
printf '%s\n' "$code" > tmp && mv tmp status
exit "$code"
"#;

pub fn spawn_login(cmd: &LoginCommand) -> Result<std::process::Child> {
    let (terminal, flags) = terminal().with_context(|| manual_login(cmd))?;
    let mut child = Command::new("/bin/sh");
    // The first argument after a -c script becomes its name ($0).
    child
        .args(["-c", WAIT_FOR_LOGIN, "manatray"])
        .arg(terminal)
        .args([flags, RUN_LOGIN]);

    // Each NAME=VALUE is one argument, see RUN_LOGIN.
    for (name, value) in &cmd.env {
        let mut assignment = OsString::from(format!("{name}="));
        assignment.push(value);
        child.arg(assignment);
    }
    Ok(child.arg("--").arg(&cmd.program).args(&cmd.args).spawn()?)
}

// ---------------------------------------------------------------------------
// Single instance and autostart
// ---------------------------------------------------------------------------

pub fn is_already_running() -> bool {
    // The single-instance plugin appends ".SingleInstance" to our identifier.
    bus_name_taken("io.github.flamedev96.manatray.SingleInstance") == Some(true)
        || another_process()
}

/// Does a program own this name on the session bus (D-Bus connects the programs
/// of a desktop)? NameHasOwner only asks, it won't start an application.
/// `None`: no answer, e.g. because neither tool is installed.
fn bus_name_taken(name: &str) -> Option<bool> {
    const BUS: &str = "org.freedesktop.DBus";
    let method = format!("{BUS}.NameHasOwner");
    // busctl belongs to systemd, dbus-send to D-Bus itself.
    let busctl = ["--user", "--timeout=2s", "call", BUS];
    let busctl =
        busctl
            .into_iter()
            .chain(["/org/freedesktop/DBus", BUS, "NameHasOwner", "s", name]);
    let dest = format!("--dest={BUS}");
    let argument = format!("string:{name}");
    let dbus_send = ["--session", "--print-reply=literal", "--reply-timeout=2000"]
        .into_iter()
        .chain([&dest, "/org/freedesktop/DBus", &method, &argument]);
    bus_answer("busctl", busctl).or_else(|| bus_answer("dbus-send", dbus_send))
}

fn bus_answer<'a>(tool: &str, args: impl Iterator<Item = &'a str>) -> Option<bool> {
    let output = Command::new(desktop_program(tool)?)
        .args(args)
        .output()
        .ok()?;
    // "b true" (busctl) or "   boolean true" (dbus-send)
    match String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .last()?
    {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Tray icons need a "watcher" that collects them. KDE and many others have one,
/// GNOME only with the AppIndicator extension. No answer counts as "no": a window
/// too many is better than an app nobody can see.
pub fn has_tray() -> bool {
    bus_name_taken("org.kde.StatusNotifierWatcher") == Some(true)
}

fn another_process() -> bool {
    let (Ok(me), Ok(exe), Ok(entries)) = (
        fs::metadata("/proc/self"),
        fs::metadata("/proc/self/exe"),
        fs::read_dir("/proc"),
    ) else {
        return false;
    };

    // Each numeric directory belongs to a process. Following its "exe"
    // link gives the device and inode, which together identify the file.
    entries.flatten().any(|entry| {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            return false;
        };
        pid != std::process::id()
            && entry.metadata().is_ok_and(|info| info.uid() == me.uid())
            && fs::metadata(entry.path().join("exe"))
                .is_ok_and(|other| other.dev() == exe.dev() && other.ino() == exe.ino())
    })
}

pub fn autostart_entry() -> Option<auto_launch::AutoLaunch> {
    // The executable inside an AppImage lives on a temporary mount.
    let exe = env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::current_exe().ok())?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name("ManaTray")
        .set_app_path(exe.to_str()?)
        .set_linux_launch_mode(auto_launch::LinuxLaunchMode::XdgAutostart)
        .build()
        .ok()
}

pub fn autostart_label() -> &'static str {
    trs!("Bei der Anmeldung starten", "Start at login")
}

pub fn autostart_error() -> &'static str {
    trs!(
        "Autostart ließ sich nicht ändern – bitte ~/.config/autostart prüfen",
        "Could not change autostart – please check ~/.config/autostart"
    )
}

// ---------------------------------------------------------------------------
// Mouse, window and appearance
// ---------------------------------------------------------------------------

pub fn can_place_windows() -> bool {
    // GTK can use X11 even in a Wayland session. OnceLock remembers the
    // decision after the first call, including for calls from other threads.
    static CAN_PLACE: OnceLock<bool> = OnceLock::new();
    *CAN_PLACE.get_or_init(|| {
        if env::var("GDK_BACKEND").is_ok_and(|s| s.starts_with("x11")) {
            return true;
        }
        env::var_os("WAYLAND_DISPLAY").is_none()
            && !env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
    })
}

pub const PANEL_AT_TOP: bool = false;

pub fn mouse_button_down() -> Option<bool> {
    None
}

pub fn is_active_window(window: &WebviewWindow) -> bool {
    window.is_focused().unwrap_or(false)
}

static LIGHT: AtomicBool = AtomicBool::new(false);

pub fn remember_theme(theme: Theme) {
    LIGHT.store(theme == Theme::Light, Ordering::Relaxed);
}

pub fn taskbar_color() -> (Option<String>, bool) {
    // GNOME keeps its top bar dark even in light mode.
    let gnome =
        env::var("XDG_CURRENT_DESKTOP").is_ok_and(|s| s.to_ascii_uppercase().contains("GNOME"));
    (None, !gnome && LIGHT.load(Ordering::Relaxed))
}

pub fn accent_colors() -> (Option<String>, Option<String>) {
    (None, None)
}

pub fn wants_translucency() -> bool {
    false
}

pub const TRANSLUCENT_EFFECT: tauri::window::Effect = tauri::window::Effect::Acrylic;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_specific_mount_wins_in_any_order() {
        let data = br"3 2 0:3 / /mnt/share/cache rw - tmpfs tmpfs rw
2 1 0:2 / /mnt/share rw shared:1 master:2 - nfs4 host:/dir rw
1 0 8:1 / / rw - ext4 /dev/sda1 rw
";
        assert!(local_mount(Path::new("/mnt/share/cache/file"), data));
        assert!(!local_mount(Path::new("/mnt/share/file"), data));
        assert!(!local_mount(Path::new("/mnt/share"), data));
        assert!(local_mount(Path::new("/mnt/shared"), data));
    }

    #[test]
    fn mount_points_decode_octal_and_preserve_non_utf8_bytes() {
        let line = b"2 1 0:2 / /my\\040space\\011\\012\\134\xff rw - fuse.sshfs host:/ rw";
        let expected = PathBuf::from(OsString::from_vec(b"/my space\t\n\\\xff".to_vec()));
        assert_eq!(parse_mount(line), Some((expected, "fuse.sshfs")));
        assert!(!local_mount(Path::new("/my space"), line));
    }

    #[test]
    fn network_mounts_are_rejected() {
        for kind in [
            "nfs",
            "nfs4",
            "cifs",
            "smb3",
            "smbfs",
            "9p",
            "afs",
            "ceph",
            "fuse.sshfs",
            "fuse.rclone",
            "fuse.davfs",
            "davfs",
        ] {
            let line = format!("1 0 0:1 / / rw - {kind} server rw");
            assert!(!local_mount(Path::new("/bin"), line.as_bytes()), "{kind}");
        }
    }

    #[test]
    fn missing_or_broken_mount_info_fails_closed() {
        for data in [
            "",
            "1 0 0:1 / /home rw - ext4 /dev/sda1 rw",
            "1 0 0:1 / / rw ext4 /dev/sda1 rw",
            r"1 0 0:1 / /bad\08 rw - tmpfs tmpfs rw",
            "1 0 0:1 / / rw - ext4 /dev/sda1 rw\nbroken",
        ] {
            assert!(!local_mount(Path::new("/bin"), data.as_bytes()));
        }
    }

    #[test]
    fn manual_command_quotes_each_word() {
        let cmd = LoginCommand {
            program: "/opt/my cli".into(),
            args: vec!["login", "$HOME"],
            env: vec![("CODEX_HOME", "/home/O'Brien".into())],
        };
        assert!(
            manual_login(&cmd)
                .ends_with(r"CODEX_HOME='/home/O'\''Brien' '/opt/my cli' 'login' '$HOME'")
        );
    }
}
