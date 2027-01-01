//! Reading, copying and comparing a whole folder.

use super::*;

pub(super) fn hash_copy(
    input: &mut File,
    output: &mut impl Write,
    max_bytes: u64,
    cancel: &ArchiveCancellation,
) -> std::io::Result<(u64, String)> {
    let mut h = Sha256::new();
    let mut total = 0u64;
    let mut buf = [0u8; 65536];
    loop {
        cancel.check()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .ok_or_else(|| invalid("size overflow"))?;
        if total > max_bytes {
            return Err(invalid("archive size limit exceeded"));
        }
        output.write_all(&buf[..n])?;
        h.update(&buf[..n]);
        cancel.advance(n as u64);
    }
    Ok((total, format!("{:x}", h.finalize())))
}

/// Everything found below one directory, keyed by relative path.
#[derive(Default)]
pub(super) struct Tree {
    pub(super) files: BTreeMap<String, ArchiveFile>,
    pub(super) directories: BTreeMap<String, ArchiveMetadata>,
    pub(super) symlinks: BTreeMap<String, ArchiveSymlink>,
    pub(super) bytes: u64,
}

impl Tree {
    pub(super) fn len(&self) -> usize {
        self.files.len() + self.directories.len() + self.symlinks.len()
    }
}

/// Reads a whole tree. `shown` is the path used to name it in errors.
pub(super) fn scan(
    root: &DirFd,
    shown: &Path,
    limits: Limits,
    cancel: &ArchiveCancellation,
) -> std::io::Result<Tree> {
    let mut tree = Tree::default();
    scan_into(root, shown, "", limits, cancel, &mut tree)?;
    Ok(tree)
}

pub(super) fn scan_into(
    dir: &DirFd,
    shown: &Path,
    prefix: &str,
    limits: Limits,
    cancel: &ArchiveCancellation,
    tree: &mut Tree,
) -> std::io::Result<()> {
    let mut names = entries(dir).map_err(at("cannot list", shown))?;
    names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    for name in names {
        cancel.check()?;
        // Quarantined output is not part of the project.
        if limits.skip_quarantine && name.as_bytes() == QUARANTINE {
            continue;
        }
        let path = shown.join(OsStr::from_bytes(name.as_bytes()));
        let part = name
            .to_str()
            .map_err(|_| invalid_at("file name is not valid UTF-8", &path))?;
        let rel = if prefix.is_empty() {
            part.to_owned()
        } else {
            format!("{prefix}/{part}")
        };
        if rel.len() > MAX_PATH_BYTES {
            return Err(invalid_at("path is too long to archive", &path));
        }
        if rel.matches('/').count() > MAX_DEPTH {
            return Err(invalid_at(
                "folders are nested too deeply to archive",
                &path,
            ));
        }
        if tree.len() >= limits.entries {
            return Err(invalid_at(
                &format!("more than {} entries to archive, at", limits.entries),
                &path,
            ));
        }
        let s = stat_at(dir, &name).map_err(at("cannot read", &path))?;
        match s.st_mode & libc::S_IFMT {
            libc::S_IFDIR => {
                let child = dir
                    .open_dir(&name)
                    .map_err(at("cannot open folder", &path))?;
                tree.directories.insert(rel.clone(), metadata_of(&s));
                scan_into(&child, &path, &rel, limits, cancel, tree)?;
            }
            libc::S_IFLNK => {
                let target = read_link_at(dir, &name).map_err(at("cannot read", &path))?;
                let target = String::from_utf8(target)
                    .map_err(|_| invalid_at("symlink target is not valid UTF-8", &path))?;
                let link = ArchiveSymlink {
                    path: rel.clone(),
                    target,
                    mtime: s.st_mtime,
                    mtime_nsec: s.st_mtime_nsec as u32,
                };
                tree.symlinks.insert(rel, link);
            }
            libc::S_IFREG => {
                let mut input =
                    open_file(dir, &name, false, false).map_err(at("cannot read", &path))?;
                let opened = file_stat(&input)?;
                if !is_regular(&opened) || !same_identity(&opened, &s) {
                    return Err(invalid_at("file changed while being read", &path));
                }
                let (size, sha256) =
                    hash_copy(&mut input, &mut std::io::sink(), limits.bytes, cancel)
                        .map_err(at("cannot read", &path))?;
                let after = file_stat(&input)?;
                if !is_regular(&after)
                    || !same_identity(&after, &opened)
                    || after.st_size as u64 != size
                {
                    return Err(invalid_at("file changed while being read", &path));
                }
                tree.bytes = tree
                    .bytes
                    .checked_add(size)
                    .ok_or_else(|| invalid("size overflow"))?;
                if tree.bytes > limits.bytes {
                    return Err(invalid_at(
                        &format!("more than {} bytes to archive, at", limits.bytes),
                        &path,
                    ));
                }
                let file = ArchiveFile {
                    path: rel.clone(),
                    size,
                    sha256,
                    metadata: metadata_of(&opened),
                };
                tree.files.insert(rel, file);
            }
            _ => {
                return Err(invalid_at(
                    "cannot archive a socket, FIFO or device file",
                    &path,
                ))
            }
        }
    }
    Ok(())
}

/// First path that is missing from one side or differs between the two.
pub(super) fn first_difference<V>(
    a: &BTreeMap<String, V>,
    b: &BTreeMap<String, V>,
    same: impl Fn(&V, &V) -> bool,
) -> Option<String> {
    a.iter()
        .find(|(path, value)| !b.get(*path).is_some_and(|other| same(value, other)))
        .map(|(path, _)| path.clone())
        .or_else(|| b.keys().find(|path| !a.contains_key(*path)).cloned())
}

/// Compares two reads of the source. Modification times are not compared, so
/// rewriting identical content does not fail a backup.
pub(super) fn source_difference(first: &Tree, second: &Tree) -> Option<String> {
    first_difference(&first.files, &second.files, |a, b| {
        a.size == b.size && a.sha256 == b.sha256 && a.metadata.mode == b.metadata.mode
    })
    .or_else(|| {
        first_difference(&first.directories, &second.directories, |a, b| {
            a.mode == b.mode
        })
    })
    .or_else(|| {
        first_difference(&first.symlinks, &second.symlinks, |a, b| {
            a.target == b.target
        })
    })
}

/// Checks file contents, directories and links on disk against a manifest.
/// `links` is false for an archive payload, which never contains symlinks.
pub(super) fn tree_matches(tree: &Tree, manifest: &ArchiveManifest, links: bool) -> bool {
    let same_files = tree.files.len() == manifest.files.len()
        && manifest.files.iter().all(|expected| {
            tree.files
                .get(&expected.path)
                .is_some_and(|found| found.size == expected.size && found.sha256 == expected.sha256)
        });
    let same_directories = tree.directories.len() == manifest.directories.len()
        && manifest
            .directories
            .iter()
            .all(|d| tree.directories.contains_key(&d.path));
    let same_links = if links {
        tree.symlinks.len() == manifest.symlinks.len()
            && manifest.symlinks.iter().all(|expected| {
                tree.symlinks
                    .get(&expected.path)
                    .is_some_and(|found| found.target == expected.target)
            })
    } else {
        tree.symlinks.is_empty()
    };
    same_files && same_directories && same_links
}

/// Directories to create for a manifest, parents before children.
pub(super) fn directory_paths(manifest: &ArchiveManifest) -> BTreeSet<&str> {
    manifest
        .directories
        .iter()
        .map(|d| d.path.as_str())
        .collect()
}

/// Creates the manifest's directories and regular files in the empty `dst`,
/// reading `src` only, and checks every file against the manifest.
pub(super) fn copy_tree(
    src: &DirFd,
    shown: &Path,
    dst: &DirFd,
    manifest: &ArchiveManifest,
    sync_files: bool,
    cancel: &ArchiveCancellation,
) -> std::io::Result<()> {
    for rel in directory_paths(manifest) {
        cancel.check()?;
        open_parent(dst, rel)
            .and_then(|(parent, name)| mkdir_at(&parent, &name))
            .map_err(at("cannot create a copy of folder", &shown.join(rel)))?;
    }
    for expected in &manifest.files {
        cancel.check()?;
        let path = shown.join(&expected.path);
        let (mut input, before) = open_parent(src, &expected.path)
            .and_then(|(parent, name)| open_file(&parent, &name, false, false))
            .and_then(|file| file_stat(&file).map(|s| (file, s)))
            .map_err(at("cannot read", &path))?;
        if !is_regular(&before) {
            return Err(invalid_at("source changed to unsafe file", &path));
        }
        let mut output = open_parent(dst, &expected.path)
            .and_then(|(parent, name)| open_file(&parent, &name, true, true))
            .map_err(at("cannot create a copy of", &path))?;
        let copied = hash_copy(&mut input, &mut output, expected.size, cancel);
        // Copying stops at the size first seen, so a file that grew fails here.
        if copied.is_err() && file_stat(&input)?.st_size as u64 > expected.size {
            return Err(invalid_at(
                "a file grew while it was being copied; stop what is writing to it and try again",
                &path,
            ));
        }
        let (size, sha256) = copied.map_err(at("cannot copy", &path))?;
        if sync_files {
            output
                .sync_all()
                .map_err(at("cannot save a copy of", &path))?;
        }
        let after = file_stat(&input)?;
        if !same_identity(&before, &after)
            || before.st_size != after.st_size
            || before.st_mtime != after.st_mtime
            || before.st_mtime_nsec != after.st_mtime_nsec
            || size != expected.size
            || sha256 != expected.sha256
        {
            return Err(invalid_at(
                "source changed or content verification failed",
                &path,
            ));
        }
    }
    Ok(())
}

pub(super) fn sync_directories(root: &DirFd, manifest: &ArchiveManifest) -> std::io::Result<()> {
    for rel in directory_paths(manifest).iter().rev() {
        open_rel_dir(root, rel)?.sync()?;
    }
    root.sync()
}

/// Recreates symlinks. This runs after all directories and files exist, and a
/// validated manifest has no entry below a symlink, so nothing is ever written
/// through one.
pub(super) fn create_symlinks(
    stage: &DirFd,
    manifest: &ArchiveManifest,
    shown: &Path,
    cancel: &ArchiveCancellation,
) -> std::io::Result<()> {
    for link in &manifest.symlinks {
        cancel.check()?;
        let path = shown.join(&link.path);
        let (parent, name) =
            open_parent(stage, &link.path).map_err(at("cannot create link", &path))?;
        let target = CString::new(link.target.as_bytes())
            .map_err(|_| invalid_at("NUL in symlink target", &path))?;
        if unsafe { libc::symlinkat(target.as_ptr(), parent.0, name.as_ptr()) } != 0 {
            return Err(at("cannot create link", &path)(last_os("symlinkat")));
        }
        let t = times(link.mtime, link.mtime_nsec);
        if unsafe {
            libc::utimensat(
                parent.0,
                name.as_ptr(),
                t.as_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } != 0
        {
            return Err(at("cannot set link time on", &path)(last_os("utimensat")));
        }
    }
    Ok(())
}

/// Applies permissions and times to a verified restore and syncs it. Children
/// come before parents so a read-only folder cannot block later steps.
pub(super) fn apply_metadata(
    stage: &DirFd,
    manifest: &ArchiveManifest,
    shown: &Path,
    cancel: &ArchiveCancellation,
) -> std::io::Result<()> {
    for file in &manifest.files {
        cancel.check()?;
        let metadata = &file.metadata;
        let path = shown.join(&file.path);
        open_parent(stage, &file.path)
            .and_then(|(parent, name)| open_file(&parent, &name, false, false))
            .and_then(|output| {
                set_metadata(output.as_raw_fd(), metadata)?;
                output.sync_all()
            })
            .map_err(at("cannot restore metadata of", &path))?;
    }
    let mut directories: Vec<_> = manifest.directories.iter().collect();
    directories.sort_by_key(|d| std::cmp::Reverse(d.path.matches('/').count()));
    for directory in directories {
        cancel.check()?;
        let path = shown.join(&directory.path);
        open_rel_dir(stage, &directory.path)
            .and_then(|dir| {
                set_metadata(dir.0, &directory.metadata)?;
                dir.sync()
            })
            .map_err(at("cannot restore metadata of", &path))?;
    }
    set_metadata(stage.0, &manifest.root).map_err(at("cannot restore metadata of", shown))?;
    stage.sync()
}
