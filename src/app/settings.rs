//! Settings, opening things outside the app and agent access.

use super::{blocking, with_catalog, with_runtime, CommandResult, Runtime};
use kazorbit_core::{AgentAccess, AgentCall, Settings, SettingsInfo};
use serde::Serialize;
use tauri::State;

#[tauri::command]
pub async fn open_project_action(
    state: State<'_, Runtime>,
    action: String,
    path: String,
) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        let settings = runtime.catalog()?.settings()?;
        Ok(kazorbit_core::open_external_action(
            &action,
            &kazorbit_core::expand_tilde(&path),
            &settings,
        )?)
    })
    .await
}

#[tauri::command]
pub async fn open_url(url: String) -> CommandResult<()> {
    blocking(move || Ok(kazorbit_core::open_url(&url)?)).await
}

#[derive(Serialize)]
pub struct AppSettings {
    #[serde(flatten)]
    pub info: SettingsInfo,
    pub data_folder: String,
}

#[tauri::command]
pub async fn get_settings(state: State<'_, Runtime>) -> CommandResult<AppSettings> {
    let data_folder = state
        .database
        .parent()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    with_catalog(state, move |catalog| {
        Ok(AppSettings {
            info: kazorbit_core::settings_info(&catalog.settings()?),
            data_folder,
        })
    })
    .await
}

#[tauri::command]
pub async fn save_settings(state: State<'_, Runtime>, settings: Settings) -> CommandResult<()> {
    with_runtime(state, move |runtime| {
        runtime.catalog()?.save_settings(&settings)?;
        runtime
            .services
            .set_stop_background_on_exit(settings.stop_background_on_exit);
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct McpConfig {
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Serialize)]
pub struct Agents {
    pub access: AgentAccess,
    pub shared: Vec<String>,
    /// The newest requests first.
    pub calls: Vec<AgentCall>,
}

/// How many requests the Agents page lists.
pub const LISTED_CALLS: usize = 50;

#[tauri::command]
pub async fn get_agents(state: State<'_, Runtime>) -> CommandResult<Agents> {
    let database = state.database.clone();
    with_catalog(state, move |catalog| {
        Ok(Agents {
            access: catalog.agent_access()?,
            shared: catalog.agent_projects()?,
            // A damaged record must not take the sharing controls with it.
            calls: kazorbit_core::agent_calls(&database, LISTED_CALLS).unwrap_or_default(),
        })
    })
    .await
}

#[tauri::command]
pub async fn save_agent_access(
    state: State<'_, Runtime>,
    access: AgentAccess,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| catalog.save_agent_access(&access)).await
}

#[tauri::command]
pub async fn set_agent_projects(
    state: State<'_, Runtime>,
    ids: Vec<String>,
    shared: bool,
) -> CommandResult<()> {
    with_catalog(state, move |catalog| {
        catalog.set_agent_projects(&ids, shared)
    })
    .await
}

#[tauri::command]
pub async fn clear_agent_activity(state: State<'_, Runtime>) -> CommandResult<()> {
    let database = state.database.clone();
    blocking(move || Ok(kazorbit_core::clear_agent_calls(&database)?)).await
}

/// How an agent starts the server. With no project it covers every shared one.
#[tauri::command]
pub async fn get_mcp_config(
    state: State<'_, Runtime>,
    project_id: Option<String>,
) -> CommandResult<McpConfig> {
    let mut args = vec![
        "--catalog".to_string(),
        state.database.to_string_lossy().into_owned(),
    ];
    if let Some(id) = project_id {
        args.extend(["--project-id".to_string(), id]);
    }
    // Inside an AppImage the programs live in a mount that vanishes on exit, so the
    // AppImage itself is the stable thing to launch. Otherwise the server is installed
    // beside the app.
    let program = std::env::current_exe().ok();
    // Started from a terminal that is itself an AppImage, its variables are inherited.
    let mounted = std::env::var_os("APPDIR")
        .and_then(|mount| std::fs::canonicalize(mount).ok())
        .is_some_and(|mount| program.as_ref().is_some_and(|path| path.starts_with(mount)));
    let command = match std::env::var("APPIMAGE").ok().filter(|_| mounted) {
        Some(appimage) => {
            args.insert(0, "mcp".to_string());
            appimage
        }
        None => program
            .map(|path| {
                path.with_file_name(format!("kazorbit-mcp{}", std::env::consts::EXE_SUFFIX))
            })
            .filter(|path| path.is_file())
            .map_or_else(
                || "kazorbit-mcp".to_string(),
                |path| path.to_string_lossy().into_owned(),
            ),
    };
    Ok(McpConfig { command, args })
}
