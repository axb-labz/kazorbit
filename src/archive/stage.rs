//! The partial copy beside the destination, and putting it in place.

use super::*;

pub(super) fn unique_stage(parent: &DirFd) -> std::io::Result<(CString, DirFd)> {
    let pid = unsafe { libc::getpid() };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    for _ in 0..64 {
        let seq = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
        let name = CString::new(format!("{STAGE_PREFIX}{pid}-{now}-{seq}")).unwrap();
        let rc = unsafe { libc::mkdirat(parent.0, name.as_ptr(), 0o700) };
        if rc == 0 {
            return Ok((name.clone(), parent.open_dir(&name)?));
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists {
            return Err(last_os("create owned staging directory"));
        }
    }
    Err(invalid("could not allocate unique staging directory"))
}

/// Adds where the partial copy was left to the error that stopped an operation.
pub(super) fn abandon_stage(
    error: std::io::Error,
    parent: &DirFd,
    name: &CString,
    destination: &Path,
) -> std::io::Error {
    // Nothing is left behind if the stage was already renamed into place.
    if stat_at(parent, name).is_err() {
        return error;
    }
    let left = destination.with_file_name(OsStr::from_bytes(name.as_bytes()));
    io_err(
        error.kind(),
        &format!(
            "{error}. An unfinished copy was left at {}; delete it when you no longer need it",
            left.display()
        ),
    )
}

/// Finishing needs a rename that never overwrites. Some network and foreign
/// filesystems lack it, so find out before copying rather than after.
pub(super) fn check_promotion(
    parent: &DirFd,
    stage_name: &CString,
    destination: &Path,
) -> std::io::Result<()> {
    let probe = CString::new([stage_name.as_bytes(), b"-probe"].concat())
        .map_err(|_| invalid("invalid staging name"))?;
    let rename =
        |from: &CString, to: &CString| platform::rename_noreplace(parent.0, from, parent.0, to);
    if let Err(error) = rename(stage_name, &probe) {
        if platform::lacks_noreplace(&error) {
            // Still empty, so removing it cannot lose anything.
            // SAFETY: the name is NUL-terminated and the folder is open.
            unsafe { libc::unlinkat(parent.0, stage_name.as_ptr(), libc::AT_REMOVEDIR) };
            return Err(invalid_at(
                "this drive cannot finish a copy without risking an overwrite; choose a folder on a local drive",
                destination,
            ));
        }
        return Err(at("cannot create a staging folder for", destination)(error));
    }
    rename(&probe, stage_name).map_err(at("cannot create a staging folder for", destination))
}

pub(super) fn promote(
    parent: &DirFd,
    stage_name: &CString,
    dest_name: &CString,
    destination: &Path,
) -> std::io::Result<()> {
    platform::rename_noreplace(parent.0, stage_name, parent.0, dest_name).map_err(|error| {
        at(
            "cannot move the finished copy into place without overwriting at",
            destination,
        )(io_err(
            error.kind(),
            &format!("atomic no-overwrite archive promotion: {error}"),
        ))
    })?;
    parent.sync().map_err(at(
        "the finished copy is in place but could not be synced to disk:",
        destination,
    ))
}

/// The unfinished copies the user has in a folder, by name. Never follows a link.
pub fn discover_interrupted_archives(parent: &Path) -> std::io::Result<Vec<String>> {
    let parent = expand(parent)?;
    let parent = platform::canonicalize(&parent).map_err(at("cannot open folder", &parent))?;
    let p = open_existing_dir(&parent).map_err(at("cannot open folder", &parent))?;
    let uid = unsafe { libc::geteuid() } as libc::uid_t;
    let mut out = Vec::new();
    for name in entries(&p)? {
        let text = name.to_string_lossy();
        if !text.starts_with(STAGE_PREFIX) {
            continue;
        }
        let s = stat_at(&p, &name)?;
        if (s.st_mode & libc::S_IFMT) == libc::S_IFDIR && s.st_uid == uid {
            out.push(text.into_owned());
        }
    }
    out.sort();
    Ok(out)
}

/// Delete an unfinished copy the user picked from the list above. Nothing is
/// followed out of it: every entry is removed through its open parent, and a
/// folder on another filesystem is left alone.
pub fn discard_interrupted_archive(parent: &Path, name: &str) -> std::io::Result<()> {
    if !name.starts_with(STAGE_PREFIX) {
        return Err(invalid("that is not an unfinished copy"));
    }
    let leaf = c_name(OsStr::new(name))?;
    let parent = expand(parent)?;
    let parent = platform::canonicalize(&parent).map_err(at("cannot open folder", &parent))?;
    let path = parent.join(name);
    let p = open_existing_dir(&parent).map_err(at("cannot open folder", &parent))?;
    let stat = stat_at(&p, &leaf).map_err(at("cannot read", &path))?;
    let uid = unsafe { libc::geteuid() } as libc::uid_t;
    if (stat.st_mode & libc::S_IFMT) != libc::S_IFDIR || stat.st_uid != uid {
        return Err(invalid_at("that is not an unfinished copy of yours", &path));
    }
    // The name carries the process that made it.
    let writer = name[STAGE_PREFIX.len()..]
        .split('-')
        .next()
        .and_then(|pid| pid.parse::<u32>().ok())
        .filter(|pid| *pid != std::process::id())
        .and_then(platform::identify);
    if writer.is_some_and(|(program, _)| program.to_string_lossy().contains("kazorbit")) {
        return Err(invalid_at("another Kazorbit is still writing it", &path));
    }
    remove_folder(&p, &leaf, p.stat()?.st_dev).map_err(at("cannot delete", &path))
}

fn remove_folder(parent: &DirFd, name: &CString, device: libc::dev_t) -> std::io::Result<()> {
    let folder = parent.open_dir(name)?;
    if folder.stat()?.st_dev != device {
        return Err(invalid("another filesystem is mounted inside it"));
    }
    // A restored folder may already carry read-only permissions.
    if unsafe { libc::fchmod(folder.0, 0o700) } != 0 {
        return Err(last_os("make folder writable"));
    }
    for child in entries(&folder)? {
        if (stat_at(&folder, &child)?.st_mode & libc::S_IFMT) == libc::S_IFDIR {
            remove_folder(&folder, &child, device)?;
        } else if unsafe { libc::unlinkat(folder.0, child.as_ptr(), 0) } != 0 {
            return Err(last_os("delete file"));
        }
    }
    if unsafe { libc::unlinkat(parent.0, name.as_ptr(), libc::AT_REMOVEDIR) } != 0 {
        return Err(last_os("delete folder"));
    }
    Ok(())
}
