//! Everything that works differently on Windows, macOS and Linux.
//!
//! Each system has its own file with the *same* functions. The compiler only
//! includes the matching one (`#[cfg(...)]` = "conditional compilation"), so the
//! rest of the app simply calls e.g. `platform::is_local_path(...)` and never
//! has to ask which system it is running on.

// `#[path]` gives all three files the same module name `system`.
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;

/// What macOS and Linux have in common (both are Unix systems).
#[cfg(unix)]
mod unix;

pub use system::*;
