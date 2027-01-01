//! What differs between operating systems: processes, ports, launch folders and
//! disk space. Everything else in the core is shared.

use std::path::{Path, PathBuf};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::boot_time;
#[cfg(target_os = "linux")]
pub(crate) use linux::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::boot_time;
#[cfg(target_os = "macos")]
pub(crate) use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::boot_time;
#[cfg(windows)]
pub(crate) use windows::*;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
compile_error!("Kazorbit supports Linux, macOS and Windows");

/// One listening TCP port.
pub(crate) struct Listener {
    pub port: u16,
    /// Reachable from other machines, not only this one.
    pub exposed: bool,
    /// Unknown when the process belongs to someone else.
    pub pid: Option<u32>,
}

/// What can be learned about a process. Empty where the system will not say.
#[derive(Default)]
pub(crate) struct Details {
    pub name: String,
    pub command: String,
    pub cwd: Option<String>,
    pub group: Option<u32>,
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = variable("HOME");
    // Windows programs name the profile folder differently.
    #[cfg(windows)]
    let home = variable("USERPROFILE").or(home);
    home.map(PathBuf::from)
}

/// `fs::canonicalize`, without the `\\?\` form on Windows that most programs,
/// `cmd.exe` among them, cannot start in.
pub(crate) fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    return dunce::canonicalize(path);
    #[cfg(not(windows))]
    std::fs::canonicalize(path)
}
