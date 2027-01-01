//! Work inside an open folder using only its handle, for systems without
//! `/proc`. Nothing here follows a link or trusts the folder's path.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

/// Folders nested deeper than this are not entered.
const MAX_DEPTH: usize = 128;

fn c_name(name: &OsStr) -> std::io::Result<CString> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes == b"." || bytes == b".." || bytes.contains(&b'/') {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    CString::new(bytes).map_err(|_| std::io::ErrorKind::InvalidInput.into())
}

fn check(result: libc::c_int) -> std::io::Result<()> {
    (result == 0)
        .then_some(())
        .ok_or_else(std::io::Error::last_os_error)
}

/// Where the folder is now. Only used to measure what is in it.
pub(super) fn path(directory: &File) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let mut buffer = vec![0u8; libc::PATH_MAX as usize];
        // SAFETY: F_GETPATH writes at most PATH_MAX bytes.
        if unsafe { libc::fcntl(directory.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } != -1
        {
            buffer.truncate(buffer.iter().position(|byte| *byte == 0).unwrap_or(0));
            return PathBuf::from(OsString::from_vec(buffer));
        }
        PathBuf::new()
    }
    #[cfg(not(target_os = "macos"))]
    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
}

pub(super) fn names(directory: &File) -> std::io::Result<Vec<OsString>> {
    // A descriptor of its own, so reading does not move the caller's.
    // SAFETY: opening "." below an open folder.
    let descriptor = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            c".".as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if descriptor < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the stream owns the descriptor from here on.
    let stream = unsafe { libc::fdopendir(descriptor) };
    if stream.is_null() {
        let error = std::io::Error::last_os_error();
        // SAFETY: not taken over by a stream.
        unsafe { libc::close(descriptor) };
        return Err(error);
    }
    let mut found = Vec::new();
    loop {
        crate::platform::clear_errno();
        // SAFETY: an open stream.
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        // SAFETY: the name is NUL-terminated.
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
        if name != b"." && name != b".." {
            found.push(OsString::from_vec(name.to_vec()));
        }
    }
    let error = std::io::Error::last_os_error();
    // SAFETY: the open stream, closed once.
    unsafe { libc::closedir(stream) };
    match error.raw_os_error() {
        Some(0) | None => Ok(found),
        _ => Err(error),
    }
}

/// Rename within one folder, replacing what was there.
pub(super) fn replace(directory: &File, name: &OsStr, with: &OsStr) -> std::io::Result<()> {
    let (name, with) = (c_name(name)?, c_name(with)?);
    let folder = directory.as_raw_fd();
    // SAFETY: an open folder and NUL-terminated names.
    check(unsafe { libc::renameat(folder, name.as_ptr(), folder, with.as_ptr()) })
}

fn unlink(directory: &File, name: &OsStr, flags: libc::c_int) -> std::io::Result<()> {
    let name = c_name(name)?;
    // SAFETY: an open folder and a NUL-terminated name.
    check(unsafe { libc::unlinkat(directory.as_raw_fd(), name.as_ptr(), flags) })
}

pub(super) fn remove_file(directory: &File, name: &OsStr) -> std::io::Result<()> {
    unlink(directory, name, 0)
}

pub(super) fn remove_empty(directory: &File, name: &OsStr) -> std::io::Result<()> {
    unlink(directory, name, libc::AT_REMOVEDIR)
}

fn open_folder(directory: &File, name: &CStr) -> std::io::Result<File> {
    // SAFETY: an open folder and a NUL-terminated name.
    let descriptor = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if descriptor < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a new descriptor that the File owns.
    Ok(unsafe { File::from_raw_fd(descriptor) })
}

/// Delete everything under `name`. Links are removed, never followed.
pub(super) fn remove_tree(directory: &File, name: &OsStr) -> std::io::Result<()> {
    remove_below(directory, name, 0)
}

fn remove_below(directory: &File, name: &OsStr, depth: usize) -> std::io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(std::io::Error::other("folders are nested too deeply"));
    }
    let entry = c_name(name)?;
    let folder = match open_folder(directory, &entry) {
        Ok(folder) => folder,
        // A file or a link.
        Err(error) if matches!(error.raw_os_error(), Some(libc::ENOTDIR | libc::ELOOP)) => {
            return remove_file(directory, name)
        }
        Err(error) => return Err(error),
    };
    // Package managers leave some folders read-only.
    let metadata = folder.metadata()?;
    let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions());
    if mode & 0o700 != 0o700 {
        // SAFETY: an open folder.
        unsafe { libc::fchmod(folder.as_raw_fd(), (mode as libc::mode_t & 0o7777) | 0o700) };
    }
    for child in names(&folder)? {
        remove_below(&folder, &child, depth + 1)?;
    }
    remove_empty(directory, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn a_tree_is_removed_through_its_handle_without_following_links() {
        let root = std::env::temp_dir().join(crate::unique_id("held"));
        let tree = root.join("trash/slot");
        fs::create_dir_all(tree.join("a/b")).unwrap();
        fs::write(tree.join("a/b/file"), "x").unwrap();
        fs::create_dir_all(root.join("keep")).unwrap();
        fs::write(root.join("keep/file"), "kept").unwrap();
        symlink(root.join("keep"), tree.join("link")).unwrap();
        fs::set_permissions(tree.join("a/b"), fs::Permissions::from_mode(0o500)).unwrap();

        let trash = File::open(root.join("trash")).unwrap();
        assert_eq!(names(&trash).unwrap(), [OsString::from("slot")]);
        replace(&trash, OsStr::new("slot"), OsStr::new("moved")).unwrap();
        assert!(path(&trash).join("moved/a/b/file").is_file());
        assert!(remove_tree(&trash, OsStr::new("..")).is_err());
        remove_tree(&trash, OsStr::new("moved")).unwrap();

        assert!(names(&trash).unwrap().is_empty());
        assert_eq!(fs::read_to_string(root.join("keep/file")).unwrap(), "kept");
        fs::remove_dir_all(root).unwrap();
    }
}
