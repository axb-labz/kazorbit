//! Where a backup may be read from and written to.

use super::*;

pub(super) fn path_parts(path: &Path) -> std::io::Result<(DirFd, Vec<CString>)> {
    let mut dir = if path.is_absolute() {
        DirFd::open_root()?
    } else {
        DirFd::open_cwd()?
    };
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::Normal(v) => parts.push(c_name(v)?),
            Component::ParentDir | Component::Prefix(_) => {
                return Err(invalid("path traversal or unsupported prefix"))
            }
        }
    }
    if parts.is_empty() {
        return Ok((dir, parts));
    }
    for p in &parts[..parts.len() - 1] {
        dir = dir.pass_through(p)?;
    }
    Ok((dir, parts))
}

/// Expands a leading `~` component to the user's home directory.
pub(super) fn expand_home(path: &Path, home: Option<&OsStr>) -> std::io::Result<PathBuf> {
    let Ok(rest) = path.strip_prefix("~") else {
        return Ok(path.to_path_buf());
    };
    let home = home
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid_at("cannot expand ~ because HOME is not set", path))?;
    Ok(Path::new(home).join(rest))
}

pub(super) fn expand(path: &Path) -> std::io::Result<PathBuf> {
    expand_home(path, platform::home_dir().as_deref().map(Path::as_os_str))
}

/// Expands `~` and resolves symlinks in the parent of `path`. The last
/// component is left as typed and is opened without following it.
pub(super) fn resolve_parent(path: &Path, what: &str) -> std::io::Result<PathBuf> {
    let path = expand(path)?;
    let Some(name) = path.file_name() else {
        return platform::canonicalize(&path).map_err(at(what, &path));
    };
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = platform::canonicalize(parent).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            io_err(
                error.kind(),
                &format!("{what} parent folder does not exist: {}", parent.display()),
            )
        } else {
            at(what, parent)(error)
        }
    })?;
    Ok(parent.join(name))
}

pub(super) type PathBinding = Option<(DirFd, CString, libc::stat)>;

pub(super) fn open_bound_dir(path: &Path) -> std::io::Result<(DirFd, PathBinding)> {
    let (parent, parts) = path_parts(path)?;
    let Some(name) = parts.last() else {
        return Ok((parent, None));
    };
    let expected = stat_at(&parent, name)?;
    if (expected.st_mode & libc::S_IFMT) != libc::S_IFDIR {
        return Err(invalid("path is not a directory"));
    }
    let dir = parent.open_dir(name)?;
    let opened = dir.stat()?;
    if opened.st_dev != expected.st_dev || opened.st_ino != expected.st_ino {
        return Err(invalid("path changed while opening"));
    }
    Ok((dir, Some((parent, name.clone(), opened))))
}

pub(super) fn binding_stable(binding: &PathBinding) -> std::io::Result<bool> {
    let Some((parent, name, expected)) = binding else {
        return Ok(true);
    };
    let current = match stat_at(parent, name) {
        Ok(v) => v,
        Err(_) => return Ok(false),
    };
    Ok(current.st_dev == expected.st_dev
        && current.st_ino == expected.st_ino
        && (current.st_mode & libc::S_IFMT) == libc::S_IFDIR)
}

pub(super) fn open_existing_dir(path: &Path) -> std::io::Result<DirFd> {
    Ok(open_bound_dir(path)?.0)
}

pub(super) fn validate_rel(path: &str) -> std::io::Result<Vec<&str>> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES || path.contains('\0') {
        return Err(invalid("unsafe archive path"));
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|part| matches!(*part, "" | "." | "..")) {
        return Err(invalid_at("unsafe archive path", Path::new(path)));
    }
    Ok(parts)
}

/// True if `dir` is `ancestor` or lies anywhere below it, by file identity, so
/// symlinks and relative spellings cannot hide the relationship.
pub(super) fn is_within(dir: &DirFd, ancestor: &libc::stat) -> std::io::Result<bool> {
    let up = CString::new("..").unwrap();
    let mut current = dir.clone_fd()?;
    loop {
        let here = current.stat()?;
        if same_identity(&here, ancestor) {
            return Ok(true);
        }
        let parent = current.pass_through(&up)?;
        if same_identity(&parent.stat()?, &here) {
            return Ok(false);
        }
        current = parent;
    }
}

pub(super) struct Target {
    pub(super) parent: DirFd,
    pub(super) name: CString,
    pub(super) binding: PathBinding,
    pub(super) path: PathBuf,
}

/// Checks, before any work is done, that `dest` is a new name in an existing
/// folder outside the tree being read.
pub(super) fn validate_target(read_only: &DirFd, dest: &Path) -> std::io::Result<Target> {
    let path = resolve_parent(dest, "destination")?;
    let (Some(leaf), Some(parent_path)) = (path.file_name(), path.parent()) else {
        return Err(invalid_at("destination must name a new folder", &path));
    };
    let name = c_name(leaf)?;
    let (parent, binding) =
        open_bound_dir(parent_path).map_err(at("cannot open destination parent", parent_path))?;
    match stat_at(&parent, &name) {
        Ok(_) => {
            return Err(io_err(
                std::io::ErrorKind::AlreadyExists,
                &format!("destination already exists: {}", path.display()),
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(at("cannot check destination", &path)(error)),
    }
    if is_within(&parent, &read_only.stat()?)? {
        return Err(invalid_at(
            "destination may not be inside the folder being read",
            &path,
        ));
    }
    Ok(Target {
        parent,
        name,
        binding,
        path,
    })
}
