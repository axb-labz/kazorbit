//! Listing, restoring and permanently deleting what was moved aside.

use super::*;

/// Package managers leave some folders read-only, which would stop a delete
/// halfway. Links are not followed.
#[cfg(target_os = "linux")]
pub(super) fn make_removable(directory: &Path) {
    let Ok(metadata) = fs::symlink_metadata(directory) else {
        return;
    };
    if !metadata.is_dir() {
        return;
    }
    let mode = metadata.permissions().mode();
    if mode & 0o700 != 0o700 {
        let _ = fs::set_permissions(directory, fs::Permissions::from_mode(mode | 0o700));
    }
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            make_removable(&entry.path());
        }
    }
}

/// The name of a folder whose deletion has begun. Renaming it says so without
/// writing anything, which a full disk, the likeliest time for it, would refuse.
fn deleting(slot: &str) -> String {
    const MARK: &str = "deleting-";
    if slot.starts_with(MARK) {
        slot.to_string()
    } else {
        format!("{MARK}{slot}")
    }
}

/// Remove the quarantine itself once nothing but its ignore file is left.
pub(super) fn drop_if_unused(root: &File, trash: &File) {
    let ignore = OsStr::new(".gitignore");
    if inside::names(trash).is_ok_and(|names| names.iter().all(|name| name == ignore)) {
        let _ = inside::remove_file(trash, ignore);
        let _ = inside::remove_empty(root, OsStr::new(TRASH));
    }
}

pub(super) struct Batch {
    pub(super) name: String,
    pub(super) handle: File,
    pub(super) entries: Vec<TrashEntry>,
}

/// Read the quarantine. Its contents could have been shipped by a repository,
/// so every entry is validated as strictly as a plan.
pub(super) fn read_trash(
    root: &Path,
) -> Result<(PathBuf, File, Option<File>, Vec<Batch>), CatalogError> {
    let root = canonical_directory(root)?;
    let root_handle = open_root(&root)?;
    let trash = match open_directory_at(&root_handle, TRASH) {
        Ok(trash) => trash,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((root, root_handle, None, Vec::new()))
        }
        Err(error) => return Err(error.into()),
    };
    let mut batches = Vec::new();
    for name in inside::names(&trash)? {
        let Ok(name) = name.into_string() else {
            continue;
        };
        let Ok(handle) = open_directory_at(&trash, &name) else {
            continue;
        };
        let manifest = open_at(
            &handle,
            OsStr::new(TRASH_MANIFEST),
            libc::O_RDONLY | libc::O_NONBLOCK,
        );
        let Ok(manifest) = manifest else {
            continue;
        };
        if !manifest.metadata().is_ok_and(|metadata| metadata.is_file()) {
            continue;
        }
        let mut data = Vec::new();
        manifest.take(MANIFEST_LIMIT).read_to_end(&mut data)?;
        let Ok(entries) = serde_json::from_slice::<Vec<TrashEntry>>(&data) else {
            continue;
        };
        let entries = entries
            .into_iter()
            .filter_map(|mut entry| {
                let single = Path::new(&entry.slot)
                    .components()
                    .eq([Component::Normal(OsStr::new(&entry.slot))]);
                if !single || artifact_components(&entry.relative_path).is_err() {
                    return None;
                }
                let begun = deleting(&entry.slot);
                if open_directory_at(&handle, &begun).is_ok() {
                    entry.slot = begun;
                    entry.partial = true;
                }
                open_directory_at(&handle, &entry.slot)
                    .is_ok()
                    .then_some(entry)
            })
            .collect();
        batches.push(Batch {
            name,
            handle,
            entries,
        });
    }
    batches.sort_by(|left, right| left.name.cmp(&right.name));
    Ok((root, root_handle, Some(trash), batches))
}

pub fn list_quarantine(root: &Path) -> Result<Vec<QuarantineEntry>, CatalogError> {
    let (_, _, _, batches) = read_trash(root)?;
    Ok(batches
        .into_iter()
        .flat_map(|batch| {
            let name = batch.name;
            batch.entries.into_iter().map(move |entry| QuarantineEntry {
                id: format!("{name}/{}", entry.slot),
                relative_path: entry.relative_path,
                bytes: entry.bytes,
                created_at: entry.created_at,
                partial: entry.partial,
            })
        })
        .collect())
}

pub(super) fn remove_if_empty(trash: &File, batch: &Batch) {
    let remaining = inside::names(&batch.handle)
        .map(|names| names.iter().filter(|name| *name != TRASH_MANIFEST).count())
        .unwrap_or(1);
    if remaining == 0 {
        let _ = inside::remove_file(&batch.handle, OsStr::new(TRASH_MANIFEST));
        let _ = inside::remove_empty(trash, OsStr::new(&batch.name));
    }
}

/// Move a quarantined artifact back where it was. Never replaces anything.
pub fn restore_quarantined(root: &Path, id: &str) -> Result<(), CatalogError> {
    let _turn = quarantine_turn();
    let (_, root_handle, trash, batches) = read_trash(root)?;
    let missing = || invalid("that quarantined item no longer exists");
    let trash = trash.ok_or_else(missing)?;
    let (batch_name, slot) = id.split_once('/').ok_or_else(missing)?;
    let batch = batches
        .iter()
        .find(|batch| batch.name == batch_name)
        .ok_or_else(missing)?;
    let entry = batch
        .entries
        .iter()
        .find(|entry| entry.slot == slot)
        .ok_or_else(missing)?;
    if entry.partial {
        return Err(invalid(format!(
            "{} was partly deleted and cannot be restored; delete the rest and reinstall or rebuild it",
            entry.relative_path
        )));
    }
    let components = artifact_components(&entry.relative_path)?;
    let parent = open_parent(&root_handle, &components).map_err(|error| {
        invalid(format!(
            "the folder that held {} is gone: {error}",
            entry.relative_path
        ))
    })?;
    rename_at(
        &batch.handle,
        OsStr::new(slot),
        &parent,
        components[components.len() - 1],
    )
    .map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            invalid(format!(
                "{} exists again; remove or rename it before restoring",
                entry.relative_path
            ))
        } else {
            error.into()
        }
    })?;
    remove_if_empty(&trash, batch);
    Ok(())
}

/// Permanently delete what Kazorbit quarantined and return the bytes freed.
pub fn purge_quarantine(root: &Path) -> Result<u64, CatalogError> {
    let _turn = quarantine_turn();
    let (root, root_handle, trash, batches) = read_trash(root)?;
    let Some(trash) = trash else {
        return Ok(0);
    };
    let trash_path = root.join(TRASH);
    match Repository::containing(&root) {
        Some(Some(repository)) => {
            if repository.tracks_anything_under(&trash_path) != Some(false) {
                return Err(invalid(
                    "the quarantine folder contains files tracked by Git; nothing was deleted",
                ));
            }
        }
        Some(None) => {
            return Err(invalid(
                "Git could not be read for this project; nothing was deleted",
            ))
        }
        None => {}
    }
    let mut freed = 0u64;
    let mut failed = Vec::new();
    for batch in &batches {
        for entry in &batch.entries {
            let name = &entry.relative_path;
            if holds_mount(&trash_path.join(&batch.name).join(&entry.slot)) {
                failed.push(format!("{name} has a mounted filesystem inside it"));
                continue;
            }
            let slot = deleting(&entry.slot);
            if slot != entry.slot {
                let (from, to) = (OsStr::new(&entry.slot), OsStr::new(&slot));
                if let Err(error) = rename_at(&batch.handle, from, &batch.handle, to) {
                    failed.push(format!("{name}: {error}"));
                    continue;
                }
            }
            let path = inside::path(&batch.handle).join(&slot);
            let bytes = measure(&path, false).bytes;
            match inside::remove_tree(&batch.handle, OsStr::new(&slot)) {
                Ok(()) => freed = freed.saturating_add(bytes),
                Err(error) => {
                    freed = freed.saturating_add(bytes.saturating_sub(measure(&path, false).bytes));
                    failed.push(format!("{name}: {error}"));
                }
            }
        }
        remove_if_empty(&trash, batch);
    }
    if !failed.is_empty() {
        return Err(invalid(format!(
            "not everything could be deleted. {}",
            failed.join(". ")
        )));
    }
    drop_if_unused(&root_handle, &trash);
    Ok(freed)
}
