//! Making, verifying and restoring a backup.

use super::*;

pub fn create_archive(
    source: &Path,
    dest: &Path,
    project_id: &str,
    lifecycle: &str,
) -> std::io::Result<ArchiveReceipt> {
    create_archive_with_cancel(
        source,
        dest,
        project_id,
        lifecycle,
        &ArchiveCancellation::new(),
    )
}

pub fn create_archive_with_cancel(
    source: &Path,
    dest: &Path,
    project_id: &str,
    lifecycle: &str,
    cancel: &ArchiveCancellation,
) -> std::io::Result<ArchiveReceipt> {
    create_bounded(source, dest, project_id, lifecycle, cancel, LIMITS)
}

pub(super) fn create_bounded(
    source: &Path,
    dest: &Path,
    project_id: &str,
    lifecycle: &str,
    cancel: &ArchiveCancellation,
    limits: Limits,
) -> std::io::Result<ArchiveReceipt> {
    if !matches!(lifecycle, "active" | "paused" | "archived")
        || project_id.is_empty()
        || project_id.len() > 1024
        || project_id.chars().any(|c| c.is_control())
    {
        return Err(invalid("invalid project metadata"));
    }
    let source = resolve_parent(source, "project")?;
    let (source_fd, source_binding) =
        open_bound_dir(&source).map_err(at("cannot open project folder", &source))?;
    test_hook("after-source-open");
    let source_stat = source_fd.stat()?;
    let target = validate_target(&source_fd, dest)?;
    test_hook("after-target-validation");
    if !binding_stable(&target.binding)? {
        return Err(invalid("destination parent changed after validation"));
    }
    let limits = Limits {
        skip_quarantine: true,
        ..limits
    };
    let tree = scan(&source_fd, &source, limits, cancel)?;
    // Still to come: the copy, a second look at the source, and the check.
    cancel.expect(tree.bytes.saturating_mul(3));
    let manifest = ArchiveManifest {
        format: FORMAT.into(),
        version: VERSION,
        project_id: project_id.into(),
        lifecycle: lifecycle.into(),
        root: metadata_of(&source_stat),
        files: tree.files.values().cloned().collect(),
        directories: tree
            .directories
            .iter()
            .map(|(path, metadata)| ArchiveDirectory {
                path: path.clone(),
                metadata: *metadata,
            })
            .collect(),
        symlinks: tree.symlinks.values().cloned().collect(),
        total_bytes: tree.bytes,
    };
    let bytes = manifest_bytes(&manifest, limits.manifest)?;
    if !binding_stable(&target.binding)? {
        return Err(invalid("destination parent changed after validation"));
    }
    let (stage_name, stage) = unique_stage(&target.parent)
        .map_err(at("cannot create a staging folder for", &target.path))?;
    let result = (|| {
        cancel.check()?;
        check_promotion(&target.parent, &stage_name, &target.path)?;
        let payload_name = CString::new("payload").unwrap();
        mkdir_at(&stage, &payload_name)?;
        let payload = stage.open_dir(&payload_name)?;
        test_hook("before-copy");
        copy_tree(&source_fd, &source, &payload, &manifest, true, cancel)?;
        let current = scan(&source_fd, &source, limits, cancel)?;
        if let Some(rel) = source_difference(&tree, &current) {
            return Err(invalid_at(
                "source changed during archive",
                &source.join(rel),
            ));
        }
        if !binding_stable(&source_binding)? || !same_identity(&source_fd.stat()?, &source_stat) {
            return Err(invalid_at("source folder was replaced", &source));
        }
        sync_directories(&payload, &manifest)?;
        let name = CString::new(MANIFEST).unwrap();
        let mut out = open_file(&stage, &name, true, true)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        stage.sync()?;
        let checked = read_manifest(&stage)?;
        verify_payload(&stage, &target.path, &checked, cancel)?;
        cancel.check()?;
        test_hook("before-promotion");
        if !binding_stable(&target.binding)? {
            return Err(invalid("destination parent changed during archive"));
        }
        promote(&target.parent, &stage_name, &target.name, &target.path)?;
        Ok(ArchiveReceipt {
            destination: target.path.to_string_lossy().into(),
            file_count: manifest.files.len(),
            total_bytes: manifest.total_bytes,
            verified: true,
        })
    })();
    result.map_err(|error| abandon_stage(error, &target.parent, &stage_name, &target.path))
}

pub(super) fn open_archive(archive: &Path) -> std::io::Result<(PathBuf, DirFd, PathBinding)> {
    let path = resolve_parent(archive, "archive")?;
    let (dir, binding) = open_bound_dir(&path).map_err(at("cannot open archive", &path))?;
    Ok((path, dir, binding))
}

pub fn verify_archive(archive: &Path) -> std::io::Result<ArchiveManifest> {
    verify_archive_with_cancel(archive, &ArchiveCancellation::new())
}

pub fn verify_archive_with_cancel(
    archive: &Path,
    cancel: &ArchiveCancellation,
) -> std::io::Result<ArchiveManifest> {
    let (path, a, _) = open_archive(archive)?;
    let m = read_manifest(&a).map_err(at("cannot read archive", &path))?;
    cancel.expect(m.total_bytes);
    verify_payload(&a, &path, &m, cancel)?;
    Ok(m)
}

pub fn restore_archive(archive: &Path, dest: &Path) -> std::io::Result<ArchiveReceipt> {
    restore_archive_with_cancel(archive, dest, &ArchiveCancellation::new())
}

pub fn restore_archive_with_cancel(
    archive: &Path,
    dest: &Path,
    cancel: &ArchiveCancellation,
) -> std::io::Result<ArchiveReceipt> {
    let (path, a, archive_binding) = open_archive(archive)?;
    test_hook("after-archive-open");
    let m = read_manifest(&a).map_err(at("cannot read archive", &path))?;
    let target = validate_target(&a, dest)?;
    test_hook("after-target-validation");
    // A check, the copy, a second check and a look at what was written.
    cancel.expect(m.total_bytes.saturating_mul(4));
    verify_payload(&a, &path, &m, cancel)?;
    if !binding_stable(&target.binding)? {
        return Err(invalid("destination parent changed after validation"));
    }
    let (stage_name, stage) = unique_stage(&target.parent)
        .map_err(at("cannot create a staging folder for", &target.path))?;
    let result = (|| {
        check_promotion(&target.parent, &stage_name, &target.path)?;
        let payload = a.open_dir(&CString::new("payload").unwrap())?;
        // Files are synced once their metadata has been applied.
        copy_tree(&payload, &path, &stage, &m, false, cancel)?;
        create_symlinks(&stage, &m, &target.path, cancel)?;
        if !binding_stable(&archive_binding)? || read_manifest(&a)? != m {
            return Err(invalid("archive changed during restore"));
        }
        verify_payload(&a, &path, &m, cancel)?;
        if !tree_matches(&scan(&stage, &target.path, LIMITS, cancel)?, &m, true) {
            return Err(invalid("restore verification failed"));
        }
        apply_metadata(&stage, &m, &target.path, cancel)?;
        cancel.check()?;
        test_hook("before-promotion");
        if !binding_stable(&target.binding)? {
            return Err(invalid("destination parent changed during restore"));
        }
        promote(&target.parent, &stage_name, &target.name, &target.path)?;
        Ok(ArchiveReceipt {
            destination: target.path.to_string_lossy().into(),
            file_count: m.files.len(),
            total_bytes: m.total_bytes,
            verified: true,
        })
    })();
    result.map_err(|error| abandon_stage(error, &target.parent, &stage_name, &target.path))
}
