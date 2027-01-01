//! Carrying out a confirmed plan by moving folders into quarantine.

use super::*;

#[derive(Serialize, Deserialize)]
pub(super) struct TrashEntry {
    pub(super) slot: String,
    pub(super) relative_path: String,
    pub(super) bytes: u64,
    pub(super) created_at: i64,
    /// Deleting it has begun, so what is left is not the whole folder.
    #[serde(default)]
    pub(super) partial: bool,
}

pub(super) fn write_manifest(batch: &File, entries: &[TrashEntry]) -> Result<(), CatalogError> {
    let temporary = OsStr::new("manifest.tmp");
    let data = serde_json::to_vec(entries).map_err(|error| invalid(error.to_string()))?;
    // A longer one would not be read back, and its folders would be lost sight of.
    if data.len() as u64 > MANIFEST_LIMIT {
        return Err(invalid("too many folders at once; choose fewer"));
    }
    let mut file = open_at(
        batch,
        temporary,
        libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
    )?;
    let written = file
        .write_all(&data)
        .and_then(|()| file.sync_all())
        .and_then(|()| inside::replace(batch, temporary, OsStr::new(TRASH_MANIFEST)));
    if written.is_err() {
        let _ = inside::remove_file(batch, temporary);
    }
    Ok(written?)
}

/// Execute a plan returned by `preview_cleanup`, or a subset of its items. A
/// false confirmation is a no-op receipt. Nothing is deleted: artifacts are
/// moved into a project-local quarantine.
pub fn execute_cleanup_plan(
    plan: &CleanupPlan,
    confirmed: bool,
    active_service: bool,
) -> Result<CleanupReceipt, CatalogError> {
    execute(plan, confirmed, active_service, || {})
}

pub(super) fn empty_receipt(plan: &CleanupPlan, state: &str, message: &str) -> CleanupReceipt {
    CleanupReceipt {
        state: state.into(),
        plan_fingerprint: plan.fingerprint.clone(),
        reclaimed_bytes: 0,
        quarantined_bytes: 0,
        items: Vec::new(),
        message: message.into(),
    }
}

pub(super) fn validate_plan(plan: &CleanupPlan) -> Result<PathBuf, CatalogError> {
    if now_seconds() > plan.expires_at {
        return Err(invalid(
            "cleanup plan is stale: confirmation window expired",
        ));
    }
    let root = canonical_directory(Path::new(&plan.project_root))?;
    if root.to_string_lossy() != plan.project_root {
        return Err(invalid_path("cleanup project root changed after preview"));
    }
    let issued = (plan.fingerprint.clone(), plan.created_at, plan.expires_at);
    if !authorizations().contains(&issued) {
        return Err(invalid(
            "cleanup preview authorization is missing; generate a fresh preview",
        ));
    }
    let fresh = build_plan(&root, Mode::Full)?;
    for item in &plan.items {
        if !fresh.items.contains(item) {
            return Err(invalid(format!(
                "cleanup plan is stale: {} changed or is no longer eligible",
                item.relative_path
            )));
        }
        artifact_components(&item.relative_path)?;
        if root.join(&item.relative_path) != Path::new(&item.path) {
            return Err(invalid_path("cleanup plan path escapes the project root"));
        }
    }
    Ok(root)
}

pub(super) struct Quarantine {
    pub(super) root: File,
    pub(super) trash: File,
    pub(super) batch: File,
    pub(super) name: String,
}

pub(super) fn prepare_quarantine(
    root: &Path,
    plan: &CleanupPlan,
) -> Result<Quarantine, CatalogError> {
    let root_handle = open_root(root)?;
    let trash = match open_directory_at(&root_handle, TRASH) {
        Ok(directory) => directory,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            create_directory_at(&root_handle, TRASH)?;
            open_directory_at(&root_handle, TRASH)?
        }
        Err(error) => return Err(error.into()),
    };
    // Keep the quarantine out of Git status and commits.
    let ignore = OsStr::new(".gitignore");
    if let Ok(mut file) = open_at(
        &trash,
        ignore,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
    ) {
        if let Err(error) = file.write_all(b"*\n") {
            let _ = inside::remove_file(&trash, ignore);
            drop_if_unused(&root_handle, &trash);
            return Err(error.into());
        }
    }
    let name = format!(
        "{}-{}",
        plan.created_at,
        plan.fingerprint.get(..16).unwrap_or(&plan.fingerprint)
    );
    create_directory_at(&trash, &name).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            invalid("this plan was already executed; preview again")
        } else {
            error.into()
        }
    })?;
    let batch = open_directory_at(&trash, &name)?;
    Ok(Quarantine {
        root: root_handle,
        trash,
        batch,
        name,
    })
}

pub(super) fn quarantine_item(
    quarantine: &Quarantine,
    item: &CleanupItem,
    slot: &str,
    before_rename: impl FnOnce(),
) -> Result<(), String> {
    let components = artifact_components(&item.relative_path).map_err(|error| error.to_string())?;
    let leaf = components[components.len() - 1];
    let parent = open_parent(&quarantine.root, &components)
        .map_err(|error| format!("artifact could not be revalidated: {error}"))?;
    let identity = |directory: &File| {
        directory
            .metadata()
            .map(|metadata| (metadata.dev(), metadata.ino()))
    };
    let expected = open_directory_at(&parent, leaf)
        .and_then(|directory| identity(&directory))
        .map_err(|error| format!("artifact changed after preview: {error}"))?;
    if !item
        .metadata_fingerprint
        .starts_with(&format!("{}:{}:", expected.0, expected.1))
    {
        return Err("artifact was replaced after preview".into());
    }
    before_rename();
    rename_at(&parent, leaf, &quarantine.batch, OsStr::new(slot))
        .map_err(|error| format!("could not quarantine artifact: {error}"))?;
    let moved = open_directory_at(&quarantine.batch, slot).and_then(|d| identity(&d));
    if moved.as_ref().is_ok_and(|moved| *moved == expected) {
        return Ok(());
    }
    match rename_at(&quarantine.batch, OsStr::new(slot), &parent, leaf) {
        Ok(()) => Err("artifact changed after final revalidation; move rolled back".into()),
        Err(error) => Err(format!(
            "artifact changed after final revalidation and could not be moved back: {error}"
        )),
    }
}

pub(super) fn execute(
    plan: &CleanupPlan,
    confirmed: bool,
    active_service: bool,
    before_rename: impl FnOnce(),
) -> Result<CleanupReceipt, CatalogError> {
    if !confirmed {
        return Ok(empty_receipt(
            plan,
            "canceled",
            "Cleanup canceled; no paths were changed.",
        ));
    }
    if active_service {
        return Ok(empty_receipt(
            plan,
            "blocked",
            "Cleanup blocked while an active service is running.",
        ));
    }
    let root = validate_plan(plan)?;
    if plan.items.is_empty() {
        return Ok(empty_receipt(
            plan,
            "blocked",
            "No artifact was eligible for cleanup; nothing was moved.",
        ));
    }
    let failed_item = |item: &CleanupItem, message: String| CleanupItemReceipt {
        path: item.path.clone(),
        status: "failed".into(),
        reclaimed_bytes: 0,
        quarantined_bytes: 0,
        message,
    };
    let created_at = now_seconds();
    let entries: Vec<TrashEntry> = plan
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| TrashEntry {
            slot: format!(
                "{index:03}-{}",
                Path::new(&item.relative_path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            relative_path: item.relative_path.clone(),
            bytes: item.estimated_bytes,
            created_at,
            partial: false,
        })
        .collect();
    let _turn = quarantine_turn();
    // Record what is about to move first, so an interruption loses nothing.
    let prepared = prepare_quarantine(&root, plan).and_then(|quarantine| {
        if let Err(error) = write_manifest(&quarantine.batch, &entries) {
            let _ = inside::remove_empty(&quarantine.trash, OsStr::new(&quarantine.name));
            drop_if_unused(&quarantine.root, &quarantine.trash);
            return Err(error);
        }
        Ok(quarantine)
    });
    let quarantine = match prepared {
        Ok(quarantine) => quarantine,
        Err(error) => {
            let mut receipt = empty_receipt(
                plan,
                "failed",
                "No artifact was moved because quarantine could not be prepared.",
            );
            receipt.items = plan
                .items
                .iter()
                .map(|item| failed_item(item, format!("quarantine unavailable: {error}")))
                .collect();
            return Ok(receipt);
        }
    };
    let mut before_rename = Some(before_rename);
    let mut quarantined_bytes = 0u64;
    let receipts: Vec<CleanupItemReceipt> = plan
        .items
        .iter()
        .zip(&entries)
        .map(|(item, entry)| {
            let hook = || {
                if let Some(hook) = before_rename.take() {
                    hook();
                }
            };
            match quarantine_item(&quarantine, item, &entry.slot, hook) {
                Ok(()) => {
                    quarantined_bytes = quarantined_bytes.saturating_add(item.estimated_bytes);
                    CleanupItemReceipt {
                        path: item.path.clone(),
                        status: "quarantined".into(),
                        reclaimed_bytes: 0,
                        quarantined_bytes: item.estimated_bytes,
                        message: format!("moved to {TRASH}/{}/{}", quarantine.name, entry.slot),
                    }
                }
                Err(message) => failed_item(item, message),
            }
        })
        .collect();
    let failed = receipts.iter().any(|item| item.status == "failed");
    Ok(CleanupReceipt {
        state: if failed { "failed" } else { "completed" }.into(),
        plan_fingerprint: plan.fingerprint.clone(),
        reclaimed_bytes: 0,
        quarantined_bytes,
        items: receipts,
        message: if failed {
            "Some folders could not be moved and were left in place."
        } else {
            "Moved to quarantine. Choose Delete for good to free the space."
        }
        .into(),
    })
}

/// Moving in, restoring and deleting never overlap: a restore in the middle of
/// a delete would put a folder back while it was still being emptied.
pub(super) fn quarantine_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|poison| poison.into_inner())
}
