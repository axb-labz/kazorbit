//! Descriptor-relative filesystem calls used while moving folders.

use super::*;

pub(super) fn c_name(name: &OsStr) -> std::io::Result<CString> {
    CString::new(name.as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in file name"))
}

pub(super) fn open_at(parent: &File, name: &OsStr, flags: i32) -> std::io::Result<File> {
    let name = c_name(name)?;
    // SAFETY: a valid descriptor and NUL-terminated name; the returned
    // descriptor is owned by the File.
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600 as libc::c_uint,
        )
    };
    if fd < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

pub(super) fn open_directory_at(parent: &File, name: impl AsRef<OsStr>) -> std::io::Result<File> {
    open_at(parent, name.as_ref(), libc::O_RDONLY | libc::O_DIRECTORY)
}

pub(super) fn create_directory_at(parent: &File, name: impl AsRef<OsStr>) -> std::io::Result<()> {
    let name = c_name(name.as_ref())?;
    // SAFETY: a valid descriptor and NUL-terminated name.
    if unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Rename without ever replacing an existing destination.
pub(super) fn rename_at(
    from: &File,
    name: &OsStr,
    to: &File,
    new_name: &OsStr,
) -> std::io::Result<()> {
    platform::rename_noreplace(
        from.as_raw_fd(),
        &c_name(name)?,
        to.as_raw_fd(),
        &c_name(new_name)?,
    )
}

/// Work inside an open folder. Linux names it through `/proc`, which keeps
/// pointing at it even if it is renamed.
#[cfg(target_os = "linux")]
pub(super) mod inside {
    use std::ffi::{OsStr, OsString};
    use std::fs::{self, File};
    use std::os::fd::AsRawFd;
    use std::path::PathBuf;

    pub(in crate::cleanup) fn path(directory: &File) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
    }

    pub(in crate::cleanup) fn names(directory: &File) -> std::io::Result<Vec<OsString>> {
        Ok(fs::read_dir(path(directory))?
            .flatten()
            .map(|entry| entry.file_name())
            .collect())
    }

    /// Rename within one folder, replacing what was there.
    pub(in crate::cleanup) fn replace(
        directory: &File,
        name: &OsStr,
        with: &OsStr,
    ) -> std::io::Result<()> {
        fs::rename(path(directory).join(name), path(directory).join(with))
    }

    pub(in crate::cleanup) fn remove_file(directory: &File, name: &OsStr) -> std::io::Result<()> {
        fs::remove_file(path(directory).join(name))
    }

    pub(in crate::cleanup) fn remove_empty(directory: &File, name: &OsStr) -> std::io::Result<()> {
        fs::remove_dir(path(directory).join(name))
    }

    pub(in crate::cleanup) fn remove_tree(directory: &File, name: &OsStr) -> std::io::Result<()> {
        let tree = path(directory).join(name);
        super::make_removable(&tree);
        fs::remove_dir_all(tree)
    }
}

pub(super) fn open_root(root: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)
}

/// Components of a path that stays inside the project and ends in an artifact.
pub(super) fn artifact_components(relative: &str) -> Result<Vec<&OsStr>, CatalogError> {
    let components: Vec<&OsStr> = Path::new(relative)
        .components()
        .map(|component| match component {
            Component::Normal(name) if name != TRASH && name != ".git" => Ok(name),
            _ => Err(invalid_path("cleanup path escapes the project root")),
        })
        .collect::<Result<_, _>>()?;
    if !components
        .last()
        .is_some_and(|name| artifact_named(name).is_some())
    {
        return Err(invalid_path("cleanup plan contains a non-allowlisted path"));
    }
    Ok(components)
}

/// Open the directory that holds the artifact, refusing symlinks on the way.
pub(super) fn open_parent(root: &File, components: &[&OsStr]) -> std::io::Result<File> {
    components[..components.len() - 1]
        .iter()
        .try_fold(root.try_clone()?, |directory, name| {
            open_directory_at(&directory, name)
        })
}
