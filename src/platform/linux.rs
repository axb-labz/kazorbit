//! Linux reads processes and ports from `/proc`.

use super::{Details, Listener};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{CStr, OsString};
use std::fs::{self, File};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// When this computer started, in seconds since the Unix epoch.
pub fn boot_time() -> Option<i64> {
    fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("btime ")?.trim().parse().ok())
}

struct Stat {
    state: char,
    parent: u32,
    group: u32,
    start: String,
}

fn process_stat(pid: u32) -> Option<Stat> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = text.rsplit_once(") ")?.1.split_whitespace().collect();
    Some(Stat {
        state: fields.first()?.chars().next()?,
        parent: fields.get(1)?.parse().ok()?,
        group: fields.get(2)?.parse().ok()?,
        start: fields.get(19)?.to_string(),
    })
}

fn process_table() -> Vec<(u32, Stat)> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| Some((pid, process_stat(pid)?)))
        .filter(|(_, stat)| !matches!(stat.state, 'Z' | 'X'))
        .collect()
}

pub(crate) fn group_alive(group: u32) -> bool {
    process_table().iter().any(|(_, stat)| stat.group == group)
}

/// Live members of the leader's process group plus all of their descendants,
/// including children that moved to a session of their own.
pub(crate) fn process_tree(leader: u32) -> Vec<u32> {
    let table = process_table();
    let mut members: HashSet<u32> = table
        .iter()
        .filter(|(pid, stat)| *pid == leader || stat.group == leader)
        .map(|(pid, _)| *pid)
        .collect();
    loop {
        let before = members.len();
        for (pid, stat) in &table {
            if members.contains(&stat.parent) {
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
    process_stat(pid).is_some_and(|stat| stat.state != 'Z')
}

/// Differs for two processes that had the same number.
pub(crate) fn start_token(pid: u32) -> Option<String> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("{}:{}", boot.trim(), process_stat(pid)?.start))
}

/// The program a process is running, and its start token.
pub(crate) fn identify(pid: u32) -> Option<(PathBuf, String)> {
    let mut executable = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    // Linux marks a program that was replaced or removed while running.
    if let Some(path) = executable
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
    {
        executable = PathBuf::from(path);
    }
    Some((executable, start_token(pid)?))
}

// --- Ports ------------------------------------------------------------------

/// `(port, exposed, socket inode)` of each listener in a `/proc/net/tcp` table.
fn tcp_table(table: &str) -> Vec<(u16, bool, u64)> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let local = fields.nth(1)?;
            let listening = fields.nth(1)? == "0A";
            let inode = fields.nth(5)?.parse().ok()?;
            let (address, port) = local.split_once(':')?;
            let loopback = (address.len() == 8 && address.ends_with("7F"))
                || address == "00000000000000000000000001000000"
                || (address.starts_with("0000000000000000FFFF0000") && address.ends_with("7F"));
            listening.then_some((u16::from_str_radix(port, 16).ok()?, !loopback, inode))
        })
        .collect()
}

fn sockets() -> Vec<(u16, bool, u64)> {
    ["/proc/net/tcp", "/proc/net/tcp6"]
        .into_iter()
        .flat_map(|table| tcp_table(&fs::read_to_string(table).unwrap_or_default()))
        .collect()
}

fn socket_of(descriptor: &Path) -> Option<u64> {
    fs::read_link(descriptor)
        .ok()?
        .to_str()?
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

fn sockets_of(pid: u32) -> impl Iterator<Item = u64> {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|descriptor| socket_of(&descriptor.path()))
}

/// Which of this user's processes hold which sockets.
fn socket_owners(wanted: &HashSet<u64>) -> HashMap<u64, u32> {
    let mut owners = HashMap::new();
    let Ok(processes) = fs::read_dir("/proc") else {
        return owners;
    };
    for process in processes.flatten() {
        let Some(pid) = process.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        for inode in sockets_of(pid).filter(|inode| wanted.contains(inode)) {
            // A server and its workers share a socket; the parent came first.
            let owner = owners.entry(inode).or_insert(pid);
            if pid < *owner {
                *owner = pid;
            }
        }
    }
    owners
}

/// Every listening port, once each.
pub(crate) fn listeners() -> Vec<Listener> {
    let mut found: BTreeMap<u16, (bool, u64)> = BTreeMap::new();
    for (port, exposed, inode) in sockets() {
        let entry = found.entry(port).or_insert((exposed, inode));
        entry.0 |= exposed;
    }
    let wanted = found.values().map(|(_, inode)| *inode).collect();
    let owners = socket_owners(&wanted);
    found
        .into_iter()
        .map(|(port, (exposed, inode))| Listener {
            port,
            exposed,
            pid: owners.get(&inode).copied(),
        })
        .collect()
}

pub(crate) fn port_listening(port: u16) -> bool {
    sockets().iter().any(|(found, _, _)| *found == port)
}

/// Whether the process group led by `leader`, or a descendant, listens on `port`.
pub(crate) fn tree_listens(leader: u32, port: u16) -> bool {
    let inodes: HashSet<u64> = sockets()
        .into_iter()
        .filter(|(found, _, _)| *found == port)
        .map(|(_, _, inode)| inode)
        .collect();
    !inodes.is_empty()
        && process_tree(leader)
            .into_iter()
            .any(|pid| sockets_of(pid).any(|inode| inodes.contains(&inode)))
}

pub(crate) fn details(pid: u32) -> Details {
    let read = |name: &str| {
        fs::read(format!("/proc/{pid}/{name}"))
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    };
    Details {
        name: read("comm").trim().to_string(),
        command: read("cmdline").replace('\0', " "),
        cwd: fs::read_link(format!("/proc/{pid}/cwd"))
            .ok()
            .map(|path| path.display().to_string()),
        group: process_stat(pid).map(|stat| stat.group),
    }
}

// --- Launch folder ----------------------------------------------------------

fn held_path(directory: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
}

/// Start the program in the folder that was checked, even if the path to it is
/// changed meanwhile.
pub(crate) fn enter(command: &mut Command, directory: &File, _path: &Path) {
    command.current_dir(held_path(directory));
}

/// Whether the open folder is still the one at `expected`.
pub(crate) fn still_held(directory: &File, expected: &Path) -> bool {
    fs::canonicalize(held_path(directory)).is_ok_and(|found| found == expected)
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
        libc::syscall(
            libc::SYS_renameat2,
            from,
            name.as_ptr(),
            to,
            new_name.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    (result == 0)
        .then_some(())
        .ok_or_else(std::io::Error::last_os_error)
}

/// Whether a failed rename means the drive cannot rename that way at all.
pub(crate) fn lacks_noreplace(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS))
}

pub(crate) fn clear_errno() {
    // SAFETY: the location is this thread's own.
    unsafe { *libc::__errno_location() = 0 };
}

/// Where other filesystems are mounted.
pub(crate) fn mount_points() -> Vec<PathBuf> {
    let Ok(text) = fs::read("/proc/self/mountinfo") else {
        return Vec::new();
    };
    text.split(|byte| *byte == b'\n')
        .filter_map(|line| line.split(|byte| *byte == b' ').nth(4))
        .map(|field| {
            // Spaces and similar are written as octal escapes.
            let mut bytes = Vec::with_capacity(field.len());
            let mut index = 0;
            while index < field.len() {
                if field[index] == b'\\' && index + 3 < field.len() {
                    let octal = std::str::from_utf8(&field[index + 1..index + 4])
                        .ok()
                        .and_then(|digits| u8::from_str_radix(digits, 8).ok());
                    if let Some(value) = octal {
                        bytes.push(value);
                        index += 4;
                        continue;
                    }
                }
                bytes.push(field[index]);
                index += 1;
            }
            PathBuf::from(OsString::from_vec(bytes))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_table_is_read() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1\n\
   1: 00000000:0050 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 77 1\n\
   2: 0100007F:1F91 0100007F:0001 01 00000000:00000000 00:00000000 00000000  1000        0 9 1\n";
        assert_eq!(tcp_table(table), [(8080, false, 4242), (80, true, 77)]);
    }
}
