//! Saved services, scripts and what is running now.

use super::{with_catalog, with_runtime, CommandError, CommandResult, Runtime};
use kazorbit_core::{Run, RunKind, Script, ServiceProfile, ServiceSpec, Setup};
use tauri::State;

#[tauri::command]
pub async fn list_service_profiles(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<ServiceProfile>> {
    with_runtime(state, move |runtime| {
        let catalog = runtime.catalog()?;
        let summaries = catalog.list_service_profiles(&project_id)?;
        let mut profiles = Vec::with_capacity(summaries.len());
        for summary in summaries {
            if let Some(profile) = catalog.get_service_profile(&summary.id)? {
                profiles.push(profile);
            }
        }
        Ok(profiles)
    })
    .await
}

#[tauri::command]
pub async fn save_service_profile(
    state: State<'_, Runtime>,
    project_id: String,
    profile_id: Option<String>,
    name: String,
    services: Vec<ServiceSpec>,
) -> CommandResult<ServiceProfile> {
    with_catalog(state, move |catalog| {
        catalog.save_service_profile(&project_id, profile_id.as_deref(), &name, &services)
    })
    .await
}

#[tauri::command]
pub async fn delete_service_profile(
    state: State<'_, Runtime>,
    profile_id: String,
) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        let up = runtime.services.list_runs().into_iter().any(|run| {
            run.profile_id.as_deref() == Some(profile_id.as_str())
                && run.services.iter().any(|service| service.state.is_active())
        });
        if up {
            return Err(CommandError::new("stop its services before deleting it"));
        }
        let mut catalog = runtime.catalog()?;
        catalog.remove_service_profile(&profile_id)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn export_setup_file(
    state: State<'_, Runtime>,
    project_id: String,
    replace: bool,
) -> CommandResult<bool> {
    with_catalog(state, move |catalog| {
        catalog.export_setup_file(&project_id, replace)
    })
    .await
}

#[tauri::command]
pub async fn detect_setups(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<Setup>> {
    with_catalog(state, move |catalog| catalog.detect_setups(&project_id)).await
}

#[tauri::command]
pub async fn launch_service_profile(
    state: State<'_, Runtime>,
    profile_id: String,
) -> CommandResult<Run> {
    with_runtime(state, move |runtime| {
        let request = runtime.catalog()?.profile_request(&profile_id)?;
        Ok(runtime.services.launch(request)?)
    })
    .await
}

#[tauri::command]
pub async fn restart_service_profile(
    state: State<'_, Runtime>,
    profile_id: String,
) -> CommandResult<Run> {
    with_runtime(state, move |runtime| {
        let request = runtime.catalog()?.profile_request(&profile_id)?;
        Ok(runtime.services.restart(request)?)
    })
    .await
}

#[tauri::command]
pub async fn stop_service_profile(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Option<Run>> {
    with_runtime(state, move |runtime| {
        Ok(runtime.services.stop(&project_id, RunKind::Profile)?)
    })
    .await
}

#[tauri::command]
pub async fn cancel_service_start(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<bool> {
    Ok(state.services.cancel_start(&project_id))
}

#[tauri::command]
pub async fn stop_run_service(
    state: State<'_, Runtime>,
    project_id: String,
    service_id: String,
) -> CommandResult<Run> {
    with_runtime(state, move |runtime| {
        Ok(runtime.services.stop_service(&project_id, &service_id)?)
    })
    .await
}

#[tauri::command]
pub async fn restart_run_service(
    state: State<'_, Runtime>,
    project_id: String,
    service_id: String,
) -> CommandResult<Run> {
    with_runtime(state, move |runtime| {
        Ok(runtime.services.restart_service(&project_id, &service_id)?)
    })
    .await
}

#[tauri::command]
pub async fn release_service(
    state: State<'_, Runtime>,
    project_id: String,
    service_id: String,
) -> CommandResult<Run> {
    with_runtime(state, move |runtime| {
        Ok(runtime.services.release_service(&project_id, &service_id)?)
    })
    .await
}

#[tauri::command]
pub async fn list_scripts(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<Script>> {
    with_catalog(state, move |catalog| catalog.list_scripts(&project_id)).await
}

#[tauri::command]
pub async fn run_script(
    state: State<'_, Runtime>,
    project_id: String,
    script_id: String,
) -> CommandResult<Run> {
    with_runtime(state, move |runtime| {
        let request = runtime.catalog()?.script_request(&project_id, &script_id)?;
        Ok(runtime.services.launch(request)?)
    })
    .await
}

#[tauri::command]
pub async fn stop_script(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Option<Run>> {
    with_runtime(state, move |runtime| {
        Ok(runtime.services.stop(&project_id, RunKind::Script)?)
    })
    .await
}

#[tauri::command]
pub async fn list_runs(state: State<'_, Runtime>) -> CommandResult<Vec<Run>> {
    Ok(state.services.list_runs())
}
