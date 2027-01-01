//! The list of what a backup holds, treated as untrusted input.

use super::*;

pub(super) fn manifest_bytes(manifest: &ArchiveManifest, limit: u64) -> std::io::Result<Vec<u8>> {
    let bytes =
        serde_json::to_vec(manifest).map_err(|_| invalid("manifest serialization failed"))?;
    if bytes.len() as u64 > limit {
        return Err(invalid(&format!(
            "the list of files to archive exceeds the {limit} byte manifest limit"
        )));
    }
    Ok(bytes)
}

pub(super) fn validate_archive_root(archive: &DirFd) -> std::io::Result<()> {
    let manifest = CString::new(MANIFEST).unwrap();
    let payload = CString::new("payload").unwrap();
    let mut saw_manifest = false;
    let mut saw_payload = false;
    for name in entries(archive)? {
        let s = stat_at(archive, &name)?;
        if name.as_bytes() == manifest.as_bytes() {
            if !regular_unique(&s) {
                return Err(invalid("manifest is not a unique regular file"));
            }
            saw_manifest = true;
        } else if name.as_bytes() == payload.as_bytes() {
            if (s.st_mode & libc::S_IFMT) != libc::S_IFDIR {
                return Err(invalid("payload is not a directory"));
            }
            saw_payload = true;
        } else {
            return Err(invalid_at(
                "unexpected archive root entry",
                Path::new(OsStr::from_bytes(name.as_bytes())),
            ));
        }
    }
    if !saw_manifest || !saw_payload {
        return Err(invalid("archive requires manifest and payload"));
    }
    Ok(())
}

pub(super) fn valid_metadata(metadata: &ArchiveMetadata) -> bool {
    metadata.mode <= 0o777 && metadata.mtime_nsec < 1_000_000_000
}

/// The manifest is untrusted input: it decides what a restore writes.
pub(super) fn validate_manifest(m: &ArchiveManifest) -> std::io::Result<()> {
    let entry_count = m.files.len() + m.directories.len() + m.symlinks.len();
    if m.format != FORMAT
        || m.version != VERSION
        || entry_count > LIMITS.entries
        || m.project_id.is_empty()
        || m.project_id.len() > 1024
        || m.project_id.chars().any(|c| c.is_control())
        || !matches!(m.lifecycle.as_str(), "active" | "paused" | "archived")
    {
        return Err(invalid("unsupported archive manifest"));
    }
    if !valid_metadata(&m.root) {
        return Err(invalid("invalid manifest root metadata"));
    }

    let mut paths = BTreeSet::new();
    let all = m
        .files
        .iter()
        .map(|f| f.path.as_str())
        .chain(m.directories.iter().map(|d| d.path.as_str()))
        .chain(m.symlinks.iter().map(|l| l.path.as_str()));
    for path in all {
        validate_rel(path)?;
        if !paths.insert(path) {
            return Err(invalid_at("duplicate manifest entry", Path::new(path)));
        }
    }
    let mut total = 0u64;
    for file in &m.files {
        if file.sha256.len() != 64
            || !file.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || !valid_metadata(&file.metadata)
        {
            return Err(invalid_at("invalid manifest entry", Path::new(&file.path)));
        }
        total = total
            .checked_add(file.size)
            .ok_or_else(|| invalid("size overflow"))?;
    }
    for directory in &m.directories {
        if !valid_metadata(&directory.metadata) {
            return Err(invalid_at(
                "invalid manifest entry",
                Path::new(&directory.path),
            ));
        }
    }
    for link in &m.symlinks {
        if link.target.is_empty()
            || link.target.len() > MAX_LINK_BYTES
            || link.target.contains('\0')
            || link.mtime_nsec >= 1_000_000_000
        {
            return Err(invalid_at("invalid manifest entry", Path::new(&link.path)));
        }
    }

    // Every entry sits in a listed folder, so nothing is below a file or a link.
    let directories: BTreeSet<&str> = m.directories.iter().map(|d| d.path.as_str()).collect();
    for path in &paths {
        if let Some((parent, _)) = path.rsplit_once('/') {
            if !directories.contains(parent) {
                return Err(invalid_at(
                    "manifest entry is not inside a listed folder",
                    Path::new(path),
                ));
            }
        }
    }
    if total != m.total_bytes || total > LIMITS.bytes {
        return Err(invalid("manifest size mismatch or limit exceeded"));
    }
    Ok(())
}

pub(super) fn read_manifest(archive: &DirFd) -> std::io::Result<ArchiveManifest> {
    validate_archive_root(archive)?;
    let name = CString::new(MANIFEST).unwrap();
    let s = stat_at(archive, &name)?;
    if !regular_unique(&s) || s.st_size < 0 || s.st_size as u64 > LIMITS.manifest {
        return Err(invalid("invalid or oversized manifest"));
    }
    let mut file = open_file(archive, &name, false, false)?;
    let opened = file_stat(&file)?;
    if opened.st_dev != s.st_dev || opened.st_ino != s.st_ino {
        return Err(invalid("manifest changed while opening"));
    }
    let mut bytes = Vec::with_capacity(s.st_size as usize);
    Read::by_ref(&mut file)
        .take(LIMITS.manifest + 1)
        .read_to_end(&mut bytes)?;
    let after = file_stat(&file)?;
    if after.st_dev != opened.st_dev
        || after.st_ino != opened.st_ino
        || after.st_size != opened.st_size
        || after.st_mtime != opened.st_mtime
        || after.st_mtime_nsec != opened.st_mtime_nsec
    {
        return Err(invalid("manifest changed while reading"));
    }
    if bytes.len() as u64 > LIMITS.manifest {
        return Err(invalid("oversized manifest"));
    }
    let m: ArchiveManifest =
        serde_json::from_slice(&bytes).map_err(|_| invalid("malformed manifest"))?;
    validate_manifest(&m)?;
    Ok(m)
}

pub(super) fn verify_payload(
    archive: &DirFd,
    shown: &Path,
    manifest: &ArchiveManifest,
    cancel: &ArchiveCancellation,
) -> std::io::Result<()> {
    let payload = archive.open_dir(&CString::new("payload").unwrap())?;
    let found = scan(&payload, &shown.join("payload"), LIMITS, cancel)?;
    if !tree_matches(&found, manifest, false) {
        return Err(invalid_at(
            "payload inventory or checksum mismatch in",
            shown,
        ));
    }
    Ok(())
}
