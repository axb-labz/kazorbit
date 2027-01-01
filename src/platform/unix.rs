//! Shared by Linux and macOS: process groups, signals and disk space.

use std::ffi::CString;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus};

/// Start a program at the head of its own process group, so that stopping it
/// also reaches whatever it starts. `_tied` matters on Windows only.
pub(crate) fn spawn(command: &mut Command, _tied: bool) -> std::io::Result<Child> {
    command.process_group(0).spawn()
}

/// Signal a group Kazorbit started, and any of its `members` that left it.
pub(crate) fn signal_group(leader: u32, members: &[u32], force: bool) {
    if leader <= 1 {
        return;
    }
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: kill has no memory effects; the ids belong to processes this
    // application started and verified.
    unsafe {
        libc::kill(-(leader as i32), signal);
        for pid in members {
            libc::kill(*pid as i32, signal);
        }
    }
}

/// Ask one process of this user to end.
pub(crate) fn stop_pid(pid: u32) -> std::io::Result<()> {
    // SAFETY: a polite signal to one process this user owns.
    if unsafe { libc::kill(pid as i32, libc::SIGTERM) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn exit_signal(status: &ExitStatus) -> Option<i32> {
    status.signal()
}

pub(crate) fn open_directory(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

/// Free and total bytes of the disk holding `path`, or zeroes when unknown.
pub(crate) fn disk(path: &Path) -> (u64, u64) {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return (0, 0);
    };
    // SAFETY: a NUL-terminated path and a zeroed struct the call fills.
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stats) } != 0 {
        return (0, 0);
    }
    #[allow(clippy::unnecessary_cast)] // The field types differ between systems.
    let (block, free, total) = (
        stats.f_frsize as u64,
        stats.f_bavail as u64,
        stats.f_blocks as u64,
    );
    (free * block, total * block)
}
