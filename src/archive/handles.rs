//! Descriptor-relative filesystem calls that never follow a symlink.

use super::*;

pub(super) fn invalid_at(text: &str, path: &Path) -> std::io::Error {
    invalid(&format!("{text}: {}", path.display()))
}

/// Prefixes an error with what was being done and to which path, keeping the
/// kind. Cancellation is passed through untouched.
pub(super) fn at<'a>(
    action: &'a str,
    path: &'a Path,
) -> impl Fn(std::io::Error) -> std::io::Error + 'a {
    move |error| {
        if error.kind() == std::io::ErrorKind::Interrupted {
            return error;
        }
        std::io::Error::new(
            error.kind(),
            format!("{action} {}: {error}", path.display()),
        )
    }
}

pub(super) fn last_os(text: &str) -> std::io::Error {
    let e = std::io::Error::last_os_error();
    std::io::Error::new(e.kind(), format!("{text}: {e}"))
}

pub(super) fn c_name(name: &OsStr) -> std::io::Result<CString> {
    if name.as_bytes().is_empty() || name.as_bytes().contains(&0) || name.as_bytes().contains(&b'/')
    {
        return Err(invalid("invalid path component"));
    }
    CString::new(name.as_bytes()).map_err(|_| invalid("NUL in path component"))
}

pub(super) struct DirFd(pub(super) RawFd);

impl Drop for DirFd {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.0);
        }
    }
}

impl DirFd {
    pub(super) fn open_root() -> std::io::Result<Self> {
        let p = CString::new("/").unwrap();
        let fd = unsafe {
            libc::open(
                p.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            Err(last_os("open root"))
        } else {
            Ok(Self(fd))
        }
    }
    pub(super) fn open_cwd() -> std::io::Result<Self> {
        let p = CString::new(".").unwrap();
        let fd = unsafe {
            libc::open(
                p.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            Err(last_os("open current directory"))
        } else {
            Ok(Self(fd))
        }
    }
    pub(super) fn clone_fd(&self) -> std::io::Result<Self> {
        self.open_dir(&CString::new(".").unwrap())
    }
    pub(super) fn open_dir(&self, name: &CString) -> std::io::Result<Self> {
        self.open_with(name, libc::O_RDONLY)
    }
    /// A folder that is only passed through on the way to another. On a shared
    /// computer the one above the home folders can often be entered, not listed.
    pub(super) fn pass_through(&self, name: &CString) -> std::io::Result<Self> {
        #[cfg(target_os = "linux")]
        let access = libc::O_PATH;
        #[cfg(not(target_os = "linux"))]
        let access = libc::O_RDONLY;
        self.open_with(name, access)
    }
    fn open_with(&self, name: &CString, access: libc::c_int) -> std::io::Result<Self> {
        let fd = unsafe {
            libc::openat(
                self.0,
                name.as_ptr(),
                access | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            Err(last_os("open directory component"))
        } else {
            Ok(Self(fd))
        }
    }
    pub(super) fn stat(&self) -> std::io::Result<libc::stat> {
        fstat(self.0)
    }
    pub(super) fn sync(&self) -> std::io::Result<()> {
        if unsafe { libc::fsync(self.0) } != 0 {
            Err(last_os("sync directory"))
        } else {
            Ok(())
        }
    }
}

pub(super) fn fstat(fd: RawFd) -> std::io::Result<libc::stat> {
    let mut s = unsafe { std::mem::zeroed::<libc::stat>() };
    if unsafe { libc::fstat(fd, &mut s) } != 0 {
        Err(last_os("stat descriptor"))
    } else {
        Ok(s)
    }
}

pub(super) fn stat_at(dir: &DirFd, name: &CString) -> std::io::Result<libc::stat> {
    let mut s = unsafe { std::mem::zeroed::<libc::stat>() };
    if unsafe { libc::fstatat(dir.0, name.as_ptr(), &mut s, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        Err(last_os("stat directory entry"))
    } else {
        Ok(s)
    }
}

pub(super) fn same_identity(a: &libc::stat, b: &libc::stat) -> bool {
    a.st_dev == b.st_dev && a.st_ino == b.st_ino
}

pub(super) fn metadata_of(s: &libc::stat) -> ArchiveMetadata {
    ArchiveMetadata {
        // `st_mode` is narrower than u32 on macOS.
        #[allow(clippy::unnecessary_cast)]
        mode: (s.st_mode & 0o777) as u32,
        mtime: s.st_mtime,
        mtime_nsec: s.st_mtime_nsec as u32,
    }
}

pub(super) fn open_file(
    dir: &DirFd,
    name: &CString,
    write: bool,
    create: bool,
) -> std::io::Result<File> {
    // O_NONBLOCK keeps a file swapped for a FIFO from hanging the open; it has
    // no effect on regular files.
    let mut flags = if write {
        libc::O_WRONLY
    } else {
        libc::O_RDONLY | libc::O_NONBLOCK
    } | libc::O_CLOEXEC
        | libc::O_NOFOLLOW;
    if create {
        flags |= libc::O_CREAT | libc::O_EXCL;
    }
    let fd = unsafe { libc::openat(dir.0, name.as_ptr(), flags, 0o600) };
    if fd < 0 {
        return Err(last_os("open file relative to directory"));
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

pub(super) fn mkdir_at(dir: &DirFd, name: &CString) -> std::io::Result<()> {
    if unsafe { libc::mkdirat(dir.0, name.as_ptr(), 0o700) } != 0 {
        Err(last_os("create directory relative to directory"))
    } else {
        Ok(())
    }
}

pub(super) fn read_link_at(dir: &DirFd, name: &CString) -> std::io::Result<Vec<u8>> {
    let mut buf = vec![0u8; MAX_LINK_BYTES + 1];
    let n = unsafe { libc::readlinkat(dir.0, name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        return Err(last_os("read symlink"));
    }
    if n as usize > MAX_LINK_BYTES {
        return Err(invalid("symlink target is too long"));
    }
    buf.truncate(n as usize);
    Ok(buf)
}

/// Access time is left alone; only the modification time is set.
pub(super) fn times(mtime: i64, mtime_nsec: u32) -> [libc::timespec; 2] {
    let mut t = unsafe { std::mem::zeroed::<[libc::timespec; 2]>() };
    t[0].tv_nsec = libc::UTIME_OMIT;
    t[1].tv_sec = mtime as libc::time_t;
    t[1].tv_nsec = mtime_nsec as _;
    t
}

pub(super) fn set_metadata(fd: RawFd, metadata: &ArchiveMetadata) -> std::io::Result<()> {
    if unsafe { libc::fchmod(fd, (metadata.mode & 0o777) as libc::mode_t) } != 0 {
        return Err(last_os("set permissions"));
    }
    let t = times(metadata.mtime, metadata.mtime_nsec);
    if unsafe { libc::futimens(fd, t.as_ptr()) } != 0 {
        return Err(last_os("set modification time"));
    }
    Ok(())
}

pub(super) fn entries(dir: &DirFd) -> std::io::Result<Vec<CString>> {
    let dup = dir.clone_fd()?;
    let stream = unsafe { libc::fdopendir(dup.0) };
    if stream.is_null() {
        return Err(last_os("open directory stream"));
    }
    std::mem::forget(dup);
    let mut out = Vec::new();
    loop {
        platform::clear_errno();
        let ent = unsafe { libc::readdir(stream) };
        if ent.is_null() {
            let e = std::io::Error::last_os_error();
            unsafe {
                libc::closedir(stream);
            }
            if e.raw_os_error() == Some(0) {
                return Ok(out);
            }
            return Err(e);
        }
        let name = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
        if name.to_bytes() != b"." && name.to_bytes() != b".." {
            out.push(name.to_owned());
            if out.len() > LIMITS.entries {
                unsafe {
                    libc::closedir(stream);
                }
                return Err(invalid("too many entries in one directory"));
            }
        }
    }
}

/// Opens the directory that holds `rel` below `root` without creating anything
/// and without following symlinks.
pub(super) fn open_parent(root: &DirFd, rel: &str) -> std::io::Result<(DirFd, CString)> {
    let parts = validate_rel(rel)?;
    let Some((leaf, parents)) = parts.split_last() else {
        return Err(invalid("empty relative path"));
    };
    let mut current = root.clone_fd()?;
    for part in parents {
        current = current.open_dir(&c_name(OsStr::new(part))?)?;
    }
    Ok((current, c_name(OsStr::new(leaf))?))
}

pub(super) fn open_rel_dir(root: &DirFd, rel: &str) -> std::io::Result<DirFd> {
    let (parent, name) = open_parent(root, rel)?;
    parent.open_dir(&name)
}

pub(super) fn file_stat(file: &File) -> std::io::Result<libc::stat> {
    fstat(file.as_raw_fd())
}

pub(super) fn regular_unique(s: &libc::stat) -> bool {
    (s.st_mode & libc::S_IFMT) == libc::S_IFREG && s.st_nlink == 1
}

pub(super) fn is_regular(s: &libc::stat) -> bool {
    (s.st_mode & libc::S_IFMT) == libc::S_IFREG
}
