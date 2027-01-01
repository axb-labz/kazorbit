//! Windows groups processes in job objects, and asks the system for ports.
//!
//! A job holds a program and everything it starts, so stopping reaches all of
//! it. Windows has no polite request to end a program without a console window,
//! so stopping ends the processes at once.

use super::{Details, Listener};
use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::{Mutex, MutexGuard, OnceLock};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, OpenThread, QueryFullProcessImageNameW,
    ResumeThread, TerminateProcess, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, THREAD_SUSPEND_RESUME,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const STILL_ACTIVE: u32 = 259;
/// The most processes of one service that are listed.
const MAX_MEMBERS: usize = 1024;

struct Handle(HANDLE);

// SAFETY: a kernel handle may be used from any thread.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

struct Job {
    handle: Handle,
    /// Where the program was started.
    cwd: Option<String>,
}

/// Jobs of the programs started here, by the leader's process id.
fn jobs() -> MutexGuard<'static, HashMap<u32, Job>> {
    static JOBS: OnceLock<Mutex<HashMap<u32, Job>>> = OnceLock::new();
    JOBS.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

fn new_job(tied: bool) -> std::io::Result<Handle> {
    // SAFETY: an unnamed job with default security.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let job = Handle(job);
    if tied {
        // SAFETY: plain data, valid when zeroed.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the struct and its size match the class.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        if set == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(job)
}

/// Let a process that was created suspended run.
fn resume(pid: u32) -> std::io::Result<()> {
    // SAFETY: a snapshot of all threads, closed by `Handle`.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    let snapshot = Handle(snapshot);
    // SAFETY: plain data; dwSize is set as the call requires.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
    let mut resumed = false;
    // SAFETY: a valid snapshot and entry.
    let mut more = unsafe { Thread32First(snapshot.0, &mut entry) };
    while more != 0 {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: the thread id came from the snapshot.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                let thread = Handle(thread);
                // SAFETY: a thread handle with resume rights.
                resumed |= unsafe { ResumeThread(thread.0) } != u32::MAX;
            }
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.0, &mut entry) };
    }
    resumed
        .then_some(())
        .ok_or_else(|| std::io::Error::other("the new process could not be started"))
}

/// Start a program in a job of its own, before it can start anything else.
/// A `tied` job ends with Kazorbit, however Kazorbit ends.
pub(crate) fn spawn(command: &mut Command, tied: bool) -> std::io::Result<Child> {
    let job = new_job(tied)?;
    let cwd = command
        .get_current_dir()
        .map(|path| path.display().to_string());
    command.creation_flags(CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    let mut child = command.spawn()?;
    // SAFETY: both handles are open and owned here.
    let joined = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) };
    let started = if joined == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        resume(child.id())
    };
    if let Err(error) = started {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let mut jobs = jobs();
    // Short-lived programs are never asked after again; their jobs are closed here.
    jobs.retain(|_, job| active(job.handle.0) > 0);
    jobs.insert(child.id(), Job { handle: job, cwd });
    drop(jobs);
    Ok(child)
}

fn open(pid: u32, access: u32) -> Option<Handle> {
    // SAFETY: opening by id; failure returns null.
    let process = unsafe { OpenProcess(access, 0, pid) };
    (!process.is_null()).then(|| Handle(process))
}

fn terminate(pid: u32) -> std::io::Result<()> {
    let process = open(pid, PROCESS_TERMINATE).ok_or_else(std::io::Error::last_os_error)?;
    // SAFETY: a handle with the right to terminate.
    if unsafe { TerminateProcess(process.0, 1) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// End a program Kazorbit started and everything it started. There is nothing
/// gentler to try first.
pub(crate) fn signal_group(leader: u32, members: &[u32], _force: bool) {
    if leader <= 4 {
        return;
    }
    if let Some(job) = jobs().get(&leader) {
        // SAFETY: the job handle is open.
        unsafe { TerminateJobObject(job.handle.0, 1) };
        return;
    }
    // A run picked up after a restart has no job.
    for pid in members.iter().chain([&leader]) {
        let _ = terminate(*pid);
    }
}

pub(crate) fn stop_pid(pid: u32) -> std::io::Result<()> {
    terminate(pid)
}

pub(crate) fn exit_signal(_status: &ExitStatus) -> Option<i32> {
    None
}

pub(crate) fn is_running(pid: u32) -> bool {
    let Some(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return false;
    };
    let mut code = 0;
    // SAFETY: a handle with query rights and a place for the code.
    unsafe { GetExitCodeProcess(process.0, &mut code) != 0 && code == STILL_ACTIVE }
}

fn members(job: HANDLE) -> Vec<u32> {
    // Two counts, then one id per process.
    let mut buffer = vec![0usize; MAX_MEMBERS + 2];
    // SAFETY: a buffer of the size passed; a longer list is cut short.
    unsafe {
        QueryInformationJobObject(
            job,
            JobObjectBasicProcessIdList,
            buffer.as_mut_ptr().cast(),
            std::mem::size_of_val(buffer.as_slice()) as u32,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: the header is two u32 values at the start of the buffer.
    let listed = unsafe { *buffer.as_ptr().cast::<u32>().add(1) } as usize;
    let ids = std::mem::offset_of!(
        windows_sys::Win32::System::JobObjects::JOBOBJECT_BASIC_PROCESS_ID_LIST,
        ProcessIdList
    ) / std::mem::size_of::<usize>();
    buffer
        .iter()
        .skip(ids)
        .take(listed.min(MAX_MEMBERS))
        .map(|pid| *pid as u32)
        .collect()
}

fn active(job: HANDLE) -> u32 {
    // SAFETY: plain data, valid when zeroed.
    let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the struct and its size match the class.
    unsafe {
        QueryInformationJobObject(
            job,
            JobObjectBasicAccountingInformation,
            (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
            std::mem::size_of_val(&accounting) as u32,
            std::ptr::null_mut(),
        )
    };
    accounting.ActiveProcesses
}

pub(crate) fn group_alive(leader: u32) -> bool {
    let mut jobs = jobs();
    let Some(job) = jobs.get(&leader) else {
        return is_running(leader);
    };
    let alive = active(job.handle.0) > 0;
    if !alive {
        jobs.remove(&leader);
    }
    alive
}

pub(crate) fn process_tree(leader: u32) -> Vec<u32> {
    let mut found = match jobs().get(&leader) {
        Some(job) => members(job.handle.0),
        None if is_running(leader) => vec![leader],
        None => Vec::new(),
    };
    found.retain(|pid| *pid != std::process::id());
    found
}

fn created(process: HANDLE) -> Option<u64> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: four places for the four times.
    let read =
        unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) };
    (read != 0)
        .then(|| u64::from(creation.dwHighDateTime) << 32 | u64::from(creation.dwLowDateTime))
}

/// Differs for two processes that had the same number.
pub(crate) fn start_token(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    Some(created(process.0)?.to_string())
}

fn executable(pid: u32) -> Option<PathBuf> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buffer = vec![0u16; 32 * 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: a buffer of `length` characters.
    let read =
        unsafe { QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut length) };
    (read != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length as usize])))
}

/// The program a process is running, and its start token.
pub(crate) fn identify(pid: u32) -> Option<(PathBuf, String)> {
    if !is_running(pid) {
        return None;
    }
    Some((executable(pid)?, start_token(pid)?))
}

/// When this computer started, in seconds since the Unix epoch.
pub fn boot_time() -> Option<i64> {
    // SAFETY: no arguments.
    let up = unsafe { GetTickCount64() } / 1000;
    Some(crate::now_seconds() - up as i64)
}

// --- Ports ------------------------------------------------------------------

/// The system's table of listening sockets for one address family.
fn table(family: u16) -> Vec<u32> {
    let mut size = 0u32;
    let mut buffer: Vec<u32> = Vec::new();
    // The table can grow between asking for its size and reading it.
    for _ in 0..4 {
        // SAFETY: the buffer holds at least `size` bytes, and `size` is updated.
        let result = unsafe {
            GetExtendedTcpTable(
                if buffer.is_empty() {
                    std::ptr::null_mut()
                } else {
                    buffer.as_mut_ptr().cast()
                },
                &mut size,
                0,
                u32::from(family),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if result == 0 && !buffer.is_empty() {
            return buffer;
        }
        buffer = vec![0u32; size as usize / 4 + 64];
        size = (buffer.len() * 4) as u32;
    }
    Vec::new()
}

/// `(port, exposed, pid)` of every listener, over IPv4 and IPv6.
fn sockets() -> Vec<(u16, bool, u32)> {
    // Ports are stored in network byte order in the low half.
    let port = |value: u32| u16::from_be(value as u16);
    let mut found = Vec::new();
    let v4 = table(AF_INET);
    if !v4.is_empty() {
        let header = v4.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        // SAFETY: the system filled the buffer with a count and that many rows.
        let rows = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*header).table).cast::<
                    windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCPROW_OWNER_PID,
                >(),
                (*header).dwNumEntries as usize,
            )
        };
        for row in rows {
            let loopback = row.dwLocalAddr.to_ne_bytes()[0] == 127;
            found.push((port(row.dwLocalPort), !loopback, row.dwOwningPid));
        }
    }
    let v6 = table(AF_INET6);
    if !v6.is_empty() {
        let header = v6.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>();
        // SAFETY: as above.
        let rows = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*header).table).cast::<
                    windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCP6ROW_OWNER_PID,
                >(),
                (*header).dwNumEntries as usize,
            )
        };
        for row in rows {
            let loopback = std::net::Ipv6Addr::from(row.ucLocalAddr).is_loopback();
            found.push((port(row.dwLocalPort), !loopback, row.dwOwningPid));
        }
    }
    found
}

/// Every listening port, once each.
pub(crate) fn listeners() -> Vec<Listener> {
    let mut found: BTreeMap<u16, (bool, u32)> = BTreeMap::new();
    for (port, exposed, pid) in sockets() {
        let entry = found.entry(port).or_insert((exposed, pid));
        entry.0 |= exposed;
    }
    found
        .into_iter()
        .map(|(port, (exposed, pid))| Listener {
            port,
            exposed,
            pid: (pid != 0).then_some(pid),
        })
        .collect()
}

pub(crate) fn port_listening(port: u16) -> bool {
    sockets().iter().any(|(found, _, _)| *found == port)
}

/// Whether the program `leader`, or something it started, listens on `port`.
pub(crate) fn tree_listens(leader: u32, port: u16) -> bool {
    let tree = process_tree(leader);
    sockets()
        .iter()
        .any(|(found, _, pid)| *found == port && tree.contains(pid))
}

/// Windows does not tell one program another's command line or folder, so the
/// folder is only known for programs started here.
pub(crate) fn details(pid: u32) -> Details {
    let ours = jobs()
        .iter()
        .find(|(_, job)| members(job.handle.0).contains(&pid))
        .map(|(leader, job)| (*leader, job.cwd.clone()));
    Details {
        name: executable(pid)
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_default(),
        command: String::new(),
        cwd: ours.as_ref().and_then(|(_, cwd)| cwd.clone()),
        group: ours.map(|(leader, _)| leader),
    }
}

// --- Folders and disks ------------------------------------------------------

/// Open a folder so that it cannot be renamed or replaced while held.
pub(crate) fn open_directory(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

pub(crate) fn enter(command: &mut Command, _directory: &File, path: &Path) {
    command.current_dir(path);
}

/// Holding the handle already keeps the folder in place.
pub(crate) fn still_held(_directory: &File, _expected: &Path) -> bool {
    true
}

/// Free and total bytes of the disk holding `path`, or zeroes when unknown.
pub(crate) fn disk(path: &Path) -> (u64, u64) {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0, 0);
    // SAFETY: a NUL-terminated path and places for the two numbers.
    let read =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    if read == 0 {
        (0, 0)
    } else {
        (free, total)
    }
}

// --- Handing over to the desktop ---------------------------------------------

/// Open a folder, address or program the way double-clicking it would, which
/// gives a console program a window of its own.
pub(crate) fn shell_open(
    target: &std::ffi::OsStr,
    parameters: Option<&str>,
    directory: Option<&Path>,
) -> std::io::Result<()> {
    let wide = |value: &std::ffi::OsStr| value.encode_wide().chain([0]).collect::<Vec<u16>>();
    let target = wide(target);
    let parameters = parameters.map(|value| wide(value.as_ref()));
    let directory = directory.map(|value| wide(value.as_os_str()));
    let pointer = |value: &Option<Vec<u16>>| {
        value
            .as_ref()
            .map_or(std::ptr::null(), |value| value.as_ptr())
    };
    // SAFETY: every string is NUL-terminated and outlives the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            target.as_ptr(),
            pointer(&parameters),
            pointer(&directory),
            SW_SHOWNORMAL,
        )
    };
    // Anything above 32 means it was started.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
