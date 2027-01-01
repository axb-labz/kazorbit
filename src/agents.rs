//! What connected coding agents may read, and the record of what they asked.

use crate::{now_seconds, CatalogError};
use serde::{Deserialize, Serialize};
use sqlite::{params, Connection, ErrorCode, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Only the newest calls are kept.
const KEPT_CALLS: i64 = 500;
const MAX_CLIENT_CHARS: usize = 60;

/// What a connected agent may read about a shared project. Its name, folder,
/// stack and saved services always go with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAccess {
    /// Off refuses every request.
    pub enabled: bool,
    /// Which services are running.
    pub status: bool,
    /// Health and release checks.
    pub checks: bool,
    /// What a cleanup would remove.
    pub cleanup: bool,
    /// What services printed. Off until the person turns it on.
    pub logs: bool,
}

impl Default for AgentAccess {
    fn default() -> Self {
        Self {
            enabled: true,
            status: true,
            checks: true,
            cleanup: true,
            logs: false,
        }
    }
}

/// One request from an agent. Arguments and answers are never recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentCall {
    pub at: i64,
    /// The name the agent gave for itself.
    pub client: String,
    pub tool: String,
    pub project_id: Option<String>,
    /// `ok`, `refused` or `error`.
    pub outcome: String,
}

/// The record is kept beside the catalog rather than in it, so a server that
/// opens the catalog read-only can still write it.
fn record_path(catalog: &Path) -> PathBuf {
    catalog.with_file_name("agent-activity.sqlite")
}

fn open_record(path: &Path, flags: OpenFlags) -> Result<Connection, CatalogError> {
    let connection = Connection::open_with_flags(path, flags)?;
    // Several agents can be asking at once.
    connection.busy_timeout(Duration::from_secs(2))?;
    Ok(connection)
}

/// Runs `action` on the record. One that can no longer be read is set aside
/// and started afresh, so that requests do not go unrecorded from then on.
fn with_record<T>(
    path: &Path,
    flags: OpenFlags,
    action: impl Fn(&Connection) -> Result<T, CatalogError>,
) -> Result<T, CatalogError> {
    match open_record(path, flags).and_then(|connection| action(&connection)) {
        Err(CatalogError::Sql(sqlite::Error::SqliteFailure(failure, _)))
            if matches!(
                failure.code,
                ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt
            ) =>
        {
            std::fs::rename(path, path.with_extension("damaged"))?;
            open_record(path, OpenFlags::default()).and_then(|connection| action(&connection))
        }
        outcome => outcome,
    }
}

const TABLE: &str = "CREATE TABLE IF NOT EXISTS calls (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    client TEXT NOT NULL,
    tool TEXT NOT NULL,
    project_id TEXT,
    outcome TEXT NOT NULL
);";

/// Add one request to the record.
pub fn record_agent_call(
    catalog: &Path,
    client: &str,
    tool: &str,
    project_id: Option<&str>,
    outcome: &str,
) -> Result<(), CatalogError> {
    let path = record_path(catalog);
    let client: String = client
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_CLIENT_CHARS)
        .collect();
    with_record(&path, OpenFlags::default(), |connection| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        connection.execute_batch(TABLE)?;
        connection.execute(
            "INSERT INTO calls (at, client, tool, project_id, outcome) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now_seconds(), client, tool, project_id, outcome],
        )?;
        connection.execute(
            "DELETE FROM calls WHERE id <= (SELECT MAX(id) FROM calls) - ?1",
            [KEPT_CALLS],
        )?;
        Ok(())
    })
}

/// The newest requests first.
pub fn agent_calls(catalog: &Path, limit: usize) -> Result<Vec<AgentCall>, CatalogError> {
    let path = record_path(catalog);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    with_record(&path, OpenFlags::SQLITE_OPEN_READ_WRITE, |connection| {
        connection.execute_batch(TABLE)?;
        let mut statement = connection.prepare(
            "SELECT at, client, tool, project_id, outcome FROM calls ORDER BY id DESC LIMIT ?1",
        )?;
        let calls = statement
            .query_map([limit.min(KEPT_CALLS as usize) as i64], |row| {
                Ok(AgentCall {
                    at: row.get(0)?,
                    client: row.get(1)?,
                    tool: row.get(2)?,
                    project_id: row.get(3)?,
                    outcome: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(calls)
    })
}

pub fn clear_agent_calls(catalog: &Path) -> Result<(), CatalogError> {
    let path = record_path(catalog);
    if !path.is_file() {
        return Ok(());
    }
    with_record(&path, OpenFlags::SQLITE_OPEN_READ_WRITE, |connection| {
        connection.execute_batch(TABLE)?;
        connection.execute("DELETE FROM calls", [])?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_keeps_only_the_newest_calls() {
        let folder = std::env::temp_dir().join(format!("kazorbit-calls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let catalog = folder.join("catalog.sqlite");
        assert!(agent_calls(&catalog, 10).unwrap().is_empty());
        for index in 0..KEPT_CALLS + 5 {
            record_agent_call(&catalog, "a\nb", &format!("tool{index}"), None, "ok").unwrap();
        }
        let calls = agent_calls(&catalog, usize::MAX).unwrap();
        assert_eq!(calls.len(), KEPT_CALLS as usize);
        assert_eq!(calls[0].tool, format!("tool{}", KEPT_CALLS + 4));
        assert_eq!(calls[0].client, "ab");
        clear_agent_calls(&catalog).unwrap();
        assert!(agent_calls(&catalog, 10).unwrap().is_empty());

        // A record that is not a database any more does not end the record.
        std::fs::write(record_path(&catalog), "not a database, ".repeat(100)).unwrap();
        record_agent_call(&catalog, "a", "after", None, "ok").unwrap();
        assert_eq!(agent_calls(&catalog, 10).unwrap()[0].tool, "after");
        let _ = std::fs::remove_dir_all(folder);
    }
}
