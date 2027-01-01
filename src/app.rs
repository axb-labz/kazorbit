//! What the commands share: their error, the running state and how blocking
//! work leaves the window's thread.

use kazorbit_core::{
    redact_line, ArchiveOperationRegistry, Catalog, CatalogError, Project, ServiceManager,
    TaskManager,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;

#[derive(Debug, Serialize)]
pub struct CommandError {
    pub message: String,
}

impl CommandError {
    pub fn new(message: impl std::fmt::Display) -> Self {
        // A tool or the filesystem may put a value in its message.
        let message = message.to_string();
        Self {
            message: message
                .lines()
                .map(redact_line)
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

impl From<CatalogError> for CommandError {
    fn from(error: CatalogError) -> Self {
        Self::new(error)
    }
}

impl From<std::io::Error> for CommandError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error)
    }
}

pub type CommandResult<T> = Result<T, CommandError>;

#[derive(Clone)]
pub struct Runtime {
    pub services: Arc<ServiceManager>,
    pub tasks: TaskManager,
    pub archives: ArchiveOperationRegistry,
    pub database: PathBuf,
}

impl Runtime {
    pub fn catalog(&self) -> CommandResult<Catalog> {
        Ok(Catalog::open(&self.database)?)
    }
}

/// Run blocking work off the window's thread.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::new(format!("background task failed: {error}")))?
}

pub async fn with_catalog<T: Send + 'static>(
    runtime: State<'_, Runtime>,
    action: impl FnOnce(&mut Catalog) -> Result<T, CatalogError> + Send + 'static,
) -> CommandResult<T> {
    let runtime = runtime.inner().clone();
    blocking(move || Ok(action(&mut runtime.catalog()?)?)).await
}

pub async fn with_runtime<T: Send + 'static>(
    runtime: State<'_, Runtime>,
    action: impl FnOnce(Runtime) -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    let runtime = runtime.inner().clone();
    blocking(move || action(runtime)).await
}

/// A project's name and folder, as the catalog has them. Commands that run or
/// delete things take the project's id and look its folder up here.
pub fn known(runtime: &Runtime, id: &str) -> CommandResult<Project> {
    Ok(runtime
        .catalog()?
        .get_project(id)?
        .ok_or_else(|| CommandError::new("project not found"))?
        .project)
}

pub mod backup;
pub mod health;
pub mod inspect;
pub mod lifetime;
pub mod projects;
pub mod running;
pub mod settings;
pub mod toolkit;
