//! The database tables, and which versions of them are opened.

use super::*;

pub(super) const SCHEMA_VERSION: i64 = 4;

/// Folders taken out of the library, so a later scan does not bring them back.
const REMOVED_PROJECTS: &str = "CREATE TABLE removed_projects (root TEXT PRIMARY KEY);";

pub(super) fn schema_version(connection: &Connection) -> Result<i64, CatalogError> {
    Ok(connection.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

pub(super) fn create_schema(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch(
        "CREATE TABLE projects (
             id TEXT PRIMARY KEY,
             root TEXT NOT NULL UNIQUE,
             name TEXT NOT NULL,
             stacks_json TEXT NOT NULL,
             evidence_json TEXT NOT NULL,
             manual_stacks_json TEXT NOT NULL DEFAULT '[]',
             hidden_stacks_json TEXT NOT NULL DEFAULT '[]',
             lifecycle TEXT NOT NULL DEFAULT 'active',
             last_opened INTEGER,
             tags_json TEXT NOT NULL DEFAULT '[]',
             git_state TEXT NOT NULL DEFAULT 'unknown',
             git_branch TEXT,
             git_dirty INTEGER,
             git_commit_subject TEXT,
             git_commit_time INTEGER,
             created_at INTEGER NOT NULL
         );
         CREATE TABLE service_profiles (
             id TEXT PRIMARY KEY,
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             name TEXT NOT NULL,
             services_json TEXT NOT NULL,
             created_at INTEGER NOT NULL
         );
         CREATE TABLE collections (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL UNIQUE,
             created_at INTEGER NOT NULL
         );
         CREATE TABLE collection_projects (
             collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             PRIMARY KEY (collection_id, project_id)
         );
         CREATE TABLE components (
             id TEXT PRIMARY KEY,
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             name TEXT NOT NULL,
             root TEXT NOT NULL UNIQUE,
             stacks_json TEXT NOT NULL,
             evidence_json TEXT NOT NULL,
             created_at INTEGER NOT NULL
         );
         CREATE TABLE removed_components (
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             root TEXT NOT NULL,
             PRIMARY KEY (project_id, root)
         );
         CREATE TABLE settings (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );
         CREATE TABLE run_snapshots (
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             kind TEXT NOT NULL,
             snapshot_json TEXT NOT NULL,
             updated_at INTEGER NOT NULL,
             PRIMARY KEY (project_id, kind)
         );
         CREATE TABLE agent_projects (
             project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE
         );",
    )?;
    connection.execute_batch(REMOVED_PROJECTS)?;
    Ok(())
}

pub(super) fn unsupported_schema(version: i64) -> CatalogError {
    if version > SCHEMA_VERSION {
        invalid("this catalog was written by a newer Kazorbit; update the app to open it")
    } else {
        invalid("this catalog was made by a pre-release build of Kazorbit; move it aside to start a new one")
    }
}

/// Make the tables of a new catalog. A later change to the schema goes here, as
/// an upgrade from the version before; one that rewrites anything must keep a
/// copy of the file first.
pub(super) fn prepare_schema(connection: &mut Connection) -> Result<(), CatalogError> {
    if schema_version(connection)? == SCHEMA_VERSION {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another process may have made them while we waited for the lock.
    let version = schema_version(&transaction)?;
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    if version == 3 {
        transaction.execute_batch(REMOVED_PROJECTS)?;
        transaction.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
        transaction.commit()?;
        return Ok(());
    }
    let empty: bool = transaction.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table')",
        [],
        |row| row.get(0),
    )?;
    if version != 0 || !empty {
        return Err(unsupported_schema(version));
    }
    create_schema(&transaction)?;
    transaction.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
    transaction.commit()?;
    Ok(())
}
