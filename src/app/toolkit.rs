//! Maintenance tasks, new projects, templates, ports, Git and environment files.

use super::{blocking, known, with_runtime, CommandError, CommandResult, Runtime};
use kazorbit_core::{
    EnvFix, EnvFolder, Generator, ListeningPort, OwnTemplate, Project, Step, SyncState, System,
    Task, TaskKind,
};
use std::path::{Path, PathBuf};
use tauri::State;

#[tauri::command]
pub async fn task_plan(
    state: State<'_, Runtime>,
    project_id: String,
    kind: TaskKind,
) -> CommandResult<Vec<Step>> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::plan_task(Path::new(&project.root), kind)?)
    })
    .await
}

#[tauri::command]
pub async fn start_task(
    state: State<'_, Runtime>,
    project_id: String,
    kind: TaskKind,
) -> CommandResult<Task> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(runtime
            .tasks
            .start(&project.id, &project.name, Path::new(&project.root), kind)?)
    })
    .await
}

#[tauri::command]
pub async fn list_tasks(state: State<'_, Runtime>) -> CommandResult<Vec<Task>> {
    Ok(state.tasks.list())
}

#[tauri::command]
pub async fn cancel_task(state: State<'_, Runtime>, id: u64) -> CommandResult<bool> {
    Ok(state.tasks.cancel(id))
}

#[tauri::command]
pub async fn list_generators() -> CommandResult<Vec<Generator>> {
    blocking(|| Ok(kazorbit_core::generators())).await
}

#[tauri::command]
pub async fn start_create(
    state: State<'_, Runtime>,
    generator: String,
    parent: String,
    name: String,
) -> CommandResult<Task> {
    with_runtime(state, move |runtime| {
        Ok(runtime
            .tasks
            .create(&generator, &kazorbit_core::expand_tilde(&parent), &name)?)
    })
    .await
}

/// Put a new project under version control, if it is not, and in the library.
pub fn adopt(runtime: &Runtime, path: &Path) -> CommandResult<Project> {
    if kazorbit_core::sync_state(path).is_ok_and(|state| !state.repository) {
        // Best effort: a project without Git is still a project.
        let mut git = std::process::Command::new("git");
        kazorbit_core::use_own_environment(&mut git);
        // CREATE_NO_WINDOW: no console window flashes up.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut git, 0x0800_0000);
        let _ = git.args(["init", "--quiet"]).current_dir(path).status();
    }
    Ok(runtime.catalog()?.add_folder(path)?)
}

#[tauri::command]
pub async fn adopt_project(state: State<'_, Runtime>, id: u64) -> CommandResult<Project> {
    with_runtime(state, move |runtime| {
        // Only a folder that a generator of this session made.
        let task = runtime
            .tasks
            .list()
            .into_iter()
            .find(|task| task.id == id && task.kind == TaskKind::Create)
            .ok_or_else(|| CommandError::new("that project was not created here"))?;
        adopt(&runtime, Path::new(&task.root))
    })
    .await
}

#[tauri::command]
pub async fn system_info() -> CommandResult<System> {
    blocking(|| Ok(kazorbit_core::system_report())).await
}

#[tauri::command]
pub async fn ports() -> CommandResult<Vec<ListeningPort>> {
    blocking(|| Ok(kazorbit_core::listening_ports())).await
}

#[tauri::command]
pub async fn stop_listener(port: u16, pid: u32) -> CommandResult<()> {
    blocking(move || Ok(kazorbit_core::stop_port(port, pid)?)).await
}

#[tauri::command]
pub async fn git_overview(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<SyncState> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::sync_state(Path::new(&project.root))?)
    })
    .await
}

#[tauri::command]
pub async fn environment(
    state: State<'_, Runtime>,
    project_id: String,
) -> CommandResult<Vec<EnvFolder>> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::env_report(Path::new(&project.root))?)
    })
    .await
}

#[tauri::command]
pub async fn fix_environment(
    state: State<'_, Runtime>,
    project_id: String,
    folder: String,
    fix: EnvFix,
) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::env_fix(
            Path::new(&project.root),
            &folder,
            fix,
        )?)
    })
    .await
}

pub fn template_store(runtime: &Runtime) -> PathBuf {
    runtime.database.with_file_name("templates")
}

#[tauri::command]
pub async fn templates(state: State<'_, Runtime>) -> CommandResult<Vec<OwnTemplate>> {
    with_runtime(state, |runtime| {
        Ok(kazorbit_core::list_templates(&template_store(&runtime)))
    })
    .await
}

#[tauri::command]
pub async fn keep_template(
    state: State<'_, Runtime>,
    project_id: String,
    name: String,
) -> CommandResult<OwnTemplate> {
    with_runtime(state, move |runtime| {
        let project = known(&runtime, &project_id)?;
        Ok(kazorbit_core::save_template(
            &template_store(&runtime),
            Path::new(&project.root),
            &name,
        )?)
    })
    .await
}

#[tauri::command]
pub async fn remove_template(state: State<'_, Runtime>, id: String) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        Ok(kazorbit_core::delete_template(
            &template_store(&runtime),
            &id,
        )?)
    })
    .await
}

#[tauri::command]
pub async fn use_template(
    state: State<'_, Runtime>,
    id: String,
    parent: String,
    name: String,
) -> CommandResult<Project> {
    with_runtime(state, move |runtime| {
        let made = kazorbit_core::create_from_template(
            &template_store(&runtime),
            &id,
            &kazorbit_core::expand_tilde(&parent),
            &name,
        )?;
        adopt(&runtime, &made)
    })
    .await
}
