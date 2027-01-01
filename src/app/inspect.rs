//! Looking a project over, and copying it out to hand to someone else.

use super::{known, with_runtime, CommandResult, Runtime};
use kazorbit_core::{ExportPlan, ExportReceipt, RuntimeCheck, SecurityScan, ServiceDiagnostic};
use std::path::Path;
use tauri::State;

#[tauri::command]
pub async fn security_scan(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<SecurityScan> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::security_scan(Path::new(&project.root))?)
    })
    .await
}

#[tauri::command]
pub async fn runtime_checks(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<RuntimeCheck>> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::runtime_checks(Path::new(&project.root))?)
    })
    .await
}

#[tauri::command]
pub async fn service_diagnostics(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<ServiceDiagnostic>> {
    with_runtime(state, move |runtime| {
        let runs = runtime.services.list_runs();
        Ok(runtime.catalog()?.service_diagnostics(&project_id, &runs)?)
    })
    .await
}

#[tauri::command]
pub async fn export_plan(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<ExportPlan> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::export_plan(Path::new(&project.root))?)
    })
    .await
}

#[tauri::command]
pub async fn export_project(
    state: State<'_, Runtime>,
    project_id: String,
    destination: String,
) -> CommandResult<ExportReceipt> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::export_project(
            Path::new(&project.root),
            &kazorbit_core::expand_tilde(&destination),
        )?)
    })
    .await
}
