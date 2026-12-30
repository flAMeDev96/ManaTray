//! Paths and shell commands shared by macOS and Linux.

use std::ffi::CString;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub(super) fn is_program(path: &Path) -> bool {
    path.is_absolute() && super::is_local_path(path) && path.is_file() && may_execute(path)
}

/// Asks the system whether *this user* may run the file.
fn may_execute(path: &Path) -> bool {
    let Ok(name) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { libc::access(name.as_ptr(), libc::X_OK) == 0 }
}

pub(super) fn path_key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(super) fn codex_login_hint(home: &Path) -> String {
    format!(
        "CODEX_HOME={} codex login",
        shell_quote(&home.to_string_lossy())
    )
}

pub(super) fn home_program_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    [
        ".local/bin",
        ".grok/bin",
        "bin",
        ".npm-global/bin",
        ".volta/bin",
        ".bun/bin",
    ]
    .map(|dir| home.join(dir))
    .into()
}

/// Include the path itself if it exists. For a new file, check its directory.
pub(super) fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    for candidate in path.ancestors() {
        // Check the link itself first. A dangling link or a permission error
        // must not make us silently fall back to a different file system.
        match candidate.symlink_metadata() {
            Ok(_) => return candidate.canonicalize().ok(),
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
    }
    None
}

pub(super) fn shell_quote(text: &str) -> String {
    // Close the quotes, write a literal apostrophe, then reopen the quotes.
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_one_shell_argument() {
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("a $b; $(c)"), "'a $b; $(c)'");
        assert_eq!(
            codex_login_hint(Path::new("/home/O'Brien/my codex")),
            r"CODEX_HOME='/home/O'\''Brien/my codex' codex login"
        );
    }
}
