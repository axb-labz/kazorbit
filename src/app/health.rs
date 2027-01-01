//! Checks, reports, release readiness and cleanup.

use super::{blocking, known, with_catalog, with_runtime, CommandError, CommandResult, Runtime};
use kazorbit_core::{
    Attention, CleanupPlan, CleanupReceipt, ProjectDoctorReport, QuarantineEntry,
    ReleaseReadinessReport, RunKind,
};
use std::path::{Path, PathBuf};
use tauri::State;

#[tauri::command]
pub async fn failure_report(
    state: State<'_, Runtime>,
    project_id: String,
    service_id: String,
    kind: RunKind,
) -> CommandResult<String> {
    with_runtime(state, move |runtime| {
        let catalog = runtime.catalog()?;
        let run = runtime
            .services
            .list_runs()
            .into_iter()
            .find(|run| run.project_id == project_id && run.kind == kind);
        let (run, service) = run
            .and_then(|run| {
                let service = run.services.iter().find(|s| s.id == service_id)?.clone();
                Some((run, service))
            })
            .ok_or_else(|| {
                CommandError::new("that service has not been run since Kazorbit opened")
            })?;
        let profile = match &run.profile_id {
            Some(id) => catalog.get_service_profile(id)?,
            None => None,
        };
        let spec = profile
            .as_ref()
            .and_then(|profile| profile.services.iter().find(|s| s.id == service_id));
        let name = if spec.is_some() {
            &service.id
        } else {
            &run.name
        };
        Ok(catalog.failure_report(&project_id, name, spec, &service)?)
    })
    .await
}

#[tauri::command]
pub async fn handover_report(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<String> {
    with_catalog(state, move |catalog| catalog.handover_report(&project_id)).await
}

#[tauri::command]
pub async fn attention(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<Attention>> {
    with_catalog(state, move |catalog| catalog.attention(&project_id)).await
}

#[tauri::command]
pub async fn port_clashes(state: State<'_, Runtime>) -> CommandResult<Vec<Attention>> {
    with_catalog(state, |catalog| catalog.port_clashes()).await
}

#[tauri::command]
pub async fn project_doctor(path: String) -> CommandResult<ProjectDoctorReport> {
    blocking(move || {
        Ok(kazorbit_core::inspect_project_doctor(
            &kazorbit_core::expand_tilde(&path),
        )?)
    })
    .await
}

#[tauri::command]
pub async fn release_readiness(path: String) -> CommandResult<ReleaseReadinessReport> {
    blocking(move || {
        Ok(kazorbit_core::inspect_release_readiness(
            &kazorbit_core::expand_tilde(&path),
        )?)
    })
    .await
}

#[tauri::command]
pub async fn release_diff_preview(
    path: String,
    relative_path: String,
    proposed_content: String,
) -> CommandResult<String> {
    blocking(move || {
        Ok(kazorbit_core::preview_release_diff(
            &kazorbit_core::expand_tilde(&path),
            &relative_path,
            &proposed_content,
        )?)
    })
    .await
}

#[tauri::command]
pub async fn save_text_file(path: String, content: String) -> CommandResult<()> {
    blocking(move || Ok(kazorbit_core::save_text_file(Path::new(&path), &content)?)).await
}

#[tauri::command]
pub async fn cleanup_preview(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<CleanupPlan> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::preview_cleanup(Path::new(&project.root))?)
    })
    .await
}

#[tauri::command]
pub async fn execute_cleanup(
    state: State<'_, Runtime>,
    project_id: String,
    plan: CleanupPlan,
    confirmed: bool,
) -> CommandResult<CleanupReceipt> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        if plan.project_root != project.root {
            return Err(CommandError::new(
                "this plan was measured for a different folder; measure again",
            ));
        }
        let _hold = runtime.tasks.hold(Path::new(&project.root))?;
        Ok(runtime
            .services
            .with_cleanup_guard(Path::new(&project.root), |active_service| {
                kazorbit_core::execute_cleanup_plan(&plan, confirmed, active_service)
            })?)
    })
    .await
}

#[tauri::command]
pub async fn list_quarantine(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<QuarantineEntry>> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::list_quarantine(Path::new(&project.root))?)
    })
    .await
}

#[tauri::command]
pub async fn restore_quarantined(
    state: State<'_, Runtime>,
    project_id: String,
    id: String,
) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        let root = PathBuf::from(known(&runtime, &project_id)?.root);
        let _hold = runtime.tasks.hold(&root)?;
        Ok(kazorbit_core::restore_quarantined(&root, &id)?)
    })
    .await
}

#[tauri::command]
pub async fn purge_quarantine(state: State<'_, Runtime>, project_id: String) -> CommandResult<u64> {
    with_runtime(state, move |runtime| {
        let root = PathBuf::from(known(&runtime, &project_id)?.root);
        let _hold = runtime.tasks.hold(&root)?;
        Ok(kazorbit_core::purge_quarantine(&root)?)
    })
    .await
}

#[tauri::command]
pub async fn add_starting_file(
    state: State<'_, Runtime>,
    project_id: String,
    path: String,
) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::add_release_file(
            Path::new(&project.root),
            &path,
        )?)
    })
    .await
}
