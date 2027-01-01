//! Backing a project up, checking a backup and restoring it.

use super::{blocking, with_runtime, CommandError, CommandResult, Runtime};
use kazorbit_core::{ArchiveManifest, ArchiveProgress, ArchiveReceipt};
use std::path::Path;
use tauri::State;

#[tauri::command]
pub async fn create_project_archive(
    state: State<'_, Runtime>,
    id: String,
    destination: String,
    operation_id: String,
) -> CommandResult<ArchiveReceipt> {
    with_runtime(state, move |runtime| {
        let project = runtime
            .catalog()?
            .get_project(&id)?
            .ok_or_else(|| CommandError::new("project not found"))?
            .project;
        let cancel = runtime.archives.register(&operation_id)?;
        let result = kazorbit_core::create_archive_with_cancel(
            Path::new(&project.root),
            Path::new(&destination),
            &project.id,
            &project.lifecycle,
            &cancel,
        );
        runtime.archives.unregister(&operation_id);
        Ok(result?)
    })
    .await
}

#[tauri::command]
pub async fn verify_project_archive(
    state: State<'_, Runtime>,
    path: String,
    operation_id: String,
) -> CommandResult<ArchiveManifest> {
    with_runtime(state, move |runtime| {
        let cancel = runtime.archives.register(&operation_id)?;
        let result = kazorbit_core::verify_archive_with_cancel(Path::new(&path), &cancel);
        runtime.archives.unregister(&operation_id);
        Ok(result?)
    })
    .await
}

/// `None` once the operation has ended.
#[tauri::command]
pub async fn archive_progress(
    state: State<'_, Runtime>,
    operation_id: String,
) -> CommandResult<Option<ArchiveProgress>> {
    Ok(state.archives.progress(&operation_id))
}

#[tauri::command]
pub async fn discard_interrupted_archive(
    state: State<'_, Runtime>,
    parent: String,
    name: String,
) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        // One still being written looks just like one left behind.
        if runtime.archives.busy() {
            return Err(CommandError::new("wait for the backup under way to finish"));
        }
        Ok(kazorbit_core::discard_interrupted_archive(
            Path::new(&parent),
            &name,
        )?)
    })
    .await
}

#[tauri::command]
pub async fn restore_project_archive(
    state: State<'_, Runtime>,
    archive: String,
    destination: String,
    operation_id: String,
) -> CommandResult<ArchiveReceipt> {
    with_runtime(state, move |runtime| {
        let cancel = runtime.archives.register(&operation_id)?;
        let result = kazorbit_core::restore_archive_with_cancel(
            Path::new(&archive),
            Path::new(&destination),
            &cancel,
        );
        runtime.archives.unregister(&operation_id);
        Ok(result?)
    })
    .await
}

#[tauri::command]
pub async fn cancel_archive_operation(
    state: State<'_, Runtime>,
    operation_id: String,
) -> CommandResult<bool> {
    Ok(state.archives.cancel(&operation_id)?)
}

#[tauri::command]
pub async fn find_interrupted_archives(parent: String) -> CommandResult<Vec<String>> {
    blocking(move || {
        Ok(kazorbit_core::discover_interrupted_archives(Path::new(
            &parent,
        ))?)
    })
    .await
}
