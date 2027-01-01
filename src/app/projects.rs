//! The library: folders, projects, components and workspaces.

use super::{with_catalog, with_runtime, CommandError, CommandResult, Runtime};
use kazorbit_core::{
    Collection, Component, Project, ProjectDetail, RunKind, RunState, ScanReport, SortOrder,
};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::State;

pub static SCAN_CANCEL: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub async fn list_projects(
    state: State<'_, Runtime>,
    query: Option<String>,
    lifecycle: Option<String>,
    sort: Option<String>,
) -> CommandResult<Vec<Project>> {
    let sort = match sort.as_deref() {
        Some("recent") => SortOrder::Recent,
        _ => SortOrder::Name,
    };
    with_catalog(state, move |catalog| {
        catalog.list_projects(query.as_deref(), lifecycle.as_deref(), sort)
    })
    .await
}

#[tauri::command]
pub async fn add_folder(state: State<'_, Runtime>, path: String) -> CommandResult<Project> {
    with_catalog(state, move |catalog| {
        catalog.add_folder(&kazorbit_core::expand_tilde(&path))
    })
    .await
}

#[tauri::command]
pub async fn scan_root(
    state: State<'_, Runtime>,
    path: String,
    max_depth: Option<usize>,
    exclusions: Option<Vec<String>>,
) -> CommandResult<ScanReport> {
    SCAN_CANCEL.store(false, Ordering::SeqCst);
    with_catalog(state, move |catalog| {
        catalog.scan_root_with_cancel(
            &kazorbit_core::expand_tilde(&path),
            max_depth,
            &exclusions.unwrap_or_default(),
            &SCAN_CANCEL,
        )
    })
    .await
}

#[tauri::command]
pub async fn cancel_scan() -> CommandResult<bool> {
    SCAN_CANCEL.store(true, Ordering::SeqCst);
    Ok(true)
}

#[tauri::command]
pub async fn get_project(
    state: State<'_, Runtime>,
    id: String,
) -> CommandResult<Option<ProjectDetail>> {
    with_catalog(state, move |catalog| catalog.get_project(&id)).await
}

#[tauri::command]
pub async fn refresh_project(state: State<'_, Runtime>, id: String) -> CommandResult<Project> {
    with_runtime(state, move |runtime| {
        let running = is_running(&runtime, &id);
        let mut catalog = runtime.catalog()?;
        Ok(if running {
            catalog.refresh_running_project(&id)?
        } else {
            catalog.refresh_project(&id)?
        })
    })
    .await
}

fn is_running(runtime: &Runtime, id: &str) -> bool {
    runtime.services.list_runs().into_iter().any(|run| {
        run.project_id == id
            && run
                .services
                .iter()
                .any(|s| matches!(s.state, RunState::Starting | RunState::Running))
    })
}

#[tauri::command]
pub async fn mark_opened(state: State<'_, Runtime>, id: String) -> CommandResult<()> {
    with_catalog(state, move |catalog| catalog.mark_opened(&id)).await
}

#[tauri::command]
pub async fn set_lifecycle(
    state: State<'_, Runtime>,
    id: String,
    lifecycle: String,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| catalog.set_lifecycle(&id, &lifecycle)).await
}

#[tauri::command]
pub async fn update_metadata(
    state: State<'_, Runtime>,
    id: String,
    name: String,
    tags: Vec<String>,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| {
        catalog.update_metadata(&id, &name, &tags)
    })
    .await
}

#[tauri::command]
pub async fn remove_project(state: State<'_, Runtime>, id: String) -> CommandResult<bool> {
    with_runtime(state, move |runtime| {
        for kind in [RunKind::Profile, RunKind::Script] {
            runtime.services.stop(&id, kind)?;
        }
        if let Some(left) = runtime.services.still_running(&id) {
            return Err(CommandError::new(format!(
                "still running: {left}. Stop it, or stop tracking it, then remove the project"
            )));
        }
        runtime.services.forget_project(&id);
        Ok(runtime.catalog()?.remove_project(&id)?)
    })
    .await
}

#[tauri::command]
pub async fn correct_stack(
    state: State<'_, Runtime>,
    id: String,
    stack: String,
    enabled: bool,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| {
        catalog.correct_stack(&id, &stack, enabled)
    })
    .await
}

#[tauri::command]
pub async fn add_component(
    state: State<'_, Runtime>,
    project_id: String,
    name: String,
    root: String,
) -> CommandResult<Component> {
    with_catalog(state, move |catalog| {
        catalog.add_component(&project_id, &name, &kazorbit_core::expand_tilde(&root))
    })
    .await
}

#[tauri::command]
pub async fn merge_component(state: State<'_, Runtime>, id: String) -> CommandResult<bool> {
    with_catalog(state, move |catalog| catalog.merge_component(&id)).await
}

#[tauri::command]
pub async fn list_collections(state: State<'_, Runtime>) -> CommandResult<Vec<Collection>> {
    with_catalog(state, |catalog| catalog.list_collections()).await
}

#[tauri::command]
pub async fn create_collection(
    state: State<'_, Runtime>,
    name: String,
) -> CommandResult<Collection> {
    with_catalog(state, move |catalog| catalog.create_collection(&name)).await
}

#[tauri::command]
pub async fn rename_collection(
    state: State<'_, Runtime>,
    id: String,
    name: String,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| {
        catalog.rename_collection(&id, &name)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn delete_collection(state: State<'_, Runtime>, id: String) -> CommandResult<()> {
    with_catalog(state, move |catalog| {
        catalog.delete_collection(&id)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn add_project_to_collection(
    state: State<'_, Runtime>,
    collection_id: String,
    project_id: String,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| {
        catalog.add_project_to_collection(&collection_id, &project_id)
    })
    .await
}

#[tauri::command]
pub async fn remove_project_from_collection(
    state: State<'_, Runtime>,
    collection_id: String,
    project_id: String,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| {
        catalog.remove_project_from_collection(&collection_id, &project_id)
    })
    .await
}

#[tauri::command]
pub async fn move_project(
    state: State<'_, Runtime>,
    id: String,
    path: String,
) -> CommandResult<Project> {
    with_runtime(state, move |runtime| {
        if is_running(&runtime, &id) {
            return Err(CommandError::new(
                "stop the project before changing its folder",
            ));
        }
        Ok(runtime
            .catalog()?
            .move_project(&id, &kazorbit_core::expand_tilde(&path))?)
    })
    .await
}

#[tauri::command]
pub async fn move_component(
    state: State<'_, Runtime>,
    id: String,
    path: String,
) -> CommandResult<Component> {
    with_catalog(state, move |catalog| {
        catalog.move_component(&id, &kazorbit_core::expand_tilde(&path))
    })
    .await
}
