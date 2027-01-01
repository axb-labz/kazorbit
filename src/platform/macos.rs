//! macOS reads processes with libproc, and ports with `netstat` and `lsof`,
//! which every installation has.

use super::{Details, Listener};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::CStr;
use std::fs::File;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const SZOMB: u32 = 5;

/// When this computer started, in seconds since the Unix epoch.
pub fn boot_time() -> Option<i64> {
    let mut time = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut size = std::mem::size_of::<libc::timeval>();
    // SAFETY: a NUL-terminated name and a buffer of the size passed.
    let read = unsafe {
        libc::sysctlbyname(
            c"kern.boottime".as_ptr(),
            (&mut time as *mut libc::timeval).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    #[allow(clippy::unnecessary_cast)]
    (read == 0).then_some(time.tv_sec as i64)
}

fn info<T>(pid: u32, flavor: libc::c_int) -> Option<T> {
    // SAFETY: the structs asked for are plain data, valid when zeroed.
    let mut value: T = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<T>() as libc::c_int;
    // SAFETY: a buffer of exactly the size passed.
    let written = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            flavor,
            0,
            (&mut value as *mut T).cast(),
            size,
        )
    };
    (written == size).then_some(value)
}

fn process(pid: u32) -> Option<libc::proc_bsdinfo> {
    info::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO)
        .filter(|found| found.pbi_status != SZOMB)
}

fn all_processes() -> Vec<u32> {
    // SAFETY: asking with no buffer returns how many there are.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids = vec![0 as libc::pid_t; usize::try_from(count).unwrap_or(0) + 128];
    let bytes = (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
    // SAFETY: a buffer of exactly the size passed.
    let found = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(found).unwrap_or(0));
    pids.into_iter()
        .filter_map(|pid| u32::try_from(pid).ok().filter(|pid| *pid > 0))
        .collect()
}

fn process_table() -> Vec<(u32, libc::proc_bsdinfo)> {
    all_processes()
        .into_iter()
        .filter_map(|pid| Some((pid, process(pid)?)))
        .collect()
}

pub(crate) fn group_alive(group: u32) -> bool {
    process_table()
        .iter()
        .any(|(_, found)| found.pbi_pgid == group)
}

/// Live members of the leader's process group plus all of their descendants.
pub(crate) fn process_tree(leader: u32) -> Vec<u32> {
    let table = process_table();
    let mut members: HashSet<u32> = table
        .iter()
        .filter(|(pid, found)| *pid == leader || found.pbi_pgid == leader)
        .map(|(pid, _)| *pid)
        .collect();
    loop {
        let before = members.len();
        for (pid, found) in &table {
            if members.contains(&found.pbi_ppid) {
                members.insert(*pid);
            }
        }
        if members.len() == before {
            break;
        }
    }
    members.remove(&std::process::id());
    members.into_iter().collect()
}

pub(crate) fn is_running(pid: u32) -> bool {
    process(pid).is_some()
}

/// Differs for two processes that had the same number. The start time is wall
/// clock time, so it also differs across restarts of the computer.
pub(crate) fn start_token(pid: u32) -> Option<String> {
    let found = process(pid)?;
    Some(format!(
        "{}:{}",
        found.pbi_start_tvsec, found.pbi_start_tvusec
    ))
}

fn executable(pid: u32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: a buffer of the size passed.
    let length = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
        )
    };
    buffer.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buffer)))
}

/// The program a process is running, and its start token.
pub(crate) fn identify(pid: u32) -> Option<(PathBuf, String)> {
    Some((executable(pid)?, start_token(pid)?))
}

fn working_directory(pid: u32) -> Option<String> {
    let found = info::<libc::proc_vnodepathinfo>(pid, libc::PROC_PIDVNODEPATHINFO)?;
    let path: Vec<u8> = found
        .pvi_cdir
        .vip_path
        .iter()
        .flatten()
        .map(|byte| *byte as u8)
        .take_while(|byte| *byte != 0)
        .collect();
    (!path.is_empty()).then(|| String::from_utf8_lossy(&path).into_owned())
}

// --- Ports ------------------------------------------------------------------

/// What a system tool prints, or nothing if it takes too long: one can stall on
/// an unreachable network volume.
fn output(program: &str, args: &[&str]) -> String {
    let child = Command::new(program)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return String::new();
    };
    let stdout = child.stdout.take();
    let (send, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stdout) = stdout {
            let _ = std::io::Read::read_to_end(&mut stdout, &mut bytes);
        }
        let _ = send.send(bytes);
    });
    let found = received.recv_timeout(std::time::Duration::from_secs(5));
    if found.is_err() {
        let _ = child.kill();
        // One stuck on a dead volume cannot be waited for here.
        std::thread::spawn(move || child.wait());
    } else {
        let _ = child.wait();
    }
    String::from_utf8_lossy(&found.unwrap_or_default()).into_owned()
}

/// Listening ports from `netstat -an -p tcp`, with whether each is reachable
/// from elsewhere. Unlike `lsof`, this shows every user's.
fn netstat_table(text: &str) -> BTreeMap<u16, bool> {
    let mut found = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if !line.starts_with("tcp") || fields.last() != Some(&"LISTEN") {
            continue;
        }
        let Some((address, port)) = fields.get(3).and_then(|local| local.rsplit_once('.')) else {
            continue;
        };
        let Ok(port) = port.parse() else {
            continue;
        };
        let loopback =
            address.starts_with("127.") || address == "::1" || address.starts_with("fe80::1%lo");
        *found.entry(port).or_insert(false) |= !loopback;
    }
    found
}

fn netstat() -> BTreeMap<u16, bool> {
    netstat_table(&output("/usr/sbin/netstat", &["-an", "-p", "tcp"]))
}

/// `(pid, port)` for this user's listeners, from `lsof -Fpn`.
fn lsof_table(text: &str) -> BTreeSet<(u16, u32)> {
    let mut found = BTreeSet::new();
    let mut pid = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix('p') {
            pid = value.parse::<u32>().ok();
        } else if let Some(address) = line.strip_prefix('n') {
            let port = address
                .rsplit_once(':')
                .and_then(|(_, port)| port.parse::<u16>().ok());
            if let (Some(pid), Some(port)) = (pid, port) {
                found.insert((port, pid));
            }
        }
    }
    found
}

fn owners() -> BTreeSet<(u16, u32)> {
    lsof_table(&output(
        "/usr/sbin/lsof",
        &["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn"],
    ))
}

/// Every listening port, once each.
pub(crate) fn listeners() -> Vec<Listener> {
    let owners = owners();
    netstat()
        .into_iter()
        .map(|(port, exposed)| Listener {
            port,
            exposed,
            // A server and its workers share a socket; the parent came first.
            pid: owners
                .range((port, 0)..=(port, u32::MAX))
                .next()
                .map(|(_, pid)| *pid),
        })
        .collect()
}

pub(crate) fn port_listening(port: u16) -> bool {
    netstat().contains_key(&port)
}

/// Whether the process group led by `leader`, or a descendant, listens on `port`.
pub(crate) fn tree_listens(leader: u32, port: u16) -> bool {
    let tree: HashSet<u32> = process_tree(leader).into_iter().collect();
    owners()
        .range((port, 0)..=(port, u32::MAX))
        .any(|(_, pid)| tree.contains(pid))
}

pub(crate) fn details(pid: u32) -> Details {
    Details {
        name: executable(pid)
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_default(),
        command: output("/bin/ps", &["-o", "command=", "-p", &pid.to_string()]),
        cwd: working_directory(pid),
        group: process(pid).map(|found| found.pbi_pgid),
    }
}

// --- Launch folder ----------------------------------------------------------

/// Start the program in the folder that was checked, even if the path to it is
/// changed meanwhile.
pub(crate) fn enter(command: &mut Command, directory: &File, _path: &Path) {
    let descriptor = directory.as_raw_fd();
    // SAFETY: fchdir is safe to call between fork and exec, and the handle stays
    // open until the program has been started.
    unsafe {
        command.pre_exec(move || {
            if libc::fchdir(descriptor) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
}

/// Whether the open folder is still the one at `expected`.
pub(crate) fn still_held(directory: &File, expected: &Path) -> bool {
    directory
        .metadata()
        .ok()
        .zip(std::fs::metadata(expected).ok())
        .is_some_and(|(held, found)| held.dev() == found.dev() && held.ino() == found.ino())
}

// --- Files ------------------------------------------------------------------

/// Rename that never replaces what is already there.
pub(crate) fn rename_noreplace(
    from: RawFd,
    name: &CStr,
    to: RawFd,
    new_name: &CStr,
) -> std::io::Result<()> {
    // SAFETY: open descriptors and NUL-terminated names.
    let result = unsafe {
        libc::renameatx_np(
            from,
            name.as_ptr(),
            to,
            new_name.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    (result == 0)
        .then_some(())
        .ok_or_else(std::io::Error::last_os_error)
}

/// Whether a failed rename means the drive cannot rename that way at all.
pub(crate) fn lacks_noreplace(error: &std::io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP)
    )
}

pub(crate) fn clear_errno() {
    // SAFETY: the location is this thread's own.
    unsafe { *libc::__error() = 0 };
}

/// Where other filesystems are mounted.
pub(crate) fn mount_points() -> Vec<PathBuf> {
    // SAFETY: asking with no buffer returns how many there are.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    // SAFETY: plain data, valid when zeroed.
    let mut mounts: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; count + 8];
    let size = (mounts.len() * std::mem::size_of::<libc::statfs>()) as libc::c_int;
    // SAFETY: a buffer of exactly the size passed.
    let found = unsafe { libc::getfsstat(mounts.as_mut_ptr(), size, libc::MNT_NOWAIT) };
    mounts.truncate(usize::try_from(found).unwrap_or(0));
    mounts
        .iter()
        .map(|mount| {
            let path: Vec<u8> = mount
                .f_mntonname
                .iter()
                .map(|byte| *byte as u8)
                .take_while(|byte| *byte != 0)
                .collect();
            PathBuf::from(std::ffi::OsString::from_vec(path))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netstat_and_lsof_output_is_read() {
        let netstat = "Active Internet connections (including servers)\n\
Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)\n\
tcp4       0      0  127.0.0.1.3000         *.*                    LISTEN\n\
tcp46      0      0  *.8080                 *.*                    LISTEN\n\
tcp6       0      0  ::1.5173               *.*                    LISTEN\n\
tcp4       0      0  127.0.0.1.3000         127.0.0.1.50000        ESTABLISHED\n";
        assert_eq!(
            netstat_table(netstat).into_iter().collect::<Vec<_>>(),
            [(3000, false), (5173, false), (8080, true)]
        );
        let lsof = "p41\nf12\nn127.0.0.1:3000\np7\nf3\nn*:8080\nn[::1]:5173\n";
        assert_eq!(
            lsof_table(lsof).into_iter().collect::<Vec<_>>(),
            [(3000, 41), (5173, 7), (8080, 7)]
        );
    }
}
