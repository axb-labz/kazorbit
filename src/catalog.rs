//! The local SQLite catalog of projects, profiles and settings.

use crate::detect::{self, Walk};
use crate::git::{self, Inspection, LastCommit};
use crate::scripts::{self, Script};
use crate::setup::{self, Setup};
use crate::setup_file;
use crate::supervise::{validate_service_dependencies, validate_service_spec};
use crate::{
    canonical_directory, folder_name, invalid, invalid_path, now_seconds, stable_id, to_json,
    unique_id, AgentAccess, CatalogError, ManagedServiceStatus, RunKind, RunRequest, RunSnapshot,
    ServiceSpec, Settings, SupervisionStatus, DEFAULT_EXCLUSIONS,
};
use serde::ser::{SerializeStruct, Serializer};
use serde::{Deserialize, Serialize};
use sqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

mod collections;
mod components;
mod profiles;
mod projects;
mod rows;
mod runs;
mod scan;
mod schema;
mod settings;
mod types;
use rows::*;
use runs::*;
use schema::*;
use types::*;
pub use types::{
    Collection, Component, GitStatus, ProfileEntry, Project, ProjectDetail, ScanReport,
    ServiceProfile, ServiceProfileSummary, SortOrder,
};

pub struct Catalog {
    connection: Connection,
}

impl Catalog {
    pub fn open(path: &Path) -> Result<Self, CatalogError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut connection = Connection::open(path)?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        // Service logs are stored here for read-only integrations. On Windows
        // the application data folder is already private to the user.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        prepare_schema(&mut connection)?;
        Ok(Self { connection })
    }

    /// Open an existing catalog without creating files or
    /// otherwise making a catalog write possible. This is the only catalog
    /// entry point intended for read-only integrations.
    pub fn open_read_only(path: &Path) -> Result<Self, CatalogError> {
        if !path.is_file() {
            return Err(invalid_path(
                "read-only catalog must be an existing regular file",
            ));
        }
        let connection =
            Connection::open_with_flags(path, sqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let version = schema_version(&connection)?;
        // Version 3 differs only in a table read-only callers never look at.
        if version != SCHEMA_VERSION && version != 3 {
            return Err(unsupported_schema(version));
        }
        Ok(Self { connection })
    }

    fn project_root(&self, id: &str) -> Result<String, CatalogError> {
        self.connection
            .query_row("SELECT root FROM projects WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?
            .ok_or_else(|| invalid("project does not exist"))
    }

    fn project_row(&self, id: &str) -> Result<Option<Project>, CatalogError> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = ?1"),
                [id],
                row_to_project,
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests;
